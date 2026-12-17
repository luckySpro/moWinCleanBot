//! 价格方案、订单与三个支付渠道：微信支付（APIv3 Native 扫码）、支付宝（当面付扫码）、Stripe Checkout。
//! 回调一律验签后幂等入账；客户端只轮询订单状态。

use crate::auth::Device;
use crate::billing::{self, Owner};
use crate::config::{AlipayConfig, StripeConfig, WechatConfig};
use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::util::{now, short_id};
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::Json;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use hmac::{Hmac, Mac};
use mowin_proto::api::{CreateOrder, OrderCreated, OrderStatus, PricePlan};
use rsa::pkcs1::{DecodeRsaPrivateKey, DecodeRsaPublicKey};
use rsa::pkcs8::{DecodePrivateKey, DecodePublicKey};
use rsa::signature::{SignatureEncoding, Signer, Verifier};
use rsa::{RsaPrivateKey, RsaPublicKey};
use serde_json::{json, Value};
use sha2::Sha256;
use std::collections::BTreeMap;

const ORDER_TTL: i64 = 30 * 60;

pub fn default_plans() -> Vec<PricePlan> {
    let p = |id: &str, name: &str, kind: &str, amount: u32, cny: u32, usd: u32| PricePlan {
        id: id.into(),
        name_zh: name.into(),
        kind: kind.into(),
        amount,
        price_cny_fen: cny,
        price_usd_cents: usd,
    };
    vec![
        p("credits-10", "AI 深度分析 10 次", "credits", 10, 1500, 299),
        p("credits-50", "AI 深度分析 50 次", "credits", 50, 5900, 999),
        p(
            "sub-month",
            "月度订阅（AI 不限次）",
            "subscription",
            30,
            1990,
            399,
        ),
        p(
            "sub-year",
            "年度订阅（AI 不限次）",
            "subscription",
            365,
            16800,
            2999,
        ),
    ]
}

pub async fn seed(db: &sqlx::SqlitePool) -> anyhow::Result<()> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM price_plans")
        .fetch_one(db)
        .await?;
    if n == 0 {
        for (i, p) in default_plans().into_iter().enumerate() {
            sqlx::query("INSERT INTO price_plans(id, name_zh, kind, amount, price_cny_fen, price_usd_cents, enabled, sort) VALUES (?, ?, ?, ?, ?, ?, 1, ?)")
                .bind(&p.id)
                .bind(&p.name_zh)
                .bind(&p.kind)
                .bind(p.amount as i64)
                .bind(p.price_cny_fen as i64)
                .bind(p.price_usd_cents as i64)
                .bind(i as i64)
                .execute(db)
                .await?;
        }
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct PlanRow {
    id: String,
    name_zh: String,
    kind: String,
    amount: i64,
    price_cny_fen: i64,
    price_usd_cents: i64,
}

impl PlanRow {
    fn plan(&self) -> PricePlan {
        PricePlan {
            id: self.id.clone(),
            name_zh: self.name_zh.clone(),
            kind: self.kind.clone(),
            amount: self.amount as u32,
            price_cny_fen: self.price_cny_fen as u32,
            price_usd_cents: self.price_usd_cents as u32,
        }
    }
}

pub async fn plans(st: &AppState) -> AppResult<Vec<PricePlan>> {
    let rows: Vec<PlanRow> = sqlx::query_as("SELECT id, name_zh, kind, amount, price_cny_fen, price_usd_cents FROM price_plans WHERE enabled = 1 ORDER BY sort, id")
        .fetch_all(&st.db)
        .await?;
    Ok(rows.iter().map(PlanRow::plan).collect())
}

/// 已配置的渠道。
pub fn channels(st: &AppState) -> Vec<&'static str> {
    let mut v = vec![];
    if st.config.wechat.is_some() {
        v.push("wechat");
    }
    if st.config.alipay.is_some() {
        v.push("alipay");
    }
    if st.config.stripe.is_some() {
        v.push("stripe");
    }
    v
}

