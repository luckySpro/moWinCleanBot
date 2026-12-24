//! 进程枚举、挂起/恢复/结束、可见窗口检测、模块枚举。

use std::collections::HashSet;
use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, Process32FirstW, Process32NextW,
    Thread32First, Thread32Next, MODULEENTRY32W, PROCESSENTRY32W, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32, TH32CS_SNAPPROCESS, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows::Win32::System::Threading::{
    OpenProcess, OpenThread, QueryFullProcessImageNameW, ResumeThread, SuspendThread,
    TerminateProcess, WaitForSingleObject, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, THREAD_SUSPEND_RESUME,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
};

#[derive(Debug, Clone)]
pub struct ProcessInfo {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    /// 完整映像路径；无权限读取时为 None。
    pub path: Option<String>,
    pub threads: u32,
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

struct Snapshot(HANDLE);
impl Drop for Snapshot {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn image_path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let r =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

pub fn list() -> windows::core::Result<Vec<ProcessInfo>> {
    unsafe {
        let snap = Snapshot(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut out = vec![];
        if Process32FirstW(snap.0, &mut e).is_ok() {
            loop {
                let pid = e.th32ProcessID;
                out.push(ProcessInfo {
                    pid,
                    ppid: e.th32ParentProcessID,
                    name: from_wide(&e.szExeFile),
                    path: image_path(pid),
                    threads: e.cntThreads,
                });
                if Process32NextW(snap.0, &mut e).is_err() {
                    break;
                }
            }
        }
        Ok(out)
    }
}

/// 拥有可见顶层窗口的进程（用户正在使用的程序，急救阶段默认保护）。
pub fn pids_with_visible_windows() -> HashSet<u32> {
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let set = &mut *(lp.0 as *mut HashSet<u32>);
        if IsWindowVisible(hwnd).as_bool() {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            set.insert(pid);
        }
        BOOL(1)
    }
    let mut set = HashSet::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut set as *mut _ as isize));
    }
    set
}

fn for_each_thread(pid: u32, mut f: impl FnMut(HANDLE) -> bool) -> windows::core::Result<u32> {
    unsafe {
        let snap = Snapshot(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)?);
        let mut e = THREADENTRY32 {
            dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut n = 0;
        if Thread32First(snap.0, &mut e).is_ok() {
            loop {
                if e.th32OwnerProcessID == pid {
                    if let Ok(h) = OpenThread(THREAD_SUSPEND_RESUME, false, e.th32ThreadID) {
                        if f(h) {
                            n += 1;
                        }
                        let _ = CloseHandle(h);
                    }
                }
                if Thread32Next(snap.0, &mut e).is_err() {
                    break;
                }
            }
        }
        Ok(n)
    }
}

/// 挂起进程的全部线程，返回成功挂起的线程数。
pub fn suspend(pid: u32) -> windows::core::Result<u32> {
    for_each_thread(pid, |h| unsafe { SuspendThread(h) != u32::MAX })
}

/// 恢复进程：对每个线程反复 ResumeThread 直到挂起计数归零。
pub fn resume(pid: u32) -> windows::core::Result<u32> {
    for_each_thread(pid, |h| unsafe {
        let mut ok = false;
        for _ in 0..64 {
            let prev = ResumeThread(h);
            if prev == u32::MAX || prev <= 1 {
                ok = prev != u32::MAX;
                break;
            }
        }
        ok
    })
}

pub fn kill(pid: u32) -> windows::core::Result<()> {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid)?;
        let r = TerminateProcess(h, 1);
        // 等它真正退出，否则紧接着隔离它的文件会因为仍被占用而失败
        if r.is_ok() {
            WaitForSingleObject(h, 3000);
        }
        let _ = CloseHandle(h);
        r
    }
}

/// 列出进程加载的模块路径。
pub fn modules(pid: u32) -> windows::core::Result<Vec<String>> {
    unsafe {
        let snap = Snapshot(CreateToolhelp32Snapshot(
            TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32,
            pid,
        )?);
        let mut e = MODULEENTRY32W {
            dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
            ..Default::default()
        };
        let mut out = vec![];
        if Module32FirstW(snap.0, &mut e).is_ok() {
            loop {
                out.push(from_wide(&e.szExePath));
                if Module32NextW(snap.0, &mut e).is_err() {
                    break;
                }
            }
        }
        Ok(out)
    }
}
