//! 设备令牌与管理员会话。

use crate::billing::DeviceRow;
use crate::error::AppError;
use crate::state::AppState;
use crate::util::{now, sha256_hex};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{header, Method};

fn bearer(parts: &Parts) -> Option<String> {
    parts
        .headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(|s| s.trim().to_string())
}

/// 已认证的设备。
pub struct Device(pub DeviceRow);

impl FromRequestParts<AppState> for Device {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, AppError> {
        let tok = bearer(parts).ok_or_else(AppError::unauthorized)?;
        let d: DeviceRow = sqlx::query_as(
            "SELECT id, user_id, bucket, trial_left, credits, sub_until, banned FROM devices WHERE token_hash = ?",
        )
        .bind(sha256_hex(tok.as_bytes()))
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(AppError::unauthorized)?;
        if d.banned != 0 {
            return Err(AppError::new(
                axum::http::StatusCode::FORBIDDEN,
                "banned",
                "该设备已被停用",
            ));
        }
        let t = now();
        {
            let limit = st.tun().device_rate_per_min;
            let mut rate = st.rate.lock().expect("rate lock");
            let e = rate.entry(d.id.clone()).or_insert((t / 60, 0));
            if e.0 != t / 60 {
                *e = (t / 60, 0);
            }
            e.1 += 1;
            if e.1 > limit {
                return Err(AppError::rate_limited());
            }
            if rate.len() > 100_000 {
                rate.retain(|_, v| v.0 == t / 60);
            }
        }
        sqlx::query("UPDATE devices SET last_seen = ? WHERE id = ? AND last_seen < ?")
            .bind(t)
            .bind(&d.id)
            .bind(t - 60)
            .execute(&st.db)
            .await?;
        Ok(Device(d))
    }
}

/// 可选设备（规则包下载允许匿名，匿名只拿稳定通道）。
pub struct MaybeDevice(pub Option<DeviceRow>);

impl FromRequestParts<AppState> for MaybeDevice {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, AppError> {
        if bearer(parts).is_none() {
            return Ok(MaybeDevice(None));
        }
        Device::from_request_parts(parts, st)
            .await
            .map(|d| MaybeDevice(Some(d.0)))
    }
}

pub const ADMIN_COOKIE: &str = "mowin_admin";
pub const CSRF_HEADER: &str = "x-mowin-admin";

#[derive(Debug, Clone)]
pub struct Admin {
    pub id: i64,
    pub username: String,
    pub role: String,
}

impl Admin {
    pub fn require_admin(&self) -> Result<(), AppError> {
        if self.role == "admin" {
            Ok(())
        } else {
            Err(AppError::forbidden("需要管理员权限"))
        }
    }
}

pub fn cookie_token(parts: &Parts) -> Option<String> {
    let raw = parts.headers.get(header::COOKIE)?.to_str().ok()?;
    raw.split(';').find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        (k == ADMIN_COOKIE).then(|| v.to_string())
    })
}

impl FromRequestParts<AppState> for Admin {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, st: &AppState) -> Result<Self, AppError> {
        // 写操作必须带自定义请求头：浏览器跨站表单无法设置，防 CSRF
        if parts.method != Method::GET && !parts.headers.contains_key(CSRF_HEADER) {
            return Err(AppError::forbidden("缺少管理后台请求头"));
        }
        let tok = cookie_token(parts).ok_or_else(AppError::unauthorized)?;
        let row: Option<(i64, String, String)> = sqlx::query_as(
            "SELECT a.id, a.username, a.role FROM admin_sessions s JOIN admins a ON a.id = s.admin_id
             WHERE s.token_hash = ? AND s.expires_at > ? AND a.disabled = 0",
        )
        .bind(sha256_hex(tok.as_bytes()))
        .bind(now())
        .fetch_optional(&st.db)
        .await?;
        let (id, username, role) = row.ok_or_else(AppError::unauthorized)?;
        Ok(Admin { id, username, role })
    }
}

pub async fn audit(st: &AppState, a: &Admin, action: &str, target: &str, detail: &str) {
    let _ = sqlx::query(
        "INSERT INTO audit_log(admin, action, target, detail, created_at) VALUES (?, ?, ?, ?, ?)",
    )
    .bind(&a.username)
    .bind(action)
    .bind(target)
    .bind(detail)
    .bind(now())
    .execute(&st.db)
    .await;
}
