//! 结果回流与每日流水线（PLAN §5.2.6、§5.3）：
//! 撤销率熔断（实时）→ 临时规则（每小时）→ 候选正式规则进人工审核、灰度转全量、发布规则包（每天）。

use crate::error::AppResult;
use crate::kb::{parse_verdict, KnowledgeRow};
use crate::state::AppState;
use crate::util::{now, sha256_hex};
use mowin_core::model::{ItemKind, Verdict};
use mowin_core::rules::{Match, Rule};
use serde::Serialize;
use std::time::Duration;

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub retired_rules: Vec<String>,
    pub retired_fingerprints: usize,
    pub provisional: usize,
    pub candidates: Vec<String>,
    pub promoted: Vec<String>,
    pub published: Option<String>,
}

/// (执行成功的设备数, 撤销的设备数)
async fn counts(st: &AppState, where_sql: &str, arg: &str) -> AppResult<(i64, i64)> {
    let sql = format!(
        "SELECT COUNT(DISTINCT CASE WHEN outcome = 'executed' THEN device_id END), COUNT(DISTINCT CASE WHEN outcome = 'undone' THEN device_id END) FROM feedback WHERE {where_sql}"
    );
    Ok(sqlx::query_as(&sql).bind(arg).fetch_one(&st.db).await?)
}

fn over(st: &AppState, exec: i64, undo: i64) -> bool {
    let t = st.tun();
    let samples = exec.max(undo);
    samples >= t.retire_min_samples && (undo as f64) / (samples as f64) > t.retire_undo_rate
}

/// 撤销率熔断：反馈写入后立即对涉及的来源检查。
pub async fn check_source(st: &AppState, source: &str, fingerprint: &str) -> AppResult<bool> {
    let t = now();
    if let Some(id) = source.strip_prefix("rule:") {
        let (e, u) = counts(st, "source = ?", source).await?;
        if over(st, e, u) {
            let n = sqlx::query("UPDATE rules SET status = 'retired', retired_at = ?, retired_reason = ? WHERE id = ? AND status IN ('published', 'gray')")
                .bind(t)
                .bind(format!("撤销率过高：{u}/{} 台设备撤销", e.max(u)))
                .bind(id)
                .execute(&st.db)
                .await?
                .rows_affected();
            if n > 0 {
                tracing::warn!("规则 {id} 撤销率过高，已自动下线");
                crate::rulepack::reload(st).await?;
                crate::rulepack::publish(st, "pipeline", &format!("自动下线 {id}")).await?;
                return Ok(true);
            }
        }
        return Ok(false);
    }
    let (e, u) = counts(
        st,
        "fingerprint = ? AND source NOT LIKE 'rule:%'",
        fingerprint,
    )
    .await?;
    if over(st, e, u) {
        let n = sqlx::query("UPDATE knowledge SET status = 'retired', retired_at = ?, retired_reason = ? WHERE fingerprint = ? AND status IN ('cache', 'provisional')")
            .bind(t)
            .bind(format!("撤销率过高：{u}/{} 台设备撤销", e.max(u)))
            .bind(fingerprint)
            .execute(&st.db)
            .await?
            .rows_affected();
        return Ok(n > 0);
    }
    Ok(false)
}

/// 判定缓存 → 临时规则：≥N 台设备执行成功、最早的执行已过静默期且无人撤销。
pub async fn promote_provisional(st: &AppState) -> AppResult<usize> {
    let tun = st.tun();
    let t = now();
    let rows: Vec<KnowledgeRow> = sqlx::query_as(
        "SELECT fingerprint, verdict, confidence, explain_zh, plan, origin, status, expires_at FROM knowledge WHERE status = 'cache' AND verdict IN ('malicious', 'pup')",
    )
    .fetch_all(&st.db)
    .await?;
    let mut n = 0;
    for r in rows {
        let (quiet_exec,): (i64,) = sqlx::query_as(
            "SELECT COUNT(DISTINCT device_id) FROM feedback WHERE fingerprint = ? AND outcome = 'executed' AND source NOT LIKE 'rule:%' AND created_at <= ?",
        )
        .bind(&r.fingerprint)
        .bind(t - tun.provisional_quiet_hours * 3600)
        .fetch_one(&st.db)
        .await?;
        let (_, undo) = counts(
            st,
            "fingerprint = ? AND source NOT LIKE 'rule:%'",
            &r.fingerprint,
        )
        .await?;
        if quiet_exec >= tun.provisional_min_devices && undo == 0 {
            sqlx::query("UPDATE knowledge SET status = 'provisional', expires_at = ?, updated_at = ? WHERE fingerprint = ? AND status = 'cache'")
                .bind(t + 365 * 86_400)
                .bind(t)
                .bind(&r.fingerprint)
                .execute(&st.db)
                .await?;
            n += 1;
        }
    }
    Ok(n)
}

