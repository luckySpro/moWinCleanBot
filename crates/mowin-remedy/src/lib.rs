//! 修复执行器。
//!
//! 每个动作执行前写撤销记录，执行后立刻把日志原子写盘；文件只移入隔离区不删除。
//! 平台操作抽象为 [`SystemOps`]：Windows 上是 [`win::WinOps`]，测试中是 [`fake::FakeOps`]。

pub mod fake;
pub mod journal;
#[cfg(windows)]
pub mod win;

use journal::{Entry, EntryStatus, Session, Undo};
use mowin_core::action::BrowserSetting;
use mowin_core::{Action, SafetyPolicy};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub type OpResult<T> = Result<T, String>;

/// 注册表值备份。`vtype == None` 表示原来不存在。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegBackup {
    pub key: String,
    pub value: String,
    pub vtype: Option<u32>,
    pub bytes: Vec<u8>,
}

/// 平台操作。所有方法都只做一件事，不做判断；判断在执行器里。
pub trait SystemOps {
    fn suspend(&mut self, pid: u32) -> OpResult<()>;
    fn resume(&mut self, pid: u32) -> OpResult<()>;
    fn kill(&mut self, pid: u32) -> OpResult<()>;
    /// 该 PID 当前的映像路径；读不到时为 None。
    fn process_image(&self, pid: u32) -> Option<String>;

    fn reg_backup(&self, key: &str, value: &str) -> OpResult<RegBackup>;
    fn reg_restore(&mut self, b: &RegBackup) -> OpResult<()>;
    fn reg_delete(&mut self, key: &str, value: &str) -> OpResult<()>;
    fn reg_set_string(&mut self, key: &str, value: &str, data: &str) -> OpResult<()>;
    fn reg_set_dword(&mut self, key: &str, value: &str, data: u32) -> OpResult<()>;

    fn task_xml(&self, path: &str) -> OpResult<Vec<u8>>;
    fn task_set_enabled(&mut self, path: &str, enabled: bool) -> OpResult<()>;
    fn task_delete(&mut self, path: &str) -> OpResult<()>;
    fn task_recreate(&mut self, path: &str, xml: &[u8]) -> OpResult<()>;

    fn service_start_type(&self, name: &str) -> OpResult<u32>;
    fn service_set_start_type(&mut self, name: &str, start: u32) -> OpResult<()>;
    fn service_stop(&mut self, name: &str) -> OpResult<()>;
    /// 启动软件自己登记的卸载程序（不等待结束）。
    fn run_uninstaller(&mut self, key: &str) -> OpResult<()>;

    fn read_file(&self, path: &str) -> OpResult<Vec<u8>>;
    /// 原子写入（同目录临时文件 + 替换）。
    fn write_file(&mut self, path: &str, bytes: &[u8]) -> OpResult<()>;
    fn remove_file(&mut self, path: &str) -> OpResult<()>;
    fn sha256(&self, path: &str) -> OpResult<String>;

    fn hosts_path(&self) -> String;
    fn browser_prefs_path(&self, browser: &str, profile: &str) -> Option<String>;
    fn browser_running(&self, browser: &str) -> bool;
    fn proxy_key(&self) -> String;

    /// 创建系统还原点；系统关闭了还原功能时返回错误。
    fn create_restore_point(&mut self, description: &str) -> OpResult<()>;
}

/// 修复执行器配置。
pub struct Executor<'a, S: SystemOps> {
    pub ops: &'a mut S,
    pub policy: &'a SafetyPolicy,
    /// 隔离区目录（`%ProgramData%\moCleanBot\Quarantine`）。
    pub quarantine_dir: PathBuf,
    /// 日志目录（`%ProgramData%\moCleanBot\Journal`）。
    pub journal_dir: PathBuf,
}

/// 隔离文件的简单混淆，防止被误执行或被杀软反复报。不是加密。
const XOR: u8 = 0xA5;

