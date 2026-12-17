//! 客户端求助流程编排：lookup → analyze → 轮询 / 补证据 → 结果。

use crate::*;

/// 收集补充证据的回调：只会被要求 [`EvidenceKind`] 白名单内的内容。
pub trait EvidenceSource {
    fn gather(
        &self,
        item_id: &str,
        kinds: &[EvidenceKind],
    ) -> BTreeMap<EvidenceKind, serde_json::Value>;
}

impl<F> EvidenceSource for F
where
    F: Fn(&str, &[EvidenceKind]) -> BTreeMap<EvidenceKind, serde_json::Value>,
{
    fn gather(
        &self,
        item_id: &str,
        kinds: &[EvidenceKind],
    ) -> BTreeMap<EvidenceKind, serde_json::Value> {
        self(item_id, kinds)
    }
}

#[derive(Debug, Default)]
pub struct AskOutcome {
    /// 来自知识库（免费）的结果。
    pub from_knowledge: Vec<SignedResult>,
    /// 来自 AI 分析的结果。
    pub from_ai: Vec<SignedResult>,
    /// 本次扣除的额度。
    pub charged: u32,
    /// 未完成（超时、失败）的 item_id，进入离线队列。
    pub pending: Vec<String>,
}

/// 同步执行一次完整求助。`wait` 在两次轮询之间被调用（真实客户端里是异步 sleep / SSE）。
pub fn ask<C: Cloud>(
    cloud: &mut C,
    client: &ClientInfo,
    items: Vec<Item>,
    allow_ai: bool,
    evidence: &dyn EvidenceSource,
    max_polls: u32,
    mut wait: impl FnMut(),
) -> Result<AskOutcome, C::Error> {
    let mut out = AskOutcome::default();
    let mut misses = vec![];
    for req in ItemsRequest::batches(client, items.clone()) {
        let r = cloud.lookup(&req)?;
        out.from_knowledge.extend(r.results);
        misses.extend(r.misses);
    }
    let miss_items: Vec<Item> = items
        .into_iter()
        .filter(|i| misses.contains(&i.item_id))
        .collect();
    if miss_items.is_empty() {
        return Ok(out);
    }
    if !allow_ai {
        out.pending = misses;
        return Ok(out);
    }
    for req in ItemsRequest::batches(client, miss_items) {
        let acc = cloud.analyze(&req)?;
        out.charged += acc.charged;
        let mut done = false;
        for _ in 0..max_polls {
            match cloud.job(&acc.job_id)? {
                JobStatus::Pending { .. } => wait(),
                JobStatus::NeedEvidence { round, requests } => {
                    if round > MAX_EVIDENCE_ROUNDS {
                        break;
                    }
                    let items = requests
                        .iter()
                        .map(|r| (r.item_id.clone(), evidence.gather(&r.item_id, &r.kinds)))
                        .collect();
                    cloud.submit_evidence(&EvidenceSubmission {
                        job_id: acc.job_id.clone(),
                        round,
                        items,
                    })?;
                }
                JobStatus::Done { results } => {
                    out.from_ai.extend(results);
                    done = true;
                    break;
                }
                JobStatus::Failed { .. } => break,
            }
        }
        if !done {
            out.pending
                .extend(req.items.iter().map(|i| i.item_id.clone()));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::{Answer, MockCloud};
    use mowin_core::model::Signature;
    use std::cell::RefCell;

    fn client(dev: &str) -> ClientInfo {
        ClientInfo {
            device_id: dev.into(),
            version: "0.1.0".into(),
            rulepack: "2026.12.17-1".into(),
            os: "10.0.22631".into(),
        }
    }

    fn finding(name: &str) -> Finding {
        let mut f = Finding::new(
            ItemKind::RunKey,
            format!(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\{name}"),
            name,
        );
        f.target = Some(format!(r"C:\Users\u\AppData\Roaming\{name}\{name}.exe"));
        f.signature = Signature::Unsigned;
        f.sha256 = Some(format!("{:0>64}", name.len()));
        f
    }

    #[test]
    fn knowledge_hit_is_free_and_ai_result_is_shared_with_next_device() {
        let key = SigningKey::generate(&mut rand::rngs::OsRng);
        let mut cloud = MockCloud::new(key);
        let env = PathEnv::example("u");
        let known = finding("pop");
        let novel = finding("kx8xx");
        cloud.know(
            &known.fingerprint(),
            Answer {
                verdict: Verdict::Pup,
                confidence: 0.9,
                explain_zh: "推广".into(),
                plan: vec![],
                ask_evidence: vec![],
            },
        );
        cloud.teach_ai(
            &novel.fingerprint(),
            Answer {
                verdict: Verdict::Malicious,
                confidence: 0.95,
                explain_zh: "恶意".into(),
                plan: vec![],
                ask_evidence: vec![EvidenceKind::PeImports],
            },
        );

        let asked = RefCell::new(vec![]);
        let ev = |id: &str, kinds: &[EvidenceKind]| {
            asked.borrow_mut().push((id.to_string(), kinds.to_vec()));
            BTreeMap::from([(EvidenceKind::PeImports, serde_json::json!(["WININET.dll"]))])
        };
        let items = vec![
            Item::from_finding(&known, &env),
            Item::from_finding(&novel, &env),
        ];
        let out = ask(
            &mut cloud,
            &client("dev-1"),
            items.clone(),
            true,
            &ev,
            5,
            || {},
        )
        .unwrap();
        assert_eq!(out.from_knowledge.len(), 1);
        assert_eq!(out.from_ai.len(), 1);
        assert_eq!(out.charged, 1, "只对未命中的指纹计费");
        assert_eq!(asked.borrow().len(), 1, "AI 追问了一次证据");

        // 第二台设备：两项都直接命中知识库，不再扣费
        let out2 = ask(&mut cloud, &client("dev-2"), items, true, &ev, 5, || {}).unwrap();
        assert_eq!(out2.from_knowledge.len(), 2);
        assert_eq!(out2.charged, 0);

        // 结果可以被客户端接受
        let policy = SafetyPolicy::new(env);
        let a = accept(
            &out2.from_knowledge[1],
            &novel,
            "dev-2",
            cloud.now,
            &cloud.verifying_key(),
            &policy,
        )
        .unwrap();
        assert_eq!(a.verdict, Verdict::Malicious);
    }

    #[test]
    fn without_quota_unknowns_stay_pending() {
        let mut cloud = MockCloud::new(SigningKey::generate(&mut rand::rngs::OsRng));
        let env = PathEnv::example("u");
        let none = |_: &str, _: &[EvidenceKind]| BTreeMap::new();
        let out = ask(
            &mut cloud,
            &client("d"),
            vec![Item::from_finding(&finding("a"), &env)],
            false,
            &none,
            5,
            || {},
        )
        .unwrap();
        assert_eq!(out.pending.len(), 1);
        assert_eq!(cloud.charged, 0);
    }
}
