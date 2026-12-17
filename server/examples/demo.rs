//! 演示服务端：临时数据库 + 模拟 AI + 演示数据，用于管理后台截图与本地体验。
//!
//! ```text
//! cargo run -p mowin-server --example demo            # 监听 127.0.0.1:8090
//! MOWIN_DEMO_LISTEN=127.0.0.1:9000 cargo run -p mowin-server --example demo
//! ```
//! 管理员：demo / demo-password（只用于演示，数据库在临时目录，退出即删）。

use mowin_core::model::{Finding, ItemKind, Signature};
use mowin_core::normalize::PathEnv;
use mowin_proto::api::{AccountBind, RegisterRequest};
use mowin_proto::http::HttpCloud;
use mowin_proto::*;
use mowin_server::config::Config;
use std::collections::BTreeMap;
use std::future::IntoFuture;

struct Demo {
    kind: ItemKind,
    name: &'static str,
    target: &'static str,
    signer: Option<&'static str>,
    sha: &'static str,
}

const ITEMS: &[Demo] = &[
    Demo {
        kind: ItemKind::ScheduledTask,
        name: "UpdaterX",
        target: r"C:\Users\{u}\AppData\Roaming\UpdaterX\run.exe",
        signer: None,
        sha: "a1",
    },
    Demo {
        kind: ItemKind::RunKey,
        name: "PopNews",
        target: r"C:\Users\{u}\AppData\Local\PopNews\PopNews.exe",
        signer: None,
        sha: "b2",
    },
    Demo {
        kind: ItemKind::Service,
        name: "KSafeHelper",
        target: r"C:\ProgramData\KSafe\khelper.exe",
        signer: None,
        sha: "c3",
    },
    Demo {
        kind: ItemKind::ScheduledTask,
        name: "WallpaperDaemon",
        target: r"C:\Users\{u}\AppData\Local\Temp\wpd\wpd.exe",
        signer: None,
        sha: "d4",
    },
    Demo {
        kind: ItemKind::RunKey,
        name: "ToolbarSvc",
        target: r"C:\Program Files (x86)\Toolbar\tbsvc.exe",
        signer: None,
        sha: "e5",
    },
    Demo {
        kind: ItemKind::Service,
        name: "OneDrive Updater",
        target: r"C:\Program Files\Microsoft OneDrive\OneDriveUpdater.exe",
        signer: Some("Microsoft Corporation"),
        sha: "f6",
    },
    Demo {
        kind: ItemKind::RunKey,
        name: "WeChat",
        target: r"C:\Program Files\Tencent\WeChat\WeChat.exe",
        signer: Some("Tencent Technology(Shenzhen) Company Limited"),
        sha: "07",
    },
];

fn finding(user: &str, d: &Demo) -> Finding {
    let mut f = Finding::new(d.kind, format!(r"\{}", d.name), d.name);
    f.target = Some(d.target.replace("{u}", user));
    f.signature = match d.signer {
        Some(s) => Signature::Valid { signer: s.into() },
        None => Signature::Unsigned,
    };
    f.sha256 = Some(d.sha.repeat(32));
    f
}

fn info(id: &str) -> ClientInfo {
    ClientInfo {
        device_id: id.into(),
        version: "0.2.0".into(),
        rulepack: String::new(),
        os: "10.0.22631".into(),
    }
}

