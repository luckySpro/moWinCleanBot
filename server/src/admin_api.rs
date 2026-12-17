//! 管理后台接口 `/admin/api/*`：会话 Cookie + 自定义请求头（防 CSRF），所有写操作记审计日志。

use crate::ai::{admin_step_from_name, ADMIN_STEP_NAMES};
use crate::apps;
use crate::auth::{audit, cookie_token, Admin, ADMIN_COOKIE};
use crate::billing::{self, new_code, Owner};
use crate::config::Tunables;
use crate::error::{AppError, AppResult};
use crate::kb::{self, verdict_str, Judgement};
use crate::state::AppState;
use crate::util::{hash_password, now, sha256_hex, token, verify_password};
use crate::{pay, pipeline, rulepack};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mowin_core::model::Verdict;
use mowin_core::rules::{Rule, Step};
use mowin_proto::api::AppAdvice;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/admin/api/login", post(login))
        .route("/admin/api/logout", post(logout))
        .route("/admin/api/me", get(me))
        .route("/admin/api/me/password", post(change_password))
        .route("/admin/api/dashboard", get(dashboard))
        .route("/admin/api/meta", get(meta))
        .route("/admin/api/fingerprints", get(fingerprints))
        .route("/admin/api/fingerprints/detail", get(fingerprint_detail))
        .route("/admin/api/fingerprints/judge", post(judge))
        .route("/admin/api/fingerprints/retire", post(retire_fp))
        .route("/admin/api/fingerprints/to-rule", post(fp_to_rule))
        .route("/admin/api/review", get(review))
        .route("/admin/api/rules", get(rules_list).post(rule_create))
        .route(
            "/admin/api/rules/{id}",
            get(rule_get).put(rule_update).delete(rule_delete),
        )
        .route("/admin/api/rules/{id}/transition", post(rule_transition))
        .route("/admin/api/lists", get(lists).post(list_add))
        .route("/admin/api/lists/delete", post(list_delete))
        .route("/admin/api/apps", get(apps_list))
        .route("/admin/api/apps/{id}", put(app_put).delete(app_delete))
        .route("/admin/api/rulepacks", get(packs))
        .route("/admin/api/rulepacks/publish", post(publish))
        .route(
            "/admin/api/rulepacks/{channel}/{version}",
            get(pack_download),
        )
        .route("/admin/api/devices", get(devices))
        .route("/admin/api/devices/{id}", get(device_detail))
        .route("/admin/api/devices/{id}/ban", post(device_ban))
        .route("/admin/api/devices/{id}/grant", post(device_grant))
        .route("/admin/api/users", get(users))
        .route("/admin/api/users/{id}", get(user_detail))
        .route("/admin/api/users/{id}/grant", post(user_grant))
        .route("/admin/api/users/{id}/disable", post(user_disable))
        .route("/admin/api/codes", get(codes).post(codes_create))
        .route("/admin/api/plans", get(plans_all))
        .route("/admin/api/plans/{id}", put(plan_put))
        .route("/admin/api/orders", get(orders))
        .route("/admin/api/orders/{id}/mark-paid", post(order_mark_paid))
        .route("/admin/api/jobs", get(jobs_list))
        .route("/admin/api/settings", get(settings).put(settings_put))
        .route("/admin/api/admins", get(admins).post(admin_create))
        .route("/admin/api/admins/{id}/disable", post(admin_disable))
        .route("/admin/api/audit", get(audit_list))
        .route("/admin/api/pipeline/run", post(pipeline_run))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ListQ {
    q: String,
    status: String,
    verdict: String,
    page: i64,
    size: i64,
}

impl ListQ {
    fn limit(&self) -> (i64, i64) {
        let size = if self.size <= 0 {
            50
        } else {
            self.size.min(200)
        };
        (size, self.page.max(0) * size)
    }
    fn like(&self) -> String {
        format!("%{}%", self.q.trim())
    }
}

#[derive(Serialize)]
struct Page<T> {
    items: Vec<T>,
    total: i64,
}

// ---------- 会话 ----------

#[derive(Deserialize)]
struct Login {
    username: String,
    password: String,
}

async fn login(
    State(st): State<AppState>,
    headers: HeaderMap,
    Json(l): Json<Login>,
) -> AppResult<Response> {
    if !headers.contains_key(crate::auth::CSRF_HEADER) {
        return Err(AppError::forbidden("缺少管理后台请求头"));
    }
    let row: Option<(i64, String, i64)> =
        sqlx::query_as("SELECT id, password_hash, disabled FROM admins WHERE username = ?")
            .bind(l.username.trim())
            .fetch_optional(&st.db)
            .await?;
    let Some((id, hash, disabled)) = row.filter(|r| verify_password(&l.password, &r.1)) else {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        return Err(AppError::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "用户名或密码错误",
        ));
    };
    let _ = hash;
    if disabled != 0 {
        return Err(AppError::forbidden("账号已停用"));
    }
    let tok = token();
    let exp = now() + 12 * 3600;
    sqlx::query("INSERT INTO admin_sessions(token_hash, admin_id, expires_at) VALUES (?, ?, ?)")
        .bind(sha256_hex(tok.as_bytes()))
        .bind(id)
        .bind(exp)
        .execute(&st.db)
        .await?;
    sqlx::query("DELETE FROM admin_sessions WHERE expires_at < ?")
        .bind(now())
        .execute(&st.db)
        .await?;
    let secure = if st.config.public_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "{ADMIN_COOKIE}={tok}; Path=/admin; HttpOnly; SameSite=Strict; Max-Age=43200{secure}"
    );
    Ok(([(header::SET_COOKIE, cookie)], Json(json!({"ok": true}))).into_response())
}

async fn logout(
    State(st): State<AppState>,
    a: Admin,
    req: axum::http::request::Parts,
) -> AppResult<Response> {
    if let Some(t) = cookie_token(&req) {
        sqlx::query("DELETE FROM admin_sessions WHERE token_hash = ?")
            .bind(sha256_hex(t.as_bytes()))
            .execute(&st.db)
            .await?;
    }
    let _ = a;
    Ok((
        [(
            header::SET_COOKIE,
            format!("{ADMIN_COOKIE}=; Path=/admin; Max-Age=0"),
        )],
        Json(json!({"ok": true})),
    )
        .into_response())
}

async fn me(a: Admin) -> Json<Value> {
    Json(json!({"id": a.id, "username": a.username, "role": a.role}))
}

#[derive(Deserialize)]
struct ChangePw {
    old: String,
    new: String,
}

async fn change_password(
    State(st): State<AppState>,
    a: Admin,
    Json(p): Json<ChangePw>,
) -> AppResult<Json<Value>> {
    let hash: String = sqlx::query_scalar("SELECT password_hash FROM admins WHERE id = ?")
        .bind(a.id)
        .fetch_one(&st.db)
        .await?;
    if !verify_password(&p.old, &hash) {
        return Err(AppError::bad_request("原密码不正确"));
    }
    if p.new.len() < 10 {
        return Err(AppError::bad_request("新密码至少 10 位"));
    }
    sqlx::query("UPDATE admins SET password_hash = ? WHERE id = ?")
        .bind(hash_password(&p.new)?)
        .bind(a.id)
        .execute(&st.db)
        .await?;
    audit(&st, &a, "修改密码", &a.username, "").await;
    Ok(Json(json!({"ok": true})))
}

// ---------- 看板 ----------

async fn count(st: &AppState, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&st.db).await.unwrap_or(0)
}