pub async fn create_order(
    State(st): State<AppState>,
    Device(d): Device,
    Json(o): Json<CreateOrder>,
) -> AppResult<Json<OrderCreated>> {
    let plan: PlanRow = sqlx::query_as("SELECT id, name_zh, kind, amount, price_cny_fen, price_usd_cents FROM price_plans WHERE id = ? AND enabled = 1")
        .bind(&o.plan_id)
        .fetch_optional(&st.db)
        .await?
        .ok_or_else(|| AppError::not_found("价格方案不存在"))?;
    let id = short_id("MO");
    let t = now();
    let exp = t + ORDER_TTL;
    let (amount, currency, pay_url, trade_no) = match o.channel.as_str() {
        "wechat" => {
            let c = st
                .config
                .wechat
                .as_ref()
                .ok_or_else(|| AppError::bad_request("微信支付未开通"))?;
            let url = wechat_native(&st, c, &id, &plan.name_zh, plan.price_cny_fen, exp).await?;
            (plan.price_cny_fen, "CNY", url, None)
        }
        "alipay" => {
            let c = st
                .config
                .alipay
                .as_ref()
                .ok_or_else(|| AppError::bad_request("支付宝未开通"))?;
            let url = alipay_precreate(&st, c, &id, &plan.name_zh, plan.price_cny_fen).await?;
            (plan.price_cny_fen, "CNY", url, None)
        }
        "stripe" => {
            let c = st
                .config
                .stripe
                .as_ref()
                .ok_or_else(|| AppError::bad_request("Stripe 未开通"))?;
            let (url, sid) =
                stripe_checkout(&st, c, &id, &plan.name_zh, plan.price_usd_cents, exp).await?;
            (plan.price_usd_cents, "USD", url, Some(sid))
        }
        _ => return Err(AppError::bad_request("未知的支付渠道")),
    };
    sqlx::query("INSERT INTO orders(id, device_id, user_id, plan_id, plan_kind, plan_qty, channel, amount, currency, status, pay_url, channel_trade_no, created_at, expires_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'pending', ?, ?, ?, ?)")
        .bind(&id)
        .bind(&d.id)
        .bind(d.user_id)
        .bind(&plan.id)
        .bind(&plan.kind)
        .bind(plan.amount)
        .bind(&o.channel)
        .bind(amount)
        .bind(currency)
        .bind(&pay_url)
        .bind(trade_no)
        .bind(t)
        .bind(exp)
        .execute(&st.db)
        .await?;
    Ok(Json(OrderCreated {
        order_id: id,
        pay_url,
        expires_at: exp as u64,
    }))
}

pub async fn order_status(
    State(st): State<AppState>,
    Device(d): Device,
    Path(id): Path<String>,
) -> AppResult<Json<OrderStatus>> {
    let row: (String, String, i64) =
        sqlx::query_as("SELECT device_id, status, expires_at FROM orders WHERE id = ?")
            .bind(&id)
            .fetch_optional(&st.db)
            .await?
            .filter(|r: &(String, String, i64)| r.0 == d.id)
            .ok_or_else(|| AppError::not_found("订单不存在"))?;
    // 过期后仍给回调一个宽限：只是展示为 expired，回调到达照常入账
    let status = if row.1 == "pending" && row.2 < now() {
        "expired".to_string()
    } else {
        row.1
    };
    Ok(Json(OrderStatus {
        order_id: id,
        status,
    }))
}

