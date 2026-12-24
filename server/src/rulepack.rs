//! 规则集合的加载、首次导入与签名规则包发布（稳定 / 灰度两个通道，PLAN §5.3、D14）。

use crate::error::{AppError, AppResult};
use crate::state::{AppState, RuleSet};
use crate::util::{date_tag, now, rfc3339};
use mowin_core::rulepack::{version_key, RulePack, SignedRulePack, Whitelist, FORMAT};
use mowin_core::rules::{CompiledRule, Rule};
use mowin_core::safety::ProtectedAdditions;
use serde::Deserialize;
use sqlx::SqlitePool;
use std::sync::Arc;

/// 随客户端安装包内置的规则包版本；服务端发布的版本必须比它新。
pub const BUILTIN_VERSION: &str = "2026.12.24-1";

const SEED: &[&str] = &[
    include_str!("../../rules/whitelist.toml"),
    include_str!("../../rules/persistence.toml"),
    include_str!("../../rules/browser.toml"),
    include_str!("../../rules/software.toml"),
    include_str!("../../rules/optimize.toml"),
];

#[derive(Deserialize, Default)]
#[serde(default)]
struct SourceFile {
    rule: Vec<Rule>,
    whitelist: Option<Whitelist>,
    protected: Option<ProtectedAdditions>,
}

/// 首次启动：导入仓库内置规则、白名单与默认应用档案。
pub async fn seed(db: &SqlitePool) -> anyhow::Result<()> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM rules")
        .fetch_one(db)
        .await?;
    if n > 0 {
        return Ok(());
    }
    let t = now();
    for text in SEED {
        let src: SourceFile = toml::from_str(text)?;
        for r in src.rule {
            CompiledRule::compile(r.clone())?;
            sqlx::query("INSERT INTO rules(id, body, status, origin, created_at, updated_at, published_at) VALUES (?, ?, 'published', 'import', ?, ?, ?)")
                .bind(&r.id)
                .bind(serde_json::to_string(&r)?)
                .bind(t)
                .bind(t)
                .bind(t)
                .execute(db)
                .await?;
        }
        if let Some(w) = src.whitelist {
            for s in w.signers {
                sqlx::query("INSERT OR IGNORE INTO whitelist(kind, value, created_at) VALUES ('signer', ?, ?)").bind(s).bind(t).execute(db).await?;
            }
            for s in w.sha256 {
                sqlx::query("INSERT OR IGNORE INTO whitelist(kind, value, created_at) VALUES ('sha256', ?, ?)").bind(s).bind(t).execute(db).await?;
            }
        }
        if let Some(p) = src.protected {
            for (k, vs) in [
                ("process", p.processes),
                ("service", p.services),
                ("path_prefix", p.path_prefixes),
            ] {
                for v in vs {
                    sqlx::query(
                        "INSERT OR IGNORE INTO protected(kind, value, created_at) VALUES (?, ?, ?)",
                    )
                    .bind(k)
                    .bind(v)
                    .bind(t)
                    .execute(db)
                    .await?;
                }
            }
        }
    }
    crate::apps::seed(db).await?;
    Ok(())
}

async fn load_rules(db: &SqlitePool, status: &str) -> anyhow::Result<Vec<Rule>> {
    let rows: Vec<String> =
        sqlx::query_scalar("SELECT body FROM rules WHERE status = ? ORDER BY id")
            .bind(status)
            .fetch_all(db)
            .await?;
    rows.iter()
        .map(|b| serde_json::from_str(b).map_err(Into::into))
        .collect()
}

async fn load_lists(db: &SqlitePool) -> anyhow::Result<(Whitelist, ProtectedAdditions)> {
    let wl: Vec<(String, String)> =
        sqlx::query_as("SELECT kind, value FROM whitelist ORDER BY kind, value")
            .fetch_all(db)
            .await?;
    let pr: Vec<(String, String)> =
        sqlx::query_as("SELECT kind, value FROM protected ORDER BY kind, value")
            .fetch_all(db)
            .await?;
    let mut w = Whitelist::default();
    for (k, v) in wl {
        match k.as_str() {
            "signer" => w.signers.push(v),
            _ => w.sha256.push(v),
        }
    }
    let mut p = ProtectedAdditions::default();
    for (k, v) in pr {
        match k.as_str() {
            "process" => p.processes.push(v),
            "service" => p.services.push(v),
            _ => p.path_prefixes.push(v),
        }
    }
    Ok((w, p))
}

/// 重建内存中的规则集合。无效规则跳过并记日志（保存时已校验，这里是兜底）。
pub async fn reload(st: &AppState) -> anyhow::Result<()> {
    let compile = |rs: Vec<Rule>| -> Vec<CompiledRule> {
        rs.into_iter()
            .filter_map(|r| {
                let id = r.id.clone();
                CompiledRule::compile(r)
                    .map_err(|e| tracing::warn!("规则 {id} 无效：{e}"))
                    .ok()
            })
            .collect()
    };
    let (whitelist, protected) = load_lists(&st.db).await?;
    let set = RuleSet {
        published: compile(load_rules(&st.db, "published").await?),
        gray: compile(load_rules(&st.db, "gray").await?),
        whitelist,
        protected,
    };
    *st.rules.write().expect("rules lock") = Arc::new(set);
    Ok(())
}

pub async fn latest_version(db: &SqlitePool) -> anyhow::Result<String> {
    let vs: Vec<String> = sqlx::query_scalar("SELECT version FROM rulepacks")
        .fetch_all(db)
        .await?;
    Ok(vs
        .into_iter()
        .chain([BUILTIN_VERSION.to_string()])
        .max_by_key(|v| version_key(v))
        .unwrap_or_else(|| BUILTIN_VERSION.into()))
}

