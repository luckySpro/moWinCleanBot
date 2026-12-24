#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod helper;
mod update;

use helper::{HelperInfo, HelperState, ProcResult, ScanProgress};
use mowin_proto::ui;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, PhysicalPosition, State};

type R<T> = Result<T, String>;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> R<T> + Send + 'static) -> R<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn helper_start(app: AppHandle) -> R<HelperInfo> {
    let v = app.package_info().version.to_string();
    blocking(move || app.state::<HelperState>().start(&v)).await
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SysStats {
    cpu: f32,
    mem: f32,
    mem_used_gb: f32,
    procs: u32,
}

/// 系统负载快照：CPU 取 400ms 内的平均占用，普通权限即可读取。
#[tauri::command]
async fn sys_stats() -> R<SysStats> {
    blocking(stats_now).await
}

#[cfg(windows)]
fn stats_now() -> R<SysStats> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::ProcessStatus::EnumProcesses;
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows::Win32::System::Threading::GetSystemTimes;
    let ft = |f: FILETIME| ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    let sample = || -> R<(u64, u64)> {
        let (mut i, mut k, mut u) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        unsafe { GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)) }
            .map_err(|e| e.to_string())?;
        // kernel 时间包含 idle
        Ok((ft(i), ft(k) + ft(u)))
    };
    let (i0, t0) = sample()?;
    std::thread::sleep(std::time::Duration::from_millis(400));
    let (i1, t1) = sample()?;
    let total = (t1 - t0).max(1) as f32;
    let cpu = (100.0 * (1.0 - (i1 - i0) as f32 / total)).clamp(0.0, 100.0);
    let mut m = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut m) }.map_err(|e| e.to_string())?;
    let used = (m.ullTotalPhys - m.ullAvailPhys) as f32 / 1024f32.powi(3);
    let mut pids = vec![0u32; 4096];
    let mut got = 0u32;
    unsafe { EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut got) }
        .map_err(|e| e.to_string())?;
    Ok(SysStats {
        cpu,
        mem: m.dwMemoryLoad as f32,
        mem_used_gb: used,
        procs: got / 4,
    })
}

#[cfg(not(windows))]
fn stats_now() -> R<SysStats> {
    Err("仅支持 Windows".into())
}

#[tauri::command]
async fn boost_plan(app: AppHandle) -> R<Vec<ui::BoostItem>> {
    blocking(move || app.state::<HelperState>().boost_plan()).await
}

#[tauri::command]
async fn suspend(app: AppHandle, pids: Vec<u32>) -> R<ProcResult> {
    blocking(move || app.state::<HelperState>().procs(true, pids)).await
}

#[tauri::command]
async fn resume(app: AppHandle, pids: Vec<u32>) -> R<ProcResult> {
    blocking(move || app.state::<HelperState>().procs(false, pids)).await
}

#[tauri::command]
async fn scan(app: AppHandle, on_progress: Channel<ScanProgress>) -> R<Vec<ui::PlanItem>> {
    blocking(move || {
        app.state::<HelperState>().scan(|p| {
            let _ = on_progress.send(p);
        })
    })
    .await
}

#[tauri::command]
async fn execute(
    app: AppHandle,
    label: String,
    ids: Vec<String>,
    restore_point: bool,
) -> R<ui::Session> {
    blocking(move || {
        app.state::<HelperState>()
            .execute(label, ids, restore_point)
    })
    .await
}

#[tauri::command]
async fn undo(app: AppHandle, session_id: String, index: Option<usize>) -> R<ui::Session> {
    blocking(move || app.state::<HelperState>().undo(session_id, index)).await
}

#[tauri::command]
async fn list_sessions() -> R<Vec<ui::Session>> {
    blocking(|| Ok(helper::sessions())).await
}

#[tauri::command]
async fn check_update(app: AppHandle) -> mowin_proto::update::Status {
    update::check(&app).await
}

#[tauri::command]
async fn install_update(app: AppHandle, on_progress: Channel<u32>) -> R<()> {
    update::install(&app, move |p| {
        let _ = on_progress.send(p);
    })
    .await
}

#[tauri::command]
fn open_download_page() -> R<()> {
    // 固定地址，不拼接外部输入
    std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", &update::download_page()])
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 主窗口最小化，悬浮窗出现在当前屏幕右上角。
#[tauri::command]
fn show_float(app: AppHandle, _state: State<HelperState>) -> R<()> {
    let main = app.get_webview_window("main").ok_or("no main")?;
    let float = app.get_webview_window("float").ok_or("no float")?;
    if let Ok(Some(m)) = main.current_monitor() {
        let size = m.size();
        let pos = m.position();
        let w = float.outer_size().map(|s| s.width as i32).unwrap_or(380);
        let _ = float.set_position(PhysicalPosition::new(
            pos.x + size.width as i32 - w - 24,
            pos.y + 24,
        ));
    }
    float.show().map_err(|e| e.to_string())?;
    main.minimize().map_err(|e| e.to_string())
}

#[tauri::command]
fn focus_main(app: AppHandle) -> R<()> {
    let main = app.get_webview_window("main").ok_or("no main")?;
    let _ = main.unminimize();
    let _ = main.show();
    let _ = main.set_focus();
    if let Some(f) = app.get_webview_window("float") {
        let _ = f.hide();
    }
    Ok(())
}

fn main() {
    // 单文件发行：同一个 exe 以管理员身份带 --pipe 参数启动时，充当提权助手
    #[cfg(windows)]
    if std::env::args().any(|a| a == "--pipe") {
        if let Err(e) = mowin_helper::pipe::run() {
            eprintln!("{e:#}");
            std::process::exit(1);
        }
        return;
    }
    let mut b = tauri::Builder::default();
    #[cfg(desktop)]
    {
        b = b.plugin(tauri_plugin_updater::Builder::new().build());
    }
    b.manage(HelperState::default())
        .on_window_event(|w, e| {
            let main = w.label() == "main";
            match e {
                // 关闭主窗口即退出（助手会随父进程退出）
                tauri::WindowEvent::CloseRequested { .. } if main => w.app_handle().exit(0),
                // 悬浮窗只隐藏不销毁（Alt+F4），否则之后再也打不开
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = w.hide();
                }
                // 从任务栏切回主窗口时收起悬浮窗
                tauri::WindowEvent::Focused(true) if main => {
                    if let Some(f) = w.app_handle().get_webview_window("float") {
                        let _ = f.hide();
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            helper_start,
            boost_plan,
            sys_stats,
            suspend,
            resume,
            scan,
            execute,
            undo,
            list_sessions,
            check_update,
            install_update,
            open_download_page,
            show_float,
            focus_main
        ])
        .run(tauri::generate_context!())
        .expect("墨小净启动失败");
}