/// 入账（幂等）：只有 pending/expired → paid 的那一次会发放额度；金额必须一致。
pub async fn fulfill(
    st: &AppState,
    order_id: &str,
    paid_amount: i64,
    trade_no: &str,
) -> AppResult<bool> {
    let mut tx = crate::util::write_tx(&st.db).await?;
    // 发放内容与归属都以下单时的快照为准：下单后改价格方案、绑定/解绑账号都不影响这笔订单
    let row: Option<(String, Option<i64>, String, i64, i64, String)> = sqlx::query_as(
        "SELECT device_id, user_id, plan_kind, plan_qty, amount, status FROM orders WHERE id = ?",
    )
    .bind(order_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((device_id, user_id, kind, qty, amount, status)) = row else {
        return Err(AppError::not_found("订单不存在"));
    };
    if status == "paid" {
        return Ok(false);
    }
    if amount != paid_amount {
        tracing::error!("订单 {order_id} 金额不符：应付 {amount}，实付 {paid_amount}");
        return Err(AppError::bad_request("金额不符"));
    }
    let n = sqlx::query("UPDATE orders SET status = 'paid', paid_at = ?, channel_trade_no = ? WHERE id = ? AND status != 'paid'")
        .bind(now())
        .bind(trade_no)
        .bind(order_id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if n == 0 {
        return Ok(false);
    }
    // 下单时绑定的账号已被停用：发给付款的设备本身
    let user_id = match user_id {
        Some(u) => {
            sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE id = ? AND disabled = 0")
                .bind(u)
                .fetch_optional(&mut *tx)
                .await?
        }
        None => None,
    };
    let owner = match user_id {
        Some(u) => Owner::User(u),
        None => Owner::Device(device_id),
    };
    billing::grant(&mut tx, &owner, &kind, qty, "order", order_id).await?;
    tx.commit().await?;
    Ok(true)
}

// ---------- RSA 工具 ----------

fn wrap_pem(raw: &str, label: &str) -> String {
    let body: String = raw.split_whitespace().collect();
    let lines: Vec<String> = body
        .as_bytes()
        .chunks(64)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect();
    format!(
        "-----BEGIN {label}-----\n{}\n-----END {label}-----\n",
        lines.join("\n")
    )
}

pub fn rsa_private(pem: &str) -> anyhow::Result<RsaPrivateKey> {
    if pem.contains("BEGIN RSA PRIVATE KEY") {
        return Ok(RsaPrivateKey::from_pkcs1_pem(pem)?);
    }
    if pem.contains("BEGIN PRIVATE KEY") {
        return Ok(RsaPrivateKey::from_pkcs8_pem(pem)?);
    }
    RsaPrivateKey::from_pkcs8_pem(&wrap_pem(pem, "PRIVATE KEY"))
        .or_else(|_| RsaPrivateKey::from_pkcs1_pem(&wrap_pem(pem, "RSA PRIVATE KEY")))
        .map_err(|e| anyhow::anyhow!("无法解析 RSA 私钥：{e}"))
}

pub fn rsa_public(pem: &str) -> anyhow::Result<RsaPublicKey> {
    if pem.contains("BEGIN RSA PUBLIC KEY") {
        return Ok(RsaPublicKey::from_pkcs1_pem(pem)?);
    }
    if pem.contains("BEGIN PUBLIC KEY") {
        return Ok(RsaPublicKey::from_public_key_pem(pem)?);
    }
    RsaPublicKey::from_public_key_pem(&wrap_pem(pem, "PUBLIC KEY"))
        .map_err(|e| anyhow::anyhow!("无法解析 RSA 公钥：{e}"))
}

pub fn rsa_sign(key: &RsaPrivateKey, msg: &[u8]) -> String {
    let sk = rsa::pkcs1v15::SigningKey::<Sha256>::new(key.clone());
    B64.encode(sk.sign(msg).to_bytes())
}

pub fn rsa_verify(key: &RsaPublicKey, msg: &[u8], sig_b64: &str) -> bool {
    let Ok(raw) = B64.decode(sig_b64.trim()) else {
        return false;
    };
    let Ok(sig) = rsa::pkcs1v15::Signature::try_from(raw.as_slice()) else {
        return false;
    };
    rsa::pkcs1v15::VerifyingKey::<Sha256>::new(key.clone())
        .verify(msg, &sig)
        .is_ok()
}

// ---------- 微信支付 APIv3 ----------

const WECHAT_API: &str = "https://api.mch.weixin.qq.com";

fn wechat_auth(c: &WechatConfig, method: &str, path: &str, body: &str) -> anyhow::Result<String> {
    let ts = now();
    let nonce = crate::util::token()[..32].to_string();
    let msg = format!("{method}\n{path}\n{ts}\n{nonce}\n{body}\n");
    let sig = rsa_sign(&rsa_private(&c.private_key_pem)?, msg.as_bytes());
    Ok(format!(
        "WECHATPAY2-SHA256-RSA2048 mchid=\"{}\",nonce_str=\"{nonce}\",signature=\"{sig}\",timestamp=\"{ts}\",serial_no=\"{}\"",
        c.mchid, c.serial_no
    ))
}

async fn wechat_native(
    st: &AppState,
    c: &WechatConfig,
    id: &str,
    desc: &str,
    fen: i64,
    exp: i64,
) -> AppResult<String> {
    let path = "/v3/pay/transactions/native";
    let expire = time::OffsetDateTime::from_unix_timestamp(exp)
        .map_err(AppError::internal)?
        .to_offset(time::macros::offset!(+8))
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(AppError::internal)?;
    let body = json!({
        "appid": c.appid,
        "mchid": c.mchid,
        "description": format!("墨小净 {desc}"),
        "out_trade_no": id,
        "time_expire": expire,
        "notify_url": format!("{}/pay/notify/wechat", st.config.public_url.trim_end_matches('/')),
        "amount": {"total": fen, "currency": "CNY"}
    })
    .to_string();
    let auth = wechat_auth(c, "POST", path, &body)?;
    let res = st
        .http
        .post(format!("{WECHAT_API}{path}"))
        .header("Authorization", auth)
        .header("Accept", "application/json")
        .header("Content-Type", "application/json")
        .body(body)
        .send()
        .await
        .map_err(AppError::internal)?;
    let status = res.status();
    let v: Value = res.json().await.map_err(AppError::internal)?;
    v["code_url"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| AppError::internal(format!("微信下单失败 {status}: {v}")))
}

/// 解密回调资源（AEAD_AES_256_GCM）。
pub fn wechat_decrypt(
    api_v3_key: &str,
    nonce: &str,
    aad: &str,
    ciphertext_b64: &str,
) -> anyhow::Result<Vec<u8>> {
    use aes_gcm::aead::{Aead, KeyInit, Payload};
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(api_v3_key.as_bytes())
        .map_err(|_| anyhow::anyhow!("APIv3 密钥必须是 32 字节"))?;
    let ct = B64.decode(ciphertext_b64)?;
    if nonce.len() != 12 {
        anyhow::bail!("nonce 长度不是 12");
    }
    cipher
        .decrypt(
            aes_gcm::Nonce::from_slice(nonce.as_bytes()),
            Payload {
                msg: &ct,
                aad: aad.as_bytes(),
            },
        )
        .map_err(|_| anyhow::anyhow!("解密失败"))
}

pub async fn notify_wechat(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    let fail = |m: &str| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"code": "FAIL", "message": m})),
        )
    };
    let Some(c) = st.config.wechat.clone() else {
        return fail("未开通");
    };
    let h = |k: &str| {
        headers
            .get(k)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string()
    };
    let (ts, nonce, sig) = (
        h("wechatpay-timestamp"),
        h("wechatpay-nonce"),
        h("wechatpay-signature"),
    );
    if (now() - ts.parse::<i64>().unwrap_or(0)).abs() > 300 {
        return fail("时间戳过期");
    }
    let msg = [ts.as_bytes(), b"\n", nonce.as_bytes(), b"\n", &body, b"\n"].concat();
    let ok = rsa_public(&c.platform_public_key_pem)
        .map(|k| rsa_verify(&k, &msg, &sig))
        .unwrap_or(false);
    if !ok {
        tracing::warn!("微信回调验签失败");
        return fail("验签失败");
    }
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    let r = &v["resource"];
    let plain = match wechat_decrypt(
        &c.api_v3_key,
        r["nonce"].as_str().unwrap_or(""),
        r["associated_data"].as_str().unwrap_or(""),
        r["ciphertext"].as_str().unwrap_or(""),
    ) {
        Ok(p) => p,
        Err(e) => return fail(&e.to_string()),
    };
    let tx: Value = serde_json::from_slice(&plain).unwrap_or_default();
    if tx["trade_state"] == "SUCCESS" && tx["mchid"] == c.mchid.as_str() {
        let id = tx["out_trade_no"].as_str().unwrap_or("");
        let total = tx["amount"]["total"].as_i64().unwrap_or(-1);
        if let Err(e) = fulfill(&st, id, total, tx["transaction_id"].as_str().unwrap_or("")).await {
            return fail(&e.message);
        }
    }
    (
        StatusCode::OK,
        Json(json!({"code": "SUCCESS", "message": "成功"})),
    )
}

