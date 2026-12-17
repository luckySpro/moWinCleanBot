//! 应用档案：每个应用的处置建议（如捆绑推广型安全软件的卸载建议、可关闭的系统服务），签名后下发给客户端。

use crate::state::AppState;
use crate::util::now;
use mowin_proto::api::{AdviceList, AppAdvice, SignedAdvice};
use sqlx::SqlitePool;

pub const CATEGORIES: &[(&str, &str)] = &[
    ("rogue_security", "捆绑推广型安全软件"),
    ("pup", "推广软件"),
    ("adware", "广告弹窗"),
    ("bloatware", "预装/冗余软件"),
    ("optional_system", "可关闭的系统组件"),
    ("other", "其他"),
];

pub const RECOMMENDATIONS: &[&str] = &["uninstall", "disable", "keep", "info"];

#[derive(sqlx::FromRow)]
pub struct AppRow {
    pub id: String,
    pub name: String,
    pub category: String,
    pub signers: String,
    pub images: String,
    pub services: String,
    pub advice_zh: String,
    pub uninstall_zh: String,
    pub recommendation: String,
    pub enabled: i64,
    pub updated_at: i64,
}

impl AppRow {
    pub fn advice(&self) -> AppAdvice {
        AppAdvice {
            id: self.id.clone(),
            name: self.name.clone(),
            category: self.category.clone(),
            signers: serde_json::from_str(&self.signers).unwrap_or_default(),
            images: serde_json::from_str(&self.images).unwrap_or_default(),
            services: serde_json::from_str(&self.services).unwrap_or_default(),
            advice_zh: self.advice_zh.clone(),
            uninstall_zh: self.uninstall_zh.clone(),
            recommendation: self.recommendation.clone(),
        }
    }
}

pub fn validate(a: &AppAdvice) -> Result<(), String> {
    if a.id.trim().is_empty()
        || !a
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("ID 只能包含字母、数字、- 和 _".into());
    }
    if a.name.trim().is_empty() || a.advice_zh.trim().is_empty() {
        return Err("名称和处置说明不能为空".into());
    }
    if !CATEGORIES.iter().any(|(c, _)| *c == a.category) {
        return Err("未知的分类".into());
    }
    if !RECOMMENDATIONS.contains(&a.recommendation.as_str()) {
        return Err("未知的建议类型".into());
    }
    if a.signers.is_empty() && a.images.is_empty() && a.services.is_empty() {
        return Err("至少填写一个签名者、进程名或服务名用于识别".into());
    }
    Ok(())
}

pub async fn upsert(db: &SqlitePool, a: &AppAdvice, enabled: bool) -> sqlx::Result<()> {
    let t = now();
    let lower = |v: &Vec<String>| {
        serde_json::to_string(
            &v.iter()
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>(),
        )
        .unwrap_or_default()
    };
    sqlx::query(
        "INSERT INTO apps(id, name, category, signers, images, services, advice_zh, uninstall_zh, recommendation, enabled, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, category = excluded.category, signers = excluded.signers, images = excluded.images,
           services = excluded.services, advice_zh = excluded.advice_zh, uninstall_zh = excluded.uninstall_zh,
           recommendation = excluded.recommendation, enabled = excluded.enabled, updated_at = excluded.updated_at",
    )
    .bind(&a.id)
    .bind(&a.name)
    .bind(&a.category)
    .bind(serde_json::to_string(&a.signers).unwrap_or_default())
    .bind(lower(&a.images))
    .bind(lower(&a.services))
    .bind(&a.advice_zh)
    .bind(&a.uninstall_zh)
    .bind(&a.recommendation)
    .bind(enabled as i64)
    .bind(t)
    .bind(t)
    .execute(db)
    .await?;
    Ok(())
}

pub async fn signed(st: &AppState) -> anyhow::Result<SignedAdvice> {
    let rows: Vec<AppRow> = sqlx::query_as("SELECT id, name, category, signers, images, services, advice_zh, uninstall_zh, recommendation, enabled, updated_at FROM apps WHERE enabled = 1 ORDER BY category, id")
        .fetch_all(&st.db)
        .await?;
    let version = rows.iter().map(|r| r.updated_at).max().unwrap_or(0) as u64;
    Ok(AdviceList {
        version,
        apps: rows.iter().map(AppRow::advice).collect(),
    }
    .sign(&st.key, &st.config.key_id))
}

