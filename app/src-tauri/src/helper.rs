//! 与提权助手的连接：以管理员身份启动 mowin-helper（UAC），通过一次性令牌的命名管道收发帧。

use mowin_core::boost::Selection;
use mowin_core::engine::Assessment;
use mowin_core::model::Finding;
use mowin_proto::ipc::{read_frame, write_frame, Event, Request, PROTOCOL};
use mowin_proto::ui;
use serde::Serialize;
use std::fs::File;
use std::sync::Mutex;

#[derive(Default)]
pub struct HelperState {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    conn: Option<File>,
    info: Option<HelperInfo>,
    findings: Vec<Finding>,
    assessments: Vec<Assessment>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperInfo {
    pub helper_version: String,
    pub rulepack: String,
    pub elevated: bool,
    pub demo: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcResult {
    pub ok: Vec<u32>,
    pub failed: Vec<(u32, String)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanProgress {
    pub stage: String,
    pub found: usize,
    pub percent: u32,
}

type R<T> = Result<T, String>;

fn send(f: &mut File, req: &Request) -> R<()> {
    write_frame(f, req).map_err(|e| format!("发送失败：{e}"))
}

fn recv(f: &mut File) -> R<Event> {
    match read_frame(f).map_err(|e| format!("助手连接断开：{e}"))? {
        Event::Error { code, message } => Err(format!("{message}（{code:?}）")),
        e => Ok(e),
    }
}

impl HelperState {
    fn with<T>(&self, f: impl FnOnce(&mut Inner, &mut File) -> R<T>) -> R<T> {
        let mut g = self.inner.lock().map_err(|_| "内部状态损坏".to_string())?;
        let mut conn = g.conn.take().ok_or("助手尚未启动")?;
        let r = f(&mut g, &mut conn);
        // 管道读写出错时丢弃连接，下次重新启动助手
        if !matches!(&r, Err(e) if e.starts_with("助手连接断开") || e.starts_with("发送失败"))
        {
            g.conn = Some(conn);
        } else {
            g.info = None;
        }
        r
    }

    pub fn start(&self, app_version: &str) -> R<HelperInfo> {
        let mut g = self.inner.lock().map_err(|_| "内部状态损坏".to_string())?;
        if let (Some(_), Some(i)) = (&g.conn, &g.info) {
            return Ok(i.clone());
        }
        let token = uuid::Uuid::new_v4().simple().to_string();
        let pipe = format!(r"\\.\pipe\mocleanbot-{}", uuid::Uuid::new_v4().simple());
        let mut conn = launch(&pipe, &token, app_version)?;
        send(
            &mut conn,
            &Request::Hello {
                token,
                app_version: app_version.into(),
                protocol: PROTOCOL,
            },
        )?;
        let info = match recv(&mut conn)? {
            Event::HelloOk {
                helper_version,
                rulepack,
            } => HelperInfo {
                helper_version,
                rulepack,
                elevated: true,
                demo: false,
            },
            e => return Err(format!("握手失败：{e:?}")),
        };
        g.conn = Some(conn);
        g.info = Some(info.clone());
        Ok(info)
    }

    pub fn boost_plan(&self) -> R<Vec<ui::BoostItem>> {
        self.with(|_, c| {
            send(c, &Request::BoostPlan)?;
            match recv(c)? {
                Event::BoostPlan { selections } => Ok(ui::boost_items(&selections as &[Selection])),
                e => Err(format!("意外响应：{e:?}")),
            }
        })
    }

    pub fn procs(&self, suspend: bool, pids: Vec<u32>) -> R<ProcResult> {
        self.with(|_, c| {
            send(
                c,
                &if suspend {
                    Request::Suspend { pids }
                } else {
                    Request::Resume { pids }
                },
            )?;
            match recv(c)? {
                Event::ProcessResult { ok, failed } => Ok(ProcResult { ok, failed }),
                e => Err(format!("意外响应：{e:?}")),
            }
        })
    }

    pub fn scan(&self, mut progress: impl FnMut(ScanProgress)) -> R<Vec<ui::PlanItem>> {
        self.with(|g, c| {
            send(c, &Request::Scan)?;
            let mut n = 0u32;
            loop {
                match recv(c)? {
                    Event::Progress { stage, found } => {
                        n += 1;
                        progress(ScanProgress {
                            stage,
                            found,
                            percent: (n * 11).min(95),
                        });
                    }
                    Event::ScanResult {
                        findings,
                        assessments,
                    } => {
                        let items = ui::plan_items(&findings, &assessments);
                        g.findings = findings;
                        g.assessments = assessments;
                        return Ok(items);
                    }
                    e => return Err(format!("意外响应：{e:?}")),
                }
            }
        })
    }

    pub fn execute(&self, label: String, ids: Vec<String>, restore_point: bool) -> R<ui::Session> {
        self.with(|g, c| {
            // 只执行本次扫描里、用户勾选项的已过安全校验的动作；助手侧还会再校验一次
            let actions: Vec<_> = g
                .assessments
                .iter()
                .filter(|a| ids.contains(&a.finding_id))
                .flat_map(|a| a.plan.iter().cloned())
                .collect();
            if actions.is_empty() {
                return Err("没有可执行的修复动作".into());
            }
            send(
                c,
                &Request::Execute {
                    label,
                    actions,
                    restore_point,
                },
            )?;
            session_reply(c)
        })
    }

    pub fn undo(&self, session_id: String, index: Option<usize>) -> R<ui::Session> {
        self.with(|_, c| {
            send(c, &Request::Undo { session_id, index })?;
            session_reply(c)
        })
    }
}

fn session_reply(c: &mut File) -> R<ui::Session> {
    loop {
        match recv(c)? {
            Event::Progress { .. } => continue,
            Event::Session { session } => {
                return ui::session(&session).ok_or_else(|| "会话格式错误".into())
            }
            e => return Err(format!("意外响应：{e:?}")),
        }
    }
}

/// 历史记录直接读助手写在 %ProgramData%\moCleanBot\Journal 的会话文件（普通用户可读）。
pub fn sessions() -> Vec<ui::Session> {
    let pd = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
    let dir = std::path::Path::new(&pd).join("moCleanBot").join("Journal");
    let mut v: Vec<ui::Session> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| std::fs::read(e.path()).ok())
        .filter_map(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .filter_map(|v| ui::session(&v))
        .collect();
    v.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    v
}

#[cfg(windows)]
fn launch(pipe: &str, token: &str, app_version: &str) -> R<File> {
    use std::os::windows::ffi::OsStrExt;
    use std::time::{Duration, Instant};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{GetCurrentProcessId, WaitForSingleObject};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("找不到程序目录")?;
    let helper = [
        dir.join("mowin-helper.exe"),
        dir.join("resources").join("mowin-helper.exe"),
    ]
    .into_iter()
    .find(|p| p.is_file())
    .ok_or("找不到 mowin-helper.exe，请重新安装")?;
    let w = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let file = w(helper.as_os_str());
    let params = w(std::ffi::OsStr::new(&format!(
        "--pipe {pipe} --token {token} --parent {} --app-version {app_version}",
        unsafe { GetCurrentProcessId() }
    )));
    let verb = w(std::ffi::OsStr::new("runas"));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // UAC 被拒绝时返回 ERROR_CANCELLED
    unsafe { ShellExecuteExW(&mut info) }
        .map_err(|_| "没有拿到管理员权限，只能查看不能修复。".to_string())?;
    let proc = info.hProcess;
    let deadline = Instant::now() + Duration::from_secs(30);
    let res = loop {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe)
        {
            Ok(f) => break Ok(f),
            Err(_) if Instant::now() < deadline => {
                if !proc.is_invalid() && unsafe { WaitForSingleObject(proc, 0) } != WAIT_TIMEOUT {
                    break Err("助手启动后立即退出了".to_string());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => break Err(format!("连接助手超时：{e}")),
        }
    };
    if !proc.is_invalid() {
        unsafe {
            let _ = CloseHandle(proc);
        }
    }
    res
}

#[cfg(not(windows))]
fn launch(_pipe: &str, _token: &str, _app_version: &str) -> R<File> {
    Err("墨小净只支持 Windows".into())
}
