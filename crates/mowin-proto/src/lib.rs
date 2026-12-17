//! 未知项求助协议（PLAN §5.2）。
//!
//! 流程：`lookup`（查共享知识库，免费）→ 未命中则 `analyze`（AI，异步）→ 可能被追问证据（最多 2 轮）
//! → 拿到服务端签名的 [`SignedResult`] → 客户端用 [`accept`] 验签、二次安全校验 → 用户确认执行 → `feedback`。

pub mod api;
pub mod flow;
#[cfg(feature = "http")]
pub mod http;
pub mod ipc;
pub mod mock;
pub mod queue;
pub mod ui;
pub mod update;

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use mowin_core::engine::{Assessment, Source};
use mowin_core::model::{Finding, ItemKind, Verdict};
use mowin_core::normalize::PathEnv;
use mowin_core::{Action, SafetyPolicy};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const API_VERSION: &str = "v1";
/// 一次请求最多的条目数。
pub const MAX_ITEMS_PER_REQUEST: usize = 50;
/// 证据追问最多轮数。
pub const MAX_EVIDENCE_ROUNDS: u8 = 2;
/// 低于此置信度只能判「可疑」且不默认勾选。
pub const MIN_CONFIDENCE_FOR_ACTION: f32 = 0.7;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientInfo {
    /// 随机 UUID，与支付账号分开存储。
    pub device_id: String,
    pub version: String,
    pub rulepack: String,
    pub os: String,
}

/// 基础特征：只包含 PLAN §5.2.3 允许的字段，且已脱敏。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Features {
    pub kind: ItemKind,
    pub name: String,
    pub location: String,
    pub path: Option<String>,
    pub command_line: Option<String>,
    pub signer: Option<String>,
    pub signature_state: String,
    pub product: Option<String>,
    pub sha256: Option<String>,
    #[serde(default)]
    pub extra: BTreeMap<String, String>,
}

/// 允许随特征上送的额外字段（其余字段如 pid、用户 SID 一律丢弃）。
const SAFE_EXTRA_KEYS: &[&str] = &[
    "trigger",
    "start_type",
    "browser",
    "extension_id",
    "reg_value",
    "file_size",
    "compile_time",
    "homepage_host",
    "search_host",
];

