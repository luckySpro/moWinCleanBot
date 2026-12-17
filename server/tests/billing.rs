//! 计费与任务的回归测试：退费范围、任务恢复、订单快照、停用账号、灰度退出。

use mowin_server::billing::{self, DeviceRow, DEVICE_SELECT};
use mowin_server::config::Config;
use mowin_server::state::AppState;

async fn state() -> (tempfile::TempDir, AppState) {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::from_env();
    cfg.database_url = format!("sqlite://{}/t.db?mode=rwc", dir.path().display());
    cfg.signing_key_b64 = None;
    cfg.ai.provider = "mock".into();
    cfg.wechat = None;
    cfg.alipay = None;
    cfg.stripe = None;
    let st = mowin_server::build_state(cfg).await.unwrap();
    (dir, st)
}

async fn device(st: &AppState, id: &str, trial: i64, credits: i64) -> DeviceRow {
    sqlx::query("INSERT INTO devices(id, token_hash, version, os, bucket, trial_left, credits, created_at, last_seen) VALUES (?, ?, '0.2.0', '10', 50, ?, ?, 0, 0)")
        .bind(id)
        .bind(format!("h-{id}"))
        .bind(trial)
        .bind(credits)
        .execute(&st.db)
        .await
        .unwrap();
    row(st, id).await
}

