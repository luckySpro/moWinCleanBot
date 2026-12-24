use mowin_files::hold::{Hold, Mode, Pick, Reason, Status, ARCHIVE_DIR};
use mowin_files::walk::Places;
use mowin_files::{scan::scan, Group, Hint, Kind, Report};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

struct Box_ {
    _t: tempfile::TempDir,
    root: PathBuf,
    hold: Hold,
}

fn sandbox() -> Box_ {
    let t = tempfile::Builder::new()
        .prefix("mo")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    // 系统临时目录在 AppData 下或以点开头，会被当成系统位置拒绝，所以放在 target 里
    let root = t.path().join("user");
    fs::create_dir_all(&root).unwrap();
    let root = mowin_files::walk::resolve(&root);
    Box_ {
        root,
        hold: Hold::new(t.path().join("data")),
        _t: t,
    }
}

impl Box_ {
    /// `age` 为距今天数，越大越旧。
    fn put(&self, rel: &str, body: &[u8], age: u64) -> String {
        let p = rel.split('/').fold(self.root.clone(), |a, s| a.join(s));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        let mut f = fs::File::create(&p).unwrap();
        f.write_all(body).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(age * 86400))
            .unwrap();
        p.to_string_lossy().into_owned()
    }
    fn docx(&self, rel: &str, text: &str, age: u64) -> String {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
        z.start_file(
            "word/document.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        write!(z, "<w:document><w:t>{text}</w:t></w:document>").unwrap();
        self.put(rel, &z.finish().unwrap().into_inner(), age)
    }
    fn scan(&self) -> Report {
        let places = Places {
            desktop: vec![self.root.join("Desktop")],
            downloads: vec![self.root.join("Downloads")],
        };
        scan(
            std::slice::from_ref(&self.root),
            &places,
            &|| false,
            &mut |_| {},
        )
    }
}

fn kind(r: &Report, k: Kind) -> Vec<&Group> {
    r.groups.iter().filter(|g| g.kind == k).collect()
}
fn pick(g: &Group) -> Pick {
    Pick {
        group: g.id.clone(),
        keep: g.files[0].path.clone(),
        remove: g.files[1..].iter().map(|f| f.path.clone()).collect(),
    }
}
const LONG: &str = "甲方委托乙方开发桌面清理软件，双方就费用、交付时间、验收标准和保密义务达成以下约定，付款分三期进行。";

#[test]
fn identical_files_keep_the_filed_one_and_undo_restores() {
    let b = sandbox();
    let big: Vec<u8> = (0..300_000u32).flat_map(|i| i.to_le_bytes()).collect();
    let keep = b.put("Documents/合同/合同.pdf", &big, 1);
    let dl = b.put("Downloads/合同(1).pdf", &big, 9);
    let filed = b.put("Documents/归档/合同扫描.pdf", &big, 0);
    let chat = b.put(
        "Documents/WeChat Files/wx/FileStorage/File/合同.pdf",
        &big,
        9,
    );
    // 大小相同、只有抽样位置之外的一个字节不同
    let mut other = big.clone();
    other[100_000] ^= 1;
    b.put("Documents/别的.pdf", &other, 0);

    let mut r = b.scan();
    let g = kind(&r, Kind::Same);
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].files.len(), 4);
    assert_eq!(g[0].files[0].path, keep);
    let sug: Vec<_> = g[0]
        .files
        .iter()
        .filter(|f| f.suggested)
        .map(|f| &f.path)
        .collect();
    assert_eq!(
        sug,
        [&dl],
        "只勾选下载目录的副本；自己归类的和聊天收到的不勾"
    );

    let p = pick(g[0]);
    let s = b.hold.apply(&mut r, Mode::Hold, &[p]).unwrap();
    assert!(s.entries.iter().all(|e| e.status == Status::Done));
    assert!(Path::new(&keep).exists());
    assert!(![&dl, &filed, &chat].iter().any(|p| Path::new(p).exists()));
    assert!(kind(&r, Kind::Same).is_empty());

    // 原位置出现了新文件：恢复时不覆盖
    fs::write(&dl, b"new").unwrap();
    let u = b.hold.undo(&s.id, None).unwrap();
    assert!(u.entries.iter().all(|e| e.status == Status::Undone));
    assert_eq!(fs::read(&dl).unwrap(), b"new");
    let back = u
        .entries
        .iter()
        .find(|e| e.original.contains("[1]"))
        .unwrap();
    assert_eq!(fs::read(&back.original).unwrap(), big);
    assert_eq!(fs::read(&filed).unwrap(), big);
}