impl<S: SystemOps> Executor<'_, S> {
    fn save(&mut self, s: &Session) {
        let path = self.journal_dir.join(format!("{}.json", s.id));
        if let Ok(b) = serde_json::to_vec_pretty(s) {
            if let Err(e) = self.ops.write_file(&path.to_string_lossy(), &b) {
                tracing::error!("撤销日志写入失败：{e}");
            }
        }
    }

    /// 执行一组动作。`label` 是给用户看的会话名。返回完整会话（含每步结果与撤销记录）。
    pub fn run(&mut self, label: &str, actions: Vec<Action>, restore_point: bool) -> Session {
        let mut s = Session::new(label);
        if restore_point {
            s.restore_point = match self.ops.create_restore_point(&format!("墨小净：{label}")) {
                Ok(()) => Some(true),
                Err(e) => {
                    s.notes.push(format!(
                        "系统还原点未创建：{e}；将只依靠墨小净自己的撤销记录"
                    ));
                    Some(false)
                }
            };
        }
        self.save(&s);
        for a in actions {
            let entry = match self.policy.check(&a) {
                Err(v) => Entry {
                    action: a,
                    status: EntryStatus::Skipped {
                        reason: v.to_string(),
                    },
                    undo: None,
                },
                Ok(()) => match self.apply(&a) {
                    Ok(undo) => Entry {
                        action: a,
                        status: EntryStatus::Done,
                        undo: Some(undo),
                    },
                    Err(e) => Entry {
                        action: a,
                        status: EntryStatus::Failed { reason: e },
                        undo: None,
                    },
                },
            };
            s.entries.push(entry);
            self.save(&s);
        }
        s
    }

    fn apply(&mut self, a: &Action) -> OpResult<Undo> {
        let ops = &mut *self.ops;
        // 扫描后 PID 可能已被系统分给别的程序，动手前核对映像路径
        if let Action::SuspendProcess { pid, image } | Action::KillProcess { pid, image } = a {
            if ops
                .process_image(*pid)
                .is_some_and(|now| !now.eq_ignore_ascii_case(image))
            {
                return Err("进程已退出，这个编号现在属于别的程序，未处理".into());
            }
        }
        Ok(match a {
            Action::SuspendProcess { pid, .. } => {
                ops.suspend(*pid)?;
                Undo::Resume { pid: *pid }
            }
            Action::ResumeProcess { pid, .. } => {
                ops.resume(*pid)?;
                Undo::Suspend { pid: *pid }
            }
            Action::KillProcess { pid, .. } => {
                ops.kill(*pid)?;
                Undo::Irreversible {
                    note: "进程已结束；重启电脑或重新打开程序即可".into(),
                }
            }
            Action::DeleteRegValue { key, value } | Action::RemoveBrowserPolicy { key, value } => {
                let b = ops.reg_backup(key, value)?;
                ops.reg_delete(key, value)?;
                Undo::Registry { backups: vec![b] }
            }
            Action::RestoreRegValue {
                key,
                value,
                default,
            } => {
                let b = ops.reg_backup(key, value)?;
                ops.reg_set_string(key, value, default)?;
                Undo::Registry { backups: vec![b] }
            }
            Action::DisableTask { path } => {
                ops.task_set_enabled(path, false)?;
                Undo::EnableTask { path: path.clone() }
            }
            Action::DeleteTask { path } => {
                let xml = ops.task_xml(path)?;
                ops.task_delete(path)?;
                Undo::RecreateTask {
                    path: path.clone(),
                    xml,
                }
            }
            // P1：删除服务以「禁用 + 停止」代替，保证可撤销；真正删除放到 P2
            Action::DisableService { name } | Action::DeleteService { name } => {
                let start = ops.service_start_type(name)?;
                ops.service_set_start_type(name, 4)?;
                let _ = ops.service_stop(name);
                Undo::ServiceStart {
                    name: name.clone(),
                    start,
                }
            }
            Action::SetServiceManual { name } => {
                let start = ops.service_start_type(name)?;
                ops.service_set_start_type(name, 3)?;
                Undo::ServiceStart {
                    name: name.clone(),
                    start,
                }
            }
            Action::RunUninstaller { key, .. } => {
                ops.run_uninstaller(key)?;
                Undo::Irreversible {
                    note: "已打开官方卸载程序；卸载后如需恢复请重新安装该软件".into(),
                }
            }
            Action::QuarantineFile {
                path,
                expect_sha256,
            } => {
                let actual = ops.sha256(path)?;
                if let Some(e) = expect_sha256 {
                    if !e.eq_ignore_ascii_case(&actual) {
                        return Err("文件已变化（哈希不一致），未隔离".into());
                    }
                }
                let bytes = ops.read_file(path)?;
                let id = uuid::Uuid::new_v4().to_string();
                let qpath = self
                    .quarantine_dir
                    .join(format!("{id}.bin"))
                    .to_string_lossy()
                    .to_string();
                let obf: Vec<u8> = bytes.iter().map(|b| b ^ XOR).collect();
                ops.write_file(&qpath, &obf)?;
                // 写入后核对再删除原文件
                let back: Vec<u8> = ops.read_file(&qpath)?.iter().map(|b| b ^ XOR).collect();
                if back != bytes {
                    let _ = ops.remove_file(&qpath);
                    return Err("隔离区写入校验失败".into());
                }
                ops.remove_file(path)?;
                Undo::Unquarantine {
                    original: path.clone(),
                    stored: qpath,
                    sha256: actual,
                }
            }
            Action::FixShortcutArgs { path } => {
                let old = ops.read_file(path)?;
                let new = fix_shortcut(&old)?;
                ops.write_file(path, &new)?;
                Undo::FileContent {
                    path: path.clone(),
                    bytes: old,
                }
            }
            Action::ResetBrowserSetting {
                browser,
                profile,
                setting,
            } => {
                let (path, old) = self.browser_prefs(browser, profile)?;
                let key = match setting {
                    BrowserSetting::Homepage => "homepage",
                    BrowserSetting::NewTab => "new_tab",
                    BrowserSetting::Search => "search",
                    BrowserSetting::StartupUrls => "startup_urls",
                };
                let new = reset_browser(&old, key)?;
                self.ops.write_file(&path, new.as_bytes())?;
                Undo::FileContent {
                    path,
                    bytes: old.into_bytes(),
                }
            }
            Action::RemoveBrowserExtension {
                browser,
                profile,
                extension_id,
            } => {
                let (path, old) = self.browser_prefs(browser, profile)?;
                let new = remove_extension(&old, extension_id)?;
                self.ops.write_file(&path, new.as_bytes())?;
                Undo::FileContent {
                    path,
                    bytes: old.into_bytes(),
                }
            }
            Action::ResetProxy => {
                let key = ops.proxy_key();
                let backups = ["ProxyEnable", "ProxyServer", "AutoConfigURL"]
                    .iter()
                    .map(|v| ops.reg_backup(&key, v))
                    .collect::<OpResult<Vec<_>>>()?;
                ops.reg_set_dword(&key, "ProxyEnable", 0)?;
                let _ = ops.reg_delete(&key, "AutoConfigURL");
                Undo::Registry { backups }
            }
            Action::RestoreHostsEntry { line } => {
                let path = ops.hosts_path();
                let old = ops.read_file(&path)?;
                let text = String::from_utf8_lossy(&old).to_string();
                ops.write_file(&path, remove_hosts_line(&text, line).as_bytes())?;
                Undo::FileContent { path, bytes: old }
            }
            Action::RemoveWmiSubscription { .. } | Action::RemoveRootCert { .. } => {
                return Err("第一期暂不支持此操作，已跳过".into())
            }
        })
    }

    fn browser_prefs(&mut self, browser: &str, profile: &str) -> OpResult<(String, String)> {
        if self.ops.browser_running(browser) {
            return Err(format!(
                "请先关闭 {browser} 再修复（浏览器运行时会覆盖设置）"
            ));
        }
        let path = self
            .ops
            .browser_prefs_path(browser, profile)
            .ok_or("找不到浏览器配置文件")?;
        let old =
            String::from_utf8(self.ops.read_file(&path)?).map_err(|_| "浏览器配置不是 UTF-8")?;
        Ok((path, old))
    }

    /// 撤销整个会话（倒序）。已撤销或无撤销记录的条目跳过。
    pub fn undo(&mut self, s: &mut Session) -> Vec<String> {
        let mut errors = vec![];
        for i in (0..s.entries.len()).rev() {
            if s.entries[i].status != EntryStatus::Done {
                continue;
            }
            let Some(u) = s.entries[i].undo.clone() else {
                continue;
            };
            if matches!(u, Undo::Irreversible { .. }) {
                continue;
            }
            match self.undo_one(&u) {
                Ok(()) => s.entries[i].status = EntryStatus::Undone,
                Err(e) => errors.push(format!("{}：{e}", s.entries[i].action.describe_zh())),
            }
            self.save(s);
        }
        errors
    }

    /// 撤销单条。
    pub fn undo_entry(&mut self, s: &mut Session, index: usize) -> OpResult<()> {
        let e = s.entries.get(index).ok_or("无此条目")?;
        if e.status != EntryStatus::Done {
            return Err("该条目不需要撤销".into());
        }
        let u = e.undo.clone().ok_or("该条目没有撤销记录")?;
        self.undo_one(&u)?;
        s.entries[index].status = EntryStatus::Undone;
        self.save(s);
        Ok(())
    }

    fn undo_one(&mut self, u: &Undo) -> OpResult<()> {
        let ops = &mut *self.ops;
        match u {
            Undo::Resume { pid } => ops.resume(*pid),
            Undo::Suspend { pid } => ops.suspend(*pid),
            Undo::Irreversible { note } => Err(note.clone()),
            Undo::Registry { backups } => backups.iter().try_for_each(|b| ops.reg_restore(b)),
            Undo::EnableTask { path } => ops.task_set_enabled(path, true),
            Undo::RecreateTask { path, xml } => ops.task_recreate(path, xml),
            Undo::ServiceStart { name, start } => ops.service_set_start_type(name, *start),
            Undo::Unquarantine {
                original,
                stored,
                sha256,
            } => {
                let bytes: Vec<u8> = ops.read_file(stored)?.iter().map(|b| b ^ XOR).collect();
                ops.write_file(original, &bytes)?;
                if !ops.sha256(original)?.eq_ignore_ascii_case(sha256) {
                    return Err("恢复后的文件哈希不一致".into());
                }
                ops.remove_file(stored)
            }
            Undo::FileContent { path, bytes } => ops.write_file(path, bytes),
        }
    }
}

fn fix_shortcut(old: &[u8]) -> OpResult<Vec<u8>> {
    mowin_win::lnk::strip_url_arguments(old)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "快捷方式中没有网址参数".into())
}

fn reset_browser(old: &str, key: &str) -> OpResult<String> {
    mowin_win::browser::chromium_reset(old, key).map_err(|e| e.to_string())
}

fn remove_extension(old: &str, id: &str) -> OpResult<String> {
    mowin_win::browser::chromium_remove_extension(old, id).map_err(|e| e.to_string())
}

fn remove_hosts_line(content: &str, line: &str) -> String {
    mowin_win::hosts::remove_line(content, line)
}