fn a(
    id: &str,
    name: &str,
    cat: &str,
    signers: &[&str],
    images: &[&str],
    services: &[&str],
    advice: &str,
    uninstall: &str,
    rec: &str,
) -> AppAdvice {
    let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect();
    AppAdvice {
        id: id.into(),
        name: name.into(),
        category: cat.into(),
        signers: v(signers),
        images: v(images),
        services: v(services),
        advice_zh: advice.into(),
        uninstall_zh: uninstall.into(),
        recommendation: rec.into(),
    }
}

/// 默认档案，管理后台可增删改。用词保持客观。
pub fn defaults() -> Vec<AppAdvice> {
    const SEC_UNINSTALL: &str = "1. 先在软件自己的设置里关闭「开机自启」和「自我保护」；2. 打开「设置 → 应用 → 已安装的应用」找到它卸载，卸载向导里拒绝「保留」「修复」等挽留选项；3. 重启后让墨小净再扫一遍，清理残留的服务和计划任务。Windows 自带的 Microsoft Defender 会在卸载后自动启用。";
    vec![
        a("qihoo-360-safe", "360 安全卫士", "rogue_security", &["Beijing Qihu Technology Co., Ltd."], &["360tray.exe", "360safe.exe", "zhudongfangyu.exe"], &["zhudongfangyu", "360rp"], "常驻进程多、弹窗和捆绑推广较多，与其他安全软件同时运行会明显拖慢开机和日常速度。Windows 10/11 自带的 Microsoft Defender 已能满足日常防护。", SEC_UNINSTALL, "uninstall"),
        a("qihoo-360-sd", "360 杀毒", "rogue_security", &["Beijing Qihu Technology Co., Ltd."], &["360sd.exe", "360rps.exe"], &["360rp"], "与 Microsoft Defender 功能重复，实时监控会额外占用磁盘和内存，并带有推广弹窗。", SEC_UNINSTALL, "uninstall"),
        a("kingsoft-duba", "金山毒霸", "rogue_security", &[], &["kxetray.exe", "kxescore.exe"], &["kxescore"], "常驻进程和推广弹窗较多，与系统自带防护功能重复。", SEC_UNINSTALL, "uninstall"),
        a("2345-safe", "2345 安全卫士 / 2345 系列", "rogue_security", &[], &["2345safetray.exe", "2345rtprotect.exe", "2345mpcsafe.exe"], &[], "常见于捆绑安装，会修改浏览器主页并推送广告。", SEC_UNINSTALL, "uninstall"),
        a("ludashi", "鲁大师", "pup", &[], &["computerz_cn.exe", "ludashi.exe"], &[], "常驻托盘并推送资讯弹窗；只在需要跑分或查看硬件信息时临时使用即可。", "在「设置 → 应用」里卸载；如需查看硬件信息，可用系统自带的「系统信息」。", "uninstall"),
        a("win-diagtrack", "Windows 遥测服务（DiagTrack）", "optional_system", &["Microsoft Windows"], &[], &["diagtrack"], "向微软上传使用数据，后台会周期性占用磁盘和网络。关闭不影响系统正常使用和更新。", "", "disable"),
        a("win-sysmain", "SysMain（超级预读）", "optional_system", &["Microsoft Windows"], &[], &["sysmain"], "在机械硬盘上有加速作用；如果系统盘是固态硬盘且开机后磁盘长时间 100%，可以关闭。", "", "info"),
        a("win-search-index", "Windows Search 索引", "optional_system", &["Microsoft Windows"], &[], &["wsearch"], "为开始菜单和文件搜索建立索引，刚装系统或大量拷贝文件后会持续占用磁盘。不常用文件搜索时可以关闭，关闭后搜索会变慢。", "", "info"),
        a("win-xbox", "Xbox 相关服务", "optional_system", &["Microsoft Windows"], &[], &["xblauthmanager", "xblgamesave", "xboxnetapisvc", "xboxgipsvc"], "不玩 Xbox / Game Pass 游戏时可以关闭。", "", "disable"),
        a("win-fax", "传真服务（Fax）", "optional_system", &["Microsoft Windows"], &[], &["fax"], "几乎没有家庭用户使用传真，可以关闭。", "", "disable"),
        a("win-print-spooler", "打印后台处理程序（Spooler）", "optional_system", &["Microsoft Windows"], &[], &["spooler"], "没有打印机时可以关闭；有打印机时请保留。", "", "info"),
    ]
}

pub async fn seed(db: &SqlitePool) -> anyhow::Result<()> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM apps")
        .fetch_one(db)
        .await?;
    if n == 0 {
        for x in defaults() {
            validate(&x).map_err(anyhow::Error::msg)?;
            upsert(db, &x, true).await?;
        }
    }
    Ok(())
}