#[test]
fn refuses_when_content_changed_after_scan() {
    let b = sandbox();
    let a = b.put("a/报表.xls", &[7; 5000], 3);
    let c = b.put("c/报表.xls", &[7; 5000], 3);
    let mut r = b.scan();
    let p = pick(&r.groups[0]);
    let (keep, gone) = (p.keep.clone(), p.remove[0].clone());
    // 保留的那份被改成等长的其他内容：不能再把另一份移走
    fs::write(&keep, [8; 5000]).unwrap();
    let s = b
        .hold
        .apply(&mut r, Mode::Hold, std::slice::from_ref(&p))
        .unwrap();
    assert_eq!(s.entries[0].reason, Some(Reason::NotIdentical));
    assert!(Path::new(&gone).exists());
    fs::remove_file(&keep).unwrap();
    let s = b
        .hold
        .apply(&mut r, Mode::Hold, std::slice::from_ref(&p))
        .unwrap();
    assert_eq!(s.entries[0].reason, Some(Reason::KeepMissing));
    fs::write(&gone, b"edited").unwrap();
    let s = b.hold.apply(&mut r, Mode::Hold, &[p]).unwrap();
    assert_eq!(s.entries[0].reason, Some(Reason::Changed));
    assert!([a, c].iter().any(|p| Path::new(p).exists()));
}

#[test]
fn rejects_paths_outside_the_report_and_removing_everything() {
    let b = sandbox();
    b.put("a/x报表.xls", &[7; 50], 3);
    b.put("c/x报表.xls", &[7; 50], 3);
    let secret = b.put("d/私人.xls", &[1; 50], 3);
    let mut r = b.scan();
    let good = pick(&r.groups[0]);
    let mut p = good.clone();
    p.remove = vec![secret.clone()];
    assert!(b.hold.apply(&mut r, Mode::Hold, &[p]).is_err());
    let mut p = good.clone();
    p.remove.push(good.keep.clone());
    assert!(b.hold.apply(&mut r, Mode::Hold, &[p]).is_err());
    // 两次选择互相把对方的保留项移走
    let swapped = Pick {
        group: good.group.clone(),
        keep: good.remove[0].clone(),
        remove: vec![good.keep.clone()],
    };
    assert!(b.hold.apply(&mut r, Mode::Hold, &[good, swapped]).is_err());
    assert!(Path::new(&secret).exists());
    assert!(b.hold.undo("../../x", None).is_err());
}

#[test]
fn versions_are_grouped_by_name_and_checked_by_text() {
    let b = sandbox();
    let newest = b.docx(
        "Desktop/合作方案_最终版.docx",
        &format!("{LONG}补充条款一。"),
        1,
    );
    b.docx("Documents/合作方案v2.docx", &format!("{LONG}第二期。"), 5);
    b.docx("Documents/合作方案.docx", LONG, 20);
    // 名字能对上、但在别处且正文毫不相干
    b.docx(
        "Documents/旧项目/合作方案.docx",
        "明月几时有把酒问青天不知天上宫阙今夕是何年我欲乘风归去又恐琼楼玉宇",
        90,
    );
    let mut r = b.scan();
    let g = kind(&r, Kind::Version);
    assert_eq!(g.len(), 1);
    let g = g[0].clone();
    assert_eq!(g.title, "合作方案");
    assert_eq!(g.files.len(), 3);
    assert_eq!(g.files[0].path, newest);
    assert!(g.files.iter().all(|f| !f.suggested), "多版本从不默认勾选");
    assert!(g.files[1].similarity.unwrap() > 0.8);
    assert!(g.hints.is_empty(), "{:?}", g.hints);

    // 归档：收进各自文件夹里的「旧版本」，下次查找不再出现，撤销后回到原位
    let s = b.hold.apply(&mut r, Mode::Archive, &[pick(&g)]).unwrap();
    assert!(b
        .root
        .join("Documents")
        .join(ARCHIVE_DIR)
        .join("合作方案v2.docx")
        .exists());
    assert!(kind(&b.scan(), Kind::Version).is_empty());
    assert!(b.hold.purge(&s.id).is_err(), "归档不能被清空");
    b.hold.undo(&s.id, None).unwrap();
    assert!(!b.root.join("Documents").join(ARCHIVE_DIR).exists());
    assert_eq!(kind(&b.scan(), Kind::Version)[0].files.len(), 3);
}