async fn dashboard(State(st): State<AppState>, _a: Admin) -> AppResult<Json<Value>> {
    let t = now();
    let day_ago = t - 86_400;
    let kv = |rows: Vec<(String, i64)>| -> Value {
        rows.into_iter()
            .map(|(k, v)| (k, json!(v)))
            .collect::<serde_json::Map<_, _>>()
            .into()
    };
    let rules: Vec<(String, i64)> =
        sqlx::query_as("SELECT status, COUNT(*) FROM rules GROUP BY status")
            .fetch_all(&st.db)
            .await?;
    let knowledge: Vec<(String, i64)> =
        sqlx::query_as("SELECT status, COUNT(*) FROM knowledge GROUP BY status")
            .fetch_all(&st.db)
            .await?;
    let verdicts: Vec<(String, i64)> = sqlx::query_as("SELECT verdict, COUNT(*) FROM knowledge WHERE status IN ('cache','provisional') GROUP BY verdict").fetch_all(&st.db).await?;
    let revenue: Vec<(String, i64)> = sqlx::query_as("SELECT currency, COALESCE(SUM(amount),0) FROM orders WHERE status = 'paid' AND paid_at > ? GROUP BY currency")
        .bind(t - 30 * 86_400)
        .fetch_all(&st.db)
        .await?;
    // 近 14 天每日新设备与 AI 任务
    let days: Vec<(i64, i64)> = sqlx::query_as("SELECT created_at / 86400 AS d, COUNT(*) FROM devices WHERE created_at > ? GROUP BY d ORDER BY d")
        .bind(t - 14 * 86_400)
        .fetch_all(&st.db)
        .await?;
    let jobs_days: Vec<(i64, i64)> = sqlx::query_as("SELECT created_at / 86400 AS d, COUNT(*) FROM jobs WHERE created_at > ? GROUP BY d ORDER BY d")
        .bind(t - 14 * 86_400)
        .fetch_all(&st.db)
        .await?;
    let fill = |v: Vec<(i64, i64)>| -> Vec<Value> {
        let today = t / 86_400;
        (today - 13..=today)
            .map(|d| json!({"day": d * 86_400, "n": v.iter().find(|x| x.0 == d).map(|x| x.1).unwrap_or(0)}))
            .collect()
    };
    let lookups_hit: i64 = 0;
    let last_daily: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'last_daily'")
            .fetch_optional(&st.db)
            .await?;
    let stable = rulepack::latest_version(&st.db).await?;
    Ok(Json(json!({
        "devices": count(&st, "SELECT COUNT(*) FROM devices").await,
        "devices_active": sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM devices WHERE last_seen > ?").bind(day_ago).fetch_one(&st.db).await?,
        "users": count(&st, "SELECT COUNT(*) FROM users").await,
        "subscribers": sqlx::query_scalar::<_, i64>("SELECT (SELECT COUNT(*) FROM users WHERE sub_until > ?1) + (SELECT COUNT(*) FROM devices WHERE sub_until > ?1)").bind(t).fetch_one(&st.db).await?,
        "fingerprints": count(&st, "SELECT COUNT(*) FROM fingerprints").await,
        "knowledge": kv(knowledge),
        "verdicts": kv(verdicts),
        "rules": kv(rules),
        "review": count(&st, "SELECT (SELECT COUNT(*) FROM knowledge WHERE status = 'review') + (SELECT COUNT(*) FROM rules WHERE status = 'review')").await,
        "jobs_today": sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM jobs WHERE created_at > ?").bind(day_ago).fetch_one(&st.db).await?,
        "jobs_failed_today": sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM jobs WHERE created_at > ? AND status = 'failed'").bind(day_ago).fetch_one(&st.db).await?,
        "revenue_30d": kv(revenue),
        "new_devices_by_day": fill(days),
        "jobs_by_day": fill(jobs_days),
        "rulepack": stable,
        "last_daily": last_daily.and_then(|s| serde_json::from_str::<Value>(&s).ok()),
        "ai_provider": st.ai.name(),
        "channels": pay::channels(&st),
        "dev_key": st.is_dev_key(),
        "lookups_hit": lookups_hit,
    })))
}

async fn meta(_a: Admin) -> Json<Value> {
    let kinds: Vec<Value> = [
        "process",
        "module",
        "run_key",
        "startup_folder",
        "winlogon",
        "app_init_dll",
        "ifeo",
        "scheduled_task",
        "service",
        "browser_setting",
        "browser_extension",
        "browser_policy",
        "shortcut",
        "proxy",
        "hosts",
        "wmi_subscription",
        "root_cert",
    ]
    .iter()
    .map(|k| {
        let kind: mowin_core::ItemKind = serde_json::from_value(json!(k)).expect("kind");
        json!({"id": k, "label": kind.label_zh()})
    })
    .collect();
    Json(json!({
        "steps": ADMIN_STEP_NAMES,
        "kinds": kinds,
        "verdicts": ["malicious", "pup", "suspicious", "benign", "unknown"],
        "categories": apps::CATEGORIES.iter().map(|(k, v)| json!({"id": k, "label": v})).collect::<Vec<_>>(),
        "recommendations": apps::RECOMMENDATIONS,
    }))
}

// ---------- 特征库 ----------

#[derive(Serialize, sqlx::FromRow)]
struct FpRow {
    fingerprint: String,
    kind: String,
    name: String,
    signer: Option<String>,
    product: Option<String>,
    path: Option<String>,
    device_count: i64,
    last_seen: i64,
    verdict: Option<String>,
    confidence: Option<f64>,
    status: Option<String>,
    origin: Option<String>,
    explain_zh: Option<String>,
}

const FP_SELECT: &str = "SELECT f.fingerprint, f.kind, f.name, f.signer, f.product, f.path, f.device_count, f.last_seen, k.verdict, k.confidence, k.status, k.origin, k.explain_zh FROM fingerprints f LEFT JOIN knowledge k ON k.fingerprint = f.fingerprint";

async fn fingerprints(
    State(st): State<AppState>,
    _a: Admin,
    Query(q): Query<ListQ>,
) -> AppResult<Json<Page<FpRow>>> {
    let (size, off) = q.limit();
    let filter = "WHERE (?1 = '%%' OR f.fingerprint LIKE ?1 OR f.name LIKE ?1 OR f.signer LIKE ?1 OR f.product LIKE ?1 OR f.path LIKE ?1)
        AND (?2 = '' OR COALESCE(k.status, 'none') = ?2) AND (?3 = '' OR COALESCE(k.verdict, 'none') = ?3)";
    let items: Vec<FpRow> = sqlx::query_as(&format!(
        "{FP_SELECT} {filter} ORDER BY f.device_count DESC, f.last_seen DESC LIMIT ?4 OFFSET ?5"
    ))
    .bind(q.like())
    .bind(&q.status)
    .bind(&q.verdict)
    .bind(size)
    .bind(off)
    .fetch_all(&st.db)
    .await?;
    let total: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM fingerprints f LEFT JOIN knowledge k ON k.fingerprint = f.fingerprint {filter}"))
        .bind(q.like())
        .bind(&q.status)
        .bind(&q.verdict)
        .fetch_one(&st.db)
        .await?;
    Ok(Json(Page { items, total }))
}

#[derive(Deserialize)]
struct FpQ {
    fp: String,
}

async fn fingerprint_detail(
    State(st): State<AppState>,
    _a: Admin,
    Query(q): Query<FpQ>,
) -> AppResult<Json<Value>> {
    let f: Option<(String, String, i64, i64, i64)> = sqlx::query_as("SELECT fingerprint, features, device_count, first_seen, last_seen FROM fingerprints WHERE fingerprint = ?")
        .bind(&q.fp)
        .fetch_optional(&st.db)
        .await?;
    let Some((fp, features, devices, first, last)) = f else {
        return Err(AppError::not_found("指纹不存在"));
    };
    let k: Option<(String, f64, String, String, String, String, i64, i64, Option<String>, String)> = sqlx::query_as(
        "SELECT verdict, confidence, explain_zh, plan, origin, status, updated_at, expires_at, retired_reason, note FROM knowledge WHERE fingerprint = ?",
    )
    .bind(&fp)
    .fetch_optional(&st.db)
    .await?;
    let fb: Vec<(String, String, i64)> = sqlx::query_as("SELECT source, outcome, COUNT(DISTINCT device_id) FROM feedback WHERE fingerprint = ? GROUP BY source, outcome")
        .bind(&fp)
        .fetch_all(&st.db)
        .await?;
    let features: Value = serde_json::from_str(&features)?;
    // 预览：当前判定落到本条目上的具体动作
    let preview = match &k {
        Some(k) => {
            let steps: Vec<Step> = serde_json::from_str(&k.3).unwrap_or_default();
            let item = mowin_proto::Item {
                item_id: "preview".into(),
                fingerprint: fp.clone(),
                features: serde_json::from_value(features.clone())?,
            };
            let f = kb::pseudo_finding(&item);
            let rules = st.rules();
            serde_json::to_value(kb::plan_for(&steps, &f, &kb::policy(&rules)))?
        }
        None => json!([]),
    };
    Ok(Json(json!({
        "fingerprint": fp,
        "features": features,
        "device_count": devices,
        "first_seen": first,
        "last_seen": last,
        "knowledge": k.map(|k| json!({
            "verdict": k.0, "confidence": k.1, "explain_zh": k.2,
            "steps": serde_json::from_str::<Vec<Step>>(&k.3).unwrap_or_default().iter().map(step_name).collect::<Vec<_>>(),
            "origin": k.4, "status": k.5, "updated_at": k.6, "expires_at": k.7, "retired_reason": k.8, "note": k.9,
        })),
        "plan_preview": preview,
        "feedback": fb.into_iter().map(|(s, o, n)| json!({"source": s, "outcome": o, "devices": n})).collect::<Vec<_>>(),
    })))
}

