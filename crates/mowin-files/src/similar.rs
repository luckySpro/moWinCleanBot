//! 正文相似度：区分「同一份文件的不同版本」和「只是名字像」。
//! 新版 Office 文档本质是 zip，直接取出里面的文字；其他格式不猜，返回空。

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;
use std::path::Path;

const MAX_FILE: u64 = 50 << 20;
/// 解压后最多读这么多，避免压缩炸弹和超大表格
const MAX_TEXT: u64 = 8 << 20;
const SHINGLE: usize = 4;

/// 一份文件的正文指纹。
pub struct Sketch(HashSet<u64>);

fn strip_tags(xml: &str, out: &mut Vec<char>) {
    let mut tag = false;
    for c in xml.chars() {
        match c {
            '<' => tag = true,
            '>' => tag = false,
            c if !tag && !c.is_whitespace() => out.push(c),
            _ => {}
        }
    }
}

fn text(path: &Path, ext: &str) -> Option<Vec<char>> {
    let f = std::fs::File::open(path).ok()?;
    if f.metadata().ok()?.len() > MAX_FILE {
        return None;
    }
    let mut out = vec![];
    let wanted: fn(&str) -> bool = match ext {
        "txt" | "md" | "csv" => {
            let mut b = vec![];
            f.take(MAX_TEXT).read_to_end(&mut b).ok()?;
            match std::str::from_utf8(&b) {
                Ok(s) => out.extend(s.chars().filter(|c| !c.is_whitespace())),
                // GBK 等编码：按字节比较，同编码的两份仍然可比
                Err(_) => out.extend(b.iter().map(|b| *b as char)),
            }
            return Some(out);
        }
        "docx" => |n| n == "word/document.xml",
        "pptx" => |n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"),
        "xlsx" | "xlsm" => |n| {
            n == "xl/sharedStrings.xml"
                || (n.starts_with("xl/worksheets/sheet") && n.ends_with(".xml"))
        },
        _ => return None,
    };
    let mut z = zip::ZipArchive::new(f).ok()?;
    let mut names: Vec<String> = z
        .file_names()
        .filter(|n| wanted(n))
        .map(String::from)
        .collect();
    names.sort();
    let mut left = MAX_TEXT;
    for n in names {
        let mut b = vec![];
        z.by_name(&n).ok()?.take(left).read_to_end(&mut b).ok()?;
        left -= b.len() as u64;
        strip_tags(&String::from_utf8_lossy(&b), &mut out);
    }
    Some(out)
}

/// 正文太短或读不出来时返回空。
pub fn sketch(path: &Path, ext: &str) -> Option<Sketch> {
    let t = text(path, ext)?;
    if t.len() < 20 {
        return None;
    }
    Some(Sketch(
        t.windows(SHINGLE)
            .map(|w| {
                let mut h = DefaultHasher::new();
                w.hash(&mut h);
                h.finish()
            })
            .collect(),
    ))
}

/// 两份正文共有片段的比例（Dice 系数）。
pub fn similarity(a: &Sketch, b: &Sketch) -> f32 {
    let common = a.0.intersection(&b.0).count();
    2.0 * common as f32 / (a.0.len() + b.0.len()) as f32
}
