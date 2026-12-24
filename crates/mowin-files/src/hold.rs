//! 执行与撤销。移走 = 同一磁盘内改名到暂存区，瞬间完成、不复制、不改内容；先写日志再动文件。
//!
//! 不用回收站：回收站放不下或在移动硬盘上时 Windows 会直接永久删除，而且没有可靠的逐条还原接口。

use crate::{walk, FileItem, Group, Kind, Report};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Component, Path, PathBuf};

pub const HOLD_DIR: &str = "墨小净暂存区";
pub const ARCHIVE_DIR: &str = "旧版本（墨小净）";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// 移到暂存区，之后可撤销或释放空间
    Hold,
    /// 收进原文件夹下的「旧版本」子文件夹
    Archive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// 已写日志、尚未确认移动结果（程序中途退出时会停在这里）
    Pending,
    Done,
    Failed,
    Undone,
    Purged,
}

/// 失败原因代码，由界面翻译。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Changed,
    KeepMissing,
    NotIdentical,
    Missing,
    InUse,
    Io,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Moved {
    pub original: String,
    pub stored: String,
    pub size: u64,
    pub status: Status,
    pub reason: Option<Reason>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub created_at: String,
    pub mode: Mode,
    pub entries: Vec<Moved>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pick {
    pub group: String,
    pub keep: String,
    pub remove: Vec<String>,
}

pub struct Hold {
    /// 本程序的数据目录：日志放这里，同盘的文件也暂存在这里
    base: PathBuf,
}

fn reason_of(e: &io::Error) -> Reason {
    match e.kind() {
        io::ErrorKind::NotFound => Reason::Missing,
        io::ErrorKind::PermissionDenied => Reason::InUse,
        // ERROR_SHARING_VIOLATION / ERROR_LOCK_VIOLATION
        _ if cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33)) => Reason::InUse,
        _ => Reason::Io,
    }
}

pub fn same_bytes(a: &Path, b: &Path) -> io::Result<bool> {
    let (fa, fb) = (File::open(a)?, File::open(b)?);
    if fa.metadata()?.len() != fb.metadata()?.len() {
        return Ok(false);
    }
    let (mut ra, mut rb) = (BufReader::new(fa), BufReader::new(fb));
    let (mut ba, mut bb) = (vec![0u8; 1 << 18], vec![0u8; 1 << 18]);
    loop {
        let n = ra.read(&mut ba)?;
        if n == 0 {
            return Ok(true);
        }
        rb.read_exact(&mut bb[..n])?;
        if ba[..n] != bb[..n] {
            return Ok(false);
        }
    }
}

/// 不覆盖任何已有文件：被占用时在名字后加序号。
fn free_path(p: &Path) -> PathBuf {
    if fs::symlink_metadata(p).is_err() {
        return p.to_path_buf();
    }
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (1..)
        .map(|n| p.with_file_name(format!("{stem} [{n}]{ext}")))
        .find(|c| fs::symlink_metadata(c).is_err())
        .expect("序号无上限")
}

impl Hold {
    pub fn new(base: PathBuf) -> Self {
        Hold { base }
    }

    fn journal(&self) -> PathBuf {
        self.base.join("journal")
    }

    /// 与文件同盘的暂存目录，保证移动只是改名。
    fn hold_root(&self, file: &Path) -> PathBuf {
        let prefix = |p: &Path| match p.components().next() {
            Some(Component::Prefix(x)) => Some(x.as_os_str().to_ascii_lowercase()),
            _ => None,
        };
        match file.components().next() {
            Some(Component::Prefix(x)) if prefix(file) != prefix(&self.base) => {
                let mut r = PathBuf::from(x.as_os_str());
                r.push(Component::RootDir);
                r.join(HOLD_DIR)
            }
            _ => self.base.join(HOLD_DIR),
        }
    }