#[test]
fn hints_for_series_and_order_mismatch() {
    let b = sandbox();
    b.docx("日报20240101.docx", &format!("{LONG}一"), 3);
    b.docx("日报20240102.docx", &format!("{LONG}二"), 2);
    b.docx("预算v3.docx", &format!("{LONG}三"), 9);
    b.docx("预算v2.docx", &format!("{LONG}四"), 1);
    b.put("图纸.dwg", b"1", 1);
    b.put("图纸v2.dwg", b"2", 0);
    let r = b.scan();
    let h = |t: &str| {
        r.groups
            .iter()
            .find(|g| g.title == t)
            .unwrap()
            .hints
            .clone()
    };
    assert_eq!(h("日报"), [Hint::Series]);
    assert_eq!(h("预算"), [Hint::OrderMismatch]);
    assert_eq!(h("图纸"), [Hint::NameOnly]);
}

#[test]
fn same_name_different_content_is_only_reported() {
    let b = sandbox();
    b.put("a/活动海报.png", b"one", 1);
    b.put("b/活动海报.png", b"twoo", 2);
    b.put("a/IMG_0001.jpg", b"one1", 1);
    b.put("b/IMG_0001.jpg", b"two22", 2);
    let mut r = b.scan();
    assert_eq!(r.groups.len(), 1, "相机编号同名不提示");
    assert_eq!(r.groups[0].kind, Kind::Name);
    let p = pick(&r.groups[0]);
    assert!(b.hold.apply(&mut r, Mode::Hold, &[p]).is_err());
    assert!(r.groups[0].files.iter().all(|f| !f.suggested));
}

#[test]
fn skips_software_projects_and_hard_links() {
    let b = sandbox();
    for d in ["软件A", "软件B"] {
        b.put(&format!("{d}/app.exe"), b"exe", 1);
        b.put(&format!("{d}/core.dll"), b"dll", 1);
        b.put(&format!("{d}/res/logo.png"), b"logo", 1);
    }
    for d in ["proj1", "proj2"] {
        b.put(&format!("{d}/package.json"), b"{}", 1);
        b.put(&format!("{d}/img/icon.png"), b"icon", 1);
    }
    let a = b.put("照片/全家福.jpg", b"photo", 1);
    fs::hard_link(&a, b.root.join("全家福.jpg")).unwrap();
    assert!(b.scan().groups.is_empty());
}

#[test]
fn purge_deletes_only_held_files_and_interrupted_move_can_be_undone() {
    let b = sandbox();
    b.put("Documents/视频.mp4", &[1; 9000], 2);
    let dup = b.put("Downloads/视频 (1).mp4", &[1; 9000], 1);
    let mut r = b.scan();
    let p = pick(&r.groups[0]);
    let s = b.hold.apply(&mut r, Mode::Hold, &[p]).unwrap();

    // 模拟移动后、写回结果前断电：日志停在 pending
    let j =
        b._t.path()
            .join("data/journal")
            .join(format!("{}.json", s.id));
    let t = fs::read_to_string(&j)
        .unwrap()
        .replace("\"done\"", "\"pending\"");
    fs::write(&j, t).unwrap();
    assert_eq!(b.hold.sessions()[0].entries[0].status, Status::Done);
    b.hold.undo(&s.id, Some(0)).unwrap();
    assert!(Path::new(&dup).exists());

    let mut r = b.scan();
    let p = pick(&r.groups[0]);
    let s = b.hold.apply(&mut r, Mode::Hold, &[p]).unwrap();
    let done = b.hold.purge(&s.id).unwrap();
    assert_eq!(done.entries[0].status, Status::Purged);
    assert!(!Path::new(&s.entries[0].stored).exists());
    assert!(b.root.join("Documents/视频.mp4").exists());
    assert!(!Path::new(&b.hold.undo(&s.id, None).unwrap().entries[0].original).exists());
}

#[cfg(unix)]
#[test]
fn linked_roots_are_resolved_before_the_folder_check() {
    let b = sandbox();
    b.put("node_modules/x/a图.png", b"same", 1);
    b.put("node_modules/y/a图.png", b"same", 1);
    b.put("真实/a图.png", b"same", 1);
    b.put("真实/b图.png", b"same", 1);
    let link = |to: &str, name: &str| {
        let l = b.root.join(name);
        std::os::unix::fs::symlink(b.root.join(to), &l).unwrap();
        l
    };
    let roots = [link("node_modules", "l1"), link("真实", "l2")];
    assert!(!mowin_files::walk::root_allowed(&roots[0]));
    let places = Places {
        desktop: vec![],
        downloads: vec![],
    };
    let r = scan(&roots, &places, &|| false, &mut |_| {});
    assert_eq!(r.files, 2);
    assert_eq!(r.unreadable, 1, "被拒绝的根目录要计入跳过数");
    assert!(r.groups[0].files.iter().all(|f| f.dir.ends_with("真实")));
}
