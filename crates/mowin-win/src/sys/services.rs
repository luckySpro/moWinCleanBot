//! 服务：从注册表枚举（比 SCM 更全，能看到 ServiceDll），通过 SCM 修改。

use super::wide;
use crate::cmdline::system_target_of;
use mowin_core::model::{Finding, ItemKind};
use windows::core::PCWSTR;
use windows::Win32::System::Services::*;
use winreg::enums::*;
use winreg::RegKey;

const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";

fn start_name(s: u32) -> &'static str {
    match s {
        0 => "boot",
        1 => "system",
        2 => "auto",
        3 => "manual",
        4 => "disabled",
        _ => "unknown",
    }
}

pub fn scan(lookup: &dyn Fn(&str) -> Option<String>) -> Vec<Finding> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(root) = hklm.open_subkey_with_flags(SERVICES, KEY_READ) else {
        return vec![];
    };
    let mut out = vec![];
    for name in root.enum_keys().flatten() {
        let Ok(k) = root.open_subkey(&name) else {
            continue;
        };
        let ty: u32 = k.get_value("Type").unwrap_or(0);
        // 只看 Win32 服务（0x10 独立进程、0x20 共享进程），驱动留给后续版本
        if ty & 0x30 == 0 {
            continue;
        }
        let Ok(image) = k.get_value::<String, _>("ImagePath") else {
            continue;
        };
        let start: u32 = k.get_value("Start").unwrap_or(3);
        let display: String = k.get_value("DisplayName").unwrap_or_else(|_| name.clone());
        let dll: Option<String> = k
            .open_subkey("Parameters")
            .ok()
            .and_then(|p| p.get_value("ServiceDll").ok());
        let mut f = Finding::new(
            ItemKind::Service,
            format!("service:{name}"),
            if display.starts_with('@') {
                name.clone()
            } else {
                display
            },
        );
        f.command_line = Some(image.clone());
        f.target = dll
            .as_deref()
            .and_then(|d| system_target_of(d, lookup))
            .or_else(|| system_target_of(&image, lookup));
        f.extra.insert("service_name".into(), name.clone());
        f.extra
            .insert("start_type".into(), start_name(start).into());
        out.push(f);
    }
    out
}

struct Sc(SC_HANDLE);
impl Drop for Sc {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

fn open(name: &str, access: u32) -> windows::core::Result<(Sc, Sc)> {
    unsafe {
        let scm = Sc(OpenSCManagerW(
            PCWSTR::null(),
            PCWSTR::null(),
            SC_MANAGER_CONNECT,
        )?);
        let w = wide(name);
        let svc = Sc(OpenServiceW(scm.0, PCWSTR(w.as_ptr()), access)?);
        Ok((scm, svc))
    }
}

/// 读当前启动类型（0–4），用于撤销。
pub fn start_type(name: &str) -> Option<u32> {
    let k = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(format!(r"{SERVICES}\{name}"))
        .ok()?;
    k.get_value("Start").ok()
}

pub fn set_start_type(name: &str, start: u32) -> windows::core::Result<()> {
    let (_scm, svc) = open(name, SERVICE_CHANGE_CONFIG)?;
    unsafe {
        ChangeServiceConfigW(
            svc.0,
            ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
            SERVICE_START_TYPE(start),
            SERVICE_ERROR(SERVICE_NO_CHANGE),
            PCWSTR::null(),
            PCWSTR::null(),
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
    }
}

pub fn stop(name: &str) -> windows::core::Result<()> {
    let (_scm, svc) = open(name, SERVICE_STOP)?;
    let mut st = SERVICE_STATUS::default();
    unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut st) }
}

pub fn disable(name: &str) -> windows::core::Result<()> {
    set_start_type(name, SERVICE_DISABLED.0)?;
    // 停止失败（例如本来就没运行）不影响「已禁用」
    let _ = stop(name);
    Ok(())
}

pub fn delete(name: &str) -> windows::core::Result<()> {
    let _ = stop(name);
    let (_scm, svc) = open(name, 0x00010000 /* DELETE */)?;
    unsafe { DeleteService(svc.0) }
}