    fn save(&self, s: &Session) -> io::Result<()> {
        let dir = self.journal();
        fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!("{}.tmp", s.id));
        let f = File::create(&tmp)?;
        serde_json::to_writer(&f, s)?;
        f.sync_all()?;
        drop(f);
        fs::rename(tmp, dir.join(format!("{}.json", s.id)))
    }

    fn load(&self, id: &str) -> Result<Session, String> {
        // id 只可能是本程序生成的 UUID，拒绝拼接出其他路径
        uuid::Uuid::parse_str(id).map_err(|_| "记录编号无效".to_string())?;
        let b = fs::read(self.journal().join(format!("{id}.json"))).map_err(|e| e.to_string())?;
        let mut s: Session = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
        settle(&mut s);
        Ok(s)
    }

    pub fn sessions(&self) -> Vec<Session> {
        let mut v: Vec<Session> = fs::read_dir(self.journal())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_string_lossy().into_owned();
                self.load(n.strip_suffix(".json")?).ok()
            })
            .collect();
        v.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        v
    }

    /// 执行用户的选择，并从 `report` 中去掉已移走的文件。
    /// 只接受上次扫描结果里的文件，且每组至少留一份。
    pub fn apply(
        &self,
        report: &mut Report,
        mode: Mode,
        picks: &[Pick],
    ) -> Result<Session, String> {
        let by_id: HashMap<&str, &Group> =
            report.groups.iter().map(|g| (g.id.as_str(), g)).collect();
        let mut plan: Vec<(Kind, FileItem, String)> = vec![];
        let mut planned = HashSet::new();
        for p in picks {
            let g = by_id
                .get(p.group.as_str())
                .ok_or("结果已过期，请重新查找")?;
            if g.kind == Kind::Name {
                return Err("只是同名的文件内容不同，不能批量移走".into());
            }
            let known = |x: &String| g.files.iter().find(|f| f.path == *x);
            if known(&p.keep).is_none() || p.remove.contains(&p.keep) {
                return Err("选择的文件不在查找结果里，请重新查找".into());
            }
            for r in &p.remove {
                let f = known(r).ok_or("选择的文件不在查找结果里，请重新查找")?;
                if planned.insert(r.as_str()) {
                    plan.push((g.kind, f.clone(), p.keep.clone()));
                }
            }
        }
        if plan.is_empty() {
            return Err("没有选中文件".into());
        }
        // 某组要保留的文件不能同时被另一组移走
        if picks.iter().any(|p| planned.contains(p.keep.as_str())) {
            return Err("有文件同时被选为保留和移走，请检查选择".into());
        }

        let id = uuid::Uuid::new_v4().to_string();
        let entries = plan
            .iter()
            .enumerate()
            .map(|(i, (_, f, _))| {
                let from = Path::new(&f.path);
                let to = match mode {
                    Mode::Hold => self
                        .hold_root(from)
                        .join(&id)
                        .join(i.to_string())
                        .join(&f.name),
                    Mode::Archive => from.with_file_name(ARCHIVE_DIR).join(&f.name),
                };
                Moved {
                    original: f.path.clone(),
                    stored: to.to_string_lossy().into_owned(),
                    size: f.size,
                    status: Status::Pending,
                    reason: None,
                }
            })
            .collect();
        let mut s = Session {
            id,
            created_at: time::OffsetDateTime::now_utc()
                .format(&time::format_description::well_known::Rfc3339)
                .map_err(|e| e.to_string())?,
            mode,
            entries,
        };
        // 归档目标可能重名，先定好最终名字再写日志，日志里的路径始终准确
        if mode == Mode::Archive {
            let mut taken = HashSet::new();
            for e in &mut s.entries {
                let mut p = free_path(Path::new(&e.stored));
                while !taken.insert(p.to_string_lossy().to_lowercase()) {
                    let stem = p
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    let ext = p.extension().map(|x| format!(".{}", x.to_string_lossy()));
                    p = free_path(&p.with_file_name(format!("{stem}_{}", ext.unwrap_or_default())));
                }
                e.stored = p.to_string_lossy().into_owned();
            }
        }
        // 日志写不下去就什么都不动
        self.save(&s)
            .map_err(|e| format!("无法写入撤销记录，未移动任何文件：{e}"))?;
        for (e, (kind, f, keep)) in s.entries.iter_mut().zip(&plan) {
            match move_one(*kind, f, Path::new(keep), Path::new(&e.stored)) {
                Ok(()) => e.status = Status::Done,
                Err(r) => {
                    e.status = Status::Failed;
                    e.reason = Some(r);
                }
            }
        }
        // 这次写失败也不丢撤销能力：Pending 会在读取时按文件实际位置判定
        let _ = self.save(&s);
        let gone: HashSet<&str> = s
            .entries
            .iter()
            .filter(|e| e.status == Status::Done)
            .map(|e| e.original.as_str())
            .collect();
        remove_from(&mut report.groups, |p| gone.contains(p));
        Ok(s)
    }

    /// 撤销整次或单条。原位置已有新文件时换个名字放回，不覆盖。
    pub fn undo(&self, id: &str, index: Option<usize>) -> Result<Session, String> {
        let mut s = self.load(id)?;
        for (i, e) in s.entries.iter_mut().enumerate() {
            if e.status != Status::Done || index.is_some_and(|x| x != i) {
                continue;
            }
            let to = free_path(Path::new(&e.original));
            let r = to
                .parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|_| fs::rename(&e.stored, &to));
            match r {
                Ok(()) => {
                    e.status = Status::Undone;
                    e.reason = None;
                    e.original = to.to_string_lossy().into_owned();
                    tidy(Path::new(&e.stored));
                }
                Err(x) => e.reason = Some(reason_of(&x)),
            }
        }
        self.save(&s).map_err(|e| e.to_string())?;
        Ok(s)
    }

    /// 释放空间：永久删除这一次移到暂存区的文件。归档的文件不受影响。
    pub fn purge(&self, id: &str) -> Result<Session, String> {
        let mut s = self.load(id)?;
        if s.mode != Mode::Hold {
            return Err("归档的文件不在暂存区".into());
        }
        for e in s.entries.iter_mut().filter(|e| e.status == Status::Done) {
            let stored = PathBuf::from(&e.stored);
            // 只删自己暂存区里、本次会话目录下的文件
            let dir = self.hold_root(Path::new(&e.original)).join(&s.id);
            if !stored.starts_with(&dir) || stored.components().any(|c| c == Component::ParentDir) {
                e.reason = Some(Reason::Io);
                continue;
            }
            match fs::remove_file(&stored) {
                Ok(()) => {
                    e.status = Status::Purged;
                    e.reason = None;
                    tidy(&stored);
                }
                Err(x) => e.reason = Some(reason_of(&x)),
            }
        }
        self.save(&s).map_err(|e| e.to_string())?;
        Ok(s)
    }
}

