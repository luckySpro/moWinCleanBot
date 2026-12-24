//! Windows 上的 [`SystemOps`] 实现。

use crate::{OpResult, RegBackup, SystemOps};
use mowin_win::sys::{process, registry, services, tasks};
use std::path::{Path, PathBuf};

fn e<E: std::fmt::Display>(x: E) -> String {
    x.to_string()
}

#[derive(Default)]
pub struct WinOps {
    /// 临时目录，用于重建计划任务时存放 XML。
    pub temp_dir: PathBuf,
}

/// 浏览器名 → (用户数据目录, 是否在 Roaming, 进程名)。
fn browser_info(browser: &str) -> Option<(&'static str, bool, &'static str)> {
    Some(match browser {
        "chrome" => (r"Google\Chrome\User Data", false, "chrome.exe"),
        "edge" => (r"Microsoft\Edge\User Data", false, "msedge.exe"),
        "brave" => (r"BraveSoftware\Brave-Browser\User Data", false, "brave.exe"),
        "360se" => (r"360se6\User Data", true, "360se.exe"),
        "360chrome" => (r"360Chrome\Chrome\User Data", false, "360chrome.exe"),
        "qqbrowser" => (r"Tencent\QQBrowser\User Data", false, "qqbrowser.exe"),
        _ => return None,
    })
}