async fn row(st: &AppState, id: &str) -> DeviceRow {
    sqlx::query_as(&format!("{DEVICE_SELECT} WHERE d.id = ?"))
        .bind(id)
        .fetch_one(&st.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn refund_only_touches_this_jobs_charges() {
    let (_d, st) = state().await;
    let d = device(&st, "dev1", 0, 5).await;
    let fps = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        billing::charge(&st, &d, &fps(&["a", "b"]), "job-1")
            .await
            .unwrap(),
        2
    );
    // 第二个任务：a 在 30 天免费复查期内不扣，只扣 c
    assert_eq!(
        billing::charge(&st, &d, &fps(&["a", "c"]), "job-2")
            .await
            .unwrap(),
        1
    );
    assert_eq!(row(&st, "dev1").await.credits, 2);
    // job-2 失败：只退 c，a 的免费复查记录（属于 job-1）保留
    assert_eq!(billing::refund(&st, "job-2", None).await.unwrap(), 1);
    assert_eq!(row(&st, "dev1").await.credits, 3);
    assert_eq!(
        billing::charge(&st, &d, &fps(&["a"]), "job-3")
            .await
            .unwrap(),
        0
    );
    // job-1 的 b 在排队期间被别人分析出来：只退 b
    assert_eq!(
        billing::refund(&st, "job-1", Some(&fps(&["b"])))
            .await
            .unwrap(),
        1
    );
    assert_eq!(row(&st, "dev1").await.credits, 4);
    // 重复退费无效
    assert_eq!(
        billing::refund(&st, "job-1", Some(&fps(&["b"])))
            .await
            .unwrap(),
        0
    );
    assert_eq!(row(&st, "dev1").await.credits, 4);
}

#[tokio::test]
async fn trial_refund_goes_back_to_trial() {
    let (_d, st) = state().await;
    let d = device(&st, "dev2", 2, 0).await;
    billing::charge(&st, &d, &["x".into(), "y".into()], "job-t")
        .await
        .unwrap();
    assert_eq!(row(&st, "dev2").await.trial_left, 0);
    billing::refund(&st, "job-t", None).await.unwrap();
    assert_eq!(row(&st, "dev2").await.trial_left, 2);
}

#[tokio::test]
async fn interrupted_jobs_are_recovered() {
    let (_d, st) = state().await;
    let d = device(&st, "dev3", 0, 3).await;
    for (id, status) in [("job-run", "running"), ("job-new", "new")] {
        sqlx::query("INSERT INTO jobs(id, device_id, status, items, created_at, updated_at) VALUES (?, 'dev3', ?, '[]', 0, 0)")
            .bind(id)
            .bind(status)
            .execute(&st.db)
            .await
            .unwrap();
    }
    billing::charge(&st, &d, &["z".into()], "job-new")
        .await
        .unwrap();
    assert_eq!(row(&st, "dev3").await.credits, 2);
    mowin_server::jobs::recover(&st).await.unwrap();
    let s = |id: &'static str| {
        let db = st.db.clone();
        async move {
            sqlx::query_scalar::<_, String>("SELECT status FROM jobs WHERE id = ?")
                .bind(id)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    assert_eq!(s("job-run").await, "pending");
    assert_eq!(s("job-new").await, "failed");
    assert_eq!(row(&st, "dev3").await.credits, 3, "未入队的任务已退费");
}

#[tokio::test]
async fn order_uses_snapshot_and_owner_at_checkout() {
    let (_d, st) = state().await;
    device(&st, "dev4", 0, 0).await;
    sqlx::query("INSERT INTO orders(id, device_id, user_id, plan_id, plan_kind, plan_qty, channel, amount, currency, status, created_at, expires_at) VALUES ('O1', 'dev4', NULL, 'credits-10', 'credits', 10, 'wechat', 1500, 'CNY', 'pending', 0, 9999999999)")
        .execute(&st.db)
        .await
        .unwrap();
    // 下单后改价格方案、再绑定账号：发放仍按下单时的 10 点、给设备
    sqlx::query("UPDATE price_plans SET amount = 999 WHERE id = 'credits-10'")
        .execute(&st.db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO users(id, email, password_hash, created_at) VALUES (7, 'a@b.c', 'x', 0)",
    )
    .execute(&st.db)
    .await
    .unwrap();
    sqlx::query("UPDATE devices SET user_id = 7 WHERE id = 'dev4'")
        .execute(&st.db)
        .await
        .unwrap();
    assert!(mowin_server::pay::fulfill(&st, "O1", 1500, "T1")
        .await
        .unwrap());
    let dc: i64 = sqlx::query_scalar("SELECT credits FROM devices WHERE id = 'dev4'")
        .fetch_one(&st.db)
        .await
        .unwrap();
    let uc: i64 = sqlx::query_scalar("SELECT credits FROM users WHERE id = 7")
        .fetch_one(&st.db)
        .await
        .unwrap();
    assert_eq!((dc, uc), (10, 0));
    assert!(
        !mowin_server::pay::fulfill(&st, "O1", 1500, "T1")
            .await
            .unwrap(),
        "重复回调不重复发放"
    );
}

#[tokio::test]
async fn disabled_account_is_not_used_by_devices() {
    let (_d, st) = state().await;
    device(&st, "dev5", 0, 0).await;
    sqlx::query("INSERT INTO users(id, email, password_hash, credits, disabled, created_at) VALUES (8, 'x@y.z', 'x', 50, 1, 0)").execute(&st.db).await.unwrap();
    sqlx::query("UPDATE devices SET user_id = 8 WHERE id = 'dev5'")
        .execute(&st.db)
        .await
        .unwrap();
    let d = row(&st, "dev5").await;
    assert_eq!(d.user_id, None);
    assert_eq!(billing::quota(&st, "dev5").await.unwrap().credits, 0);
}

#[tokio::test]
async fn stable_pack_is_newer_than_gray_in_each_publish() {
    let (_d, st) = state().await;
    let p = mowin_server::rulepack::publish(&st, "test", "t")
        .await
        .unwrap();
    let k = |v: &str| {
        v.split(['.', '-'])
            .map(|x| x.parse::<u64>().unwrap())
            .collect::<Vec<_>>()
    };
    assert!(
        k(&p.stable) > k(&p.gray),
        "退出灰度的设备要能升级到稳定包：{} vs {}",
        p.stable,
        p.gray
    );
    // 拿着灰度包的稳定设备能拿到稳定包
    let pack = mowin_server::rulepack::for_device(&st, Some(99), &p.gray)
        .await
        .unwrap();
    assert!(pack.is_some());
}

#[tokio::test]
async fn refund_follows_owner_at_charge_time() {
    let (_d, st) = state().await;
    device(&st, "dev6", 0, 0).await;
    sqlx::query("INSERT INTO users(id, email, password_hash, credits, created_at) VALUES (9, 'p@q.r', 'x', 5, 0)").execute(&st.db).await.unwrap();
    sqlx::query("UPDATE devices SET user_id = 9 WHERE id = 'dev6'")
        .execute(&st.db)
        .await
        .unwrap();
    let d = row(&st, "dev6").await;
    billing::charge(&st, &d, &["m".into()], "job-o")
        .await
        .unwrap();
    // 扣费后解绑：退费仍回到账号
    sqlx::query("UPDATE devices SET user_id = NULL WHERE id = 'dev6'")
        .execute(&st.db)
        .await
        .unwrap();
    assert_eq!(billing::refund(&st, "job-o", None).await.unwrap(), 1);
    let uc: i64 = sqlx::query_scalar("SELECT credits FROM users WHERE id = 9")
        .fetch_one(&st.db)
        .await
        .unwrap();
    assert_eq!(uc, 5);
}

#[tokio::test]
async fn order_for_disabled_account_goes_to_device() {
    let (_d, st) = state().await;
    device(&st, "dev7", 0, 0).await;
    sqlx::query("INSERT INTO users(id, email, password_hash, disabled, created_at) VALUES (10, 's@t.u', 'x', 1, 0)").execute(&st.db).await.unwrap();
    sqlx::query("INSERT INTO orders(id, device_id, user_id, plan_id, plan_kind, plan_qty, channel, amount, currency, status, created_at, expires_at) VALUES ('O2', 'dev7', 10, 'credits-10', 'credits', 10, 'wechat', 1500, 'CNY', 'pending', 0, 9999999999)")
        .execute(&st.db)
        .await
        .unwrap();
    assert!(mowin_server::pay::fulfill(&st, "O2", 1500, "T2")
        .await
        .unwrap());
    assert_eq!(row(&st, "dev7").await.credits, 10);
}
