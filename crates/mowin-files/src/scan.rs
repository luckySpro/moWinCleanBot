//! 归组：先找内容完全相同的，再在「内容各不相同」的代表里找多版本和同名。

use crate::names::{self, Parsed};
use crate::walk::{self, Entry, Places};
use crate::{similar, FileItem, Group, Hint, Kind, Origin, Progress, Report, Stage};
use sha2::{Digest, Sha256};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

const SAMPLE: u64 = 16 * 1024;
/// 相似度低于此值：同一文件夹里给提示，不同文件夹则认为无关
const UNRELATED: f32 = 0.2;
const LOW: f32 = 0.4;

type Digest32 = [u8; 32];

fn sample_hash(e: &Entry) -> std::io::Result<Digest32> {
    let mut f = File::open(&e.path)?;
    let mut h = Sha256::new();
    let mut buf = Vec::with_capacity(SAMPLE as usize);
    if e.size <= SAMPLE * 3 {
        f.read_to_end(&mut buf)?;
        h.update(&buf);
    } else {
        for at in [0, e.size / 2, e.size - SAMPLE] {
            f.seek(SeekFrom::Start(at))?;
            buf.clear();
            f.by_ref().take(SAMPLE).read_to_end(&mut buf)?;
            h.update(&buf);
        }
    }
    Ok(h.finalize().into())
}

fn full_hash(
    p: &Path,
    cancel: &AtomicBool,
    mut read: impl FnMut(u64),
) -> std::io::Result<Digest32> {
    let mut f = File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(h.finalize().into());
        }
        h.update(&buf[..n]);
        read(n as u64);
    }
}

fn item(e: &Entry, p: &Parsed) -> FileItem {
    FileItem {
        path: e.path.to_string_lossy().into_owned(),
        name: e.name.clone(),
        dir: e
            .path
            .parent()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default(),
        size: e.size,
        modified: e.modified,
        origin: e.origin,
        copy: p.copy,
        marks: p.marks.clone(),
        similarity: None,
        suggested: false,
    }
}

/// 保留顺序：没有复制痕迹 → 位置最像用户自己归类的 → 最早的 → 路径最短的。
fn keep_rank(e: &Entry, p: &Parsed) -> impl Ord {
    (
        p.copy,
        e.origin,
        e.modified,
        e.path.as_os_str().len(),
        e.path.clone(),
    )
}