fn move_one(kind: Kind, f: &FileItem, keep: &Path, to: &Path) -> Result<(), Reason> {
    let from = Path::new(&f.path);
    let m = fs::symlink_metadata(from).map_err(|e| reason_of(&e))?;
    if !m.is_file() || m.len() != f.size || walk::modified_ms(&m) != f.modified {
        return Err(Reason::Changed);
    }
    if !keep.is_file() {
        return Err(Reason::KeepMissing);
    }
    if kind == Kind::Same {
        // 哈希是扫描时的结论；动手前按当前内容再比一次，并确认两者真是两份文件
        if same_file::is_same_file(from, keep).map_err(|e| reason_of(&e))? {
            return Err(Reason::NotIdentical);
        }
        match same_bytes(from, keep) {
            Ok(true) => {}
            Ok(false) => return Err(Reason::NotIdentical),
            Err(e) => return Err(reason_of(&e)),
        }
    }
    if let Some(d) = to.parent() {
        fs::create_dir_all(d).map_err(|e| reason_of(&e))?;
    }
    if fs::symlink_metadata(to).is_ok() {
        return Err(Reason::Io);
    }
    fs::rename(from, to).map_err(|e| {
        tidy(to);
        reason_of(&e)
    })
}

/// 清掉移空了的上级目录（只会删掉空目录）。
fn tidy(stored: &Path) {
    for d in stored.ancestors().skip(1).take(3) {
        let own = d.ancestors().any(|a| {
            a.file_name()
                .is_some_and(|n| n == HOLD_DIR || n == ARCHIVE_DIR)
        });
        if !own || fs::remove_dir(d).is_err() {
            break;
        }
    }
}

/// 中途退出留下的 Pending：以文件实际在哪里为准。
fn settle(s: &mut Session) {
    for e in s.entries.iter_mut().filter(|e| e.status == Status::Pending) {
        if Path::new(&e.stored).is_file() {
            e.status = Status::Done;
        } else {
            e.status = Status::Failed;
            e.reason = Some(Reason::Io);
        }
    }
}

fn remove_from(groups: &mut Vec<Group>, gone: impl Fn(&str) -> bool) {
    for g in groups.iter_mut() {
        g.files.retain(|f| !gone(&f.path));
    }
    groups.retain(|g| g.files.len() > 1);
}
