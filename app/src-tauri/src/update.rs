//! 升级检查：先官方 GitHub Release，再镜像；10 秒超时、64 KB 上限；验签后才采信并缓存。

use mowin_proto::update::{decide, from_releases, merge, verify, Policy, Status};
use std::time::Duration;
use tauri::{AppHandle, Manager};

const REPO: &str = "https://github.com/luckySpro/moWinCleanBot";
const MIRROR: &str = "https://gh-proxy.com/";
const RELEASES_API: &str =
    "https://api.github.com/repos/luckySpro/moWinCleanBot/releases?per_page=10";
const LIMIT: usize = 64 * 1024;
const RELEASES_LIMIT: usize = 1024 * 1024;

pub fn download_page() -> String {
    // 预览版不算 latest，直接打开版本列表
    format!("{REPO}/releases")
}

fn bases() -> Vec<String> {
    if let Ok(b) = std::env::var("MOCLEANBOT_UPDATE_BASE") {
        return vec![b.trim_end_matches('/').to_string() + "/"];
    }
    let official = format!("{REPO}/releases/latest/download/");
    vec![official.clone(), format!("{MIRROR}{official}")]
}

pub fn pubkey(app: &AppHandle) -> String {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.get("pubkey"))
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string()
}

async fn fetch(c: &reqwest::Client, url: &str, limit: usize) -> Result<Vec<u8>, String> {
    let r = c.get(url).send().await.map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("HTTP {}", r.status()));
    }
    let b = r.bytes().await.map_err(|e| e.to_string())?;
    if b.len() > limit {
        return Err("响应过大".into());
    }
    Ok(b.to_vec())
}

fn cache_path(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path()
        .app_data_dir()
        .ok()
        .map(|d| d.join("update-policy.json"))
}

pub async fn check(app: &AppHandle) -> Status {
    let current = app.package_info().version.to_string();
    let key = pubkey(app);
    let cached: Option<Policy> = cache_path(app)
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok());
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("moCleanBot") // GitHub API 要求带 User-Agent
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return Status::Unknown {
                reason: e.to_string(),
            }
        }
    };
    let mut last_err = String::from("无法连接");
    // 没配置升级公钥时策略一定验不过，不必去下载
    let policy_bases = if key.is_empty() { vec![] } else { bases() };
    for base in policy_bases {
        let (body, sig) = match (
            fetch(&client, &format!("{base}policy.json"), LIMIT).await,
            fetch(&client, &format!("{base}policy.json.sig"), LIMIT).await,
        ) {
            (Ok(b), Ok(s)) => (b, s),
            (Err(e), _) | (_, Err(e)) => {
                last_err = e;
                continue;
            }
        };
        match verify(&body, &String::from_utf8_lossy(&sig), &key) {
            Ok(p) => {
                let merged = merge(cached, p);
                if let Some(path) = cache_path(app) {
                    let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
                    let tmp = path.with_extension("tmp");
                    if std::fs::write(&tmp, serde_json::to_vec(&merged).unwrap_or_default()).is_ok()
                    {
                        let _ = std::fs::rename(tmp, &path);
                    }
                }
                return decide(&current, &merged);
            }
            Err(e) => last_err = e.to_string(),
        }
    }
    // 网络失败本身不强制，但已认证缓存里的最低版本仍然有效
    if let Some(p) = cached {
        if let s @ Status::Required { .. } = decide(&current, &p) {
            return s;
        }
    }
    // 配了公钥的版本只认已签名的策略，验不过就如实报失败，不拿未签名的发布列表顶替
    if !key.is_empty() {
        return Status::Unknown { reason: last_err };
    }
    match fetch(&client, RELEASES_API, RELEASES_LIMIT).await {
        Ok(b) => from_releases(&current, &b),
        Err(reason) => Status::Unknown { reason },
    }
}

#[cfg(desktop)]
pub async fn install(
    app: &AppHandle,
    on_progress: impl Fn(u32) + Send + 'static,
) -> Result<(), String> {
    use tauri_plugin_updater::UpdaterExt;
    if pubkey(app).is_empty() {
        return Err("此版本未配置升级签名，请前往下载页面手动安装".into());
    }
    let mut last = String::new();
    for base in bases() {
        let url = format!("{base}latest.json")
            .parse()
            .map_err(|e: url::ParseError| e.to_string())?;
        let updater = app
            .updater_builder()
            .endpoints(vec![url])
            .map_err(|e| e.to_string())?
            .build()
            .map_err(|e| e.to_string())?;
        match updater.check().await {
            Ok(Some(u)) => {
                let mut got = 0usize;
                u.download_and_install(
                    |n, total| {
                        got += n;
                        if let Some(t) = total {
                            on_progress(((got as u64 * 100) / t.max(1)) as u32);
                        }
                    },
                    || {},
                )
                .await
                .map_err(|e| e.to_string())?;
                app.restart();
            }
            Ok(None) => return Err("已是最新版本".into()),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}
