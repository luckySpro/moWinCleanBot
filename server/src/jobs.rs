//! AI 分析任务：创建、后台执行、证据追问（最多 2 轮）、结果签名与写入知识库。

use crate::ai::{ai_item, AiAnswer, AiError};
use crate::billing::{self, DeviceRow};
use crate::error::{AppError, AppResult};
use crate::kb::{self, Judgement};
use crate::state::AppState;
use crate::util::{now, short_id};
use mowin_core::model::Verdict;
use mowin_proto::{
    AnalyzeAccepted, EvidenceKind, EvidenceRequest, EvidenceSubmission, Item, JobStatus,
    SignedResult, MAX_EVIDENCE_ROUNDS,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;

type Evidence = BTreeMap<String, BTreeMap<EvidenceKind, Value>>;

#[derive(sqlx::FromRow)]
#[allow(dead_code)]
struct JobRow {
    id: String,
    device_id: String,
    status: String,
    progress: i64,
    round: i64,
    items: String,
    evidence: String,
    requests: String,
    results: String,
    error: Option<String>,
}

pub async fn create(st: &AppState, d: &DeviceRow, items: Vec<Item>) -> AppResult<AnalyzeAccepted> {
    let id = short_id("job-");
    // 已在知识库里的条目免费（lookup 之后其他设备刚好分析完的情况）
    let gray = d.bucket < st.tun().gray_percent;
    let mut fps: Vec<String> = vec![];
    for it in &items {
        if kb::find(st, it, gray).await?.is_none() {
            fps.push(it.fingerprint.clone());
        }
    }
    // 先建任务（status = 'new'，执行器不会取），再扣费，最后放进队列：
    // 扣费失败删掉任务；进程在中间退出时，启动恢复会把 'new' 任务按流水退费并标记失败。
    let t = now();
    sqlx::query("INSERT INTO jobs(id, device_id, status, items, charged, provider, created_at, updated_at) VALUES (?, ?, 'new', ?, 0, ?, ?, ?)")
        .bind(&id)
        .bind(&d.id)
        .bind(serde_json::to_string(&items)?)
        .bind(st.ai.name())
        .bind(t)
        .bind(t)
        .execute(&st.db)
        .await?;
    let charged = match billing::charge(st, d, &fps, &id).await {
        Ok(n) => n,
        Err(e) => {
            sqlx::query("DELETE FROM jobs WHERE id = ? AND status = 'new'")
                .bind(&id)
                .execute(&st.db)
                .await?;
            return Err(e);
        }
    };
    sqlx::query("UPDATE jobs SET status = 'pending', charged = ? WHERE id = ?")
        .bind(charged as i64)
        .bind(&id)
        .execute(&st.db)
        .await?;
    st.job_notify.notify_one();
    Ok(AnalyzeAccepted {
        job_id: id,
        charged,
        eta_secs: 10,
    })
}

pub async fn status(st: &AppState, device_id: &str, job_id: &str) -> AppResult<JobStatus> {
    let j: JobRow = sqlx::query_as("SELECT id, device_id, status, progress, round, items, evidence, requests, results, error FROM jobs WHERE id = ?")
        .bind(job_id)
        .fetch_optional(&st.db)
        .await?
        .filter(|j: &JobRow| j.device_id == device_id)
        .ok_or_else(|| AppError::not_found("无此任务"))?;
    Ok(match j.status.as_str() {
        "need_evidence" => JobStatus::NeedEvidence {
            round: j.round as u8 + 1,
            requests: serde_json::from_str(&j.requests)?,
        },
        "done" => JobStatus::Done {
            results: serde_json::from_str(&j.results)?,
        },
        "failed" => JobStatus::Failed {
            reason: j.error.unwrap_or_default(),
            retry_after_secs: Some(60),
        },
        _ => JobStatus::Pending {
            progress: j.progress.clamp(0, 99) as u8,
        },
    })
}

pub async fn submit_evidence(
    st: &AppState,
    device_id: &str,
    job_id: &str,
    ev: EvidenceSubmission,
) -> AppResult<()> {
    let j: JobRow = sqlx::query_as("SELECT id, device_id, status, progress, round, items, evidence, requests, results, error FROM jobs WHERE id = ?")
        .bind(job_id)
        .fetch_optional(&st.db)
        .await?
        .filter(|j: &JobRow| j.device_id == device_id)
        .ok_or_else(|| AppError::not_found("无此任务"))?;
    if j.status != "need_evidence" {
        return Err(AppError::conflict("任务当前不需要补充证据"));
    }
    if ev.round as i64 != j.round + 1 || ev.round > MAX_EVIDENCE_ROUNDS {
        return Err(AppError::bad_request("证据轮次不符"));
    }
    // 只收服务端点名要的证据
    let asked: Vec<EvidenceRequest> = serde_json::from_str(&j.requests)?;
    let mut all: Evidence = serde_json::from_str(&j.evidence)?;
    for (item_id, kinds) in ev.items {
        let Some(req) = asked.iter().find(|r| r.item_id == item_id) else {
            continue;
        };
        let entry = all.entry(item_id).or_default();
        for (k, v) in kinds {
            if req.kinds.contains(&k) && v.to_string().len() <= 64 * 1024 {
                entry.insert(k, v);
            }
        }
    }
    sqlx::query("UPDATE jobs SET status = 'pending', round = ?, evidence = ?, requests = '[]', updated_at = ? WHERE id = ?")
        .bind(ev.round as i64)
        .bind(serde_json::to_string(&all)?)
        .bind(now())
        .bind(job_id)
        .execute(&st.db)
        .await?;
    st.job_notify.notify_one();
    Ok(())
}

/// 后台执行器：被唤醒或每 5 秒扫一次待处理任务。
pub async fn runner(st: AppState) {
    if let Err(e) = recover(&st).await {
        tracing::error!("恢复中断的任务失败：{}", e.message);
    }
    loop {
        let _ = tokio::time::timeout(Duration::from_secs(5), st.job_notify.notified()).await;
        let ids: Vec<String> = match sqlx::query_scalar(
            "SELECT id FROM jobs WHERE status = 'pending' ORDER BY created_at LIMIT 8",
        )
        .fetch_all(&st.db)
        .await
        {
            Ok(v) => v,
            Err(e) => {
                tracing::error!("读取任务失败：{e}");
                continue;
            }
        };
        for id in ids {
            if let Err(e) = run_one(&st, &id).await {
                tracing::error!("任务 {id} 执行失败：{}", e.message);
                if let Err(e) =
                    fail_and_refund(&st, &id, "云端分析出错，额度已退回，请稍后重试").await
                {
                    tracing::error!("任务 {id} 退费失败：{}", e.message);
                }
            }
        }
    }
}

/// 启动时恢复：上次进程退出时还在执行的任务放回队列；扣费后没来得及入队的任务退费并标记失败。
pub async fn recover(st: &AppState) -> AppResult<()> {
    let n =
        sqlx::query("UPDATE jobs SET status = 'pending', updated_at = ? WHERE status = 'running'")
            .bind(now())
            .execute(&st.db)
            .await?
            .rows_affected();
    if n > 0 {
        tracing::warn!("{n} 个中断的分析任务已放回队列");
    }
    let stale: Vec<String> = sqlx::query_scalar("SELECT id FROM jobs WHERE status = 'new'")
        .fetch_all(&st.db)
        .await?;
    for id in stale {
        fail_and_refund(st, &id, "服务重启，任务未开始，额度已退回，请重试").await?;
    }
    Ok(())
}

/// 把任务标记为失败并退回本任务的扣费（已完成或已失败的任务不动）。
pub async fn fail_and_refund(st: &AppState, id: &str, reason: &str) -> AppResult<()> {
    let row: Option<(String, Option<i64>)> = sqlx::query_as(
        "SELECT j.device_id, d.user_id FROM jobs j JOIN devices d ON d.id = j.device_id WHERE j.id = ? AND j.status NOT IN ('done', 'failed')",
    )
    .bind(id)
    .fetch_optional(&st.db)
    .await?;
    let Some((device_id, user_id)) = row else {
        return Ok(());
    };
    sqlx::query("UPDATE jobs SET status = 'failed', error = ?, updated_at = ? WHERE id = ?")
        .bind(reason)
        .bind(now())
        .bind(id)
        .execute(&st.db)
        .await?;
    // 扣费记录里的归属（设备或账号）以扣费时为准：两个都试，只有匹配的那个会有记录
    billing::refund(st, id, &format!("d:{device_id}"), None).await?;
    if let Some(u) = user_id {
        billing::refund(st, id, &format!("u:{u}"), None).await?;
    }
    Ok(())
}

/// 相似指纹的历史：同签名者或同产品的已有判定。
async fn similar(st: &AppState, it: &Item) -> Vec<Value> {
    let rows: Vec<(String, String, f64, String)> = sqlx::query_as(
        "SELECT k.fingerprint, k.verdict, k.confidence, k.explain_zh FROM knowledge k JOIN fingerprints f ON f.fingerprint = k.fingerprint
         WHERE k.status IN ('cache', 'provisional') AND k.fingerprint != ? AND ((f.signer IS NOT NULL AND f.signer = ?) OR (f.product IS NOT NULL AND f.product = ?))
         ORDER BY k.updated_at DESC LIMIT 5",
    )
    .bind(&it.fingerprint)
    .bind(&it.features.signer)
    .bind(&it.features.product)
    .fetch_all(&st.db)
    .await
    .unwrap_or_default();
    let mut out = vec![];
    for (fp, v, c, e) in rows {
        let (exec, undo): (i64, i64) = sqlx::query_as(
            "SELECT COALESCE(SUM(outcome = 'executed'), 0), COALESCE(SUM(outcome = 'undone'), 0) FROM feedback WHERE fingerprint = ?",
        )
        .bind(&fp)
        .fetch_one(&st.db)
        .await
        .unwrap_or((0, 0));
        out.push(serde_json::json!({"verdict": v, "confidence": c, "explain_zh": e, "executed": exec, "undone": undo}));
    }
    out
}

async fn run_one(st: &AppState, id: &str) -> AppResult<()> {
    // 抢占：pending → running，避免重复执行
    let claimed = sqlx::query("UPDATE jobs SET status = 'running', progress = 30, updated_at = ? WHERE id = ? AND status = 'pending'")
        .bind(now())
        .bind(id)
        .execute(&st.db)
        .await?
        .rows_affected();
    if claimed == 0 {
        return Ok(());
    }
    let j: JobRow = sqlx::query_as("SELECT id, device_id, status, progress, round, items, evidence, requests, results, error FROM jobs WHERE id = ?")
        .bind(id)
        .fetch_one(&st.db)
        .await?;
    let items: Vec<Item> = serde_json::from_str(&j.items)?;
    let evidence: Evidence = serde_json::from_str(&j.evidence)?;
    let can_ask = (j.round as u8) < MAX_EVIDENCE_ROUNDS;
    let rules = st.rules();
    let device: DeviceRow = sqlx::query_as(&format!("{} WHERE d.id = ?", billing::DEVICE_SELECT))
        .bind(&j.device_id)
        .fetch_one(&st.db)
        .await?;
    let gray = device.bucket < st.tun().gray_percent;
    let mut known = std::collections::HashMap::new();
    for it in &items {
        if let Some(hit) = kb::find(st, it, gray).await? {
            known.insert(it.item_id.clone(), hit);
        }
    }
    // 排队期间别的设备已分析出结果的指纹：直接用知识库结果，并退回本任务为它扣的费
    if !known.is_empty() && j.round == 0 {
        let hit: Vec<String> = items
            .iter()
            .filter(|i| known.contains_key(&i.item_id))
            .map(|i| i.fingerprint.clone())
            .collect();
        let mut n = billing::refund(st, id, &format!("d:{}", device.id), Some(&hit)).await?;
        if let Some(u) = device.user_id {
            n += billing::refund(st, id, &format!("u:{u}"), Some(&hit)).await?;
        }
        if n > 0 {
            sqlx::query("UPDATE jobs SET charged = MAX(0, charged - ?) WHERE id = ?")
                .bind(n as i64)
                .bind(id)
                .execute(&st.db)
                .await?;
        }
    }
    let mut ai_items = vec![];
    for it in items.iter().filter(|i| !known.contains_key(&i.item_id)) {
        let mut a = ai_item(
            it,
            evidence.get(&it.item_id).cloned().unwrap_or_default(),
            can_ask,
        );
        a.similar = similar(st, it).await;
        let f = kb::pseudo_finding(it);
        a.related_rules = rules
            .published
            .iter()
            .filter(|r| r.rule.matcher.kinds.contains(&f.kind))
            .take(5)
            .map(|r| format!("{}：{}", r.rule.id, r.rule.name))
            .collect();
        ai_items.push(a);
    }
    let timeout = Duration::from_secs(st.tun().ai_timeout_secs as u64);
    let answers = if ai_items.is_empty() {
        Ok(vec![])
    } else {
        st.ai.analyze(&st.http, &ai_items, timeout).await
    };
    let answers: Vec<AiAnswer> = match answers {
        Ok(a) => a,
        Err(AiError::NotConfigured) => vec![],
        Err(e) => {
            tracing::warn!("任务 {id} AI 失败：{e}");
            fail_and_refund(
                st,
                id,
                &format!("云端分析暂时不可用（{e}），额度已退回，请稍后重试"),
            )
            .await?;
            return Ok(());
        }
    };

    // 追问证据
    if can_ask {
        let requests: Vec<EvidenceRequest> = answers
            .iter()
            .filter(|a| !a.need_evidence.is_empty())
            .map(|a| EvidenceRequest {
                item_id: a.item_id.clone(),
                kinds: a.need_evidence.clone(),
            })
            .collect();
        if !requests.is_empty() {
            sqlx::query("UPDATE jobs SET status = 'need_evidence', progress = 50, requests = ?, updated_at = ? WHERE id = ?")
                .bind(serde_json::to_string(&requests)?)
                .bind(now())
                .bind(id)
                .execute(&st.db)
                .await?;
            return Ok(());
        }
    }

    let t = now();
    let tun = st.tun();
    let device_id = j.device_id.clone();
    let mut retired = std::collections::HashSet::new();
    for it in &items {
        let r: Option<i64> = sqlx::query_scalar(
            "SELECT 1 FROM knowledge WHERE fingerprint = ? AND status = 'retired'",
        )
        .bind(&it.fingerprint)
        .fetch_optional(&st.db)
        .await?;
        if r.is_some() {
            retired.insert(it.fingerprint.clone());
        }
    }
    let mut results: Vec<SignedResult> = vec![];
    for it in &items {
        if let Some((kj, exp)) = known.get(&it.item_id) {
            results.push(kb::sign(st, it, &device_id, kj, *exp));
            continue;
        }
        // 已因撤销率过高下线的指纹：不再采用 AI 的结论，按无法判定处理（只建议禁用）
        let a = answers
            .iter()
            .find(|a| a.item_id == it.item_id)
            .filter(|_| !retired.contains(&it.fingerprint));
        let j = match a {
            Some(a) if a.verdict != Verdict::Unknown => Judgement {
                verdict: a.verdict,
                confidence: a.confidence,
                explain_zh: a.explain_zh.clone(),
                steps: a.steps.clone(),
                source: format!("ai:{id}"),
            },
            _ => Judgement {
                verdict: Verdict::Unknown,
                confidence: 0.0,
                explain_zh: "云端暂时无法判定，已转人工审核；先建议禁用而不删除".into(),
                steps: vec![mowin_core::rules::Step::Disable],
                source: format!("ai:{id}"),
            },
        };
        let f = kb::pseudo_finding(it);
        let clean = kb::sanitize(j.clone(), &f, &rules);
        if clean.verdict == Verdict::Unknown {
            // 人工审核队列：不覆盖已有判定
            sqlx::query(
                "INSERT INTO knowledge(fingerprint, verdict, confidence, explain_zh, plan, origin, status, created_at, updated_at, expires_at)
                 VALUES (?, 'unknown', 0, ?, '[]', ?, 'review', ?, ?, 0) ON CONFLICT(fingerprint) DO NOTHING",
            )
            .bind(&it.fingerprint)
            .bind(&clean.explain_zh)
            .bind(format!("ai:{id}"))
            .bind(t)
            .bind(t)
            .execute(&st.db)
            .await?;
        } else {
            kb::remember(
                st,
                &it.fingerprint,
                &clean,
                &format!("ai:{id}"),
                "cache",
                t + tun.cache_days * 86_400,
            )
            .await?;
        }
        results.push(kb::sign(st, it, &device_id, &clean, t + 7 * 86_400));
    }
    sqlx::query(
        "UPDATE jobs SET status = 'done', progress = 100, results = ?, updated_at = ? WHERE id = ?",
    )
    .bind(serde_json::to_string(&results)?)
    .bind(now())
    .bind(id)
    .execute(&st.db)
    .await?;
    Ok(())
}