pub fn scan(
    roots: &[PathBuf],
    places: &Places,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Report {
    let t0 = Instant::now();
    let mut report = Report::default();
    let mut last = Instant::now();
    let w = walk::walk(roots, places, cancel, |n| {
        if last.elapsed().as_millis() > 100 {
            last = Instant::now();
            progress(Progress {
                stage: Stage::Walk,
                files: n,
                percent: 0,
            });
        }
    });
    let files = w.files;
    let n = files.len() as u64;
    report.files = n;
    report.cloud_only = w.cloud_only;
    report.unreadable = w.unreadable;
    let parsed: Vec<Parsed> = files.iter().map(|e| names::parse(&e.stem)).collect();

    // 不参与后面比较的文件：相同内容的多余份、硬链接、读不了的
    let mut dropped = HashSet::new();
    let sets = identical_sets(
        &files,
        cancel,
        &mut report.unreadable,
        &mut dropped,
        &mut |pct| {
            progress(Progress {
                stage: Stage::Hash,
                files: n,
                percent: pct,
            })
        },
    );
    for mut set in sets {
        set.sort_by_cached_key(|&i| keep_rank(&files[i], &parsed[i]));
        dropped.extend(set[1..].iter().copied());
        let items = set
            .iter()
            .enumerate()
            .map(|(k, &i)| {
                let mut f = item(&files[i], &parsed[i]);
                f.suggested = k > 0
                    && files[i].origin != Origin::Chat
                    && (parsed[i].copy || files[i].origin == Origin::Download);
                f
            })
            .collect();
        report.groups.push(Group {
            id: String::new(),
            kind: Kind::Same,
            title: files[set[0]].name.clone(),
            files: items,
            hints: vec![],
        });
    }

    progress(Progress {
        stage: Stage::Compare,
        files: n,
        percent: 0,
    });
    let unique: Vec<usize> = (0..files.len()).filter(|i| !dropped.contains(i)).collect();
    if !cancel.load(Ordering::Relaxed) {
        let used = versions(
            &files,
            &parsed,
            &unique,
            cancel,
            &mut report.groups,
            &mut |pct| {
                progress(Progress {
                    stage: Stage::Compare,
                    files: n,
                    percent: pct,
                })
            },
        );
        same_names(&files, &parsed, &unique, &used, &mut report.groups);
    }

    // 各类内部按可回收空间从大到小
    report.groups.sort_by_cached_key(|g| {
        let extra: u64 = g.files[1..].iter().map(|f| f.size).sum();
        (g.kind as u8, Reverse(extra), g.title.clone())
    });
    for (i, g) in report.groups.iter_mut().enumerate() {
        g.id = format!("g{i}");
    }
    report.cancelled = cancel.load(Ordering::Relaxed);
    report.ms = t0.elapsed().as_millis() as u64;
    report
}

/// 大小 → 抽样 → 全文，逐级缩小，绝大多数文件只需看大小。
fn identical_sets(
    files: &[Entry],
    cancel: &AtomicBool,
    unreadable: &mut u64,
    dropped: &mut HashSet<usize>,
    progress: &mut dyn FnMut(u32),
) -> Vec<Vec<usize>> {
    let mut by_size: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for (i, e) in files.iter().enumerate() {
        by_size.entry(e.size).or_default().push(i);
    }
    by_size.retain(|_, v| v.len() > 1);

    let total: usize = by_size.values().map(Vec::len).sum();
    let mut seen = 0;
    let mut sets = vec![];
    let mut candidates = vec![];
    for (size, idx) in by_size {
        let mut by_sample: HashMap<Digest32, Vec<usize>> = HashMap::new();
        for i in idx {
            if cancel.load(Ordering::Relaxed) {
                return sets;
            }
            match sample_hash(&files[i]) {
                Ok(h) => by_sample.entry(h).or_default().push(i),
                Err(_) => {
                    *unreadable += 1;
                    dropped.insert(i);
                }
            }
            seen += 1;
            if seen % 64 == 0 {
                progress((seen * 30 / total) as u32);
            }
        }
        for v in by_sample.into_values() {
            let v = drop_hard_links(files, v, dropped);
            if v.len() < 2 {
                continue;
            }
            if size <= SAMPLE * 3 {
                sets.push(v);
            } else {
                candidates.push(v);
            }
        }
    }

    let bytes: u64 = candidates.iter().flatten().map(|&i| files[i].size).sum();
    let mut read = 0u64;
    let mut shown = 30;
    for v in candidates {
        let mut by_hash: HashMap<Digest32, Vec<usize>> = HashMap::new();
        for i in v {
            let r = full_hash(&files[i].path, cancel, |n| {
                read += n;
                let pct = 30 + (read * 70 / bytes.max(1)).min(70) as u32;
                if pct > shown {
                    shown = pct;
                    progress(pct);
                }
            });
            match r {
                Ok(h) => by_hash.entry(h).or_default().push(i),
                Err(_) if cancel.load(Ordering::Relaxed) => return sets,
                Err(_) => {
                    *unreadable += 1;
                    dropped.insert(i);
                }
            }
        }
        sets.extend(by_hash.into_values().filter(|v| v.len() > 1));
    }
    sets
}

/// 硬链接是同一份数据的两个名字，不占双份空间，移走也不省地方。
fn drop_hard_links(files: &[Entry], v: Vec<usize>, dropped: &mut HashSet<usize>) -> Vec<usize> {
    if v.len() < 2 {
        return v;
    }
    let mut seen = HashSet::new();
    v.into_iter()
        .filter(|&i| {
            let first = same_file::Handle::from_path(&files[i].path).is_ok_and(|h| seen.insert(h));
            if !first {
                dropped.insert(i);
            }
            first
        })
        .collect()
}

fn versions(
    files: &[Entry],
    parsed: &[Parsed],
    unique: &[usize],
    cancel: &AtomicBool,
    groups: &mut Vec<Group>,
    progress: &mut dyn FnMut(u32),
) -> HashSet<usize> {
    let mut by_key: BTreeMap<(&str, &str, Option<&Path>), Vec<usize>> = BTreeMap::new();
    for &i in unique {
        let Some((fam, true)) = walk::family(&files[i].ext) else {
            continue;
        };
        let key = parsed[i].key.as_str();
        let dir = names::is_generic(key)
            .then(|| files[i].path.parent())
            .flatten();
        by_key.entry((key, fam, dir)).or_default().push(i);
    }
    by_key.retain(|_, v| v.len() > 1);
    let total = by_key.len();
    let mut used = HashSet::new();
    for (n, mut v) in by_key.into_values().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if n % 8 == 0 {
            progress((n * 100 / total) as u32);
        }
        v.sort_by_cached_key(|&i| (Reverse(files[i].modified), files[i].path.clone()));
        let newest = v[0];
        let base = similar::sketch(&files[newest].path, &files[newest].ext);
        let mut items = vec![];
        let mut kept = vec![];
        for &i in &v {
            let mut f = item(&files[i], &parsed[i]);
            if i != newest {
                f.similarity = base.as_ref().and_then(|b| {
                    similar::sketch(&files[i].path, &files[i].ext)
                        .map(|s| similar::similarity(b, &s))
                });
                let elsewhere = files[i].path.parent() != files[newest].path.parent();
                if elsewhere && f.similarity.is_some_and(|s| s < UNRELATED) {
                    continue;
                }
            }
            items.push(f);
            kept.push(i);
        }
        let same_name = kept
            .iter()
            .all(|&i| files[i].name.to_lowercase() == files[newest].name.to_lowercase());
        let sims: Vec<f32> = items.iter().filter_map(|f| f.similarity).collect();
        // 名字完全一样的，只有正文确实相近才算版本，否则归到「同名」
        if kept.len() < 2 || (same_name && !sims.iter().any(|s| *s >= LOW)) {
            continue;
        }
        let ps: Vec<&Parsed> = kept.iter().map(|&i| &parsed[i]).collect();
        let mut hints = vec![];
        if ps.iter().filter(|p| p.date).count() >= 2
            && ps.iter().all(|p| p.version.is_none() && !p.is_final)
        {
            hints.push(Hint::Series);
        }
        if order_mismatch(&ps) {
            hints.push(Hint::OrderMismatch);
        }
        if sims.iter().any(|s| *s < LOW) {
            hints.push(Hint::LowSimilarity);
        }
        if sims.is_empty() {
            hints.push(Hint::NameOnly);
        }
        used.extend(kept);
        groups.push(Group {
            id: String::new(),
            kind: Kind::Version,
            title: parsed[newest].title.clone(),
            files: items,
            hints,
        });
    }
    used
}