// ---------- 支付宝 ----------

fn alipay_sign_content(params: &BTreeMap<String, String>) -> String {
    params
        .iter()
        .filter(|(k, v)| k.as_str() != "sign" && k.as_str() != "sign_type" && !v.is_empty())
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

fn yuan(fen: i64) -> String {
    format!("{}.{:02}", fen / 100, fen % 100)
}

async fn alipay_precreate(
    st: &AppState,
    c: &AlipayConfig,
    id: &str,
    subject: &str,
    fen: i64,
) -> AppResult<String> {
    let ts = time::OffsetDateTime::now_utc()
        .to_offset(time::macros::offset!(+8))
        .format(time::macros::format_description!(
            "[year]-[month]-[day] [hour]:[minute]:[second]"
        ))
        .map_err(AppError::internal)?;
    let mut p = BTreeMap::new();
    p.insert("app_id".to_string(), c.app_id.clone());
    p.insert("method".into(), "alipay.trade.precreate".into());
    p.insert("format".into(), "JSON".into());
    p.insert("charset".into(), "utf-8".into());
    p.insert("sign_type".into(), "RSA2".into());
    p.insert("timestamp".into(), ts);
    p.insert("version".into(), "1.0".into());
    p.insert(
        "notify_url".into(),
        format!(
            "{}/pay/notify/alipay",
            st.config.public_url.trim_end_matches('/')
        ),
    );
    p.insert(
        "biz_content".into(),
        json!({"out_trade_no": id, "total_amount": yuan(fen), "subject": format!("墨小净 {subject}"), "timeout_express": "30m"}).to_string(),
    );
    let key = rsa_private(&c.private_key_pem).map_err(AppError::internal)?;
    let sig = rsa_sign(&key, alipay_sign_content(&p).as_bytes());
    p.insert("sign".into(), sig);
    let res = st
        .http
        .post(&c.gateway)
        .form(&p)
        .send()
        .await
        .map_err(AppError::internal)?;
    let v: Value = res.json().await.map_err(AppError::internal)?;
    let r = &v["alipay_trade_precreate_response"];
    r["qr_code"].as_str().map(str::to_string).ok_or_else(|| {
        AppError::internal(format!("支付宝下单失败：{} {}", r["code"], r["sub_msg"]))
    })
}

pub fn alipay_verify(c: &AlipayConfig, params: &BTreeMap<String, String>) -> bool {
    let Some(sig) = params.get("sign") else {
        return false;
    };
    rsa_public(&c.alipay_public_key_pem)
        .map(|k| rsa_verify(&k, alipay_sign_content(params).as_bytes(), sig))
        .unwrap_or(false)
}

pub async fn notify_alipay(State(st): State<AppState>, body: Bytes) -> impl IntoResponse {
    let Some(c) = st.config.alipay.clone() else {
        return "fail";
    };
    let params: BTreeMap<String, String> = url_decode_form(&body);
    if !alipay_verify(&c, &params) || params.get("app_id") != Some(&c.app_id) {
        tracing::warn!("支付宝回调验签失败");
        return "fail";
    }
    let status = params.get("trade_status").map(String::as_str).unwrap_or("");
    if status == "TRADE_SUCCESS" || status == "TRADE_FINISHED" {
        let id = params.get("out_trade_no").cloned().unwrap_or_default();
        let total = parse_yuan(params.get("total_amount").map(String::as_str).unwrap_or(""));
        if fulfill(
            &st,
            &id,
            total,
            params.get("trade_no").map(String::as_str).unwrap_or(""),
        )
        .await
        .is_err()
        {
            return "fail";
        }
    }
    "success"
}

fn parse_yuan(s: &str) -> i64 {
    let (a, b) = s.split_once('.').unwrap_or((s, "0"));
    let b = format!("{b:0<2}");
    a.parse::<i64>().unwrap_or(-1) * 100 + b[..2].parse::<i64>().unwrap_or(0)
}

fn url_decode_form(body: &[u8]) -> BTreeMap<String, String> {
    String::from_utf8_lossy(body)
        .split('&')
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            let d = |s: &str| {
                urlencoding::decode(&s.replace('+', " "))
                    .map(|c| c.into_owned())
                    .ok()
            };
            Some((d(k)?, d(v)?))
        })
        .collect()
}