pub fn step_name(s: &Step) -> String {
    ADMIN_STEP_NAMES
        .iter()
        .find(|n| admin_step_from_name(n).as_ref() == Some(s))
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn parse_steps(names: &[String]) -> AppResult<Vec<Step>> {
    names
        .iter()
        .map(|n| {
            admin_step_from_name(n).ok_or_else(|| AppError::bad_request(format!("未知步骤 {n}")))
        })
        .collect()
}

#[derive(Deserialize)]
struct Judge {
    fingerprint: String,
    verdict: Verdict,
    confidence: f32,
    explain_zh: String,
    steps: Vec<String>,
    /// `cache`（判定缓存）或 `provisional`（直接作为临时规则）。
    status: String,
    #[serde(default)]
    note: String,
}

async fn judge(
    State(st): State<AppState>,
    a: Admin,
    Json(j): Json<Judge>,
) -> AppResult<Json<Value>> {
    if !["cache", "provisional"].contains(&j.status.as_str()) {
        return Err(AppError::bad_request("状态只能是 cache 或 provisional"));
    }
    if j.explain_zh.trim().is_empty()
        || !(0.0..=1.0).contains(&j.confidence)
        || j.verdict == Verdict::Unknown
    {
        return Err(AppError::bad_request("请填写判定、0–1 的置信度和说明"));
    }
    let exists: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM fingerprints WHERE fingerprint = ?")
        .bind(&j.fingerprint)
        .fetch_one(&st.db)
        .await?;
    if exists == 0 {
        return Err(AppError::not_found("指纹不存在"));
    }
    let jd = Judgement {
        verdict: j.verdict,
        confidence: j.confidence,
        explain_zh: j.explain_zh.trim().into(),
        steps: parse_steps(&j.steps)?,
        source: String::new(),
    };
    let days = if j.status == "provisional" {
        365
    } else {
        st.tun().cache_days.max(30)
    };
    kb::remember(
        &st,
        &j.fingerprint,
        &jd,
        &format!("admin:{}", a.username),
        &j.status,
        now() + days * 86_400,
    )
    .await?;
    sqlx::query("UPDATE knowledge SET note = ? WHERE fingerprint = ?")
        .bind(&j.note)
        .bind(&j.fingerprint)
        .execute(&st.db)
        .await?;
    audit(
        &st,
        &a,
        "人工判定",
        &j.fingerprint,
        &format!("{} {} {:?}", verdict_str(j.verdict), j.status, j.steps),
    )
    .await;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct Retire {
    fingerprint: String,
    reason: String,
}

async fn retire_fp(
    State(st): State<AppState>,
    a: Admin,
    Json(r): Json<Retire>,
) -> AppResult<Json<Value>> {
    sqlx::query("UPDATE knowledge SET status = 'retired', retired_at = ?, retired_reason = ? WHERE fingerprint = ?")
        .bind(now())
        .bind(format!("人工下线：{}", r.reason))
        .bind(&r.fingerprint)
        .execute(&st.db)
        .await?;
    audit(&st, &a, "下线判定", &r.fingerprint, &r.reason).await;
    Ok(Json(json!({"ok": true})))
}

async fn fp_to_rule(
    State(st): State<AppState>,
    a: Admin,
    Json(q): Json<FpQ>,
) -> AppResult<Json<Value>> {
    let row: Option<(String, String, f64, String, String, Option<String>, Option<String>, Option<String>, String)> = sqlx::query_as(
        "SELECT k.verdict, k.explain_zh, k.confidence, k.plan, f.kind, f.sha256, f.signer, f.path, f.name FROM knowledge k JOIN fingerprints f ON f.fingerprint = k.fingerprint WHERE k.fingerprint = ?",
    )
    .bind(&q.fp)
    .fetch_optional(&st.db)
    .await?;
    let Some((verdict, explain, conf, plan, kind, sha, signer, path, name)) = row else {
        return Err(AppError::not_found("该指纹还没有判定"));
    };
    let kind: mowin_core::ItemKind = serde_json::from_value(json!(kind))?;
    let mut m = mowin_core::rules::Match {
        kinds: vec![kind],
        ..Default::default()
    };
    match sha {
        Some(h) => m.sha256 = vec![h],
        None => {
            m.signer = vec![signer.unwrap_or_else(|| "@untrusted".into())];
            m.target = path.into_iter().collect();
        }
    }
    let id = format!("R-M-{}", sha256_hex(q.fp.as_bytes())[..10].to_uppercase());
    let rule = Rule {
        checked: None,
        tags: vec![],
        id: id.clone(),
        name: name.clone(),
        reason_zh: explain,
        verdict: kb::parse_verdict(&verdict),
        confidence: conf as f32,
        matcher: m,
        steps: serde_json::from_str(&plan).unwrap_or_default(),
    };
    save_rule(
        &st,
        &rule,
        "draft",
        "admin",
        None,
        &format!("由指纹 {} 生成", q.fp),
        true,
    )
    .await?;
    audit(&st, &a, "由指纹生成规则", &id, &q.fp).await;
    Ok(Json(json!({"id": id})))
}

async fn review(State(st): State<AppState>, _a: Admin) -> AppResult<Json<Value>> {
    let fps: Vec<FpRow> = sqlx::query_as(&format!(
        "{FP_SELECT} WHERE k.status = 'review' ORDER BY f.device_count DESC LIMIT 200"
    ))
    .fetch_all(&st.db)
    .await?;
    let rules: Vec<RuleRow> = sqlx::query_as(&format!(
        "{RULE_SELECT} WHERE status = 'review' ORDER BY updated_at DESC"
    ))
    .fetch_all(&st.db)
    .await?;
    Ok(Json(
        json!({"fingerprints": fps, "rules": rules_out(&st, rules).await?}),
    ))
}

// ---------- 规则 ----------

#[derive(sqlx::FromRow)]
struct RuleRow {
    id: String,
    body: String,
    status: String,
    app_id: Option<String>,
    origin: String,
    note: String,
    created_at: i64,
    updated_at: i64,
    gray_since: Option<i64>,
    published_at: Option<i64>,
    retired_at: Option<i64>,
    retired_reason: Option<String>,
}

const RULE_SELECT: &str = "SELECT id, body, status, app_id, origin, note, created_at, updated_at, gray_since, published_at, retired_at, retired_reason FROM rules";

async fn rules_out(st: &AppState, rows: Vec<RuleRow>) -> AppResult<Vec<Value>> {
    let mut out = vec![];
    for r in rows {
        let src = format!("rule:{}", r.id);
        let (e, u): (i64, i64) = sqlx::query_as(
            "SELECT COUNT(DISTINCT CASE WHEN outcome = 'executed' THEN device_id END), COUNT(DISTINCT CASE WHEN outcome = 'undone' THEN device_id END) FROM feedback WHERE source = ?",
        )
        .bind(&src)
        .fetch_one(&st.db)
        .await?;
        let body: Value = serde_json::from_str(&r.body)?;
        let steps: Vec<Step> = serde_json::from_value(body["steps"].clone()).unwrap_or_default();
        out.push(json!({
            "id": r.id, "rule": body, "steps": steps.iter().map(step_name).collect::<Vec<_>>(),
            "status": r.status, "app_id": r.app_id, "origin": r.origin, "note": r.note,
            "created_at": r.created_at, "updated_at": r.updated_at, "gray_since": r.gray_since, "published_at": r.published_at,
            "retired_at": r.retired_at, "retired_reason": r.retired_reason, "executed": e, "undone": u,
        }));
    }
    Ok(out)
}

async fn rules_list(
    State(st): State<AppState>,
    _a: Admin,
    Query(q): Query<ListQ>,
) -> AppResult<Json<Value>> {
    let rows: Vec<RuleRow> = sqlx::query_as(&format!("{RULE_SELECT} WHERE (?1 = '' OR status = ?1) AND (?2 = '%%' OR id LIKE ?2 OR body LIKE ?2) ORDER BY id"))
        .bind(&q.status)
        .bind(q.like())
        .fetch_all(&st.db)
        .await?;
    Ok(Json(json!({"items": rules_out(&st, rows).await?})))
}

async fn rule_get(
    State(st): State<AppState>,
    _a: Admin,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let rows: Vec<RuleRow> = sqlx::query_as(&format!("{RULE_SELECT} WHERE id = ?"))
        .bind(&id)
        .fetch_all(&st.db)
        .await?;
    rules_out(&st, rows)
        .await?
        .pop()
        .map(Json)
        .ok_or_else(|| AppError::not_found("规则不存在"))
}

#[derive(Deserialize)]
struct RuleIn {
    rule: Value,
    /// 步骤名称（与 rule.steps 二选一，优先这里）。
    #[serde(default)]
    steps: Option<Vec<String>>,
    #[serde(default)]
    app_id: Option<String>,
    #[serde(default)]
    note: String,
}

fn parse_rule(r: &RuleIn) -> AppResult<Rule> {
    let mut v = r.rule.clone();
    if let Some(names) = &r.steps {
        v["steps"] = serde_json::to_value(parse_steps(names)?)?;
    }
    let rule: Rule = serde_json::from_value(v)
        .map_err(|e| AppError::bad_request(format!("规则格式错误：{e}")))?;
    rulepack::validate_rule(&rule).map_err(AppError::bad_request)?;
    Ok(rule)
}

async fn save_rule(
    st: &AppState,
    r: &Rule,
    status: &str,
    origin: &str,
    app: Option<&str>,
    note: &str,
    insert: bool,
) -> AppResult<()> {
    let t = now();
    if insert {
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM rules WHERE id = ?")
            .bind(&r.id)
            .fetch_one(&st.db)
            .await?;
        if n > 0 {
            return Err(AppError::conflict(format!("规则 {} 已存在", r.id)));
        }
        sqlx::query("INSERT INTO rules(id, body, status, app_id, origin, note, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
            .bind(&r.id)
            .bind(serde_json::to_string(r)?)
            .bind(status)
            .bind(app)
            .bind(origin)
            .bind(note)
            .bind(t)
            .bind(t)
            .execute(&st.db)
            .await?;
    } else {
        sqlx::query("UPDATE rules SET body = ?, app_id = ?, note = ?, updated_at = ? WHERE id = ?")
            .bind(serde_json::to_string(r)?)
            .bind(app)
            .bind(note)
            .bind(t)
            .bind(&r.id)
            .execute(&st.db)
            .await?;
    }
    Ok(())
}

async fn rule_create(
    State(st): State<AppState>,
    a: Admin,
    Json(r): Json<RuleIn>,
) -> AppResult<Json<Value>> {
    let rule = parse_rule(&r)?;
    save_rule(
        &st,
        &rule,
        "draft",
        "admin",
        r.app_id.as_deref(),
        &r.note,
        true,
    )
    .await?;
    audit(&st, &a, "新建规则", &rule.id, &rule.name).await;
    Ok(Json(json!({"id": rule.id})))
}

async fn rule_update(
    State(st): State<AppState>,
    a: Admin,
    Path(id): Path<String>,
    Json(r): Json<RuleIn>,
) -> AppResult<Json<Value>> {
    let rule = parse_rule(&r)?;
    if rule.id != id {
        return Err(AppError::bad_request("不能修改规则 ID"));
    }
    let status: Option<String> = sqlx::query_scalar("SELECT status FROM rules WHERE id = ?")
        .bind(&id)
        .fetch_optional(&st.db)
        .await?;
    let status = status.ok_or_else(|| AppError::not_found("规则不存在"))?;
    // 已上线的规则修改后回到审核，避免未经审核的改动直接下发
    save_rule(
        &st,
        &rule,
        &status,
        "admin",
        r.app_id.as_deref(),
        &r.note,
        false,
    )
    .await?;
    if status == "published" || status == "gray" {
        sqlx::query("UPDATE rules SET status = 'review' WHERE id = ?")
            .bind(&id)
            .execute(&st.db)
            .await?;
        rulepack::reload(&st).await?;
        rulepack::publish(&st, &a.username, &format!("规则 {id} 修改后撤回审核")).await?;
    }
    audit(&st, &a, "修改规则", &id, &rule.name).await;
    Ok(Json(json!({"ok": true})))
}

async fn rule_delete(
    State(st): State<AppState>,
    a: Admin,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let n = sqlx::query("DELETE FROM rules WHERE id = ? AND status IN ('draft', 'review')")
        .bind(&id)
        .execute(&st.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(AppError::conflict(
            "只能删除草稿或待审核的规则；已上线的请下线",
        ));
    }
    audit(&st, &a, "删除规则", &id, "").await;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct Transition {
    to: String,
    #[serde(default)]
    reason: String,
}

async fn rule_transition(
    State(st): State<AppState>,
    a: Admin,
    Path(id): Path<String>,
    Json(tr): Json<Transition>,
) -> AppResult<Json<Value>> {
    let from: String = sqlx::query_scalar("SELECT status FROM rules WHERE id = ?")
        .bind(&id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::not_found("规则不存在"))?;
    let allowed = matches!(
        (from.as_str(), tr.to.as_str()),
        ("draft", "review")
            | ("review", "draft")
            | ("review", "gray")
            | ("review", "published")
            | ("gray", "published")
            | ("gray", "retired")
            | ("published", "retired")
            | ("retired", "review")
            | ("gray", "review")
    );
    if !allowed {
        return Err(AppError::conflict(format!("不能从 {from} 变为 {}", tr.to)));
    }
    if tr.to == "published" {
        a.require_admin()?;
    }
    let t = now();
    sqlx::query(
        "UPDATE rules SET status = ?1, updated_at = ?2,
           gray_since = CASE WHEN ?1 = 'gray' THEN ?2 ELSE gray_since END,
           published_at = CASE WHEN ?1 = 'published' THEN ?2 ELSE published_at END,
           retired_at = CASE WHEN ?1 = 'retired' THEN ?2 ELSE retired_at END,
           retired_reason = CASE WHEN ?1 = 'retired' THEN ?3 ELSE retired_reason END
         WHERE id = ?4",
    )
    .bind(&tr.to)
    .bind(t)
    .bind(format!("人工下线：{}", tr.reason))
    .bind(&id)
    .execute(&st.db)
    .await?;
    let mut published = None;
    if [from.as_str(), tr.to.as_str()]
        .iter()
        .any(|s| *s == "gray" || *s == "published")
    {
        rulepack::reload(&st).await?;
        published =
            Some(rulepack::publish(&st, &a.username, &format!("{id}：{from} → {}", tr.to)).await?);
    }
    audit(
        &st,
        &a,
        "规则状态",
        &id,
        &format!("{from} → {} {}", tr.to, tr.reason),
    )
    .await;
    Ok(Json(json!({"ok": true, "published": published})))
}

// ---------- 白名单与保护项 ----------

async fn lists(State(st): State<AppState>, _a: Admin) -> AppResult<Json<Value>> {
    let w: Vec<(String, String, String, i64)> =
        sqlx::query_as("SELECT kind, value, note, created_at FROM whitelist ORDER BY kind, value")
            .fetch_all(&st.db)
            .await?;
    let p: Vec<(String, String, String, i64)> =
        sqlx::query_as("SELECT kind, value, note, created_at FROM protected ORDER BY kind, value")
            .fetch_all(&st.db)
            .await?;
    let f = |rows: Vec<(String, String, String, i64)>| {
        rows.into_iter()
            .map(|(k, v, n, c)| json!({"kind": k, "value": v, "note": n, "created_at": c}))
            .collect::<Vec<_>>()
    };
    Ok(Json(json!({"whitelist": f(w), "protected": f(p)})))
}

#[derive(Deserialize)]
struct ListItem {
    table: String,
    kind: String,
    value: String,
    #[serde(default)]
    note: String,
}

fn list_table(i: &ListItem) -> AppResult<&'static str> {
    match (i.table.as_str(), i.kind.as_str()) {
        ("whitelist", "signer" | "sha256") => Ok("whitelist"),
        ("protected", "process" | "service" | "path_prefix") => Ok("protected"),
        _ => Err(AppError::bad_request("未知的列表或类型")),
    }
}

async fn list_add(
    State(st): State<AppState>,
    a: Admin,
    Json(i): Json<ListItem>,
) -> AppResult<Json<Value>> {
    a.require_admin()?;
    let table = list_table(&i)?;
    let v = i.value.trim();
    if v.is_empty() || v.len() > 300 {
        return Err(AppError::bad_request("值不能为空"));
    }
    if i.kind == "sha256" && (v.len() != 64 || !v.chars().all(|c| c.is_ascii_hexdigit())) {
        return Err(AppError::bad_request("SHA-256 必须是 64 位十六进制"));
    }
    sqlx::query(&format!(
        "INSERT OR REPLACE INTO {table}(kind, value, note, created_at) VALUES (?, ?, ?, ?)"
    ))
    .bind(&i.kind)
    .bind(v)
    .bind(&i.note)
    .bind(now())
    .execute(&st.db)
    .await?;
    rulepack::reload(&st).await?;
    let p = rulepack::publish(&st, &a.username, &format!("{table} 增加 {v}")).await?;
    audit(&st, &a, "增加名单项", table, &format!("{} {v}", i.kind)).await;
    Ok(Json(json!({"ok": true, "published": p})))
}

async fn list_delete(
    State(st): State<AppState>,
    a: Admin,
    Json(i): Json<ListItem>,
) -> AppResult<Json<Value>> {
    a.require_admin()?;
    let table = list_table(&i)?;
    sqlx::query(&format!("DELETE FROM {table} WHERE kind = ? AND value = ?"))
        .bind(&i.kind)
        .bind(&i.value)
        .execute(&st.db)
        .await?;
    rulepack::reload(&st).await?;
    let p = rulepack::publish(&st, &a.username, &format!("{table} 删除 {}", i.value)).await?;
    audit(
        &st,
        &a,
        "删除名单项",
        table,
        &format!("{} {}", i.kind, i.value),
    )
    .await;
    Ok(Json(json!({"ok": true, "published": p})))
}

// ---------- 应用档案 ----------

async fn apps_list(State(st): State<AppState>, _a: Admin) -> AppResult<Json<Value>> {
    let rows: Vec<apps::AppRow> = sqlx::query_as("SELECT id, name, category, signers, images, services, advice_zh, uninstall_zh, recommendation, enabled, updated_at FROM apps ORDER BY category, id")
        .fetch_all(&st.db)
        .await?;
    let mut out = vec![];
    for r in rows {
        let rules: Vec<String> = sqlx::query_scalar("SELECT id FROM rules WHERE app_id = ?")
            .bind(&r.id)
            .fetch_all(&st.db)
            .await?;
        let mut v = serde_json::to_value(r.advice())?;
        v["enabled"] = json!(r.enabled != 0);
        v["updated_at"] = json!(r.updated_at);
        v["rules"] = json!(rules);
        out.push(v);
    }
    Ok(Json(json!({"items": out})))
}

#[derive(Deserialize)]
struct AppIn {
    #[serde(flatten)]
    app: AppAdvice,
    #[serde(default = "yes")]
    enabled: bool,
}

fn yes() -> bool {
    true
}

async fn app_put(
    State(st): State<AppState>,
    a: Admin,
    Path(id): Path<String>,
    Json(x): Json<AppIn>,
) -> AppResult<Json<Value>> {
    if x.app.id != id {
        return Err(AppError::bad_request("ID 不一致"));
    }
    apps::validate(&x.app).map_err(AppError::bad_request)?;
    apps::upsert(&st.db, &x.app, x.enabled).await?;
    audit(&st, &a, "保存应用档案", &id, &x.app.name).await;
    Ok(Json(json!({"ok": true})))
}

async fn app_delete(
    State(st): State<AppState>,
    a: Admin,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    sqlx::query("DELETE FROM apps WHERE id = ?")
        .bind(&id)
        .execute(&st.db)
        .await?;
    sqlx::query("UPDATE rules SET app_id = NULL WHERE app_id = ?")
        .bind(&id)
        .execute(&st.db)
        .await?;
    audit(&st, &a, "删除应用档案", &id, "").await;
    Ok(Json(json!({"ok": true})))
}

// ---------- 规则包 ----------

async fn packs(State(st): State<AppState>, _a: Admin) -> AppResult<Json<Value>> {
    let rows: Vec<(String, String, i64, String, String, i64)> =
        sqlx::query_as("SELECT version, channel, rule_count, note, created_by, created_at FROM rulepacks ORDER BY created_at DESC, channel LIMIT 100")
            .fetch_all(&st.db)
            .await?;
    let tun = st.tun();
    Ok(Json(json!({
        "gray_percent": tun.gray_percent,
        "items": rows.into_iter().map(|(v, c, n, note, by, at)| json!({"version": v, "channel": c, "rule_count": n, "note": note, "created_by": by, "created_at": at})).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
struct PublishIn {
    #[serde(default)]
    note: String,
}

async fn publish(
    State(st): State<AppState>,
    a: Admin,
    Json(p): Json<PublishIn>,
) -> AppResult<Json<Value>> {
    a.require_admin()?;
    rulepack::reload(&st).await?;
    let r = rulepack::publish(&st, &a.username, &p.note).await?;
    audit(&st, &a, "发布规则包", &r.stable, &p.note).await;
    Ok(Json(serde_json::to_value(r)?))
}

async fn pack_download(
    State(st): State<AppState>,
    _a: Admin,
    Path((channel, version)): Path<(String, String)>,
) -> AppResult<Response> {
    let s: String =
        sqlx::query_scalar("SELECT signed FROM rulepacks WHERE version = ? AND channel = ?")
            .bind(&version)
            .bind(&channel)
            .fetch_optional(&st.db)
            .await?
            .ok_or_else(|| AppError::not_found("规则包不存在"))?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/json".to_string()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"rulepack-{channel}-{version}.json\""),
            ),
        ],
        s,
    )
        .into_response())
}

// ---------- 设备与用户 ----------

#[derive(Serialize, sqlx::FromRow)]
struct DevRow {
    id: String,
    user_id: Option<i64>,
    email: Option<String>,
    version: String,
    os: String,
    rulepack: String,
    bucket: i64,
    trial_left: i64,
    credits: i64,
    sub_until: Option<i64>,
    banned: i64,
    created_at: i64,
    last_seen: i64,
}

const DEV_SELECT: &str = "SELECT d.id, d.user_id, u.email, d.version, d.os, d.rulepack, d.bucket, d.trial_left, d.credits, d.sub_until, d.banned, d.created_at, d.last_seen FROM devices d LEFT JOIN users u ON u.id = d.user_id";

async fn devices(
    State(st): State<AppState>,
    _a: Admin,
    Query(q): Query<ListQ>,
) -> AppResult<Json<Page<DevRow>>> {
    let (size, off) = q.limit();
    let filter = "WHERE (?1 = '%%' OR d.id LIKE ?1 OR u.email LIKE ?1 OR d.version LIKE ?1) AND (?2 = '' OR (?2 = 'banned' AND d.banned = 1) OR (?2 = 'bound' AND d.user_id IS NOT NULL) OR (?2 = 'subscribed' AND d.sub_until > ?3))";
    let items = sqlx::query_as(&format!(
        "{DEV_SELECT} {filter} ORDER BY d.last_seen DESC LIMIT ?4 OFFSET ?5"
    ))
    .bind(q.like())
    .bind(&q.status)
    .bind(now())
    .bind(size)
    .bind(off)
    .fetch_all(&st.db)
    .await?;
    let total = sqlx::query_scalar(&format!(
        "SELECT COUNT(*) FROM devices d LEFT JOIN users u ON u.id = d.user_id {filter}"
    ))
    .bind(q.like())
    .bind(&q.status)
    .bind(now())
    .fetch_one(&st.db)
    .await?;
    Ok(Json(Page { items, total }))
}

#[derive(Serialize, sqlx::FromRow)]
struct LedgerRow {
    id: i64,
    device_id: Option<String>,
    user_id: Option<i64>,
    kind: String,
    delta: i64,
    reason: String,
    r#ref: String,
    created_at: i64,
}

#[derive(Serialize, sqlx::FromRow)]
struct OrderRow {
    id: String,
    device_id: String,
    user_id: Option<i64>,
    plan_id: String,
    channel: String,
    amount: i64,
    currency: String,
    status: String,
    channel_trade_no: Option<String>,
    created_at: i64,
    paid_at: Option<i64>,
}

const ORDER_SELECT: &str = "SELECT id, device_id, user_id, plan_id, channel, amount, currency, status, channel_trade_no, created_at, paid_at FROM orders";

async fn device_detail(
    State(st): State<AppState>,
    _a: Admin,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    let d: DevRow = sqlx::query_as(&format!("{DEV_SELECT} WHERE d.id = ?"))
        .bind(&id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::not_found("设备不存在"))?;
    // 绑定账号后的扣费、订单、发放记在账号上，一起列出
    let ledger: Vec<LedgerRow> = sqlx::query_as("SELECT id, device_id, user_id, kind, delta, reason, ref, created_at FROM ledger WHERE device_id = ? OR (user_id IS NOT NULL AND user_id = (SELECT user_id FROM devices WHERE id = ?)) ORDER BY id DESC LIMIT 100")
        .bind(&id)
        .bind(&id)
        .fetch_all(&st.db)
        .await?;
    let orders: Vec<OrderRow> = sqlx::query_as(&format!(
        "{ORDER_SELECT} WHERE device_id = ? ORDER BY created_at DESC LIMIT 50"
    ))
    .bind(&id)
    .fetch_all(&st.db)
    .await?;
    let fb: Vec<(String, i64)> = sqlx::query_as(
        "SELECT outcome, COUNT(*) FROM feedback WHERE device_id = ? GROUP BY outcome",
    )
    .bind(&id)
    .fetch_all(&st.db)
    .await?;
    let jobs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE device_id = ?")
        .bind(&id)
        .fetch_one(&st.db)
        .await?;
    let quota = billing::quota(&st, &id).await?;
    Ok(Json(
        json!({"device": d, "quota": quota, "ledger": ledger, "orders": orders, "feedback": fb.into_iter().collect::<std::collections::BTreeMap<_, _>>(), "jobs": jobs}),
    ))
}

#[derive(Deserialize)]
struct Ban {
    banned: bool,
}

async fn device_ban(
    State(st): State<AppState>,
    a: Admin,
    Path(id): Path<String>,
    Json(b): Json<Ban>,
) -> AppResult<Json<Value>> {
    sqlx::query("UPDATE devices SET banned = ? WHERE id = ?")
        .bind(b.banned as i64)
        .bind(&id)
        .execute(&st.db)
        .await?;
    audit(
        &st,
        &a,
        if b.banned {
            "停用设备"
        } else {
            "启用设备"
        },
        &id,
        "",
    )
    .await;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct Grant {
    kind: String,
    amount: i64,
    #[serde(default)]
    note: String,
}

async fn do_grant(st: &AppState, a: &Admin, o: Owner, g: Grant) -> AppResult<Json<Value>> {
    a.require_admin()?;
    if g.amount == 0 || g.amount.abs() > 100_000 {
        return Err(AppError::bad_request("数量无效"));
    }
    if g.kind == "subscription" && g.amount < 0 {
        return Err(AppError::bad_request("订阅只能增加天数"));
    }
    let mut tx = crate::util::write_tx(&st.db).await?;
    billing::grant(
        &mut tx,
        &o,
        &g.kind,
        g.amount,
        "admin",
        &format!("{}:{}", a.username, g.note),
    )
    .await?;
    tx.commit().await?;
    audit(
        st,
        a,
        "调整额度",
        &o.key(),
        &format!("{} {} {}", g.kind, g.amount, g.note),
    )
    .await;
    Ok(Json(json!({"ok": true})))
}

async fn device_grant(
    State(st): State<AppState>,
    a: Admin,
    Path(id): Path<String>,
    Json(g): Json<Grant>,
) -> AppResult<Json<Value>> {
    let user: Option<Option<i64>> = sqlx::query_scalar("SELECT user_id FROM devices WHERE id = ?")
        .bind(&id)
        .fetch_optional(&st.db)
        .await?;
    let user = user.ok_or_else(|| AppError::not_found("设备不存在"))?;
    // 免费体验永远按设备；点数与订阅归绑定的账号
    let o = match (g.kind.as_str(), user) {
        ("trial", _) | (_, None) => Owner::Device(id),
        (_, Some(u)) => Owner::User(u),
    };
    do_grant(&st, &a, o, g).await
}

#[derive(Serialize, sqlx::FromRow)]
struct UserRow {
    id: i64,
    email: String,
    note: String,
    credits: i64,
    sub_until: Option<i64>,
    disabled: i64,
    created_at: i64,
    devices: i64,
}

const USER_SELECT: &str = "SELECT u.id, u.email, u.note, u.credits, u.sub_until, u.disabled, u.created_at, (SELECT COUNT(*) FROM devices d WHERE d.user_id = u.id) AS devices FROM users u";

async fn users(
    State(st): State<AppState>,
    _a: Admin,
    Query(q): Query<ListQ>,
) -> AppResult<Json<Page<UserRow>>> {
    let (size, off) = q.limit();
    let items = sqlx::query_as(&format!("{USER_SELECT} WHERE (?1 = '%%' OR u.email LIKE ?1 OR u.note LIKE ?1) ORDER BY u.id DESC LIMIT ?2 OFFSET ?3"))
        .bind(q.like())
        .bind(size)
        .bind(off)
        .fetch_all(&st.db)
        .await?;
    let total = sqlx::query_scalar(
        "SELECT COUNT(*) FROM users u WHERE (?1 = '%%' OR u.email LIKE ?1 OR u.note LIKE ?1)",
    )
    .bind(q.like())
    .fetch_one(&st.db)
    .await?;
    Ok(Json(Page { items, total }))
}

async fn user_detail(
    State(st): State<AppState>,
    _a: Admin,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let u: UserRow = sqlx::query_as(&format!("{USER_SELECT} WHERE u.id = ?"))
        .bind(id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::not_found("用户不存在"))?;
    let devices: Vec<DevRow> = sqlx::query_as(&format!(
        "{DEV_SELECT} WHERE d.user_id = ? ORDER BY d.last_seen DESC"
    ))
    .bind(id)
    .fetch_all(&st.db)
    .await?;
    let ledger: Vec<LedgerRow> = sqlx::query_as("SELECT id, device_id, user_id, kind, delta, reason, ref, created_at FROM ledger WHERE user_id = ? ORDER BY id DESC LIMIT 100")
        .bind(id)
        .fetch_all(&st.db)
        .await?;
    let orders: Vec<OrderRow> = sqlx::query_as(&format!("{ORDER_SELECT} WHERE user_id = ? OR device_id IN (SELECT id FROM devices WHERE user_id = ?) ORDER BY created_at DESC LIMIT 50"))
        .bind(id)
        .bind(id)
        .fetch_all(&st.db)
        .await?;
    Ok(Json(
        json!({"user": u, "devices": devices, "ledger": ledger, "orders": orders}),
    ))
}

async fn user_grant(
    State(st): State<AppState>,
    a: Admin,
    Path(id): Path<i64>,
    Json(g): Json<Grant>,
) -> AppResult<Json<Value>> {
    if g.kind == "trial" {
        return Err(AppError::bad_request("免费体验次数按设备发放"));
    }
    do_grant(&st, &a, Owner::User(id), g).await
}

#[derive(Deserialize)]
struct Disable {
    disabled: bool,
    #[serde(default)]
    note: Option<String>,
}

async fn user_disable(
    State(st): State<AppState>,
    a: Admin,
    Path(id): Path<i64>,
    Json(d): Json<Disable>,
) -> AppResult<Json<Value>> {
    sqlx::query("UPDATE users SET disabled = ?, note = COALESCE(?, note) WHERE id = ?")
        .bind(d.disabled as i64)
        .bind(&d.note)
        .bind(id)
        .execute(&st.db)
        .await?;
    if d.disabled {
        sqlx::query("DELETE FROM user_sessions WHERE user_id = ?")
            .bind(id)
            .execute(&st.db)
            .await?;
    }
    audit(
        &st,
        &a,
        if d.disabled {
            "停用账号"
        } else {
            "启用账号"
        },
        &id.to_string(),
        "",
    )
    .await;
    Ok(Json(json!({"ok": true})))
}

// ---------- 兑换码、价格、订单 ----------

#[derive(Serialize, sqlx::FromRow)]
struct CodeRow {
    code: String,
    kind: String,
    amount: i64,
    batch: String,
    used_by: Option<String>,
    used_at: Option<i64>,
    expires_at: Option<i64>,
    created_at: i64,
}

async fn codes(
    State(st): State<AppState>,
    _a: Admin,
    Query(q): Query<ListQ>,
) -> AppResult<Json<Page<CodeRow>>> {
    let (size, off) = q.limit();
    let filter = "WHERE (?1 = '%%' OR code LIKE ?1 OR batch LIKE ?1) AND (?2 = '' OR (?2 = 'used' AND used_by IS NOT NULL) OR (?2 = 'unused' AND used_by IS NULL))";
    let items = sqlx::query_as(&format!("SELECT code, kind, amount, batch, used_by, used_at, expires_at, created_at FROM redeem_codes {filter} ORDER BY created_at DESC, code LIMIT ?3 OFFSET ?4"))
        .bind(q.like())
        .bind(&q.status)
        .bind(size)
        .bind(off)
        .fetch_all(&st.db)
        .await?;
    let total = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM redeem_codes {filter}"))
        .bind(q.like())
        .bind(&q.status)
        .fetch_one(&st.db)
        .await?;
    Ok(Json(Page { items, total }))
}

#[derive(Deserialize)]
struct NewCodes {
    kind: String,
    amount: i64,
    count: i64,
    #[serde(default)]
    batch: String,
    #[serde(default)]
    expires_days: Option<i64>,
}

async fn codes_create(
    State(st): State<AppState>,
    a: Admin,
    Json(n): Json<NewCodes>,
) -> AppResult<Json<Value>> {
    a.require_admin()?;
    if !["credits", "subscription"].contains(&n.kind.as_str())
        || !(1..=100_000).contains(&n.amount)
        || !(1..=1000).contains(&n.count)
    {
        return Err(AppError::bad_request("类型、数量（1–1000 个）或面额无效"));
    }
    let t = now();
    let exp = n.expires_days.filter(|d| *d > 0).map(|d| t + d * 86_400);
    let mut out = vec![];
    let mut tx = crate::util::write_tx(&st.db).await?;
    for _ in 0..n.count {
        let c = new_code();
        sqlx::query("INSERT INTO redeem_codes(code, kind, amount, batch, expires_at, created_at) VALUES (?, ?, ?, ?, ?, ?)")
            .bind(&c)
            .bind(&n.kind)
            .bind(n.amount)
            .bind(&n.batch)
            .bind(exp)
            .bind(t)
            .execute(&mut *tx)
            .await?;
        out.push(c);
    }
    tx.commit().await?;
    audit(
        &st,
        &a,
        "生成兑换码",
        &n.batch,
        &format!("{} 个 {} {}", n.count, n.kind, n.amount),
    )
    .await;
    Ok(Json(json!({"codes": out})))
}

async fn plans_all(State(st): State<AppState>, _a: Admin) -> AppResult<Json<Value>> {
    let rows: Vec<(String, String, String, i64, i64, i64, i64, i64)> =
        sqlx::query_as("SELECT id, name_zh, kind, amount, price_cny_fen, price_usd_cents, enabled, sort FROM price_plans ORDER BY sort, id").fetch_all(&st.db).await?;
    Ok(Json(json!({
        "channels": pay::channels(&st),
        "items": rows.into_iter().map(|r| json!({"id": r.0, "name_zh": r.1, "kind": r.2, "amount": r.3, "price_cny_fen": r.4, "price_usd_cents": r.5, "enabled": r.6 != 0, "sort": r.7})).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
struct PlanIn {
    name_zh: String,
    kind: String,
    amount: i64,
    price_cny_fen: i64,
    price_usd_cents: i64,
    enabled: bool,
    #[serde(default)]
    sort: i64,
}

async fn plan_put(
    State(st): State<AppState>,
    a: Admin,
    Path(id): Path<String>,
    Json(p): Json<PlanIn>,
) -> AppResult<Json<Value>> {
    a.require_admin()?;
    if !["credits", "subscription"].contains(&p.kind.as_str())
        || p.amount <= 0
        || p.price_cny_fen <= 0
        || p.price_usd_cents <= 0
        || p.name_zh.trim().is_empty()
    {
        return Err(AppError::bad_request("价格方案字段无效"));
    }
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(AppError::bad_request("ID 只能包含字母、数字和 -"));
    }
    sqlx::query(
        "INSERT INTO price_plans(id, name_zh, kind, amount, price_cny_fen, price_usd_cents, enabled, sort) VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET name_zh = excluded.name_zh, kind = excluded.kind, amount = excluded.amount,
           price_cny_fen = excluded.price_cny_fen, price_usd_cents = excluded.price_usd_cents, enabled = excluded.enabled, sort = excluded.sort",
    )
    .bind(&id)
    .bind(p.name_zh.trim())
    .bind(&p.kind)
    .bind(p.amount)
    .bind(p.price_cny_fen)
    .bind(p.price_usd_cents)
    .bind(p.enabled as i64)
    .bind(p.sort)
    .execute(&st.db)
    .await?;
    audit(
        &st,
        &a,
        "保存价格方案",
        &id,
        &format!("{} ¥{} ${}", p.name_zh, p.price_cny_fen, p.price_usd_cents),
    )
    .await;
    Ok(Json(json!({"ok": true})))
}

async fn orders(
    State(st): State<AppState>,
    _a: Admin,
    Query(q): Query<ListQ>,
) -> AppResult<Json<Page<OrderRow>>> {
    let (size, off) = q.limit();
    let filter = "WHERE (?1 = '%%' OR id LIKE ?1 OR device_id LIKE ?1 OR channel_trade_no LIKE ?1) AND (?2 = '' OR status = ?2)";
    let items = sqlx::query_as(&format!(
        "{ORDER_SELECT} {filter} ORDER BY created_at DESC LIMIT ?3 OFFSET ?4"
    ))
    .bind(q.like())
    .bind(&q.status)
    .bind(size)
    .bind(off)
    .fetch_all(&st.db)
    .await?;
    let total = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM orders {filter}"))
        .bind(q.like())
        .bind(&q.status)
        .fetch_one(&st.db)
        .await?;
    Ok(Json(Page { items, total }))
}

#[derive(Deserialize)]
struct MarkPaid {
    note: String,
}

async fn order_mark_paid(
    State(st): State<AppState>,
    a: Admin,
    Path(id): Path<String>,
    Json(m): Json<MarkPaid>,
) -> AppResult<Json<Value>> {
    a.require_admin()?;
    if m.note.trim().is_empty() {
        return Err(AppError::bad_request("请填写核对依据（如渠道流水号）"));
    }
    let amount: i64 = sqlx::query_scalar("SELECT amount FROM orders WHERE id = ?")
        .bind(&id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::not_found("订单不存在"))?;
    let done = pay::fulfill(&st, &id, amount, &format!("manual:{}", m.note.trim())).await?;
    audit(&st, &a, "手动确认到账", &id, &m.note).await;
    Ok(Json(json!({"ok": true, "granted": done})))
}

async fn jobs_list(
    State(st): State<AppState>,
    _a: Admin,
    Query(q): Query<ListQ>,
) -> AppResult<Json<Value>> {
    let (size, off) = q.limit();
    let rows: Vec<(String, String, String, i64, i64, Option<String>, i64, String, i64, i64, String)> = sqlx::query_as(
        "SELECT id, device_id, status, progress, round, error, charged, provider, created_at, updated_at, items FROM jobs WHERE (?1 = '' OR status = ?1) ORDER BY created_at DESC LIMIT ?2 OFFSET ?3",
    )
    .bind(&q.status)
    .bind(size)
    .bind(off)
    .fetch_all(&st.db)
    .await?;
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE (?1 = '' OR status = ?1)")
        .bind(&q.status)
        .fetch_one(&st.db)
        .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            let n = serde_json::from_str::<Vec<Value>>(&r.10).map(|v| v.len()).unwrap_or(0);
            json!({"id": r.0, "device_id": r.1, "status": r.2, "progress": r.3, "round": r.4, "error": r.5, "charged": r.6, "provider": r.7, "created_at": r.8, "updated_at": r.9, "items": n})
        })
        .collect();
    Ok(Json(json!({"items": items, "total": total})))
}

// ---------- 设置与管理员 ----------

async fn settings(State(st): State<AppState>, _a: Admin) -> AppResult<Json<Value>> {
    let c = &st.config;
    Ok(Json(json!({
        "tunables": st.tun(),
        "defaults": Tunables::default(),
        "deployment": {
            "public_url": c.public_url,
            "ai_provider": st.ai.name(),
            "signing_key": if st.is_dev_key() { "开发密钥（仅供测试，发行前必须配置 MOWIN_SIGNING_KEY）" } else { "正式密钥" },
            "pubkey": st.pubkey_b64(),
            "key_id": c.key_id,
            "wechat": c.wechat.is_some(),
            "alipay": c.alipay.is_some(),
            "stripe": c.stripe.is_some(),
            "notify_urls": {
                "wechat": format!("{}/pay/notify/wechat", c.public_url),
                "alipay": format!("{}/pay/notify/alipay", c.public_url),
                "stripe": format!("{}/pay/notify/stripe", c.public_url),
            }
        }
    })))
}

async fn settings_put(
    State(st): State<AppState>,
    a: Admin,
    Json(t): Json<Tunables>,
) -> AppResult<Json<Value>> {
    a.require_admin()?;
    t.validate().map_err(AppError::bad_request)?;
    // 灰度比例变了：先重新发布（失败则不保存），让新进出灰度的设备拿到对应通道的包
    if st.tun().gray_percent != t.gray_percent {
        rulepack::publish(&st, &a.username, "灰度比例调整").await?;
    }
    t.save(&st.db).await?;
    let old = std::mem::replace(&mut *st.tunables.write().expect("tunables lock"), t.clone());
    audit(
        &st,
        &a,
        "修改运行参数",
        "tunables",
        &format!(
            "{} → {}",
            serde_json::to_string(&old)?,
            serde_json::to_string(&t)?
        ),
    )
    .await;
    Ok(Json(json!({"ok": true})))
}

async fn admins(State(st): State<AppState>, a: Admin) -> AppResult<Json<Value>> {
    a.require_admin()?;
    let rows: Vec<(i64, String, String, i64, i64)> =
        sqlx::query_as("SELECT id, username, role, disabled, created_at FROM admins ORDER BY id")
            .fetch_all(&st.db)
            .await?;
    Ok(Json(
        json!({"items": rows.into_iter().map(|r| json!({"id": r.0, "username": r.1, "role": r.2, "disabled": r.3 != 0, "created_at": r.4})).collect::<Vec<_>>()}),
    ))
}

#[derive(Deserialize)]
struct NewAdmin {
    username: String,
    password: String,
    role: String,
}

async fn admin_create(
    State(st): State<AppState>,
    a: Admin,
    Json(n): Json<NewAdmin>,
) -> AppResult<Json<Value>> {
    a.require_admin()?;
    if !["admin", "reviewer"].contains(&n.role.as_str())
        || n.username.trim().len() < 3
        || n.password.len() < 10
    {
        return Err(AppError::bad_request(
            "用户名至少 3 位、密码至少 10 位，角色为 admin 或 reviewer",
        ));
    }
    create_admin(&st.db, n.username.trim(), &n.password, &n.role)
        .await
        .map_err(|_| AppError::conflict("用户名已存在"))?;
    audit(&st, &a, "新建管理员", &n.username, &n.role).await;
    Ok(Json(json!({"ok": true})))
}

pub async fn create_admin(
    db: &sqlx::SqlitePool,
    user: &str,
    pw: &str,
    role: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO admins(username, password_hash, role, created_at) VALUES (?, ?, ?, ?)",
    )
    .bind(user)
    .bind(hash_password(pw)?)
    .bind(role)
    .bind(now())
    .execute(db)
    .await?;
    Ok(())
}

async fn admin_disable(
    State(st): State<AppState>,
    a: Admin,
    Path(id): Path<i64>,
    Json(d): Json<Disable>,
) -> AppResult<Json<Value>> {
    a.require_admin()?;
    if id == a.id {
        return Err(AppError::bad_request("不能停用自己"));
    }
    sqlx::query("UPDATE admins SET disabled = ? WHERE id = ?")
        .bind(d.disabled as i64)
        .bind(id)
        .execute(&st.db)
        .await?;
    sqlx::query("DELETE FROM admin_sessions WHERE admin_id = ?")
        .bind(id)
        .execute(&st.db)
        .await?;
    audit(
        &st,
        &a,
        if d.disabled {
            "停用管理员"
        } else {
            "启用管理员"
        },
        &id.to_string(),
        "",
    )
    .await;
    Ok(Json(json!({"ok": true})))
}

async fn audit_list(
    State(st): State<AppState>,
    _a: Admin,
    Query(q): Query<ListQ>,
) -> AppResult<Json<Value>> {
    let (size, off) = q.limit();
    let rows: Vec<(i64, String, String, String, String, i64)> =
        sqlx::query_as("SELECT id, admin, action, target, detail, created_at FROM audit_log WHERE (?1 = '%%' OR admin LIKE ?1 OR action LIKE ?1 OR target LIKE ?1) ORDER BY id DESC LIMIT ?2 OFFSET ?3")
            .bind(q.like())
            .bind(size)
            .bind(off)
            .fetch_all(&st.db)
            .await?;
    Ok(Json(
        json!({"items": rows.into_iter().map(|r| json!({"id": r.0, "admin": r.1, "action": r.2, "target": r.3, "detail": r.4, "created_at": r.5})).collect::<Vec<_>>()}),
    ))
}

#[derive(Deserialize)]
struct RunIn {
    #[serde(default)]
    daily: bool,
}

async fn pipeline_run(
    State(st): State<AppState>,
    a: Admin,
    Json(r): Json<RunIn>,
) -> AppResult<Json<Value>> {
    a.require_admin()?;
    let rep = if r.daily {
        pipeline::run_daily(&st).await?
    } else {
        pipeline::run_hourly(&st).await?
    };
    audit(
        &st,
        &a,
        "手动运行流水线",
        if r.daily { "daily" } else { "hourly" },
        "",
    )
    .await;
    Ok(Json(serde_json::to_value(rep)?))
}