/// `ps` 按修改时间从新到旧。
fn order_mismatch(ps: &[&Parsed]) -> bool {
    let top = ps.iter().filter_map(|p| p.version.as_ref()).max();
    let newest = ps[0];
    // 最新的一份就叫「最终版」时，不要求它带最大的版本号
    let by_number = top.is_some() && newest.version.as_ref() != top && !newest.is_final;
    let by_final = ps.iter().any(|p| p.is_final) && !newest.is_final;
    by_number || by_final
}

fn same_names(
    files: &[Entry],
    parsed: &[Parsed],
    unique: &[usize],
    used: &HashSet<usize>,
    groups: &mut Vec<Group>,
) {
    let mut by_name: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for &i in unique {
        if used.contains(&i)
            || names::is_auto_numbered(&files[i].stem)
            || names::is_generic(&parsed[i].key)
        {
            continue;
        }
        by_name
            .entry(files[i].name.to_lowercase())
            .or_default()
            .push(i);
    }
    for mut v in by_name.into_values().filter(|v| v.len() > 1) {
        v.sort_by_cached_key(|&i| (Reverse(files[i].modified), files[i].path.clone()));
        groups.push(Group {
            id: String::new(),
            kind: Kind::Name,
            title: files[v[0]].name.clone(),
            files: v.iter().map(|&i| item(&files[i], &parsed[i])).collect(),
            hints: vec![],
        });
    }
}