// ---------- Stripe ----------

async fn stripe_checkout(
    st: &AppState,
    c: &StripeConfig,
    id: &str,
    name: &str,
    cents: i64,
    exp: i64,
) -> AppResult<(String, String)> {
    let base = st.config.public_url.trim_end_matches('/');
    let form = [
        ("mode", "payment".to_string()),
        ("client_reference_id", id.to_string()),
        ("metadata[order_id]", id.to_string()),
        ("line_items[0][quantity]", "1".into()),
        ("line_items[0][price_data][currency]", "usd".into()),
        ("line_items[0][price_data][unit_amount]", cents.to_string()),
        (
            "line_items[0][price_data][product_data][name]",
            format!("moCleanBot {name}"),
        ),
        ("success_url", format!("{base}/pay/done?order={id}")),
        ("cancel_url", format!("{base}/pay/done?order={id}&cancel=1")),
        ("expires_at", exp.max(now() + 1800).to_string()),
    ];
    let res = st
        .http
        .post("https://api.stripe.com/v1/checkout/sessions")
        .basic_auth(&c.secret_key, Some(""))
        .form(&form)
        .send()
        .await
        .map_err(AppError::internal)?;
    let v: Value = res.json().await.map_err(AppError::internal)?;
    match (v["url"].as_str(), v["id"].as_str()) {
        (Some(u), Some(s)) => Ok((u.into(), s.into())),
        _ => Err(AppError::internal(format!(
            "Stripe 下单失败：{}",
            v["error"]["message"]
        ))),
    }
}

