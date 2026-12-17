//! 额度与计费（PLAN §5.2.7、§6）：lookup 永远免费；analyze 按指纹计次，同一指纹 30 天内复查免费；
//! 订阅不限次（每日公平使用上限）；先用免费体验，再扣点数。

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::util::{day, now};
use mowin_proto::api::QuotaStatus;
use sqlx::{Sqlite, Transaction};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct DeviceRow {
    pub id: String,
    pub user_id: Option<i64>,
    pub bucket: i64,
    pub trial_left: i64,
    pub credits: i64,
    pub sub_until: Option<i64>,
    pub banned: i64,
}

/// 读取设备的统一查询：绑定的账号被停用时视同未绑定，只能用设备自己的额度。
pub const DEVICE_SELECT: &str = "SELECT d.id, CASE WHEN u.disabled = 0 THEN d.user_id END AS user_id, d.bucket, d.trial_left, d.credits, d.sub_until, d.banned
     FROM devices d LEFT JOIN users u ON u.id = d.user_id";

/// 计费主体：绑定了账号的设备用账号的点数和订阅，免费体验始终按设备。
#[derive(Debug, Clone, PartialEq)]
pub enum Owner {
    User(i64),
    Device(String),
}

impl Owner {
    pub fn of(d: &DeviceRow) -> Self {
        match d.user_id {
            Some(u) => Owner::User(u),
            None => Owner::Device(d.id.clone()),
        }
    }
    pub fn key(&self) -> String {
        match self {
            Owner::User(u) => format!("u:{u}"),
            Owner::Device(d) => format!("d:{d}"),
        }
    }
}

async fn wallet(tx: &mut Transaction<'_, Sqlite>, o: &Owner) -> AppResult<(i64, Option<i64>)> {
    Ok(match o {
        Owner::User(u) => {
            sqlx::query_as("SELECT credits, sub_until FROM users WHERE id = ?")
                .bind(u)
                .fetch_one(&mut **tx)
                .await?
        }
        Owner::Device(d) => {
            sqlx::query_as("SELECT credits, sub_until FROM devices WHERE id = ?")
                .bind(d)
                .fetch_one(&mut **tx)
                .await?
        }
    })
}

pub async fn quota(st: &AppState, device_id: &str) -> AppResult<QuotaStatus> {
    let d: DeviceRow = sqlx::query_as(&format!("{DEVICE_SELECT} WHERE d.id = ?"))
        .bind(device_id)
        .fetch_one(&st.db)
        .await?;
    let o = Owner::of(&d);
    let mut tx = st.db.begin().await?;
    let (credits, sub) = wallet(&mut tx, &o).await?;
    let used: Option<i64> =
        sqlx::query_scalar("SELECT used FROM fair_use WHERE owner = ? AND day = ?")
            .bind(o.key())
            .bind(day(now()))
            .fetch_optional(&mut *tx)
            .await?;
    tx.commit().await?;
    Ok(QuotaStatus {
        trial_left: d.trial_left.max(0) as u32,
        credits: credits.max(0) as u32,
        subscription_until: sub.map(|s| s as u64),
        fair_use_today: used.unwrap_or(0) as u32,
        fair_use_limit: st.tun().fair_use_daily as u32,
    })
}