fn wait(c: &mut HttpCloud, job: &str) -> JobStatus {
    for _ in 0..100 {
        let s = c.job(job).expect("job");
        if !matches!(s, JobStatus::Pending { .. }) {
            return s;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("任务超时")
}

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut cfg = Config::from_env();
    cfg.database_url = format!("sqlite://{}/demo.db?mode=rwc", dir.path().display());
    cfg.signing_key_b64 = None;
    cfg.ai.provider = "mock".into();
    cfg.wechat = None;
    cfg.alipay = None;
    cfg.stripe = None;
    let st = mowin_server::build_state(cfg).await?;
    mowin_server::admin_api::create_admin(&st.db, "demo", "demo-password", "admin").await?;
    mowin_server::admin_api::create_admin(&st.db, "reviewer", "demo-password", "reviewer").await?;
    mowin_server::spawn_workers(&st);
    let listen = std::env::var("MOWIN_DEMO_LISTEN").unwrap_or_else(|_| "127.0.0.1:8090".into());
    let listener = tokio::net::TcpListener::bind(&listen).await?;
    let base = format!("http://{}", listener.local_addr()?);
    let server = tokio::spawn(axum::serve(listener, mowin_server::app(st.clone())).into_future());

    {
        let mut t = st.tun();
        t.provisional_quiet_hours = 0;
        t.provisional_min_devices = 3;
        *st.tunables.write().unwrap() = t;
    }
    let st2 = st.clone();
    let base2 = base.clone();
    let rt = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let users = ["dicky", "amy", "bob", "chen", "lin", "wang", "zhao", "sun"];
        let reg = RegisterRequest {
            version: "0.2.0".into(),
            os: "10.0.22631".into(),
            rulepack: String::new(),
        };
        let mut first: Option<(HttpCloud, String)> = None;
        for (n, u) in users.iter().enumerate() {
            let mut c = HttpCloud::new(&base2, None);
            let r = c.register(&reg)?;
            let env = PathEnv::example(u);
            let mine: Vec<&Demo> = ITEMS
                .iter()
                .enumerate()
                .filter(|(i, _)| (i + n) % 3 != 0)
                .map(|(_, d)| d)
                .collect();
            let fs: Vec<Finding> = mine.iter().map(|d| finding(u, d)).collect();
            let items: Vec<Item> = fs.iter().map(|f| Item::from_finding(f, &env)).collect();
            let req = ItemsRequest {
                client: info(&r.device_id),
                items: items.clone(),
            };
            let l = c.lookup(&req)?;
            if !l.misses.is_empty() {
                let miss: Vec<Item> = items
                    .iter()
                    .filter(|i| l.misses.contains(&i.item_id))
                    .cloned()
                    .collect();
                let miss: Vec<Item> = miss.into_iter().take(3).collect();
                let acc = c.analyze(&ItemsRequest {
                    client: info(&r.device_id),
                    items: miss.clone(),
                })?;
                while let JobStatus::NeedEvidence { round, requests } = wait(&mut c, &acc.job_id) {
                    let mut ev = BTreeMap::new();
                    for q in requests {
                        ev.insert(
                            q.item_id.clone(),
                            q.kinds
                                .iter()
                                .map(|k| (*k, serde_json::json!("demo")))
                                .collect(),
                        );
                    }
                    c.submit_evidence(&EvidenceSubmission {
                        job_id: acc.job_id.clone(),
                        round,
                        items: ev,
                    })?;
                }
            }
            let l = c.lookup(&req)?;
            let entries: Vec<FeedbackEntry> = l
                .results
                .iter()
                .map(|r| {
                    let it = items.iter().find(|i| i.item_id == r.body.item_id).unwrap();
                    FeedbackEntry {
                        item_id: it.item_id.clone(),
                        fingerprint: it.fingerprint.clone(),
                        source: r.body.source.clone(),
                        outcome: if n == 5
                            && it
                                .features
                                .path
                                .as_deref()
                                .unwrap_or("")
                                .contains("Toolbar")
                        {
                            Outcome::Undone
                        } else {
                            Outcome::Executed
                        },
                    }
                })
                .collect();
            if !entries.is_empty() {
                c.feedback(&Feedback {
                    client: info(&r.device_id),
                    entries,
                })?;
            }
            if n == 1 {
                c.bind_account(&AccountBind {
                    email: "amy@example.com".into(),
                    password: "demo-password".into(),
                    create: true,
                })?;
            }
            if first.is_none() {
                first = Some((c, r.device_id));
            }
        }
        rt.block_on(mowin_server::pipeline::run_hourly(&st2))
            .map_err(|e| anyhow::anyhow!("{e:?}"))?;
        rt.block_on(mowin_server::pipeline::run_daily(&st2))
            .map_err(|e| anyhow::anyhow!("{e:?}"))?;
        Ok(())
    })
    .await??;

    // 订单示例（演示环境没有商户号，直接写入）
    let t = mowin_server::util::now();
    let dev: String = sqlx::query_scalar("SELECT id FROM devices ORDER BY created_at LIMIT 1")
        .fetch_one(&st.db)
        .await?;
    for (i, (plan, ch, amt, cur, status)) in [
        ("credits-10", "wechat", 1500, "CNY", "paid"),
        ("sub-month", "alipay", 1990, "CNY", "paid"),
        ("sub-year", "stripe", 2999, "USD", "pending"),
        ("credits-50", "wechat", 5900, "CNY", "expired"),
    ]
    .iter()
    .enumerate()
    {
        sqlx::query("INSERT INTO orders(id, device_id, plan_id, plan_kind, plan_qty, channel, amount, currency, status, created_at, paid_at, expires_at)
             SELECT ?, ?, id, kind, amount, ?, ?, ?, ?, ?, ?, ? FROM price_plans WHERE id = ?")
            .bind(format!("DEMO{:04}", i + 1))
            .bind(&dev)
            .bind(ch)
            .bind(amt)
            .bind(cur)
            .bind(status)
            .bind(t - 3600 * (i as i64 + 1))
            .bind(if *status == "paid" { Some(t - 3600 * (i as i64 + 1) + 60) } else { None })
            .bind(t - 3600 * (i as i64 + 1) + 1800)
            .bind(plan)
            .execute(&st.db)
            .await?;
    }

    // 审核队列示例：AI 判不了的指纹、流水线提交的候选规则；设备与任务分布到近两周
    sqlx::query("UPDATE knowledge SET status = 'review', verdict = 'unknown', confidence = 0, explain_zh = 'AI 证据不足，转人工判定' WHERE fingerprint IN (SELECT fingerprint FROM fingerprints WHERE name IN ('ToolbarSvc', 'KSafeHelper'))")
        .execute(&st.db)
        .await?;
    let pending: Option<String> =
        sqlx::query_scalar("SELECT id FROM rules WHERE status = 'published' ORDER BY id LIMIT 1")
            .fetch_optional(&st.db)
            .await?;
    if let Some(id) = pending {
        let body: String = sqlx::query_scalar("SELECT body FROM rules WHERE id = ?")
            .bind(&id)
            .fetch_one(&st.db)
            .await?;
        let body = body.replacen(&id, "R-AUTO-20261217-01", 1);
        sqlx::query("INSERT INTO rules(id, body, status, origin, note, created_at, updated_at) VALUES ('R-AUTO-20261217-01', ?, 'review', 'pipeline', '23 台设备执行、0 撤销', ?, ?)")
            .bind(body)
            .bind(t)
            .bind(t)
            .execute(&st.db)
            .await?;
    }
    for (i, back) in [1i64, 2, 2, 4, 6, 7, 9, 11].iter().enumerate() {
        sqlx::query("UPDATE devices SET created_at = created_at - ? WHERE rowid = ?")
            .bind(back * 86_400)
            .bind(i as i64 + 1)
            .execute(&st.db)
            .await?;
        sqlx::query("UPDATE jobs SET created_at = created_at - ? WHERE rowid = ?")
            .bind(back * 86_400)
            .bind(i as i64 + 1)
            .execute(&st.db)
            .await?;
    }

    println!("DEMO READY {base}/admin/  （demo / demo-password）");
    server.await??;
    Ok(())
}
