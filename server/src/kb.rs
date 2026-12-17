//! 知识库：把云端判定落到具体条目、服务端安全校验、签名，以及 lookup 查询（PLAN §5.2.5）。
//!
//! AI 与人工只给出「步骤」（[`Step`]，与规则相同），由服务端结合本条目的特征生成具体动作，
//! 所以判定无法指向条目以外的文件或注册表。

use crate::error::AppResult;
use crate::state::{AppState, RuleSet};
use crate::util::now;
use mowin_core::model::{Finding, Signature, Verdict};
use mowin_core::normalize::PathEnv;
use mowin_core::rules::{resolve, Step};
use mowin_core::{Action, SafetyPolicy};
use mowin_proto::{Item, LookupResponse, Precondition, ResultBody, SignedResult};
use serde::{Deserialize, Serialize};

/// 一条判定（规则、临时规则、缓存或 AI 给出）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Judgement {
    pub verdict: Verdict,
    pub confidence: f32,
    pub explain_zh: String,
    pub steps: Vec<Step>,
    /// `rule:R-…`、`provisional:…`、`cache:…`、`ai:job-…`、`whitelist`。
    pub source: String,
}

/// 由脱敏特征还原一个「伪发现项」，用于规则匹配与步骤落地。路径保持 `%APPDATA%\…` 形式。
pub fn pseudo_finding(item: &Item) -> Finding {
    let ft = &item.features;
    let mut f = Finding::new(ft.kind, ft.location.clone(), ft.name.clone());
    f.id = item.item_id.clone();
    f.target = ft.path.clone();
    f.command_line = ft.command_line.clone();
    f.sha256 = ft.sha256.clone();
    f.product = ft.product.clone();
    f.signature = match (ft.signature_state.as_str(), &ft.signer) {
        ("valid", Some(s)) => Signature::Valid { signer: s.clone() },
        ("unsigned", _) => Signature::Unsigned,
        ("invalid", _) => Signature::Invalid {
            reason: String::new(),
        },
        _ => Signature::Unknown,
    };
    f.extra = ft.extra.clone();
    // 注册表类条目的位置是「键\值名」，拆出 reg_key / reg_value 供步骤使用
    if !f.extra.contains_key("reg_key") {
        if let Some((k, v)) = ft.location.rsplit_once('\\') {
            if k.to_uppercase().starts_with("HK") {
                f.extra.insert("reg_key".into(), k.into());
                f.extra
                    .entry("reg_value".into())
                    .or_insert_with(|| v.into());
            }
        }
    }
    if ft.kind == mowin_core::ItemKind::Service && !f.extra.contains_key("service_name") {
        f.extra.insert("service_name".into(), ft.location.clone());
    }
    f
}

/// 服务端使用的安全策略：路径已规范化，用空环境即可。
pub fn policy(rules: &RuleSet) -> SafetyPolicy {
    SafetyPolicy::new(PathEnv::default()).with_additions(rules.protected.clone())
}

/// 步骤 → 动作；不适用于本条目的步骤直接丢弃，再经安全策略过滤。
pub fn plan_for(steps: &[Step], f: &Finding, policy: &SafetyPolicy) -> Vec<Action> {
    let actions: Vec<Action> = steps.iter().filter_map(|s| resolve(*s, f).ok()).collect();
    policy.filter(actions).0
}

/// 服务端校验（PLAN §5.2.5 第 4 步）：白名单签名者不能被判恶意、低置信度降级、不确定时只保留保守步骤。
pub fn sanitize(mut j: Judgement, f: &Finding, rules: &RuleSet) -> Judgement {
    let trusted = f
        .signature
        .signer()
        .is_some_and(|s| rules.whitelist.trusts_signer(s))
        || f.sha256
            .as_deref()
            .is_some_and(|h| rules.whitelist.trusts_hash(h));
    if trusted && j.verdict > Verdict::Benign {
        return Judgement {
            verdict: Verdict::Benign,
            confidence: 1.0,
            explain_zh: "签名者在可信白名单中，判为正常".into(),
            steps: vec![],
            source: j.source,
        };
    }
    j.confidence = j.confidence.clamp(0.0, 1.0);
    if j.confidence < mowin_proto::MIN_CONFIDENCE_FOR_ACTION && j.verdict > Verdict::Suspicious {
        j.verdict = Verdict::Suspicious;
    }
    if matches!(j.verdict, Verdict::Benign) {
        j.steps.clear();
    }
    if matches!(j.verdict, Verdict::Unknown | Verdict::Suspicious) {
        j.steps
            .retain(|s| matches!(s, Step::Disable | Step::SuspendProcess));
    }
    j
}

