//! 修复动作 DSL（PLAN §4.5）。规则和 AI 只能输出这里定义的动作，客户端不执行任何任意命令。

use serde::{Deserialize, Serialize};

/// 浏览器可被重置的设置。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserSetting {
    Homepage,
    NewTab,
    Search,
    StartupUrls,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    SuspendProcess {
        pid: u32,
        image: String,
    },
    ResumeProcess {
        pid: u32,
        image: String,
    },
    KillProcess {
        pid: u32,
        image: String,
    },
    /// 删除注册表值，`key` 为完整键路径（HKLM\…），`value` 为值名。
    DeleteRegValue {
        key: String,
        value: String,
    },
    /// 把注册表值恢复为默认值（如 Winlogon\Shell = explorer.exe）。
    RestoreRegValue {
        key: String,
        value: String,
        default: String,
    },
    DisableTask {
        path: String,
    },
    DeleteTask {
        path: String,
    },
    DisableService {
        name: String,
    },
    DeleteService {
        name: String,
    },
    /// 移入隔离区；`expect_sha256` 不一致时拒绝执行。
    QuarantineFile {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expect_sha256: Option<String>,
    },
    /// 去掉快捷方式目标后面追加的网址等参数。
    FixShortcutArgs {
        path: String,
    },
    ResetBrowserSetting {
        browser: String,
        profile: String,
        setting: BrowserSetting,
    },
    RemoveBrowserExtension {
        browser: String,
        profile: String,
        extension_id: String,
    },
    RemoveBrowserPolicy {
        key: String,
        value: String,
    },
    /// 把服务启动方式改为「手动」（需要时仍可由系统拉起）。
    SetServiceManual {
        name: String,
    },
    /// 运行软件自己登记的卸载程序。`key` 是卸载信息注册表键，卸载命令由助手从注册表读取，不接受外部命令。
    RunUninstaller {
        key: String,
        display_name: String,
    },
    ResetProxy,
    RestoreHostsEntry {
        line: String,
    },
    RemoveWmiSubscription {
        consumer: String,
    },
    RemoveRootCert {
        thumbprint: String,
    },
}

impl Action {
    /// 是否可以不经备份直接逆转（挂起/恢复）。
    pub fn is_trivially_reversible(&self) -> bool {
        matches!(
            self,
            Action::SuspendProcess { .. } | Action::ResumeProcess { .. }
        )
    }

    /// 是否具有破坏性（删除类）。离线/低置信度时只允许非破坏性动作。
    pub fn is_destructive(&self) -> bool {
        matches!(
            self,
            Action::KillProcess { .. }
                | Action::RunUninstaller { .. }
                | Action::DeleteRegValue { .. }
                | Action::DeleteTask { .. }
                | Action::DeleteService { .. }
                | Action::RemoveBrowserExtension { .. }
                | Action::RemoveWmiSubscription { .. }
                | Action::RemoveRootCert { .. }
        )
    }

    /// 对应的保守替代动作（禁用而不删除）。
    pub fn conservative(&self) -> Option<Action> {
        match self {
            Action::DeleteTask { path } => Some(Action::DisableTask { path: path.clone() }),
            Action::DeleteService { name } => Some(Action::DisableService { name: name.clone() }),
            Action::KillProcess { pid, image } => Some(Action::SuspendProcess {
                pid: *pid,
                image: image.clone(),
            }),
            a if !a.is_destructive() => Some(a.clone()),
            _ => None,
        }
    }

    pub fn describe_zh(&self) -> String {
        match self {
            Action::SuspendProcess { image, .. } => format!("挂起进程 {image}"),
            Action::ResumeProcess { image, .. } => format!("恢复进程 {image}"),
            Action::KillProcess { image, .. } => format!("结束进程 {image}"),
            Action::DeleteRegValue { key, value } => format!("删除注册表值 {key}\\{value}"),
            Action::RestoreRegValue {
                key,
                value,
                default,
            } => format!("恢复 {key}\\{value} 为 {default}"),
            Action::DisableTask { path } => format!("禁用计划任务 {path}"),
            Action::DeleteTask { path } => format!("删除计划任务 {path}"),
            Action::DisableService { name } => format!("禁用服务 {name}"),
            Action::DeleteService { name } => format!("删除服务 {name}"),
            Action::QuarantineFile { path, .. } => format!("隔离文件 {path}"),
            Action::FixShortcutArgs { path } => format!("修复快捷方式 {path}"),
            Action::ResetBrowserSetting {
                browser, setting, ..
            } => format!("重置 {browser} 的 {setting:?}"),
            Action::RemoveBrowserExtension {
                browser,
                extension_id,
                ..
            } => format!("移除 {browser} 扩展 {extension_id}"),
            Action::RemoveBrowserPolicy { key, value } => format!("移除浏览器策略 {key}\\{value}"),
            Action::SetServiceManual { name } => format!("把服务 {name} 改为手动启动"),
            Action::RunUninstaller { display_name, .. } => {
                format!("打开 {display_name} 的官方卸载程序")
            }
            Action::ResetProxy => "重置系统代理".into(),
            Action::RestoreHostsEntry { line } => format!("移除 hosts 条目 {line}"),
            Action::RemoveWmiSubscription { consumer } => format!("移除 WMI 订阅 {consumer}"),
            Action::RemoveRootCert { thumbprint } => format!("移除根证书 {thumbprint}"),
        }
    }
}

/// 针对一个发现项的修复计划。
pub type Plan = Vec<Action>;
