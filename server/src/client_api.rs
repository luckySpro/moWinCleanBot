//! 客户端接口 `/v1/*`（契约见 `mowin_proto::api`）。

use crate::auth::{Device, MaybeDevice};
use crate::billing::{self, DeviceRow, Owner};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::util::{bucket, hash_password, now, sha256_hex, token, verify_password};
use crate::{jobs, kb, pay, pipeline, rulepack};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use mowin_proto::api::*;
use mowin_proto::*;
use serde::Deserialize;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/v1/devices", post(register))
        .route("/v1/rulepack", get(rulepack_get))
        .route("/v1/lookup", post(lookup))
        .route("/v1/analyze", post(analyze))
        .route("/v1/jobs/{id}", get(job))
        .route("/v1/jobs/{id}/evidence", post(evidence))
        .route("/v1/feedback", post(feedback))
        .route("/v1/quota", get(quota))
        .route("/v1/advice", get(advice))
        .route("/v1/notices", get(notices))
        .route("/v1/plans", get(plans))
        .route("/v1/orders", post(pay::create_order))
        .route("/v1/orders/{id}", get(pay::order_status))
        .route("/v1/redeem", post(redeem))
        .route("/v1/account/bind", post(bind))
        .route("/v1/account/unbind", post(unbind))
        .route("/v1/pubkey", get(pubkey))
}

fn check_text(s: &str, max: usize, what: &str) -> AppResult<()> {
    if s.len() > max {
        return Err(AppError::bad_request(format!("{what} 过长")));
    }
    Ok(())
}

async fn register(
    State(st): State<AppState>,
    Json(r): Json<RegisterRequest>,
) -> AppResult<Json<RegisterResponse>> {
    check_text(&r.version, 32, "version")?;
    check_text(&r.os, 64, "os")?;
    check_text(&r.rulepack, 32, "rulepack")?;
    let id = uuid::Uuid::new_v4().to_string();
    let tok = token();
    let t = now();
    sqlx::query("INSERT INTO devices(id, token_hash, version, os, rulepack, bucket, trial_left, created_at, last_seen) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
        .bind(&id)
        .bind(sha256_hex(tok.as_bytes()))
        .bind(&r.version)
        .bind(&r.os)
        .bind(&r.rulepack)
        .bind(bucket(&id))
        .bind(st.tun().trial_free)
        .bind(t)
        .bind(t)
        .execute(&st.db)
        .await?;
    Ok(Json(RegisterResponse {
        device_id: id,
        token: tok,
        pubkey: st.pubkey_b64(),
    }))
}

async fn pubkey(State(st): State<AppState>) -> Json<serde_json::Value> {
    Json(
        serde_json::json!({"key_id": st.config.key_id, "pubkey": st.pubkey_b64(), "dev": st.is_dev_key()}),
    )
}

#[derive(Deserialize)]
struct PackQuery {
    #[serde(default)]
    current: String,
}

async fn rulepack_get(
    State(st): State<AppState>,
    MaybeDevice(d): MaybeDevice,
    Query(q): Query<PackQuery>,
) -> AppResult<Response> {
    check_text(&q.current, 32, "current")?;
    if let Some(d) = &d {
        sqlx::query("UPDATE devices SET rulepack = ? WHERE id = ?")
            .bind(&q.current)
            .bind(&d.id)
            .execute(&st.db)
            .await?;
    }
    match rulepack::for_device(&st, d.as_ref().map(|d| d.bucket), &q.current).await? {
        Some(p) => Ok(Json(p).into_response()),
        None => Ok(StatusCode::NO_CONTENT.into_response()),
    }
}

fn check_items(req: &ItemsRequest, d: &DeviceRow) -> AppResult<()> {
    if req.items.is_empty() || req.items.len() > MAX_ITEMS_PER_REQUEST {
        return Err(AppError::bad_request(format!(
            "每次 1–{MAX_ITEMS_PER_REQUEST} 项"
        )));
    }
    if req.client.device_id != d.id {
        return Err(AppError::bad_request("device_id 与令牌不符"));
    }
    for it in &req.items {
        check_text(&it.item_id, 512, "item_id")?;
        check_text(&it.fingerprint, 512, "fingerprint")?;
        if serde_json::to_string(&it.features)?.len() > 16 * 1024 {
            return Err(AppError::bad_request("特征过大"));
        }
    }
    Ok(())
}

fn in_gray(st: &AppState, d: &DeviceRow) -> bool {
    d.bucket < st.tun().gray_percent
}

async fn lookup(
    State(st): State<AppState>,
    Device(d): Device,
    Json(req): Json<ItemsRequest>,
) -> AppResult<Json<LookupResponse>> {
    check_items(&req, &d)?;
    Ok(Json(
        kb::lookup(&st, &d.id, in_gray(&st, &d), &req.items).await?,
    ))
}

async fn analyze(
    State(st): State<AppState>,
    Device(d): Device,
    Json(req): Json<ItemsRequest>,
) -> AppResult<(StatusCode, Json<AnalyzeAccepted>)> {
    check_items(&req, &d)?;
    kb::ingest(&st, &d.id, &req.items).await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(jobs::create(&st, &d, req.items).await?),
    ))
}