/// 签名下发。
pub fn sign(
    st: &AppState,
    item: &Item,
    device_id: &str,
    j: &Judgement,
    expires_at: i64,
) -> SignedResult {
    let rules = st.rules();
    let f = pseudo_finding(item);
    let j = sanitize(j.clone(), &f, &rules);
    let plan = plan_for(&j.steps, &f, &policy(&rules));
    let mut preconditions = vec![];
    if let (Some(path), Some(sha)) = (&f.target, &f.sha256) {
        if plan
            .iter()
            .any(|a| matches!(a, Action::QuarantineFile { .. }))
        {
            preconditions.push(Precondition::FileSha256 {
                path: path.clone(),
                sha256: sha.clone(),
            });
        }
    }
    ResultBody {
        item_id: item.item_id.clone(),
        fingerprint: item.fingerprint.clone(),
        device_id: device_id.into(),
        verdict: j.verdict,
        confidence: j.confidence,
        explain_zh: j.explain_zh.clone(),
        source: j.source.clone(),
        plan,
        preconditions,
        expires_at: expires_at.max(0) as u64,
    }
    .sign(&st.key, &st.config.key_id)
}

/// 指纹库聚合（ingest）：记录特征与设备数。
pub async fn ingest(st: &AppState, device_id: &str, items: &[Item]) -> AppResult<()> {
    let t = now();
    let mut tx = crate::util::write_tx(&st.db).await?;
    for it in items {
        let ft = &it.features;
        let kind = serde_json::to_value(ft.kind)?
            .as_str()
            .unwrap_or("unknown")
            .to_string();
        sqlx::query(
            "INSERT INTO fingerprints(fingerprint, kind, name, signer, product, sha256, path, features, device_count, first_seen, last_seen)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, 0, ?, ?)
             ON CONFLICT(fingerprint) DO UPDATE SET features = excluded.features, last_seen = excluded.last_seen,
               path = COALESCE(excluded.path, fingerprints.path)",
        )
        .bind(&it.fingerprint)
        .bind(&kind)
        .bind(&ft.name)
        .bind(&ft.signer)
        .bind(&ft.product)
        .bind(&ft.sha256)
        .bind(&ft.path)
        .bind(serde_json::to_string(ft)?)
        .bind(t)
        .bind(t)
        .execute(&mut *tx)
        .await?;
        let new = sqlx::query(
            "INSERT OR IGNORE INTO fingerprint_devices(fingerprint, device_id, first_seen) VALUES (?, ?, ?)",
        )
        .bind(&it.fingerprint)
        .bind(device_id)
        .bind(t)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if new > 0 {
            sqlx::query(
                "UPDATE fingerprints SET device_count = device_count + 1 WHERE fingerprint = ?",
            )
            .bind(&it.fingerprint)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
pub struct KnowledgeRow {
    pub fingerprint: String,
    pub verdict: String,
    pub confidence: f64,
    pub explain_zh: String,
    pub plan: String,
    pub origin: String,
    pub status: String,
    pub expires_at: i64,
}

pub fn parse_verdict(s: &str) -> Verdict {
    serde_json::from_value(serde_json::Value::String(s.into())).unwrap_or(Verdict::Unknown)
}

pub fn verdict_str(v: Verdict) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|x| x.as_str().map(str::to_string))
        .unwrap_or_else(|| "unknown".into())
}

impl KnowledgeRow {
    pub fn judgement(&self) -> Judgement {
        let tag = &crate::util::sha256_hex(self.fingerprint.as_bytes())[..12];
        Judgement {
            verdict: parse_verdict(&self.verdict),
            confidence: self.confidence as f32,
            explain_zh: self.explain_zh.clone(),
            steps: serde_json::from_str(&self.plan).unwrap_or_default(),
            source: match self.status.as_str() {
                "provisional" => format!("provisional:P-{tag}"),
                _ if self.origin.starts_with("admin") => format!("manual:M-{tag}"),
                _ => format!("cache:C-{tag}"),
            },
        }
    }
}

/// 查询知识库：正式规则 → 临时规则 / 人工判定 → 判定缓存。
pub async fn find(
    st: &AppState,
    item: &Item,
    in_gray: bool,
) -> AppResult<Option<(Judgement, i64)>> {
    let t = now();
    let rules = st.rules();
    let f = pseudo_finding(item);
    let env = PathEnv::default();
    let week = t + 7 * 86_400;
    // 白名单
    if f.signature
        .signer()
        .is_some_and(|s| rules.whitelist.trusts_signer(s))
        || f.sha256
            .as_deref()
            .is_some_and(|h| rules.whitelist.trusts_hash(h))
    {
        return Ok(Some((
            Judgement {
                verdict: Verdict::Benign,
                confidence: 1.0,
                explain_zh: "签名者在可信白名单中".into(),
                steps: vec![],
                source: "whitelist".into(),
            },
            week,
        )));
    }
    let candidates = rules.published.iter().chain(if in_gray {
        rules.gray.iter()
    } else {
        [].iter()
    });
    for r in candidates {
        if r.matches(&f, &env) {
            return Ok(Some((
                Judgement {
                    verdict: r.rule.verdict,
                    confidence: r.rule.confidence,
                    explain_zh: r.rule.reason_zh.clone(),
                    steps: r.rule.steps.clone(),
                    source: format!("rule:{}", r.rule.id),
                },
                week,
            )));
        }
    }
    let row: Option<KnowledgeRow> = sqlx::query_as(
        "SELECT fingerprint, verdict, confidence, explain_zh, plan, origin, status, expires_at FROM knowledge
         WHERE fingerprint = ? AND status IN ('cache', 'provisional') AND expires_at > ?",
    )
    .bind(&item.fingerprint)
    .bind(t)
    .fetch_optional(&st.db)
    .await?;
    Ok(row.map(|r| {
        let exp = r.expires_at.min(week);
        (r.judgement(), exp)
    }))
}

pub async fn lookup(
    st: &AppState,
    device_id: &str,
    in_gray: bool,
    items: &[Item],
) -> AppResult<LookupResponse> {
    ingest(st, device_id, items).await?;
    let mut results = vec![];
    let mut misses = vec![];
    for it in items {
        match find(st, it, in_gray).await? {
            Some((j, exp)) => results.push(sign(st, it, device_id, &j, exp)),
            None => misses.push(it.item_id.clone()),
        }
    }
    Ok(LookupResponse { results, misses })
}

/// 写入或更新判定缓存（AI 判完或人工判定）。
/// 写入判定。已下线（retired）的指纹只有人工判定能改回，AI 和流水线写不回去；
/// 临时规则只被新的临时规则或人工判定覆盖。
pub async fn remember(
    st: &AppState,
    fingerprint: &str,
    j: &Judgement,
    origin: &str,
    status: &str,
    expires_at: i64,
) -> AppResult<()> {
    let t = now();
    sqlx::query(
        "INSERT INTO knowledge(fingerprint, verdict, confidence, explain_zh, plan, origin, status, created_at, updated_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(fingerprint) DO UPDATE SET verdict = excluded.verdict, confidence = excluded.confidence,
           explain_zh = excluded.explain_zh, plan = excluded.plan, origin = excluded.origin, status = excluded.status,
           updated_at = excluded.updated_at, expires_at = excluded.expires_at, retired_reason = NULL, retired_at = NULL
         WHERE excluded.origin LIKE 'admin%'
            OR (knowledge.status NOT IN ('provisional', 'retired') OR excluded.status = 'provisional') AND knowledge.status != 'retired'",
    )
    .bind(fingerprint)
    .bind(verdict_str(j.verdict))
    .bind(j.confidence as f64)
    .bind(&j.explain_zh)
    .bind(serde_json::to_string(&j.steps)?)
    .bind(origin)
    .bind(status)
    .bind(t)
    .bind(t)
    .bind(expires_at)
    .execute(&st.db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mowin_core::model::ItemKind;

    fn item() -> Item {
        let mut f = Finding::new(
            ItemKind::ScheduledTask,
            r"\Microsoft\Windows\UpdateSvcX",
            "UpdateSvcX",
        );
        f.target = Some(r"C:\Users\u\AppData\Roaming\kx8\run.exe".into());
        f.signature = Signature::Unsigned;
        f.sha256 = Some("ab".repeat(32));
        Item::from_finding(&f, &PathEnv::example("u"))
    }

    #[test]
    fn steps_resolve_on_item_only() {
        let it = item();
        let f = pseudo_finding(&it);
        let rules = RuleSet::default();
        let plan = plan_for(
            &[
                Step::RemoveEntry,
                Step::Disable,
                Step::QuarantineTarget,
                Step::KillProcess,
            ],
            &f,
            &policy(&rules),
        );
        // 删除微软目录下的任务被拦，结束进程不适用（缺 pid），剩禁用与隔离
        assert_eq!(plan.len(), 2);
        assert!(
            matches!(&plan[1], Action::QuarantineFile { path, .. } if path == r"%APPDATA%\kx8\run.exe")
        );
    }

    #[test]
    fn whitelist_and_low_confidence() {
        let mut rules = RuleSet::default();
        rules.whitelist.signers.push("Good Co".into());
        let mut it = item();
        it.features.signer = Some("Good Co".into());
        it.features.signature_state = "valid".into();
        let j = Judgement {
            verdict: Verdict::Malicious,
            confidence: 0.99,
            explain_zh: "x".into(),
            steps: vec![Step::QuarantineTarget],
            source: "ai:job-1".into(),
        };
        let s = sanitize(j.clone(), &pseudo_finding(&it), &rules);
        assert_eq!(s.verdict, Verdict::Benign);
        assert!(s.steps.is_empty());

        let mut low = j;
        low.confidence = 0.5;
        let s = sanitize(low, &pseudo_finding(&item()), &RuleSet::default());
        assert_eq!(s.verdict, Verdict::Suspicious);
        assert!(s.steps.is_empty());
    }
}
