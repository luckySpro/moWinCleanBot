//! 墨小净服务端。
//!
//! ```text
//! mowin-server serve                         启动（默认 0.0.0.0:8080）
//! mowin-server create-admin <用户名> [角色]  创建管理员，密码从环境变量 MOWIN_ADMIN_PASSWORD 或标准输入读取
//! mowin-server keygen                        生成签名密钥（MOWIN_SIGNING_KEY）与对应公钥
//! mowin-server version
//! ```
//! 配置全部通过环境变量，见 server/README.md。

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use mowin_server::config::Config;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,sqlx=warn".into()),
        )
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str).unwrap_or("serve") {
        "serve" => serve().await,
        "create-admin" => {
            let user = args.get(1).ok_or_else(|| {
                anyhow::anyhow!("用法：mowin-server create-admin <用户名> [admin|reviewer]")
            })?;
            let role = args.get(2).map(String::as_str).unwrap_or("admin");
            let pw = match std::env::var("MOWIN_ADMIN_PASSWORD") {
                Ok(p) => p,
                Err(_) => {
                    eprint!("密码（至少 10 位）：");
                    let mut s = String::new();
                    std::io::stdin().read_line(&mut s)?;
                    s.trim().to_string()
                }
            };
            anyhow::ensure!(pw.len() >= 10, "密码至少 10 位");
            let db = mowin_server::connect(&Config::from_env().database_url).await?;
            mowin_server::admin_api::create_admin(&db, user, &pw, role).await?;
            println!("已创建管理员 {user}（{role}）");
            Ok(())
        }
        "keygen" => {
            let key = ed25519_dalek::SigningKey::generate(&mut rand::rngs::OsRng);
            println!("MOWIN_SIGNING_KEY={}", B64.encode(key.to_bytes()));
            println!("# 公钥（编译客户端时设为 MOWIN_RULEPACK_PUBKEY）：");
            println!("{}", B64.encode(key.verifying_key().to_bytes()));
            Ok(())
        }
        "version" | "--version" | "-V" => {
            println!("mowin-server {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => anyhow::bail!("未知命令 {other}；可用：serve、create-admin、keygen、version"),
    }
}

async fn serve() -> anyhow::Result<()> {
    let cfg = Config::from_env();
    let listen = cfg.listen.clone();
    let st = mowin_server::build_state(cfg).await?;
    if st.is_dev_key() {
        tracing::warn!("未配置 MOWIN_SIGNING_KEY，正在使用开发密钥签名：只能用于测试");
    }
    let admins: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admins")
        .fetch_one(&st.db)
        .await?;
    if admins == 0 {
        tracing::warn!("还没有管理员：运行 `mowin-server create-admin <用户名>` 创建");
    }
    tracing::info!(
        "AI 提供方：{}；支付渠道：{:?}",
        st.ai.name(),
        mowin_server::pay::channels(&st)
    );
    mowin_server::spawn_workers(&st);
    let listener = tokio::net::TcpListener::bind(&listen).await?;
    tracing::info!("墨小净服务端 {} 监听 {listen}", env!("CARGO_PKG_VERSION"));
    axum::serve(listener, mowin_server::app(st))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
