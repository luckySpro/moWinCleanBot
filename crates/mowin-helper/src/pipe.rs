//! Windows：命名管道服务端、调用方校验、父进程监视、平台实现。

use anyhow::{bail, Context, Result};
use mowin_core::boost::ProcFacts;
use mowin_core::model::Finding;
use mowin_core::normalize::PathEnv;
use mowin_core::rulepack::{verifying_key_from_b64, SignedRulePack};
use mowin_core::Engine;
use mowin_helper::{Config, Flow, Handler, Platform};
use mowin_proto::ipc::{read_frame, write_frame, Event, Request};
use mowin_remedy::journal::Session;
use mowin_remedy::win::WinOps;
use mowin_win::sys::scan::{self, SigCache};
use std::fs::File;
use std::os::windows::io::FromRawHandle;
use std::path::PathBuf;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER,
};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, WaitForSingleObject, INFINITE,
    PROCESS_SYNCHRONIZE,
};

struct WinPlatform {
    env: PathEnv,
    sig: SigCache,
}

impl Platform for WinPlatform {
    fn process_facts(&mut self) -> Vec<ProcFacts> {
        scan::process_facts(&mut self.sig)
    }
    fn scan(&mut self, progress: &mut dyn FnMut(&str, usize)) -> Vec<Finding> {
        let p = std::cell::RefCell::new(progress);
        scan::scan_all(&self.env, &mut self.sig, &|s, n| (p.borrow_mut())(s, n))
    }
}

struct Args {
    pipe: String,
    token: String,
    parent: u32,
    app_version: String,
}

fn args() -> Result<Args> {
    let a: Vec<String> = std::env::args().collect();
    let get = |k: &str| {
        a.iter()
            .position(|x| x == k)
            .and_then(|i| a.get(i + 1))
            .cloned()
    };
    let pipe = get("--pipe").context("缺少 --pipe")?;
    if !pipe.starts_with(r"\\.\pipe\mocleanbot-") {
        bail!("管道名不合法");
    }
    Ok(Args {
        pipe,
        token: get("--token").context("缺少 --token")?,
        parent: get("--parent").context("缺少 --parent")?.parse()?,
        app_version: get("--app-version").unwrap_or_default(),
    })
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 当前用户 SID 字符串（提权后仍是同一用户）。
fn current_user_sid() -> Result<String> {
    unsafe {
        let mut tok = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok)?;
        let mut len = 0u32;
        let _ = GetTokenInformation(tok, TokenUser, None, 0, &mut len);
        let mut buf = vec![0u8; len as usize];
        GetTokenInformation(
            tok,
            TokenUser,
            Some(buf.as_mut_ptr() as *mut _),
            len,
            &mut len,
        )?;
        let _ = CloseHandle(tok);
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut s)?;
        let out = s.to_string()?;
        let _ = LocalFree(Some(HLOCAL(s.0 as *mut _)));
        Ok(out)
    }
}

fn create_pipe(name: &str) -> Result<HANDLE> {
    // 只允许 SYSTEM、管理员组与当前用户访问；拒绝远程客户端
    let sddl = format!(
        "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;{})",
        current_user_sid()?
    );
    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(wide(&sddl).as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };
        let h = CreateNamedPipeW(
            PCWSTR(wide(name).as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            64 * 1024,
            64 * 1024,
            0,
            Some(&sa),
        );
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        if h.is_invalid() {
            bail!("创建管道失败：{}", windows::core::Error::from_win32());
        }
        Ok(h)
    }
}

fn watch_parent(pid: u32) {
    std::thread::spawn(move || unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, INFINITE);
        }
        std::process::exit(0);
    });
}

fn data_dir() -> PathBuf {
    let pd = std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into());
    PathBuf::from(pd).join("moCleanBot")
}

fn load_sessions(dir: &std::path::Path) -> Vec<Session> {
    let Ok(rd) = std::fs::read_dir(dir.join("Journal")) else {
        return vec![];
    };
    rd.flatten()
        .filter_map(|e| std::fs::read(e.path()).ok())
        .filter_map(|b| serde_json::from_slice(&b).ok())
        .collect()
}

pub fn run() -> Result<()> {
    let a = args()?;
    watch_parent(a.parent);

    let signed: SignedRulePack = serde_json::from_str(crate::BUILTIN_RULEPACK)?;
    let pack = signed
        .verify(&verifying_key_from_b64(crate::PUBKEY)?, None)
        .context("内置规则包验签失败")?;
    let env = mowin_win::sys::path_env();
    let engine = Engine::new(pack, env.clone())?;
    let dir = data_dir();
    std::fs::create_dir_all(dir.join("Quarantine"))?;
    std::fs::create_dir_all(dir.join("Journal"))?;
    let ops = WinOps {
        temp_dir: std::env::temp_dir(),
    };
    let cfg = Config {
        token: a.token,
        helper_version: env!("CARGO_PKG_VERSION").into(),
        data_dir: dir.clone(),
        cloud_pubkey: crate::PUBKEY.into(),
    };
    let mut handler = Handler::new(
        engine,
        ops,
        WinPlatform {
            env,
            sig: SigCache::default(),
        },
        cfg,
    );
    handler.load_sessions(load_sessions(&dir));
    let _ = a.app_version;

    let h = create_pipe(&a.pipe)?;
    unsafe {
        if let Err(e) = ConnectNamedPipe(h, None) {
            // ERROR_PIPE_CONNECTED：客户端在 Connect 之前已连上，视为成功
            if e.code() != windows::Win32::Foundation::ERROR_PIPE_CONNECTED.to_hresult() {
                bail!("等待连接失败：{e}");
            }
        }
        let mut client = 0u32;
        GetNamedPipeClientProcessId(h, &mut client)?;
        if client != a.parent {
            let _ = CloseHandle(h);
            bail!("拒绝非父进程的连接（{client}）");
        }
    }
    let mut stream = unsafe { File::from_raw_handle(h.0) };
    while let Ok(req) = read_frame::<_, Request>(&mut stream) {
        // 事件（含扫描进度）边产生边写回，界面可实时显示
        let mut write_failed = false;
        let flow = handler.handle(req, &mut |e: Event| {
            if write_frame(&mut stream, &e).is_err() {
                write_failed = true;
            }
        });
        if flow == Flow::Stop || write_failed {
            break;
        }
    }
    Ok(())
}
