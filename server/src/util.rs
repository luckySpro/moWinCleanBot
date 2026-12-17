use rand::RngCore;
use sha2::{Digest, Sha256};

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 随机令牌（URL 安全的十六进制，256 位）。
pub fn token() -> String {
    let mut b = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut b);
    hex::encode(b)
}

/// 短随机 ID。
pub fn short_id(prefix: &str) -> String {
    let mut b = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut b);
    format!("{prefix}{}", hex::encode(b))
}

pub fn sha256_hex(s: &[u8]) -> String {
    hex::encode(Sha256::digest(s))
}

/// 设备灰度分桶：0..99，按设备 ID 哈希固定。
pub fn bucket(device_id: &str) -> i64 {
    let h = Sha256::digest(device_id.as_bytes());
    (u16::from_be_bytes([h[0], h[1]]) % 100) as i64
}

pub fn hash_password(pw: &str) -> anyhow::Result<String> {
    use argon2::password_hash::{PasswordHasher, SaltString};
    let salt = SaltString::generate(&mut rand::rngs::OsRng);
    Ok(argon2::Argon2::default()
        .hash_password(pw.as_bytes(), &salt)
        .map_err(|e| anyhow::anyhow!("{e}"))?
        .to_string())
}

pub fn verify_password(pw: &str, hash: &str) -> bool {
    use argon2::password_hash::{PasswordHash, PasswordVerifier};
    PasswordHash::new(hash)
        .map(|h| {
            argon2::Argon2::default()
                .verify_password(pw.as_bytes(), &h)
                .is_ok()
        })
        .unwrap_or(false)
}

/// 一天的编号（UTC）。
pub fn day(t: i64) -> i64 {
    t / 86_400
}

/// `2026.12.17` 形式的 UTC 日期。
pub fn date_tag(t: i64) -> String {
    let d =
        time::OffsetDateTime::from_unix_timestamp(t).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!("{}.{}.{}", d.year(), u8::from(d.month()), d.day())
}

pub fn rfc3339(t: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(t)
        .ok()
        .and_then(|d| {
            d.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_default()
}

/// 写事务一律 `BEGIN IMMEDIATE`：先拿写锁再读余额等，避免 WAL 下读后写升级失败（SQLITE_BUSY_SNAPSHOT），
/// 并发时按 busy_timeout 排队而不是报错。
pub async fn write_tx(
    db: &sqlx::SqlitePool,
) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>, sqlx::Error> {
    db.begin_with("BEGIN IMMEDIATE").await
}