/// 校验 `Stripe-Signature: t=…,v1=…`。
pub fn stripe_verify(secret: &str, header: &str, body: &[u8], now_ts: i64) -> bool {
    let mut t = None;
    let mut sigs = vec![];
    for part in header.split(',') {
        match part.split_once('=') {
            Some(("t", v)) => t = v.parse::<i64>().ok(),
            Some(("v1", v)) => sigs.push(v.to_string()),
            _ => {}
        }
    }
    let Some(t) = t else { return false };
    if (now_ts - t).abs() > 300 {
        return false;
    }
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(format!("{t}.").as_bytes());
    mac.update(body);
    let expect = mac.finalize().into_bytes();
    sigs.iter().any(|s| {
        hex::decode(s).is_ok_and(|raw| {
            let mut m = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("hmac");
            m.update(format!("{t}.").as_bytes());
            m.update(body);
            raw.len() == expect.len() && m.verify_slice(&raw).is_ok()
        })
    })
}

pub async fn notify_stripe(
    State(st): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    let Some(c) = st.config.stripe.clone() else {
        return StatusCode::NOT_FOUND;
    };
    let sig = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !stripe_verify(&c.webhook_secret, sig, &body, now()) {
        tracing::warn!("Stripe 回调验签失败");
        return StatusCode::BAD_REQUEST;
    }
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    if v["type"] == "checkout.session.completed"
        || v["type"] == "checkout.session.async_payment_succeeded"
    {
        let o = &v["data"]["object"];
        if o["payment_status"] == "paid" {
            let id = o["client_reference_id"].as_str().unwrap_or("");
            let total = o["amount_total"].as_i64().unwrap_or(-1);
            if fulfill(&st, id, total, o["id"].as_str().unwrap_or(""))
                .await
                .is_err()
            {
                return StatusCode::BAD_REQUEST;
            }
        }
    }
    StatusCode::OK
}