async fn job(
    State(st): State<AppState>,
    Device(d): Device,
    Path(id): Path<String>,
) -> AppResult<Json<JobStatus>> {
    Ok(Json(jobs::status(&st, &d.id, &id).await?))
}

async fn evidence(
    State(st): State<AppState>,
    Device(d): Device,
    Path(id): Path<String>,
    Json(ev): Json<EvidenceSubmission>,
) -> AppResult<StatusCode> {
    if ev.job_id != id {
        return Err(AppError::bad_request("job_id 不符"));
    }
    jobs::submit_evidence(&st, &d.id, &id, ev).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn feedback(
    State(st): State<AppState>,
    Device(d): Device,
    Json(fb): Json<Feedback>,
) -> AppResult<StatusCode> {
    if fb.entries.len() > 500 {
        return Err(AppError::bad_request("一次最多 500 条"));
    }
    let t = now();
    let mut undone = vec![];
    for e in &fb.entries {
        check_text(&e.fingerprint, 512, "fingerprint")?;
        check_text(&e.source, 128, "source")?;
        let (outcome, reason) = match &e.outcome {
            Outcome::Executed => ("executed", String::new()),
            Outcome::Failed { reason } => ("failed", reason.chars().take(200).collect()),
            Outcome::Undone => ("undone", String::new()),
            Outcome::UserSkipped => ("user_skipped", String::new()),
        };
        // 每台设备对同一来源同一结果只计一次：限制单设备权重，防刷量投毒
        sqlx::query("INSERT OR IGNORE INTO feedback(device_id, fingerprint, source, outcome, reason, created_at) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(&d.id)
            .bind(&e.fingerprint)
            .bind(&e.source)
            .bind(outcome)
            .bind(reason)
            .bind(t)
            .execute(&st.db)
            .await?;
        if outcome == "undone" {
            undone.push((e.source.clone(), e.fingerprint.clone()));
        }
    }
    undone.sort();
    undone.dedup();
    for (s, f) in undone {
        pipeline::check_source(&st, &s, &f).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn quota(State(st): State<AppState>, Device(d): Device) -> AppResult<Json<QuotaStatus>> {
    Ok(Json(billing::quota(&st, &d.id).await?))
}

async fn advice(State(st): State<AppState>, Device(_d): Device) -> AppResult<Json<SignedAdvice>> {
    Ok(Json(crate::apps::signed(&st).await?))
}

async fn notices(State(st): State<AppState>, Device(_d): Device) -> AppResult<Json<Notices>> {
    let since = now() - 30 * 86_400;
    let rules: Vec<(String, Option<String>, Option<i64>)> = sqlx::query_as("SELECT id, retired_reason, retired_at FROM rules WHERE status = 'retired' AND retired_at > ?")
        .bind(since)
        .fetch_all(&st.db)
        .await?;
    let kn: Vec<(String, Option<String>, Option<i64>)> = sqlx::query_as("SELECT fingerprint, retired_reason, retired_at FROM knowledge WHERE status = 'retired' AND retired_at > ?")
        .bind(since)
        .fetch_all(&st.db)
        .await?;
    let mut retired: Vec<RetiredSource> = rules
        .into_iter()
        .map(|(id, r, at)| RetiredSource {
            source: format!("rule:{id}"),
            fingerprint: None,
            reason_zh: r.unwrap_or_default(),
            retired_at: at.unwrap_or(0) as u64,
        })
        .collect();
    // 知识库按指纹下线，覆盖该指纹所有非规则来源：逐条列出客户端反馈过的来源，
    // 再补上知识库自身的三种来源标识，客户端按 source 精确匹配即可。
    for (fp, r, at) in kn {
        let tag = &crate::util::sha256_hex(fp.as_bytes())[..12];
        let mut sources: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT source FROM feedback WHERE fingerprint = ? AND source NOT LIKE 'rule:%'",
        )
        .bind(&fp)
        .fetch_all(&st.db)
        .await?;
        for s in [
            format!("cache:C-{tag}"),
            format!("provisional:P-{tag}"),
            format!("manual:M-{tag}"),
        ] {
            if !sources.contains(&s) {
                sources.push(s);
            }
        }
        retired.extend(sources.into_iter().map(|source| RetiredSource {
            source,
            fingerprint: Some(fp.clone()),
            reason_zh: r.clone().unwrap_or_default(),
            retired_at: at.unwrap_or(0) as u64,
        }));
    }
    Ok(Json(Notices { retired }))
}

async fn plans(State(st): State<AppState>) -> AppResult<Json<Vec<PricePlan>>> {
    Ok(Json(pay::plans(&st).await?))
}

async fn redeem(
    State(st): State<AppState>,
    Device(d): Device,
    Json(r): Json<Redeem>,
) -> AppResult<Json<QuotaStatus>> {
    check_text(&r.code, 64, "code")?;
    billing::redeem(&st, &d, &r.code).await?;
    Ok(Json(billing::quota(&st, &d.id).await?))
}

async fn bind(
    State(st): State<AppState>,
    Device(d): Device,
    Json(b): Json<AccountBind>,
) -> AppResult<Json<QuotaStatus>> {
    let email = b.email.trim().to_lowercase();
    if !email.contains('@') || email.len() > 120 {
        return Err(AppError::bad_request("邮箱格式不正确"));
    }
    if b.password.len() < 8 || b.password.len() > 128 {
        return Err(AppError::bad_request("密码长度需为 8–128 位"));
    }
    let existing: Option<(i64, String, i64)> =
        sqlx::query_as("SELECT id, password_hash, disabled FROM users WHERE email = ?")
            .bind(&email)
            .fetch_optional(&st.db)
            .await?;
    let uid =
        match (existing, b.create) {
            (Some(_), true) => return Err(AppError::conflict("该邮箱已注册，请直接登录")),
            (None, false) => {
                return Err(AppError::new(
                    StatusCode::UNAUTHORIZED,
                    "unauthorized",
                    "邮箱或密码错误",
                ))
            }
            (Some((id, h, dis)), false) => {
                if !verify_password(&b.password, &h) {
                    return Err(AppError::new(
                        StatusCode::UNAUTHORIZED,
                        "unauthorized",
                        "邮箱或密码错误",
                    ));
                }
                if dis != 0 {
                    return Err(AppError::forbidden("账号已停用"));
                }
                id
            }
            (None, true) => sqlx::query_scalar(
                "INSERT INTO users(email, password_hash, created_at) VALUES (?, ?, ?) RETURNING id",
            )
            .bind(&email)
            .bind(hash_password(&b.password)?)
            .bind(now())
            .fetch_one(&st.db)
            .await?,
        };
    if d.user_id == Some(uid) {
        return Ok(Json(billing::quota(&st, &d.id).await?));
    }
    if d.user_id.is_some() {
        return Err(AppError::conflict("本设备已绑定其他账号，请先解绑"));
    }
    // 设备上的点数与订阅并入账号：在写事务内重新读取设备，且只在仍未绑定时合并，避免并发扣费或重复绑定
    let mut tx = crate::util::write_tx(&st.db).await?;
    let cur: Option<(i64, Option<i64>)> =
        sqlx::query_as("SELECT credits, sub_until FROM devices WHERE id = ? AND user_id IS NULL")
            .bind(&d.id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((credits, sub_until)) = cur else {
        return Err(AppError::conflict("本设备已绑定其他账号，请先解绑"));
    };
    let o = Owner::User(uid);
    if credits > 0 {
        billing::grant(&mut tx, &o, "credits", credits, "bind", &d.id).await?;
    }
    if let Some(s) = sub_until.filter(|s| *s > now()) {
        let days = (s - now() + 86_399) / 86_400;
        billing::grant(&mut tx, &o, "subscription", days, "bind", &d.id).await?;
    }
    sqlx::query("UPDATE devices SET user_id = ?, credits = 0, sub_until = NULL WHERE id = ? AND user_id IS NULL")
        .bind(uid)
        .bind(&d.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(billing::quota(&st, &d.id).await?))
}

async fn unbind(State(st): State<AppState>, Device(d): Device) -> AppResult<Json<QuotaStatus>> {
    sqlx::query("UPDATE devices SET user_id = NULL WHERE id = ?")
        .bind(&d.id)
        .execute(&st.db)
        .await?;
    Ok(Json(billing::quota(&st, &d.id).await?))
}
