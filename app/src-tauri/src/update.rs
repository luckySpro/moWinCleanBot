//! 升级检查：先官方 GitHub Release，再镜像；10 秒超时、64 KB 上限；验签后才采信并缓存。

use mowin_proto::update::{decide, merge, verify, Policy, Status};
use std::time::Duration;
use tauri::{AppHandle, Manager};

const REPO: &str = "https://github.com/luckySpro/moWinCleanBot";
const MIRROR: &str = "https://gh-proxy.com/";
const LIMIT: usize = 64 * 1024;

pub fn download_page() -> String {
    format!("{REPO}/releases/latest")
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

async fn fetch(c: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let r = c.get(url).send().await.map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("HTTP {}", r.status()));
    }
    let b = r.bytes().await.map_err(|e| e.to_string())?;
    if b.len() > LIMIT {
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
    for base in bases() {
        let (body, sig) = match (
            fetch(&client, &format!("{base}policy.json")).await,
            fetch(&client, &format!("{base}policy.json.sig")).await,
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
    match cached {
        Some(p) => match decide(&current, &p) {
            s @ Status::Required { .. } => s,
            _ => Status::Unknown { reason: last_err },
        },
        None => Status::Unknown { reason: last_err },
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