impl SystemOps for WinOps {
    fn suspend(&mut self, pid: u32) -> OpResult<()> {
        match process::suspend(pid).map_err(e)? {
            0 => Err("没有可挂起的线程（权限不足或进程已退出）".into()),
            _ => Ok(()),
        }
    }
    fn resume(&mut self, pid: u32) -> OpResult<()> {
        process::resume(pid).map(|_| ()).map_err(e)
    }
    fn kill(&mut self, pid: u32) -> OpResult<()> {
        process::kill(pid).map_err(e)
    }
    fn process_image(&self, pid: u32) -> Option<String> {
        process::image_path(pid)
    }
    fn reg_backup(&self, key: &str, value: &str) -> OpResult<RegBackup> {
        let b = registry::backup_value(key, value).map_err(e)?;
        Ok(RegBackup {
            key: b.key,
            value: b.value,
            vtype: b.vtype,
            bytes: b.bytes,
        })
    }
    fn reg_restore(&mut self, b: &RegBackup) -> OpResult<()> {
        registry::restore_value(&registry::ValueBackup {
            key: b.key.clone(),
            value: b.value.clone(),
            vtype: b.vtype,
            bytes: b.bytes.clone(),
        })
        .map_err(e)
    }
    fn reg_delete(&mut self, key: &str, value: &str) -> OpResult<()> {
        registry::delete_value(key, value).map_err(e)
    }
    fn reg_set_string(&mut self, key: &str, value: &str, data: &str) -> OpResult<()> {
        registry::set_string(key, value, data).map_err(e)
    }
    fn reg_set_dword(&mut self, key: &str, value: &str, data: u32) -> OpResult<()> {
        registry::set_dword(key, value, data).map_err(e)
    }
    fn task_xml(&self, path: &str) -> OpResult<Vec<u8>> {
        tasks::read_xml(path).map_err(e)
    }
    fn task_set_enabled(&mut self, path: &str, enabled: bool) -> OpResult<()> {
        if enabled {
            tasks::enable(path)
        } else {
            tasks::disable(path)
        }
        .map_err(e)
    }
    fn task_delete(&mut self, path: &str) -> OpResult<()> {
        tasks::delete(path).map_err(e)
    }
    fn task_recreate(&mut self, path: &str, xml: &[u8]) -> OpResult<()> {
        let f = self
            .temp_dir
            .join(format!("task-{}.xml", uuid::Uuid::new_v4()));
        std::fs::write(&f, xml).map_err(e)?;
        let r = tasks::recreate(path, &f).map_err(e);
        let _ = std::fs::remove_file(f);
        r
    }
    fn service_start_type(&self, name: &str) -> OpResult<u32> {
        services::start_type(name).ok_or_else(|| format!("读取服务 {name} 失败"))
    }
    fn service_set_start_type(&mut self, name: &str, start: u32) -> OpResult<()> {
        services::set_start_type(name, start).map_err(e)
    }
    fn service_stop(&mut self, name: &str) -> OpResult<()> {
        services::stop(name).map_err(e)
    }
    fn run_uninstaller(&mut self, key: &str) -> OpResult<()> {
        let cmd = registry::uninstall_command(key).map_err(e)?;
        let (exe, args) = mowin_win::cmdline::split_command(&cmd).ok_or("卸载命令格式无法识别")?;
        if !Path::new(&exe).is_file()
            && !exe.eq_ignore_ascii_case("msiexec.exe")
            && !exe.eq_ignore_ascii_case("msiexec")
        {
            return Err(format!("卸载程序不存在：{exe}"));
        }
        use std::os::windows::process::CommandExt;
        std::process::Command::new(&exe)
            .raw_arg(args)
            .spawn()
            .map(|_| ())
            .map_err(e)
    }
    fn read_file(&self, path: &str) -> OpResult<Vec<u8>> {
        std::fs::read(path).map_err(e)
    }
    fn write_file(&mut self, path: &str, bytes: &[u8]) -> OpResult<()> {
        let p = Path::new(path);
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir).map_err(e)?;
        }
        let tmp = p.with_extension(format!("mowin-{}.tmp", std::process::id()));
        std::fs::write(&tmp, bytes).map_err(e)?;
        std::fs::rename(&tmp, p).map_err(|x| {
            let _ = std::fs::remove_file(&tmp);
            e(x)
        })
    }
    fn remove_file(&mut self, path: &str) -> OpResult<()> {
        std::fs::remove_file(path).map_err(e)
    }
    fn sha256(&self, path: &str) -> OpResult<String> {
        mowin_win::sha256_file(Path::new(path)).map_err(e)
    }
    fn hosts_path(&self) -> String {
        mowin_win::sys::scan::hosts_path()
            .to_string_lossy()
            .into_owned()
    }
    fn browser_prefs_path(&self, browser: &str, profile: &str) -> Option<String> {
        let (rel, roaming, _) = browser_info(browser)?;
        let base = std::env::var(if roaming { "APPDATA" } else { "LOCALAPPDATA" }).ok()?;
        Some(
            Path::new(&base)
                .join(rel)
                .join(profile)
                .join("Preferences")
                .to_string_lossy()
                .into_owned(),
        )
    }
    fn browser_running(&self, browser: &str) -> bool {
        let Some((_, _, exe)) = browser_info(browser) else {
            return false;
        };
        process::list()
            .unwrap_or_default()
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(exe))
    }
    fn proxy_key(&self) -> String {
        registry::INTERNET_SETTINGS.into()
    }
    fn create_restore_point(&mut self, description: &str) -> OpResult<()> {
        restore_point(description)
    }
}

/// 调用 SRSetRestorePointW 创建「修改设置」类型的还原点。
fn restore_point(description: &str) -> OpResult<()> {
    use windows::Win32::System::Restore::{
        SRSetRestorePointW, BEGIN_SYSTEM_CHANGE, MODIFY_SETTINGS, RESTOREPOINTINFOW, STATEMGRSTATUS,
    };
    let mut info = RESTOREPOINTINFOW {
        dwEventType: BEGIN_SYSTEM_CHANGE,
        dwRestorePtType: MODIFY_SETTINGS,
        llSequenceNumber: 0,
        ..Default::default()
    };
    let mut desc = [0u16; 256];
    for (i, c) in description.encode_utf16().take(desc.len() - 1).enumerate() {
        desc[i] = c;
    }
    info.szDescription = desc;
    let mut status = STATEMGRSTATUS::default();
    let ok = unsafe { SRSetRestorePointW(&info, &mut status) };
    if ok.as_bool() {
        Ok(())
    } else {
        Err(match status.nStatus.0 {
            1058 => "系统还原已被关闭".into(),
            0x800 => "系统 24 小时内已创建过还原点".into(),
            c => format!("创建还原点失败（{c}）"),
        })
    }
}