pub async fn pay_done() -> axum::response::Html<&'static str> {
    axum::response::Html("<!doctype html><meta charset=utf-8><title>墨小净</title><body style=\"font-family:sans-serif;text-align:center;padding:4em\"><h2>支付已提交</h2><p>回到墨小净即可看到额度更新。</p></body>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stripe_signature() {
        let body = br#"{"type":"x"}"#;
        let mut m = Hmac::<Sha256>::new_from_slice(b"whsec_test").unwrap();
        m.update(b"1000.");
        m.update(body);
        let sig = hex::encode(m.finalize().into_bytes());
        assert!(stripe_verify(
            "whsec_test",
            &format!("t=1000,v1={sig}"),
            body,
            1100
        ));
        assert!(
            !stripe_verify("whsec_test", &format!("t=1000,v1={sig}"), body, 2000),
            "超时"
        );
        assert!(!stripe_verify(
            "whsec_other",
            &format!("t=1000,v1={sig}"),
            body,
            1100
        ));
        assert!(!stripe_verify(
            "whsec_test",
            &format!("t=1000,v1={sig}"),
            b"{}",
            1100
        ));
    }

    #[test]
    fn rsa_roundtrip_and_alipay_content() {
        let key = RsaPrivateKey::new(&mut rand::rngs::OsRng, 1024).unwrap();
        let pubk = RsaPublicKey::from(&key);
        let s = rsa_sign(&key, b"a=1&b=2");
        assert!(rsa_verify(&pubk, b"a=1&b=2", &s));
        assert!(!rsa_verify(&pubk, b"a=1&b=3", &s));
        let mut p = BTreeMap::new();
        p.insert("b".to_string(), "2".to_string());
        p.insert("a".to_string(), "1".to_string());
        p.insert("sign".to_string(), "x".to_string());
        p.insert("empty".to_string(), String::new());
        assert_eq!(alipay_sign_content(&p), "a=1&b=2");
        assert_eq!(parse_yuan("19.9"), 1990);
        assert_eq!(parse_yuan("168.00"), 16800);
        assert_eq!(yuan(1990), "19.90");
    }

    #[test]
    fn wechat_aead() {
        use aes_gcm::aead::{Aead, KeyInit, Payload};
        let key = "0123456789abcdef0123456789abcdef";
        let c = aes_gcm::Aes256Gcm::new_from_slice(key.as_bytes()).unwrap();
        let ct = c
            .encrypt(
                aes_gcm::Nonce::from_slice(b"abcdefghijkl"),
                Payload {
                    msg: b"{\"ok\":1}",
                    aad: b"transaction",
                },
            )
            .unwrap();
        let pt = wechat_decrypt(key, "abcdefghijkl", "transaction", &B64.encode(ct)).unwrap();
        assert_eq!(pt, b"{\"ok\":1}");
    }
}