async fn ledger(
    tx: &mut Transaction<'_, Sqlite>,
    device: Option<&str>,
    user: Option<i64>,
    kind: &str,
    delta: i64,
    reason: &str,
    r#ref: &str,
) -> AppResult<()> {
    sqlx::query("INSERT INTO ledger(device_id, user_id, kind, delta, reason, ref, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
        .bind(device)
        .bind(user)
        .bind(kind)
        .bind(delta)
        .bind(reason)
        .bind(r#ref)
        .bind(now())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

fn owner_ids(o: &Owner) -> (Option<&str>, Option<i64>) {
    match o {
        Owner::User(u) => (None, Some(*u)),
        Owner::Device(d) => (Some(d.as_str()), None),
    }
}

/// 为一批指纹扣费，返回实际扣除的次数。额度不足时整批不扣、返回 402。
pub async fn charge(
    st: &AppState,
    d: &DeviceRow,
    fingerprints: &[String],
    job: &str,
) -> AppResult<u32> {
    let t = now();
    let tun = st.tun();
    let o = Owner::of(d);
    let mut fps: Vec<&String> = fingerprints.iter().collect();
    fps.sort();
    fps.dedup();
    let mut tx = crate::util::write_tx(&st.db).await?;
    let mut need = vec![];
    for fp in fps {
        let last: Option<i64> = sqlx::query_scalar(
            "SELECT charged_at FROM charges WHERE owner = ? AND fingerprint = ?",
        )
        .bind(o.key())
        .bind(fp)
        .fetch_optional(&mut *tx)
        .await?;
        if last.is_some_and(|l| t - l < tun.free_recheck_days * 86_400) {
            continue;
        }
        need.push(fp.clone());
    }
    if need.is_empty() {
        tx.commit().await?;
        return Ok(0);
    }
    let n = need.len() as i64;
    let (credits, sub) = wallet(&mut tx, &o).await?;
    let trial: i64 = sqlx::query_scalar("SELECT trial_left FROM devices WHERE id = ?")
        .bind(&d.id)
        .fetch_one(&mut *tx)
        .await?;
    let (dev, user) = owner_ids(&o);
    if sub.is_some_and(|s| s > t) {
        let used: i64 = sqlx::query_scalar(
            "SELECT COALESCE((SELECT used FROM fair_use WHERE owner = ? AND day = ?), 0)",
        )
        .bind(o.key())
        .bind(day(t))
        .fetch_one(&mut *tx)
        .await?;
        if used + n > tun.fair_use_daily {
            return Err(AppError::new(
                axum::http::StatusCode::PAYMENT_REQUIRED,
                "quota_exhausted",
                "今日订阅的公平使用次数已用完，明天恢复",
            ));
        }
        sqlx::query("INSERT INTO fair_use(owner, day, used) VALUES (?, ?, ?) ON CONFLICT(owner, day) DO UPDATE SET used = used + excluded.used")
            .bind(o.key())
            .bind(day(t))
            .bind(n)
            .execute(&mut *tx)
            .await?;
        ledger(&mut tx, dev, user, "subscription", 0, "analyze", job).await?;
    } else {
        if trial + credits < n {
            return Err(AppError::quota());
        }
        let from_trial = trial.min(n);
        let from_credits = n - from_trial;
        if from_trial > 0 {
            sqlx::query("UPDATE devices SET trial_left = trial_left - ? WHERE id = ?")
                .bind(from_trial)
                .bind(&d.id)
                .execute(&mut *tx)
                .await?;
            ledger(
                &mut tx,
                Some(&d.id),
                None,
                "trial",
                -from_trial,
                "analyze",
                job,
            )
            .await?;
        }
        if from_credits > 0 {
            match &o {
                Owner::User(u) => {
                    sqlx::query("UPDATE users SET credits = credits - ? WHERE id = ?")
                        .bind(from_credits)
                        .bind(u)
                        .execute(&mut *tx)
                        .await?
                }
                Owner::Device(x) => {
                    sqlx::query("UPDATE devices SET credits = credits - ? WHERE id = ?")
                        .bind(from_credits)
                        .bind(x)
                        .execute(&mut *tx)
                        .await?
                }
            };
            ledger(&mut tx, dev, user, "credits", -from_credits, "analyze", job).await?;
        }
    }
    for fp in &need {
        sqlx::query("INSERT INTO charges(owner, fingerprint, charged_at, job) VALUES (?, ?, ?, ?) ON CONFLICT DO UPDATE SET charged_at = excluded.charged_at, job = excluded.job")
            .bind(o.key())
            .bind(fp)
            .bind(t)
            .bind(job)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(n as u32)
}

/// 退费：只退本任务实际扣过费的指纹（`only` 为 None 时退本任务全部，否则只退其中这些指纹），
/// 按次数退回：先退点数、再退试用次数；订阅扣的是当日公平使用次数，同样减回。
pub async fn refund(st: &AppState, job: &str, only: Option<&[String]>) -> AppResult<u32> {
    let mut tx = crate::util::write_tx(&st.db).await?;
    // 按扣费时记下的主体退：之后绑定、解绑或账号停用都不影响
    let mut rows: Vec<(String, String)> =
        sqlx::query_as("SELECT owner, fingerprint FROM charges WHERE job = ?")
            .bind(job)
            .fetch_all(&mut *tx)
            .await?;
    if let Some(only) = only {
        rows.retain(|(_, f)| only.contains(f));
    }
    let mut k = rows.len() as i64;
    if k == 0 {
        tx.commit().await?;
        return Ok(0);
    }
    let owner_key = rows[0].0.clone();
    for (owner, fp) in &rows {
        sqlx::query("DELETE FROM charges WHERE owner = ? AND fingerprint = ? AND job = ?")
            .bind(owner)
            .bind(fp)
            .bind(job)
            .execute(&mut *tx)
            .await?;
    }
    let refunded = k as u32;
    // 本任务各类扣费的剩余可退数量（扣费流水减去已退流水）
    let rows: Vec<(Option<String>, Option<i64>, String, i64, i64)> = sqlx::query_as(
        "SELECT device_id, user_id, kind, SUM(CASE WHEN reason = 'analyze' THEN -delta ELSE 0 END), SUM(CASE WHEN reason = 'refund' THEN delta ELSE 0 END)
         FROM ledger WHERE ref = ? AND reason IN ('analyze', 'refund') GROUP BY device_id, user_id, kind",
    )
    .bind(job)
    .fetch_all(&mut *tx)
    .await?;
    let order = |k: &str| match k {
        "credits" => 0,
        "trial" => 1,
        _ => 2,
    };
    let mut rows = rows;
    rows.sort_by_key(|r| order(&r.2));
    for (dev, user, kind, spent, back) in rows {
        if k == 0 {
            break;
        }
        match kind.as_str() {
            "subscription" => {
                let created: i64 = sqlx::query_scalar("SELECT created_at FROM jobs WHERE id = ?")
                    .bind(job)
                    .fetch_optional(&mut *tx)
                    .await?
                    .unwrap_or_else(now);
                sqlx::query(
                    "UPDATE fair_use SET used = MAX(0, used - ?) WHERE owner = ? AND day = ?",
                )
                .bind(k)
                .bind(&owner_key)
                .bind(day(created))
                .execute(&mut *tx)
                .await?;
                k = 0;
            }
            "trial" | "credits" => {
                let n = (spent - back).min(k);
                if n <= 0 {
                    continue;
                }
                match (kind.as_str(), &dev, user) {
                    ("trial", Some(d), _) | ("credits", Some(d), None) => {
                        let col = if kind == "trial" {
                            "trial_left"
                        } else {
                            "credits"
                        };
                        sqlx::query(&format!(
                            "UPDATE devices SET {col} = {col} + ? WHERE id = ?"
                        ))
                        .bind(n)
                        .bind(d)
                        .execute(&mut *tx)
                        .await?;
                    }
                    ("credits", None, Some(u)) => {
                        sqlx::query("UPDATE users SET credits = credits + ? WHERE id = ?")
                            .bind(n)
                            .bind(u)
                            .execute(&mut *tx)
                            .await?;
                    }
                    _ => continue,
                }
                ledger(&mut tx, dev.as_deref(), user, &kind, n, "refund", job).await?;
                k -= n;
            }
            _ => {}
        }
    }
    tx.commit().await?;
    Ok(refunded)
}

/// 入账：点数或订阅天数（兑换码、订单、后台发放共用）。
pub async fn grant(
    tx: &mut Transaction<'_, Sqlite>,
    o: &Owner,
    kind: &str,
    amount: i64,
    reason: &str,
    r#ref: &str,
) -> AppResult<()> {
    let t = now();
    let (dev, user) = owner_ids(o);
    match kind {
        "credits" => {
            match o {
                Owner::User(u) => {
                    sqlx::query("UPDATE users SET credits = MAX(0, credits + ?) WHERE id = ?")
                        .bind(amount)
                        .bind(u)
                        .execute(&mut **tx)
                        .await?
                }
                Owner::Device(d) => {
                    sqlx::query("UPDATE devices SET credits = MAX(0, credits + ?) WHERE id = ?")
                        .bind(amount)
                        .bind(d)
                        .execute(&mut **tx)
                        .await?
                }
            };
        }
        "subscription" => {
            let secs = amount * 86_400;
            let sql_u =
                "UPDATE users SET sub_until = MAX(COALESCE(sub_until, 0), ?) + ? WHERE id = ?";
            let sql_d =
                "UPDATE devices SET sub_until = MAX(COALESCE(sub_until, 0), ?) + ? WHERE id = ?";
            match o {
                Owner::User(u) => {
                    sqlx::query(sql_u)
                        .bind(t)
                        .bind(secs)
                        .bind(u)
                        .execute(&mut **tx)
                        .await?
                }
                Owner::Device(d) => {
                    sqlx::query(sql_d)
                        .bind(t)
                        .bind(secs)
                        .bind(d)
                        .execute(&mut **tx)
                        .await?
                }
            };
        }
        "trial" => {
            if let Owner::Device(d) = o {
                sqlx::query("UPDATE devices SET trial_left = MAX(0, trial_left + ?) WHERE id = ?")
                    .bind(amount)
                    .bind(d)
                    .execute(&mut **tx)
                    .await?;
            }
        }
        _ => return Err(AppError::bad_request("未知的额度类型")),
    }
    ledger(tx, dev, user, kind, amount, reason, r#ref).await
}

/// 兑换码：一次性使用。
pub async fn redeem(st: &AppState, d: &DeviceRow, code: &str) -> AppResult<()> {
    let code = code.trim().to_uppercase();
    let t = now();
    let mut tx = crate::util::write_tx(&st.db).await?;
    let row: Option<(String, i64, Option<String>, Option<i64>)> =
        sqlx::query_as("SELECT kind, amount, used_by, expires_at FROM redeem_codes WHERE code = ?")
            .bind(&code)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((kind, amount, used_by, exp)) = row else {
        return Err(AppError::not_found("兑换码不存在"));
    };
    if used_by.is_some() {
        return Err(AppError::conflict("兑换码已被使用"));
    }
    if exp.is_some_and(|e| e <= t) {
        return Err(AppError::conflict("兑换码已过期"));
    }
    let o = Owner::of(d);
    let done = sqlx::query(
        "UPDATE redeem_codes SET used_by = ?, used_at = ? WHERE code = ? AND used_by IS NULL",
    )
    .bind(o.key())
    .bind(t)
    .bind(&code)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if done == 0 {
        return Err(AppError::conflict("兑换码已被使用"));
    }
    grant(&mut tx, &o, &kind, amount, "redeem", &code).await?;
    tx.commit().await?;
    Ok(())
}

/// 生成兑换码：去掉易混字符的 16 位，分 4 组。
pub fn new_code() -> String {
    use rand::Rng;
    const A: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut r = rand::rngs::OsRng;
    let s: String = (0..16)
        .map(|_| A[r.gen_range(0..A.len())] as char)
        .collect();
    format!("{}-{}-{}-{}", &s[0..4], &s[4..8], &s[8..12], &s[12..16])
}
