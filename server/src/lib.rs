//! 墨小净服务端（PLAN §5）：共享知识库、AI 分析、规则包发布、计费与管理后台。

// SQL 查询结果用元组承接，类型长但直观
#![allow(clippy::type_complexity, clippy::too_many_arguments)]

pub mod admin_api;
pub mod ai;
pub mod apps;
pub mod auth;
pub mod billing;
pub mod client_api;
pub mod config;
pub mod error;
pub mod jobs;
pub mod kb;
pub mod pay;
pub mod pipeline;
pub mod rulepack;
pub mod state;
pub mod util;
pub mod web;

use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::Router;
use config::{Config, Tunables};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use state::{AppState, Inner};
use std::str::FromStr;
use std::sync::{Arc, Mutex, RwLock};

pub async fn connect(url: &str) -> anyhow::Result<sqlx::SqlitePool> {
    if let Some(path) = url
        .strip_prefix("sqlite://")
        .map(|p| p.split('?').next().unwrap_or(p))
    {
        if let Some(dir) = std::path::Path::new(path)
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
        {
            std::fs::create_dir_all(dir)?;
        }
    }
    let opts = SqliteConnectOptions::from_str(url)?
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true)
        .busy_timeout(std::time::Duration::from_secs(10));
    let db = SqlitePoolOptions::new()
        .max_connections(8)
        .connect_with(opts)
        .await?;
    sqlx::migrate!("./migrations").run(&db).await?;
    Ok(db)
}

/// 建立状态：迁移、首次导入、加载规则；首次启动发布第一个规则包。
pub async fn build_state(config: Config) -> anyhow::Result<AppState> {
    let db = connect(&config.database_url).await?;
    rulepack::seed(&db).await?;
    pay::seed(&db).await?;
    let tunables = Tunables::load(&db).await?;
    let st: AppState = Arc::new(Inner {
        key: state::signing_key(&config)?,
        ai: ai::Provider::from_config(&config.ai),
        http: reqwest::Client::builder()
            .user_agent("mowin-server")
            .build()?,
        rules: RwLock::new(Arc::new(state::RuleSet::default())),
        tunables: RwLock::new(tunables),
        job_notify: tokio::sync::Notify::new(),
        rate: Mutex::new(Default::default()),
        db,
        config,
    });
    rulepack::reload(&st).await?;
    jobs::recover(&st)
        .await
        .map_err(|e| anyhow::anyhow!("恢复中断的任务失败：{}", e.message))?;
    let packs: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM rulepacks")
        .fetch_one(&st.db)
        .await?;
    if packs == 0 {
        rulepack::publish(&st, "system", "首次启动：导入内置规则")
            .await
            .map_err(|e| anyhow::anyhow!(e.message))?;
    }
    Ok(st)
}

pub fn app(st: AppState) -> Router {
    Router::new()
        .merge(client_api::router())
        .merge(admin_api::router())
        .route("/pay/notify/wechat", post(pay::notify_wechat))
        .route("/pay/notify/alipay", post(pay::notify_alipay))
        .route("/pay/notify/stripe", post(pay::notify_stripe))
        .route("/pay/done", get(pay::pay_done))
        .route("/healthz", get(|| async { "ok" }))
        .route(
            "/",
            get(|| async { axum::response::Redirect::to("/admin/") }),
        )
        .route(
            "/admin",
            get(|| async { axum::response::Redirect::to("/admin/") }),
        )
        .route("/admin/", get(web::admin_assets))
        .route("/admin/{*path}", get(web::admin_assets))
        .layer(tower_http::limit::RequestBodyLimitLayer::new(
            2 * 1024 * 1024,
        ))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .layer(axum::middleware::map_response(security_headers))
        .with_state(st)
}

async fn security_headers(mut r: axum::response::Response) -> impl IntoResponse {
    let h = r.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        "nosniff".parse().expect("header"),
    );
    h.insert(header::X_FRAME_OPTIONS, "DENY".parse().expect("header"));
    h.insert(
        header::REFERRER_POLICY,
        "no-referrer".parse().expect("header"),
    );
    r
}

/// 启动后台任务：AI 执行器与流水线定时器。
pub fn spawn_workers(st: &AppState) {
    tokio::spawn(jobs::runner(st.clone()));
    tokio::spawn(pipeline::scheduler(st.clone()));
}
