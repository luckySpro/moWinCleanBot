use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 扫描位置类型，对应 PLAN §4.3 的 9 类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Process,
    Module,
    RunKey,
    StartupFolder,
    Winlogon,
    AppInitDll,
    Ifeo,
    ScheduledTask,
    Service,
    BrowserSetting,
    BrowserExtension,
    BrowserPolicy,
    Shortcut,
    Proxy,
    Hosts,
    WmiSubscription,
    RootCert,
    /// 已安装的软件（卸载信息注册表项）。
    InstalledProgram,
}

impl ItemKind {
    /// 是否属于持久化位置（出现在这里且无签名时值得求助云端）。
    pub fn is_persistence(self) -> bool {
        !matches!(self, ItemKind::Process | ItemKind::Module)
    }

    /// 界面显示用的中文类别。
    pub fn label_zh(self) -> &'static str {
        match self {
            ItemKind::Process => "进程",
            ItemKind::Module => "注入模块",
            ItemKind::RunKey | ItemKind::StartupFolder | ItemKind::Winlogon => "启动项",
            ItemKind::AppInitDll | ItemKind::Ifeo => "系统劫持",
            ItemKind::ScheduledTask => "计划任务",
            ItemKind::Service => "服务",
            ItemKind::BrowserSetting | ItemKind::BrowserExtension | ItemKind::BrowserPolicy => {
                "浏览器"
            }
            ItemKind::Shortcut => "快捷方式",
            ItemKind::Proxy | ItemKind::Hosts => "网络",
            ItemKind::WmiSubscription => "WMI 订阅",
            ItemKind::RootCert => "根证书",
            ItemKind::InstalledProgram => "已安装软件",
        }
    }
}

/// 文件的数字签名状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Signature {
    /// 未检查（例如文件不存在或无权限）。
    #[default]
    Unknown,
    /// 没有签名。
    Unsigned,
    /// 签名有效，`signer` 是证书主体名称。
    Valid { signer: String },
    /// 有签名但校验失败（被篡改、过期且无时间戳等）。
    Invalid { reason: String },
}

impl Signature {
    pub fn signer(&self) -> Option<&str> {
        match self {
            Signature::Valid { signer } => Some(signer),
            _ => None,
        }
    }
}

/// 一个扫描发现项。`location` 唯一标识它在系统中的位置（注册表值、任务路径、服务名……），
/// `target` 是它指向的可执行文件（如果有）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub id: String,
    pub kind: ItemKind,
    /// 位置，如 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\PopNews`、`\Microsoft\Windows\UpdateSvcX`。
    pub location: String,
    /// 显示名（服务显示名、任务名、扩展名等）。
    pub name: String,
    /// 指向的文件，已展开环境变量的真实路径。
    pub target: Option<String>,
    /// 命令行或参数。
    pub command_line: Option<String>,
    #[serde(default)]
    pub signature: Signature,
    pub sha256: Option<String>,
    pub product: Option<String>,
    /// 额外字段：触发器、启动类型、主页网址、进程 PID 等。
    #[serde(default)]
    pub extra: BTreeMap<String, String>,
}

impl Finding {
    pub fn new(kind: ItemKind, location: impl Into<String>, name: impl Into<String>) -> Self {
        let location = location.into();
        Finding {
            id: format!("{:?}:{}", kind, location).to_lowercase(),
            kind,
            location,
            name: name.into(),
            target: None,
            command_line: None,
            signature: Signature::Unknown,
            sha256: None,
            product: None,
            extra: BTreeMap::new(),
        }
    }

    /// 云端共享知识库使用的「应用指纹」：签名者 + 产品名 + 哈希。
    pub fn fingerprint(&self) -> String {
        format!(
            "sha256:{}|signer:{}|product:{}",
            self.sha256.as_deref().unwrap_or("-"),
            self.signature.signer().unwrap_or("none"),
            self.product.as_deref().unwrap_or(&self.name)
        )
    }
}

/// 判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// 正常。
    Benign,
    /// 正常但可以优化（如家用用不到的系统服务）。是否默认勾选由规则决定。
    Tweak,
    /// 本地无法判定，需要向云端求助。
    Unknown,
    /// 可疑：默认不勾选，用户自己决定。
    Suspicious,
    /// 推广软件（PUP）：默认不勾选。
    Pup,
    /// 恶意：默认勾选。
    Malicious,
}

impl Verdict {
    /// 修复方案里是否默认勾选。
    pub fn checked_by_default(self) -> bool {
        matches!(self, Verdict::Malicious)
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Verdict::Benign => "正常",
            Verdict::Tweak => "可优化",
            Verdict::Unknown => "待云端分析",
            Verdict::Suspicious => "可疑",
            Verdict::Pup => "推广软件",
            Verdict::Malicious => "恶意",
        }
    }
}
