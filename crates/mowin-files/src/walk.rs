//! 遍历用户文件夹。只收用户自己的文档、图片、影音、压缩包、安装包；
//! 系统目录、软件安装目录、代码仓库里的重复是正常的，一律不进去。

use crate::hold::{ARCHIVE_DIR, HOLD_DIR};
use crate::Origin;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub stem: String,
    pub ext: String,
    pub size: u64,
    pub modified: i64,
    pub origin: Origin,
}

#[derive(Debug, Default)]
pub struct Walked {
    pub files: Vec<Entry>,
    pub cloud_only: u64,
    pub unreadable: u64,
}

const SKIP_DIRS: &[&str] = &[
    "windows",
    "windows.old",
    "program files",
    "program files (x86)",
    "programdata",
    "appdata",
    "system volume information",
    "recovery",
    "perflogs",
    "msocache",
    "node_modules",
    "__pycache__",
    "venv",
    "site-packages",
    "steamapps",
    "wegameapps",
    "windowsapps",
];
/// 有这些条目的文件夹是代码仓库或工程，里面的重复不能动。
const PROJECT_MARKS: &[&str] = &[
    ".git",
    ".svn",
    ".hg",
    "package.json",
    "cargo.toml",
    "go.mod",
    "pom.xml",
    "build.gradle",
    "pyproject.toml",
    "cmakelists.txt",
];

/// 扩展名所属的族：同族之间才可能是同一文件的不同版本。返回 (族, 是否文档类)。
pub fn family(ext: &str) -> Option<(&'static str, bool)> {
    Some(match ext {
        "doc" | "docx" | "wps" | "rtf" | "odt" | "pages" => ("doc", true),
        "xls" | "xlsx" | "xlsm" | "et" | "csv" | "ods" | "numbers" => ("sheet", true),
        "ppt" | "pptx" | "dps" | "odp" | "key" => ("slide", true),
        "pdf" => ("pdf", true),
        "txt" | "md" => ("text", true),
        "psd" | "ai" | "cdr" | "dwg" | "dxf" | "skp" | "sketch" | "xmind" | "vsdx" | "prproj"
        | "aep" => ("design", true),
        "epub" | "mobi" | "azw3" => ("ebook", false),
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "heic" | "tif" | "tiff" | "raw"
        | "cr2" | "nef" | "arw" | "dng" => ("image", false),
        "mp4" | "mov" | "avi" | "mkv" | "wmv" | "flv" | "m4v" | "webm" | "rmvb" | "mpg" => {
            ("video", false)
        }
        "mp3" | "flac" | "wav" | "m4a" | "aac" | "ogg" | "wma" | "ape" => ("audio", false),
        "zip" | "rar" | "7z" | "tar" | "gz" | "iso" => ("archive", false),
        "exe" | "msi" | "apk" | "dmg" => ("installer", false),
        _ => return None,
    })
}

/// 用小写路径段判断来源，盘符和用户名无关。
pub fn origin_of(path: &Path, desktop: &[PathBuf], downloads: &[PathBuf]) -> Origin {
    const CHAT: &[&str] = &[
        "wechat files",
        "xwechat_files",
        "tencent files",
        "wxwork",
        "dingtalk",
        "dingtalk_docs",
        "feishu",
        "lark",
        "telegram desktop",
    ];
    let chat = path
        .parent()
        .into_iter()
        .flat_map(Path::components)
        .any(|c| CHAT.contains(&c.as_os_str().to_string_lossy().to_lowercase().as_str()));
    if chat {
        Origin::Chat
    } else if downloads.iter().any(|d| path.starts_with(d)) {
        Origin::Download
    } else if desktop.iter().any(|d| path.parent() == Some(d)) {
        Origin::Desktop
    } else {
        Origin::Folder
    }
}

#[cfg(windows)]
fn attrs(m: &Metadata) -> u32 {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes()
}
#[cfg(not(windows))]
fn attrs(_: &Metadata) -> u32 {
    0
}
const HIDDEN_OR_SYSTEM: u32 = 0x2 | 0x4;
/// OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS：OneDrive 等「仅联机可用」的文件
const CLOUD: u32 = 0x1000 | 0x4_0000 | 0x40_0000;

pub fn modified_ms(m: &Metadata) -> i64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

fn skip_dir(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with('.')
        || n.starts_with('$')
        || name == ARCHIVE_DIR
        || name == HOLD_DIR
        || SKIP_DIRS.contains(&n.as_str())
}

