//! 内存版云端，用于 P1 离线开发与测试：模拟「知识库命中 → AI 分析 → 追问证据 → 结果进入共享缓存」。

use crate::*;
use std::collections::HashMap;

#[derive(Debug, thiserror::Error)]
#[error("mock: {0}")]
pub struct MockError(pub String);

/// AI 对某个指纹的「答案」。
#[derive(Debug, Clone)]
pub struct Answer {
    pub verdict: Verdict,
    pub confidence: f32,
    pub explain_zh: String,
    pub plan: Vec<Action>,
    /// 第一轮先追问这些证据。
    pub ask_evidence: Vec<EvidenceKind>,
}

struct Job {
    items: Vec<Item>,
    device_id: String,
    round: u8,
    evidence_received: bool,
}

pub struct MockCloud {
    key: SigningKey,
    pub now: u64,
    /// 共享知识库：指纹 → 已签名前的结果模板。
    knowledge: HashMap<String, Answer>,
    /// AI 会给出的答案（只有 analyze 才会用到）。
    ai: HashMap<String, Answer>,
    jobs: HashMap<String, Job>,
    pub feedback: Vec<FeedbackEntry>,
    pub charged: u32,
}

impl MockCloud {
    pub fn new(key: SigningKey) -> Self {
        MockCloud {
            key,
            now: 1_000,
            knowledge: HashMap::new(),
            ai: HashMap::new(),
            jobs: HashMap::new(),
            feedback: vec![],
            charged: 0,
        }
    }
    pub fn know(&mut self, fingerprint: &str, a: Answer) {
        self.knowledge.insert(fingerprint.into(), a);
    }
    pub fn teach_ai(&mut self, fingerprint: &str, a: Answer) {
        self.ai.insert(fingerprint.into(), a);
    }
    pub fn verifying_key(&self) -> VerifyingKey {
        self.key.verifying_key()
    }

    fn sign(&self, item: &Item, device_id: &str, a: &Answer, source: &str) -> SignedResult {
        ResultBody {
            item_id: item.item_id.clone(),
            fingerprint: item.fingerprint.clone(),
            device_id: device_id.into(),
            verdict: a.verdict,
            confidence: a.confidence,
            explain_zh: a.explain_zh.clone(),
            source: source.into(),
            plan: a.plan.clone(),
            preconditions: vec![],
            expires_at: self.now + 7 * 24 * 3600,
        }
        .sign(&self.key, "mock")
    }
}

impl Cloud for MockCloud {
    type Error = MockError;

    fn lookup(&mut self, req: &ItemsRequest) -> Result<LookupResponse, MockError> {
        let mut results = vec![];
        let mut misses = vec![];
        for it in &req.items {
            match self.knowledge.get(&it.fingerprint) {
                Some(a) => results.push(self.sign(it, &req.client.device_id, a, "cache:mock")),
                None => misses.push(it.item_id.clone()),
            }
        }
        Ok(LookupResponse { results, misses })
    }

    fn analyze(&mut self, req: &ItemsRequest) -> Result<AnalyzeAccepted, MockError> {
        let id = format!("job-{}", self.jobs.len() + 1);
        let mut fps: Vec<&str> = req.items.iter().map(|i| i.fingerprint.as_str()).collect();
        fps.sort();
        fps.dedup();
        let charged = fps.len() as u32; // 按指纹计费
        self.charged += charged;
        self.jobs.insert(
            id.clone(),
            Job {
                items: req.items.clone(),
                device_id: req.client.device_id.clone(),
                round: 0,
                evidence_received: false,
            },
        );
        Ok(AnalyzeAccepted {
            job_id: id,
            charged,
            eta_secs: 5,
        })
    }

    fn job(&mut self, job_id: &str) -> Result<JobStatus, MockError> {
        let job = self
            .jobs
            .get(job_id)
            .ok_or_else(|| MockError(format!("无此任务 {job_id}")))?;
        let asks: Vec<EvidenceRequest> = job
            .items
            .iter()
            .filter_map(|it| {
                let a = self.ai.get(&it.fingerprint)?;
                (!a.ask_evidence.is_empty()).then(|| EvidenceRequest {
                    item_id: it.item_id.clone(),
                    kinds: a.ask_evidence.clone(),
                })
            })
            .collect();
        if !asks.is_empty() && !job.evidence_received && job.round < MAX_EVIDENCE_ROUNDS {
            return Ok(JobStatus::NeedEvidence {
                round: job.round + 1,
                requests: asks,
            });
        }
        let unknown = Answer {
            verdict: Verdict::Unknown,
            confidence: 0.0,
            explain_zh: "AI 无法判定，已转人工审核".into(),
            plan: vec![],
            ask_evidence: vec![],
        };
        let mut results = vec![];
        let mut learned = vec![];
        for it in &job.items {
            let a = self
                .ai
                .get(&it.fingerprint)
                .cloned()
                .unwrap_or_else(|| unknown.clone());
            results.push(self.sign(it, &job.device_id, &a, &format!("ai:{job_id}")));
            if a.verdict != Verdict::Unknown {
                learned.push((it.fingerprint.clone(), a));
            }
        }
        // AI 判完写入共享知识库：其他客户端下次 lookup 直接命中
        self.knowledge.extend(learned);
        Ok(JobStatus::Done { results })
    }

    fn submit_evidence(&mut self, ev: &EvidenceSubmission) -> Result<(), MockError> {
        let job = self
            .jobs
            .get_mut(&ev.job_id)
            .ok_or_else(|| MockError("无此任务".into()))?;
        job.round = ev.round;
        job.evidence_received = true;
        Ok(())
    }

    fn feedback(&mut self, fb: &Feedback) -> Result<(), MockError> {
        self.feedback.extend(fb.entries.iter().cloned());
        Ok(())
    }
}