/// 临时规则 → 候选正式规则（进人工审核，P2 阶段先人工把关）。
pub async fn propose_rules(st: &AppState) -> AppResult<Vec<String>> {
    let tun = st.tun();
    let t = now();
    let rows: Vec<(String, String, f64, String, String, String, Option<String>, Option<String>, Option<String>, String)> = sqlx::query_as(
        "SELECT k.fingerprint, k.verdict, k.confidence, k.explain_zh, k.plan, f.kind, f.sha256, f.signer, f.path, f.name
         FROM knowledge k JOIN fingerprints f ON f.fingerprint = k.fingerprint WHERE k.status = 'provisional'",
    )
    .fetch_all(&st.db)
    .await?;
    let mut out = vec![];
    for (fp, verdict, conf, explain, plan, kind, sha, signer, path, name) in rows {
        let id = format!("R-AUTO-{}", sha256_hex(fp.as_bytes())[..10].to_uppercase());
        let exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM rules WHERE id = ?")
            .bind(&id)
            .fetch_one(&st.db)
            .await?;
        if exists > 0 {
            continue;
        }
        let (exec, _) = counts(st, "fingerprint = ? AND source NOT LIKE 'rule:%'", &fp).await?;
        if exec < tun.formal_min_devices {
            continue;
        }
        let Ok(kind) = serde_json::from_value::<ItemKind>(serde_json::Value::String(kind)) else {
            continue;
        };
        let mut m = Match {
            kinds: vec![kind],
            ..Default::default()
        };
        match (&sha, &signer) {
            (Some(h), _) => m.sha256 = vec![h.clone()],
            (None, Some(s)) => {
                m.signer = vec![s.clone()];
                if let Some(p) = &path {
                    m.target = vec![p.clone()];
                }
            }
            (None, None) => {
                m.signer = vec!["@untrusted".into()];
                match &path {
                    Some(p) => m.target = vec![p.clone()],
                    None => continue,
                }
            }
        }
        let rule = Rule {
            checked: None,
            tags: vec![],
            id: id.clone(),
            name: format!("共享经验：{name}"),
            reason_zh: explain,
            verdict: parse_verdict(&verdict),
            confidence: conf as f32,
            matcher: m,
            steps: serde_json::from_str(&plan).unwrap_or_default(),
        };
        if rule.verdict < Verdict::Pup || crate::rulepack::validate_rule(&rule).is_err() {
            continue;
        }
        sqlx::query("INSERT INTO rules(id, body, status, origin, note, created_at, updated_at) VALUES (?, ?, 'review', 'pipeline', ?, ?, ?)")
            .bind(&id)
            .bind(serde_json::to_string(&rule)?)
            .bind(format!("由指纹 {fp} 的共享经验生成，{exec} 台设备执行成功"))
            .bind(t)
            .bind(t)
            .execute(&st.db)
            .await?;
        out.push(id);
    }
    Ok(out)
}

/// 灰度满时长且撤销率正常 → 全量。
pub async fn promote_gray(st: &AppState) -> AppResult<Vec<String>> {
    let tun = st.tun();
    let t = now();
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM rules WHERE status = 'gray' AND gray_since <= ?")
            .bind(t - tun.gray_promote_hours * 3600)
            .fetch_all(&st.db)
            .await?;
    let mut out = vec![];
    for id in ids {
        let (e, u) = counts(st, "source = ?", &format!("rule:{id}")).await?;
        if over(st, e, u) {
            continue;
        }
        sqlx::query("UPDATE rules SET status = 'published', published_at = ?, updated_at = ? WHERE id = ? AND status = 'gray'")
            .bind(t)
            .bind(t)
            .bind(&id)
            .execute(&st.db)
            .await?;
        out.push(id);
    }
    Ok(out)
}

/// 全量重查撤销率（兜底，正常由 feedback 实时触发）。
async fn sweep_retire(st: &AppState, r: &mut Report) -> AppResult<()> {
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM rules WHERE status IN ('published', 'gray')")
            .fetch_all(&st.db)
            .await?;
    for id in ids {
        if check_source(st, &format!("rule:{id}"), "").await? {
            r.retired_rules.push(id);
        }
    }
    let fps: Vec<String> = sqlx::query_scalar(
        "SELECT fingerprint FROM knowledge WHERE status IN ('cache', 'provisional')",
    )
    .fetch_all(&st.db)
    .await?;
    for fp in fps {
        if check_source(st, "", &fp).await? {
            r.retired_fingerprints += 1;
        }
    }
    Ok(())
}

pub async fn run_hourly(st: &AppState) -> AppResult<Report> {
    let mut r = Report::default();
    sweep_retire(st, &mut r).await?;
    r.provisional = promote_provisional(st).await?;
    Ok(r)
}

pub async fn run_daily(st: &AppState) -> AppResult<Report> {
    let mut r = run_hourly(st).await?;
    r.candidates = propose_rules(st).await?;
    r.promoted = promote_gray(st).await?;
    // 清理 30 天前的任务
    sqlx::query("DELETE FROM jobs WHERE updated_at < ?")
        .bind(now() - 30 * 86_400)
        .execute(&st.db)
        .await?;
    if !r.promoted.is_empty() {
        crate::rulepack::reload(st).await?;
        let p = crate::rulepack::publish(
            st,
            "pipeline",
            &format!("灰度转全量：{}", r.promoted.join("、")),
        )
        .await?;
        r.published = Some(p.stable);
    }
    sqlx::query("INSERT INTO settings(key, value) VALUES ('last_daily', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
        .bind(serde_json::to_string(&serde_json::json!({"at": now(), "report": &r}))?)
        .execute(&st.db)
        .await?;
    Ok(r)
}

/// 定时器：每小时跑轻量部分，每天指定小时跑完整流水线。
pub async fn scheduler(st: AppState) {
    let mut last_daily_day = -1;
    loop {
        tokio::time::sleep(Duration::from_secs(3600)).await;
        let t = now();
        let hour = (t % 86_400) / 3600;
        let res = if hour == st.tun().daily_hour_utc && crate::util::day(t) != last_daily_day {
            last_daily_day = crate::util::day(t);
            run_daily(&st).await
        } else {
            run_hourly(&st).await
        };
        if let Err(e) = res {
            tracing::error!("流水线失败：{}", e.message);
        }
    }
}