impl Features {
    pub fn from_finding(f: &Finding, env: &PathEnv) -> Self {
        let user_scrub = |s: &str| env.sanitize_command_line(s);
        Features {
            kind: f.kind,
            name: f.name.clone(),
            location: user_scrub(&f.location),
            path: f.target.as_deref().map(|p| env.normalize_path(p)),
            command_line: f.command_line.as_deref().map(user_scrub),
            signer: f.signature.signer().map(str::to_string),
            signature_state: serde_json::to_value(&f.signature)
                .ok()
                .and_then(|v| v.get("state").and_then(|s| s.as_str()).map(str::to_string))
                .unwrap_or_else(|| "unknown".into()),
            product: f.product.clone(),
            sha256: f.sha256.clone(),
            extra: f
                .extra
                .iter()
                .filter(|(k, _)| SAFE_EXTRA_KEYS.contains(&k.as_str()))
                .map(|(k, v)| (k.clone(), user_scrub(v)))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// 本地临时 ID（即 Finding::id）。
    pub item_id: String,
    pub fingerprint: String,
    pub features: Features,
}

impl Item {
    pub fn from_finding(f: &Finding, env: &PathEnv) -> Self {
        Item {
            item_id: f.id.clone(),
            fingerprint: f.fingerprint(),
            features: Features::from_finding(f, env),
        }
    }
}

/// `POST /v1/lookup` 与 `POST /v1/analyze` 的请求体。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemsRequest {
    pub client: ClientInfo,
    pub items: Vec<Item>,
}

impl ItemsRequest {
    /// 按 [`MAX_ITEMS_PER_REQUEST`] 分批。
    pub fn batches(client: &ClientInfo, items: Vec<Item>) -> Vec<ItemsRequest> {
        items
            .chunks(MAX_ITEMS_PER_REQUEST)
            .map(|c| ItemsRequest {
                client: client.clone(),
                items: c.to_vec(),
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LookupResponse {
    pub results: Vec<SignedResult>,
    /// 知识库未命中的 item_id，需要 analyze。
    pub misses: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalyzeAccepted {
    pub job_id: String,
    /// 本次扣除的额度（按指纹计）。
    pub charged: u32,
    pub eta_secs: u32,
}

/// 服务端只能从这里点名要补充证据（PLAN §5.2.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    PeImports,
    SectionEntropy,
    VersionInfo,
    SiblingFiles,
    ParentChain,
    RelatedRegKeys,
    SameInstallerEntries,
    NetworkDomains,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceRequest {
    pub item_id: String,
    pub kinds: Vec<EvidenceKind>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceSubmission {
    pub job_id: String,
    pub round: u8,
    pub items: BTreeMap<String, BTreeMap<EvidenceKind, serde_json::Value>>,
}

/// `GET /v1/jobs/{id}` 与 SSE 推送的状态。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum JobStatus {
    Pending {
        progress: u8,
    },
    NeedEvidence {
        round: u8,
        requests: Vec<EvidenceRequest>,
    },
    Done {
        results: Vec<SignedResult>,
    },
    Failed {
        reason: String,
        retry_after_secs: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Precondition {
    FileSha256 { path: String, sha256: String },
}

/// 处理方法正文（被签名的部分）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultBody {
    pub item_id: String,
    pub fingerprint: String,
    pub device_id: String,
    pub verdict: Verdict,
    pub confidence: f32,
    pub explain_zh: String,
    /// `rule:R-…`、`provisional:P-…`、`cache:…`、`ai:job-…`。
    pub source: String,
    pub plan: Vec<Action>,
    #[serde(default)]
    pub preconditions: Vec<Precondition>,
    /// Unix 秒。
    pub expires_at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignedResult {
    #[serde(flatten)]
    pub body: ResultBody,
    pub key_id: String,
    pub sig: String,
}

impl ResultBody {
    fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("ResultBody 总能序列化")
    }

    /// 服务端签名。
    pub fn sign(self, key: &SigningKey, key_id: &str) -> SignedResult {
        let sig = B64.encode(key.sign(&self.bytes()).to_bytes());
        SignedResult {
            body: self,
            key_id: key_id.into(),
            sig,
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum AcceptError {
    #[error("处理方法签名无效")]
    BadSignature,
    #[error("处理方法不是发给本设备的")]
    WrongDevice,
    #[error("处理方法对应的软件指纹与本机不一致")]
    FingerprintMismatch,
    #[error("处理方法已过期")]
    Expired,
    #[error("文件已变化（哈希不一致），不执行")]
    PreconditionFailed,
}

impl SignedResult {
    pub fn verify(&self, key: &VerifyingKey) -> Result<(), AcceptError> {
        let raw = B64
            .decode(&self.sig)
            .map_err(|_| AcceptError::BadSignature)?;
        let sig = Signature::from_slice(&raw).map_err(|_| AcceptError::BadSignature)?;
        key.verify(&self.body.bytes(), &sig)
            .map_err(|_| AcceptError::BadSignature)
    }
}

/// 客户端接收云端处理方法：验签 → 设备/指纹/有效期 → 前置条件 → 置信度降级 → 本地安全策略过滤。
pub fn accept(
    result: &SignedResult,
    finding: &Finding,
    device_id: &str,
    now_unix: u64,
    key: &VerifyingKey,
    policy: &SafetyPolicy,
) -> Result<Assessment, AcceptError> {
    result.verify(key)?;
    let b = &result.body;
    if b.device_id != device_id {
        return Err(AcceptError::WrongDevice);
    }
    if b.fingerprint != finding.fingerprint() {
        return Err(AcceptError::FingerprintMismatch);
    }
    if now_unix >= b.expires_at {
        return Err(AcceptError::Expired);
    }
    for p in &b.preconditions {
        match p {
            Precondition::FileSha256 { sha256, .. } => {
                if finding
                    .sha256
                    .as_deref()
                    .map(|h| h.eq_ignore_ascii_case(sha256))
                    != Some(true)
                {
                    return Err(AcceptError::PreconditionFailed);
                }
            }
        }
    }

    let mut verdict = b.verdict;
    let mut plan = b.plan.clone();
    if b.confidence < MIN_CONFIDENCE_FOR_ACTION && verdict > Verdict::Suspicious {
        verdict = Verdict::Suspicious;
    }
    // AI 也判不了，或低置信度：只保留保守、可逆的动作（禁用而不删除）。
    if matches!(verdict, Verdict::Unknown | Verdict::Suspicious) {
        plan = plan.iter().filter_map(Action::conservative).collect();
    }
    let (plan, rejected) = policy.filter(plan);
    Ok(Assessment {
        finding_id: finding.id.clone(),
        verdict,
        confidence: b.confidence,
        source: Source::Cloud(b.source.clone()),
        reason_zh: b.explain_zh.clone(),
        checked: verdict.checked_by_default() && !plan.is_empty(),
        plan,
        rejected,
        tags: vec![],
    })
}

/// `POST /v1/feedback`：执行结果回流，用于临时规则升级与撤销率熔断（PLAN §5.2.6）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Feedback {
    pub client: ClientInfo,
    pub entries: Vec<FeedbackEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeedbackEntry {
    pub item_id: String,
    pub fingerprint: String,
    pub source: String,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    Executed,
    Failed { reason: String },
    Undone,
    UserSkipped,
}

/// 云端接口。P1 使用 [`mock::MockCloud`]，P2 实现 HTTP 版本。
pub trait Cloud {
    type Error: std::error::Error;
    fn lookup(&mut self, req: &ItemsRequest) -> Result<LookupResponse, Self::Error>;
    fn analyze(&mut self, req: &ItemsRequest) -> Result<AnalyzeAccepted, Self::Error>;
    fn job(&mut self, job_id: &str) -> Result<JobStatus, Self::Error>;
    fn submit_evidence(&mut self, ev: &EvidenceSubmission) -> Result<(), Self::Error>;
    fn feedback(&mut self, fb: &Feedback) -> Result<(), Self::Error>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use mowin_core::model::Signature;

    fn finding() -> Finding {
        let mut f = Finding::new(
            ItemKind::ScheduledTask,
            r"\Microsoft\Windows\UpdateSvcX",
            "UpdateSvcX",
        );
        f.target = Some(r"C:\Users\Dicky\AppData\Roaming\kx8\run.exe".into());
        f.command_line =
            Some(r"C:\Users\Dicky\AppData\Roaming\kx8\run.exe --u=https://x.cn/?id=Dicky".into());
        f.signature = Signature::Unsigned;
        f.sha256 = Some("ab".repeat(32));
        f.extra.insert("trigger".into(), "every_30m".into());
        f.extra.insert("user_sid".into(), "S-1-5-21-xxx".into());
        f
    }

    fn body(f: &Finding) -> ResultBody {
        ResultBody {
            item_id: f.id.clone(),
            fingerprint: f.fingerprint(),
            device_id: "dev-1".into(),
            verdict: Verdict::Malicious,
            confidence: 0.93,
            explain_zh: "伪装微软任务".into(),
            source: "ai:job-1".into(),
            plan: vec![
                Action::DeleteTask {
                    path: f.location.clone(),
                },
                Action::DisableTask {
                    path: f.location.clone(),
                },
                Action::QuarantineFile {
                    path: f.target.clone().unwrap(),
                    expect_sha256: f.sha256.clone(),
                },
            ],
            preconditions: vec![Precondition::FileSha256 {
                path: f.target.clone().unwrap(),
                sha256: f.sha256.clone().unwrap(),
            }],
            expires_at: 2_000,
        }
    }

    fn policy() -> SafetyPolicy {
        SafetyPolicy::new(PathEnv::example("Dicky"))
    }

    #[test]
    fn features_are_scrubbed() {
        let it = Item::from_finding(&finding(), &PathEnv::example("Dicky"));
        let json = serde_json::to_string(&it).unwrap();
        assert!(!json.to_lowercase().contains("dicky"), "{json}");
        assert!(!json.contains("S-1-5-21"), "非白名单字段不得上送");
        assert!(json.contains("every_30m"));
        assert_eq!(it.features.path.as_deref(), Some(r"%APPDATA%\kx8\run.exe"));
    }

    #[test]
    fn accept_verifies_and_filters() {
        let key = SigningKey::generate(&mut rand::rngs::OsRng);
        let f = finding();
        let signed = body(&f).sign(&key, "k1");
        let a = accept(&signed, &f, "dev-1", 1_000, &key.verifying_key(), &policy()).unwrap();
        assert_eq!(a.verdict, Verdict::Malicious);
        // 删除微软目录下的任务被安全策略拦下，禁用与隔离保留
        assert_eq!(a.plan.len(), 2);
        assert_eq!(a.rejected.len(), 1);
        assert!(a.checked);
    }

    #[test]
    fn accept_rejects_tampering_and_misuse() {
        let key = SigningKey::generate(&mut rand::rngs::OsRng);
        let f = finding();
        let vk = key.verifying_key();
        let mut tampered = body(&f).sign(&key, "k1");
        tampered.body.plan.push(Action::KillProcess {
            pid: 4,
            image: "x.exe".into(),
        });
        assert_eq!(
            accept(&tampered, &f, "dev-1", 1_000, &vk, &policy()),
            Err(AcceptError::BadSignature)
        );

        let ok = body(&f).sign(&key, "k1");
        assert_eq!(
            accept(&ok, &f, "dev-2", 1_000, &vk, &policy()),
            Err(AcceptError::WrongDevice)
        );
        assert_eq!(
            accept(&ok, &f, "dev-1", 2_000, &vk, &policy()),
            Err(AcceptError::Expired)
        );

        let mut changed = f.clone();
        changed.sha256 = Some("cd".repeat(32));
        // 指纹含哈希，变化后先被指纹校验拦下
        assert_eq!(
            accept(&ok, &changed, "dev-1", 1_000, &vk, &policy()),
            Err(AcceptError::FingerprintMismatch)
        );
    }

    #[test]
    fn low_confidence_is_downgraded_to_conservative_plan() {
        let key = SigningKey::generate(&mut rand::rngs::OsRng);
        let f = finding();
        let mut b = body(&f);
        b.confidence = 0.5;
        b.location_free_plan();
        let a = accept(
            &b.sign(&key, "k1"),
            &f,
            "dev-1",
            1_000,
            &key.verifying_key(),
            &policy(),
        )
        .unwrap();
        assert_eq!(a.verdict, Verdict::Suspicious);
        assert!(!a.checked);
        assert!(a.plan.iter().all(|x| !x.is_destructive()));
    }

    impl ResultBody {
        fn location_free_plan(&mut self) {
            self.plan = vec![Action::DeleteService {
                name: "DriverBoostSvc".into(),
            }];
        }
    }

    #[test]
    fn batching() {
        let env = PathEnv::example("u");
        let items: Vec<Item> = (0..120)
            .map(|i| {
                Item::from_finding(&Finding::new(ItemKind::RunKey, format!("k{i}"), "n"), &env)
            })
            .collect();
        let client = ClientInfo {
            device_id: "d".into(),
            version: "0.1.0".into(),
            rulepack: "r".into(),
            os: "w".into(),
        };
        let b = ItemsRequest::batches(&client, items);
        assert_eq!(
            b.iter().map(|r| r.items.len()).collect::<Vec<_>>(),
            vec![50, 50, 20]
        );
    }
}
