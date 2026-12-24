//! 文件整理：在界面进程内以普通用户权限运行，不经过提权助手，也不联网。

use mowin_files::hold::{Hold, Mode, Pick, Session};
use mowin_files::walk::{root_allowed, Places};
use mowin_files::{scan, Progress, Report};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};

type R<T> = Result<T, String>;

#[derive(Default)]
pub struct FilesState {
    /// 上次查找的结果：移走和「打开位置」只接受这里面的路径
    report: Mutex<Report>,
    /// 要停止的那次查找的编号；带编号可避免停止请求早到时丢失、晚到时误停下一次
    cancel: AtomicU64,
    /// 移动、撤销、清空、读记录互斥：移动到一半时读日志会误判还没移的文件
    journal: Mutex<()>,
}

#[derive(Serialize)]
pub struct Root {
    path: String,
    /// desktop / downloads / documents / pictures / videos / music / drive
    kind: &'static str,
}

fn hold(app: &AppHandle) -> R<Hold> {
    let d = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
    Ok(Hold::new(d.join("files")))
}

#[tauri::command]
pub async fn files_roots(app: AppHandle) -> Vec<Root> {
    let p = app.path();
    let mut v: Vec<Root> = [
        ("desktop", p.desktop_dir()),
        ("downloads", p.download_dir()),
        ("documents", p.document_dir()),
        ("pictures", p.picture_dir()),
        ("videos", p.video_dir()),
        ("music", p.audio_dir()),
    ]
    .into_iter()
    .filter_map(|(kind, d)| Some((kind, d.ok()?)))
    .filter(|(_, d)| d.is_dir() && root_allowed(d))
    .map(|(kind, d)| Root {
        path: d.to_string_lossy().into_owned(),
        kind,
    })
    .collect();
    v.extend(sys::data_drives().into_iter().map(|path| Root {
        path,
        kind: "drive",
    }));
    v
}

#[tauri::command]
pub async fn files_pick() -> R<Option<String>> {
    let picked = super::blocking(sys::pick_folder).await?;
    match picked {
        Some(p) if !root_allowed(Path::new(&p)) => Err("system_folder".into()),
        p => Ok(p),
    }
}

#[tauri::command]
pub async fn files_scan(
    app: AppHandle,
    roots: Vec<String>,
    token: u64,
    on_progress: Channel<Progress>,
) -> R<Report> {
    super::blocking(move || {
        let st = app.state::<FilesState>();
        // 全程持锁：查找期间不会有另一次查找或移动
        let mut g = st.report.lock().map_err(|_| "内部状态损坏")?;
        let p = app.path();
        let places = Places {
            desktop: p.desktop_dir().into_iter().collect(),
            downloads: p.download_dir().into_iter().collect(),
        };
        let roots: Vec<PathBuf> = roots.into_iter().map(PathBuf::from).collect();
        *g = scan::scan(
            &roots,
            &places,
            &|| st.cancel.load(Ordering::Relaxed) == token,
            &mut |x| {
                let _ = on_progress.send(x);
            },
        );
        Ok(g.clone())
    })
    .await
}

#[tauri::command]
pub fn files_cancel(app: AppHandle, token: u64) {
    app.state::<FilesState>()
        .cancel
        .store(token, Ordering::Relaxed);
}

#[tauri::command]
pub async fn files_apply(app: AppHandle, mode: Mode, picks: Vec<Pick>) -> R<Session> {
    super::blocking(move || {
        let st = app.state::<FilesState>();
        let mut g = st.report.lock().map_err(|_| "内部状态损坏")?;
        let _j = st.journal.lock().map_err(|_| "内部状态损坏")?;
        hold(&app)?.apply(&mut g, mode, &picks)
    })
    .await
}

#[tauri::command]
pub async fn files_sessions(app: AppHandle) -> R<Vec<Session>> {
    super::blocking(move || {
        let st = app.state::<FilesState>();
        let _j = st.journal.lock().map_err(|_| "内部状态损坏")?;
        Ok(hold(&app)?.sessions())
    })
    .await
}

#[tauri::command]
pub async fn files_undo(app: AppHandle, id: String, index: Option<usize>) -> R<Session> {
    super::blocking(move || {
        let st = app.state::<FilesState>();
        let _j = st.journal.lock().map_err(|_| "内部状态损坏")?;
        hold(&app)?.undo(&id, index)
    })
    .await
}

#[tauri::command]
pub async fn files_purge(app: AppHandle, id: String) -> R<Session> {
    super::blocking(move || {
        let st = app.state::<FilesState>();
        let _j = st.journal.lock().map_err(|_| "内部状态损坏")?;
        hold(&app)?.purge(&id)
    })
    .await
}

#[tauri::command]
pub async fn files_reveal(app: AppHandle, path: String) -> R<()> {
    super::blocking(move || {
        let st = app.state::<FilesState>();
        let g = st.report.lock().map_err(|_| "内部状态损坏")?;
        if !g
            .groups
            .iter()
            .any(|x| x.files.iter().any(|f| f.path == path))
        {
            return Err("选择的文件不在查找结果里，请重新查找".into());
        }
        sys::reveal(&path)
    })
    .await
}

#[cfg(windows)]
mod sys {
    use super::R;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };

    const DRIVE_FIXED: u32 = 3;

    /// 系统盘以外的本地硬盘。
    pub fn data_drives() -> Vec<String> {
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let mask = unsafe { GetLogicalDrives() };
        ('A'..='Z')
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, c)| format!("{c}:\\"))
            .filter(|d| !d[..2].eq_ignore_ascii_case(&system))
            .filter(|d| {
                let w: Vec<u16> = d.encode_utf16().chain(Some(0)).collect();
                unsafe { GetDriveTypeW(PCWSTR(w.as_ptr())) == DRIVE_FIXED }
            })
            .collect()
    }

    pub fn pick_folder() -> R<Option<String>> {
        // 对话框需要单线程套间；用独立线程，不影响线程池里其他任务的 COM 状态
        std::thread::spawn(|| unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                .ok()
                .map_err(|e| e.to_string())?;
            let r = show();
            CoUninitialize();
            match r {
                Ok(p) => Ok(Some(p)),
                Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        })
        .join()
        .map_err(|_| "选择文件夹失败".to_string())?
    }

    unsafe fn show() -> windows::core::Result<String> {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        d.SetOptions(d.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        d.Show(None)?;
        let w = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let s = w.to_string();
        CoTaskMemFree(Some(w.0 as _));
        Ok(s?)
    }

    pub fn reveal(path: &str) -> R<()> {
        use std::os::windows::process::CommandExt;
        // Windows 文件名不能含引号，路径又来自查找结果，不会拼出其他参数
        std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{path}\""))
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

#[cfg(not(windows))]
mod sys {
    use super::R;
    pub fn data_drives() -> Vec<String> {
        vec![]
    }
    pub fn pick_folder() -> R<Option<String>> {
        Err("仅支持 Windows".into())
    }
    pub fn reveal(_: &str) -> R<()> {
        Err("仅支持 Windows".into())
    }
}