/// 下一个版本号：当天第一次为 `日期-1`，否则在最新版本上加一。
pub fn next_version(last: &str, t: i64) -> String {
    let today = format!("{}-1", date_tag(t));
    if version_key(&today) > version_key(last) {
        return today;
    }
    match last.rsplit_once('-') {
        Some((d, n)) => format!("{d}-{}", n.parse::<u64>().unwrap_or(0) + 1),
        None => format!("{last}-1"),
    }
}

#[derive(Debug, serde::Serialize)]
pub struct Published {
    pub stable: String,
    pub gray: String,
    pub stable_rules: usize,
    pub gray_rules: usize,
}

/// 发布：稳定包只含已发布规则；灰度包 = 已发布 + 灰度规则。
/// 同一次发布里稳定包的版本号更高：设备退出灰度（调低灰度比例）时能直接换到稳定包，
/// 客户端拒绝版本回退，反过来进入灰度的设备在下一次发布时拿到灰度包。
pub async fn publish(st: &AppState, by: &str, note: &str) -> AppResult<Published> {
    let published = load_rules(&st.db, "published").await?;
    let gray = load_rules(&st.db, "gray").await?;
    let (whitelist, protected) = load_lists(&st.db).await?;
    let t = now();
    let v1 = next_version(&latest_version(&st.db).await?, t);
    let v2 = next_version(&v1, t);
    let mut all = published.clone();
    all.extend(gray.clone());
    let mut tx = crate::util::write_tx(&st.db).await?;
    for (version, channel, rules) in [(&v1, "gray", all), (&v2, "stable", published.clone())] {
        let pack = RulePack {
            format: FORMAT,
            version: version.clone(),
            created_at: rfc3339(t),
            whitelist: whitelist.clone(),
            protected: protected.clone(),
            rules,
        };
        pack.compile()
            .map_err(|e| AppError::bad_request(format!("规则包无法编译：{e}")))?;
        let n = pack.rules.len() as i64;
        let signed = pack
            .sign(&st.key, &st.config.key_id)
            .map_err(AppError::internal)?;
        sqlx::query("INSERT INTO rulepacks(version, channel, signed, rule_count, note, created_by, created_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
            .bind(version)
            .bind(channel)
            .bind(serde_json::to_string(&signed)?)
            .bind(n)
            .bind(note)
            .bind(by)
            .bind(t)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Published {
        stable: v2,
        gray: v1,
        stable_rules: published.len(),
        gray_rules: published.len() + gray.len(),
    })
}

/// 设备应拿到的最新包；不比 `current` 新时返回 `None`。
pub async fn for_device(
    st: &AppState,
    bucket: Option<i64>,
    current: &str,
) -> AppResult<Option<SignedRulePack>> {
    let gray = bucket.is_some_and(|b| b < st.tun().gray_percent);
    let channel = if gray { "gray" } else { "stable" };
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT version, signed FROM rulepacks WHERE channel = ?")
            .bind(channel)
            .fetch_all(&st.db)
            .await?;
    let Some((v, signed)) = rows.into_iter().max_by_key(|(v, _)| version_key(v)) else {
        return Ok(None);
    };
    if !current.is_empty() && version_key(&v) <= version_key(current) {
        return Ok(None);
    }
    Ok(Some(serde_json::from_str(&signed)?))
}

/// 规则校验：能编译、ID 格式、步骤非空（判正常除外）。
pub fn validate_rule(r: &Rule) -> Result<(), String> {
    if !r.id.starts_with("R-") || r.id.len() > 40 || r.id.contains(char::is_whitespace) {
        return Err("规则 ID 必须以 R- 开头、不含空格、不超过 40 个字符".into());
    }
    if r.name.trim().is_empty() || r.reason_zh.trim().is_empty() {
        return Err("名称和原因说明不能为空".into());
    }
    if !(0.0..=1.0).contains(&r.confidence) {
        return Err("置信度必须在 0–1 之间".into());
    }
    let m = &r.matcher;
    let has_cond = !m.kinds.is_empty()
        && (!m.sha256.is_empty()
            || !m.signer.is_empty()
            || !m.target.is_empty()
            || !m.location.is_empty()
            || m.name_regex.is_some()
            || !m.command_line_contains.is_empty()
            || !m.extra.is_empty());
    if !has_cond {
        return Err("匹配条件过宽：至少指定条目类型和一个其他条件".into());
    }
    CompiledRule::compile(r.clone()).map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {

    #[test]
    fn builtin_version_matches_client_pack() {
        let f: serde_json::Value =
            serde_json::from_str(include_str!("../../rules/builtin.dev.json")).unwrap();
        let p: serde_json::Value = serde_json::from_str(f["payload"].as_str().unwrap()).unwrap();
        assert_eq!(
            p["version"],
            super::BUILTIN_VERSION,
            "客户端内置规则包版本变了，同步 BUILTIN_VERSION"
        );
    }

    use super::*;

    #[test]
    fn versions_increase() {
        let t = 1_797_480_000; // 2026-12-17 UTC
        assert_eq!(date_tag(t), "2026.12.17");
        assert_eq!(next_version("2026.12.17-1", t), "2026.12.17-2");
        assert_eq!(next_version("2026.12.9-4", t), "2026.12.17-1");
        assert_eq!(next_version("2026.12.17-9", t), "2026.12.17-10");
    }

    #[test]
    fn seed_sources_parse() {
        let mut n = 0;
        for s in SEED {
            let f: SourceFile = toml::from_str(s).unwrap();
            for r in &f.rule {
                validate_rule(r).unwrap();
            }
            n += f.rule.len();
        }
        assert_eq!(n, 37, "与 rules/builtin.dev.json 的规则数一致");
    }
}
