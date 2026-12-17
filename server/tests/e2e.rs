//! 端到端：用客户端的 HTTP 实现（mowin-proto `http` 特性）走完 PLAN §5.2 的整条链路。

use mowin_core::model::{Finding, ItemKind, Signature, Verdict};
use mowin_core::normalize::PathEnv;
use mowin_core::rulepack::verifying_key_from_b64;
use mowin_core::SafetyPolicy;
use mowin_proto::api::RegisterRequest;
use mowin_proto::http::HttpCloud;
use mowin_proto::*;
use mowin_server::config::Config;
use std::collections::BTreeMap;
use std::future::IntoFuture;

fn finding(user: &str, name: &str, sha: &str) -> Finding {
    let mut f = Finding::new(ItemKind::ScheduledTask, format!(r"\{name}"), name);
    f.target = Some(format!(r"C:\Users\{user}\AppData\Roaming\{name}\run.exe"));
    f.signature = Signature::Unsigned;
    f.sha256 = Some(sha.repeat(32));
    f
}

fn client(c: &HttpCloud, id: &str) -> ClientInfo {
    let _ = c;
    ClientInfo {
        device_id: id.into(),
        version: "0.2.0".into(),
        rulepack: String::new(),
        os: "10.0.22631".into(),
    }
}

fn wait_done(c: &mut HttpCloud, job: &str) -> JobStatus {
    for _ in 0..100 {
        let s = c.job(job).unwrap();
        if !matches!(s, JobStatus::Pending { .. }) {
            return s;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("任务超时");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_flow() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = Config::from_env();
    cfg.database_url = format!("sqlite://{}/t.db?mode=rwc", dir.path().display());
    cfg.signing_key_b64 = None;
    cfg.ai.provider = "mock".into();
    cfg.wechat = None;
    cfg.alipay = None;
    cfg.stripe = None;
    let st = mowin_server::build_state(cfg).await.unwrap();
    mowin_server::spawn_workers(&st);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(axum::serve(listener, mowin_server::app(st.clone())).into_future());
    let base = format!("http://{addr}");
    let st2 = st.clone();
    let rt = tokio::runtime::Handle::current();

    tokio::task::spawn_blocking(move || {
        let reg = RegisterRequest { version: "0.2.0".into(), os: "10".into(), rulepack: String::new() };
        let mut a = HttpCloud::new(&base, None);
        let ra = a.register(&reg).unwrap();
        let mut b = HttpCloud::new(&base, None);
        let rb = b.register(&reg).unwrap();
        let vk = verifying_key_from_b64(&ra.pubkey).unwrap();
        assert_eq!(ra.pubkey, "KaNH/BvgyVCHBgWWcnSfnGgf51jJ92xkLJJmjSNrdPI=", "开发密钥与客户端一致");

        // 规则包：比内置版本新，可验签；已是最新时 204
        let pack = a.rulepack("2026.12.17-2").unwrap().expect("有新包");
        let p = pack.verify(&vk, Some("2026.12.17-2")).unwrap();
        assert_eq!(p.rules.len(), 37);
        assert!(a.rulepack(&p.version).unwrap().is_none());

        // 未知项：lookup 未命中 → analyze（追问证据）→ 签名结果被客户端接受
        let env = PathEnv::example("dicky");
        let f = finding("dicky", "UpdaterX", "ab");
        let item = Item::from_finding(&f, &env);
        let req = ItemsRequest { client: client(&a, &ra.device_id), items: vec![item.clone()] };
        let l = a.lookup(&req).unwrap();
        assert_eq!(l.misses, vec![item.item_id.clone()]);
        let acc = a.analyze(&req).unwrap();
        assert_eq!(acc.charged, 1);
        let s = wait_done(&mut a, &acc.job_id);
        let JobStatus::NeedEvidence { round, requests } = s else { panic!("应先追问证据：{s:?}") };
        assert_eq!(round, 1);
        let mut ev = BTreeMap::new();
        ev.insert(item.item_id.clone(), requests[0].kinds.iter().map(|k| (*k, serde_json::json!("x"))).collect());
        a.submit_evidence(&EvidenceSubmission { job_id: acc.job_id.clone(), round: 1, items: ev }).unwrap();
        let JobStatus::Done { results } = wait_done(&mut a, &acc.job_id) else { panic!() };
        let r = &results[0];
        let policy = SafetyPolicy::new(env.clone());
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let asm = accept(r, &f, &ra.device_id, now, &vk, &policy).unwrap();
        assert_eq!(asm.verdict, Verdict::Malicious);
        assert!(asm.checked);
        assert!(asm.plan.iter().any(|x| matches!(x, mowin_core::Action::QuarantineFile { path, .. } if path == r"%APPDATA%\UpdaterX\run.exe")));
        // 其他设备的结果不能被本设备使用
        assert_eq!(accept(r, &f, &rb.device_id, now, &vk, &policy).unwrap_err(), AcceptError::WrongDevice);

        // 另一台设备：lookup 直接命中，免费
        let fb_ = finding("bob", "UpdaterX", "ab");
        let item_b = Item::from_finding(&fb_, &PathEnv::example("bob"));
        assert_eq!(item_b.fingerprint, item.fingerprint);
        let lb = b.lookup(&ItemsRequest { client: client(&b, &rb.device_id), items: vec![item_b.clone()] }).unwrap();
        assert!(lb.misses.is_empty());
        assert!(lb.results[0].body.source.starts_with("cache:"));
        accept(&lb.results[0], &fb_, &rb.device_id, now, &vk, &SafetyPolicy::new(PathEnv::example("bob"))).unwrap();
        assert_eq!(b.quota().unwrap().trial_left, 3);
        assert_eq!(a.quota().unwrap().trial_left, 2);
        // 同一指纹再次 analyze 不扣费
        assert_eq!(a.analyze(&req).unwrap().charged, 0);

        // 额度用完返回 402
        let items: Vec<Item> = ["c1", "c2", "c3"].iter().map(|n| Item::from_finding(&finding("dicky", n, "cd"), &env)).collect();
        let items: Vec<Item> = items.into_iter().enumerate().map(|(i, mut it)| { it.fingerprint = format!("{}-{i}", it.fingerprint); it }).collect();
        let e = a.analyze(&ItemsRequest { client: client(&a, &ra.device_id), items }).unwrap_err();
        assert!(e.is_quota_exhausted(), "{e}");

        // 回流：调低门槛后 2 台设备执行 → 临时规则；2 台撤销 → 下线
        let mut t = st2.tun();
        t.provisional_quiet_hours = 0;
        t.provisional_min_devices = 2;
        t.retire_min_samples = 2;
        *st2.tunables.write().unwrap() = t;
        let fb = |id: &str, o: Outcome| Feedback {
            client: ClientInfo { device_id: id.into(), version: "0.2.0".into(), rulepack: String::new(), os: "10".into() },
            entries: vec![FeedbackEntry { item_id: item.item_id.clone(), fingerprint: item.fingerprint.clone(), source: "cache:x".into(), outcome: o }],
        };
        a.feedback(&fb(&ra.device_id, Outcome::Executed)).unwrap();
        a.feedback(&fb(&ra.device_id, Outcome::Executed)).unwrap(); // 重复反馈只计一次
        b.feedback(&fb(&rb.device_id, Outcome::Executed)).unwrap();
        let rep = rt.block_on(mowin_server::pipeline::run_hourly(&st2)).unwrap();
        assert_eq!(rep.provisional, 1);
        let lb = b.lookup(&ItemsRequest { client: client(&b, &rb.device_id), items: vec![item_b.clone()] }).unwrap();
        assert!(lb.results[0].body.source.starts_with("provisional:"), "{}", lb.results[0].body.source);

        a.feedback(&fb(&ra.device_id, Outcome::Undone)).unwrap();
        b.feedback(&fb(&rb.device_id, Outcome::Undone)).unwrap();
        let n = b.notices().unwrap();
        assert!(n.retired.iter().any(|r| r.fingerprint.as_deref() == Some(item.fingerprint.as_str())));
        assert!(n.retired.iter().any(|r| r.source == "cache:x"), "反馈过的来源要出现在下线通知里");
        let lb = b.lookup(&ItemsRequest { client: client(&b, &rb.device_id), items: vec![item_b.clone()] }).unwrap();
        assert_eq!(lb.misses.len(), 1, "下线后不再命中");

        // 管理后台：登录、看板、兑换码、规则流转
        rt.block_on(mowin_server::admin_api::create_admin(&st2.db, "root", "correct-horse-1", "admin")).unwrap();
        let ag = ureq::AgentBuilder::new().build();
        let err = ag.post(&format!("{base}/admin/api/login")).send_json(serde_json::json!({"username": "root", "password": "correct-horse-1"})).unwrap_err();
        assert!(matches!(err, ureq::Error::Status(403, _)), "无请求头被拒");
        let r = ag.post(&format!("{base}/admin/api/login")).set("x-mowin-admin", "1").send_json(serde_json::json!({"username": "root", "password": "correct-horse-1"})).unwrap();
        let cookie = r.header("set-cookie").unwrap().split(';').next().unwrap().to_string();
        let d: serde_json::Value = ag.get(&format!("{base}/admin/api/dashboard")).set("cookie", &cookie).call().unwrap().into_json().unwrap();
        assert_eq!(d["devices"], 2);
        let c: serde_json::Value = ag.post(&format!("{base}/admin/api/codes")).set("cookie", &cookie).set("x-mowin-admin", "1")
            .send_json(serde_json::json!({"kind": "credits", "amount": 10, "count": 2, "batch": "test"})).unwrap().into_json().unwrap();
        let code = c["codes"][0].as_str().unwrap().to_lowercase();
        let q = a.redeem(&code).unwrap();
        assert_eq!(q.credits, 10);
        assert!(a.redeem(&code).is_err(), "兑换码只能用一次");

        let rule = serde_json::json!({"rule": {"id": "R-T-0001", "name": "测试", "reason_zh": "测试规则", "verdict": "pup", "confidence": 0.9,
            "match": {"kinds": ["run_key"], "target": ["%APPDATA%\\zz\\*.exe"]}}, "steps": ["remove_entry", "quarantine_target"]});
        ag.post(&format!("{base}/admin/api/rules")).set("cookie", &cookie).set("x-mowin-admin", "1").send_json(rule).unwrap();
        for to in ["review", "gray"] {
            ag.post(&format!("{base}/admin/api/rules/R-T-0001/transition")).set("cookie", &cookie).set("x-mowin-admin", "1").send_json(serde_json::json!({"to": to})).unwrap();
        }
        let packs: serde_json::Value = ag.get(&format!("{base}/admin/api/rulepacks")).set("cookie", &cookie).call().unwrap().into_json().unwrap();
        let gray = packs["items"].as_array().unwrap().iter().find(|p| p["channel"] == "gray").unwrap();
        assert_eq!(gray["rule_count"], 38);
        let stable = packs["items"].as_array().unwrap().iter().find(|p| p["channel"] == "stable").unwrap();
        assert_eq!(stable["rule_count"], 37);
        let advice = a.advice().unwrap().verify(&vk).unwrap();
        assert!(advice.apps.iter().any(|x| x.id == "qihoo-360-safe"));
        // 前端页面已嵌入（或给出可操作的提示）
        let page = ag.get(&format!("{base}/admin/")).call();
        assert!(page.is_ok() || matches!(page, Err(ureq::Error::Status(404, _))));
    })
    .await
    .unwrap();
}