/// 盘符路径以外的 `\\` 开头都是网络位置；`\\?\C:\` 是本地路径的长写法。
fn is_network(s: &str) -> bool {
    s.starts_with(r"\\") && (!s.starts_with(r"\\?\") || s.starts_with(r"\\?\UNC\"))
}

/// 解开目录联接，得到真实位置：既防止绕过系统目录检查，也让暂存区落在文件真正所在的磁盘。
pub fn resolve(p: &Path) -> PathBuf {
    real_path(p).unwrap_or_else(|| p.to_path_buf())
}

fn real_path(p: &Path) -> Option<PathBuf> {
    let real = std::fs::canonicalize(p).ok()?;
    // Windows 返回 \\?\ 开头的形式，还原成普通写法
    let s = real.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(plain) if !is_network(&s) => Some(PathBuf::from(plain)),
        _ => Some(real),
    }
}

/// 用户选的根目录实际在系统、软件目录或网络位置时拒绝扫描。
/// 网络位置（包括映射的盘符和指向共享的联接）比对要把文件整个传一遍，也没有可靠的同盘暂存区。
pub fn root_allowed(root: &Path) -> bool {
    // 查不出真实位置时也拒绝：无法确认它不是网络盘或系统目录
    let Some(real) = real_path(root) else {
        return false;
    };
    if is_network(&real.to_string_lossy()) {
        return false;
    }
    !real.components().any(|c| match c {
        std::path::Component::Normal(n) => skip_dir(&n.to_string_lossy()),
        _ => false,
    })
}

/// 返回真表示用户要求停止。
pub type Cancel<'a> = &'a dyn Fn() -> bool;

pub struct Places {
    pub desktop: Vec<PathBuf>,
    pub downloads: Vec<PathBuf>,
}

pub fn walk(
    roots: &[PathBuf],
    places: &Places,
    cancel: Cancel,
    mut on_dir: impl FnMut(u64),
) -> Walked {
    let mut out = Walked::default();
    let roots: Vec<PathBuf> = roots.iter().map(|r| resolve(r)).collect();
    let places = &Places {
        desktop: places.desktop.iter().map(|p| resolve(p)).collect(),
        downloads: places.downloads.iter().map(|p| resolve(p)).collect(),
    };
    // 去掉被其他根目录包含的根，避免同一个文件被当成两份
    let mut stack: Vec<(PathBuf, bool)> = vec![];
    for (i, r) in roots.iter().enumerate() {
        let covered = roots.iter().enumerate().any(|(j, o)| {
            let (a, b) = (fold(r), fold(o));
            i != j && a.starts_with(&b) && (a != b || j < i)
        });
        if covered {
            continue;
        }
        if root_allowed(r) {
            stack.push((r.clone(), true));
        } else {
            // 选过的文件夹没查到（已移除、断开或不允许），要让用户知道结果不完整
            out.unreadable += 1;
        }
    }
    while let Some((dir, is_root)) = stack.pop() {
        if cancel() {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            out.unreadable += 1;
            continue;
        };
        let (mut files, mut dirs) = (vec![], vec![]);
        let (mut exe, mut dll, mut project) = (false, false, false);
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let lower = name.to_lowercase();
            exe |= lower.ends_with(".exe");
            dll |= lower.ends_with(".dll");
            project |= PROJECT_MARKS.contains(&lower.as_str());
            let Ok(ft) = e.file_type() else { continue };
            // 快捷链接、目录联接会指回别处，跟进去会把同一个文件数两遍
            if ft.is_symlink() {
                continue;
            }
            // Windows 上 DirEntry::metadata 不需要额外打开文件
            let Ok(m) = e.metadata() else {
                out.unreadable += 1;
                continue;
            };
            if ft.is_dir() {
                if !skip_dir(&name) && attrs(&m) & HIDDEN_OR_SYSTEM == 0 {
                    dirs.push((e.path(), false));
                }
                continue;
            }
            let p = Path::new(&name);
            let ext = p
                .extension()
                .map(|x| x.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            // 「~$」是 Office 打开文件时的锁文件
            if family(&ext).is_none()
                || m.len() == 0
                || name.starts_with("~$")
                || name.starts_with('.')
                || attrs(&m) & HIDDEN_OR_SYSTEM != 0
            {
                continue;
            }
            if attrs(&m) & CLOUD != 0 {
                out.cloud_only += 1;
                continue;
            }
            let path = e.path();
            files.push(Entry {
                origin: origin_of(&path, &places.desktop, &places.downloads),
                stem: p
                    .file_stem()
                    .map(|x| x.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                size: m.len(),
                modified: modified_ms(&m),
                path,
                name,
                ext,
            });
        }
        // 软件安装目录（有 exe 又有 dll）或工程目录：整棵子树跳过。用户亲自选的根除外
        if !is_root && ((exe && dll) || project) {
            continue;
        }
        out.files.append(&mut files);
        stack.append(&mut dirs);
        on_dir(out.files.len() as u64);
    }
    out
}

/// Windows 路径不分大小写。
fn fold(p: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(p.to_string_lossy().to_lowercase())
    } else {
        p.to_path_buf()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_locations_are_refused() {
        assert!(is_network(r"\\?\UNC\nas\share\docs"));
        assert!(is_network(r"\\nas\share"));
        assert!(!is_network(r"\\?\D:\docs"));
        assert!(!is_network(r"D:\docs"));
        assert!(!root_allowed(Path::new("/不存在的位置")));
    }
}
