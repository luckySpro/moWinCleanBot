//! 极简 Shell Link（.lnk）解析与修复，只处理「命令行参数」字段。
//! 格式参考 [MS-SHLLINK]。纯 Rust 实现，可在任何平台上测试。

use thiserror::Error;

const HEADER_SIZE: usize = 0x4C;
const HAS_LINK_TARGET_ID_LIST: u32 = 0x1;
const HAS_LINK_INFO: u32 = 0x2;
const HAS_NAME: u32 = 0x4;
const HAS_RELATIVE_PATH: u32 = 0x8;
const HAS_WORKING_DIR: u32 = 0x10;
const HAS_ARGUMENTS: u32 = 0x20;
const HAS_ICON_LOCATION: u32 = 0x40;
const IS_UNICODE: u32 = 0x80;

#[derive(Debug, Error, PartialEq)]
pub enum LnkError {
    #[error("不是有效的快捷方式文件")]
    BadHeader,
    #[error("快捷方式文件被截断")]
    Truncated,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Link {
    pub flags: u32,
    pub name: Option<String>,
    pub relative_path: Option<String>,
    pub working_dir: Option<String>,
    pub arguments: Option<String>,
    pub icon_location: Option<String>,
    /// LinkInfo 里的本地目标路径（如有）。
    pub local_base_path: Option<String>,
    /// StringData 中 arguments 字段所在区间（字节偏移，含 2 字节长度前缀），用于重写。
    args_span: Option<(usize, usize)>,
}

fn u16_at(b: &[u8], o: usize) -> Result<u16, LnkError> {
    b.get(o..o + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or(LnkError::Truncated)
}
fn u32_at(b: &[u8], o: usize) -> Result<u32, LnkError> {
    b.get(o..o + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or(LnkError::Truncated)
}

fn read_c_string(b: &[u8], o: usize) -> Option<String> {
    let s = b.get(o..)?;
    let end = s.iter().position(|&c| c == 0)?;
    Some(String::from_utf8_lossy(&s[..end]).into_owned())
}

pub fn parse(b: &[u8]) -> Result<Link, LnkError> {
    if u32_at(b, 0)? != HEADER_SIZE as u32
        || b.get(4..20) != Some(&[1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46][..])
    {
        return Err(LnkError::BadHeader);
    }
    let flags = u32_at(b, 0x14)?;
    let mut o = HEADER_SIZE;
    let mut link = Link {
        flags,
        ..Default::default()
    };
    if flags & HAS_LINK_TARGET_ID_LIST != 0 {
        o += 2 + u16_at(b, o)? as usize;
    }
    if flags & HAS_LINK_INFO != 0 {
        let size = u32_at(b, o)? as usize;
        let header_size = u32_at(b, o + 4)?;
        let link_info_flags = u32_at(b, o + 8)?;
        if link_info_flags & 1 != 0 {
            let lbp_off = u32_at(b, o + 16)? as usize;
            link.local_base_path = read_c_string(b, o + lbp_off);
            if header_size >= 0x24 {
                let uoff = u32_at(b, o + 0x1C)? as usize;
                if uoff != 0 {
                    link.local_base_path = read_utf16z(b, o + uoff).or(link.local_base_path);
                }
            }
        }
        o += size;
    }
    let unicode = flags & IS_UNICODE != 0;
    let read_string = |o: &mut usize| -> Result<(String, (usize, usize)), LnkError> {
        let start = *o;
        let count = u16_at(b, *o)? as usize;
        let bytes = if unicode { count * 2 } else { count };
        let data = b.get(*o + 2..*o + 2 + bytes).ok_or(LnkError::Truncated)?;
        *o += 2 + bytes;
        let s = if unicode {
            String::from_utf16_lossy(
                &data
                    .chunks(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect::<Vec<_>>(),
            )
        } else {
            String::from_utf8_lossy(data).into_owned()
        };
        Ok((s, (start, *o)))
    };
    if flags & HAS_NAME != 0 {
        link.name = Some(read_string(&mut o)?.0);
    }
    if flags & HAS_RELATIVE_PATH != 0 {
        link.relative_path = Some(read_string(&mut o)?.0);
    }
    if flags & HAS_WORKING_DIR != 0 {
        link.working_dir = Some(read_string(&mut o)?.0);
    }
    if flags & HAS_ARGUMENTS != 0 {
        let (s, span) = read_string(&mut o)?;
        link.arguments = Some(s);
        link.args_span = Some(span);
    }
    if flags & HAS_ICON_LOCATION != 0 {
        link.icon_location = Some(read_string(&mut o)?.0);
    }
    Ok(link)
}

fn read_utf16z(b: &[u8], o: usize) -> Option<String> {
    let s = b.get(o..)?;
    let units: Vec<u16> = s
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&u| u != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

/// 从参数中找出被追加的网址。
pub fn appended_url(args: &str) -> Option<String> {
    args.split_whitespace()
        .map(|t| t.trim_matches('"'))
        .find(|t| {
            let l = t.to_ascii_lowercase();
            l.starts_with("http://") || l.starts_with("https://") || l.starts_with("www.")
        })
        .map(str::to_string)
}

/// 返回去掉网址参数后的新文件内容；没有网址时返回 `None`。
pub fn strip_url_arguments(b: &[u8]) -> Result<Option<Vec<u8>>, LnkError> {
    let link = parse(b)?;
    let (Some(args), Some((start, end))) = (&link.arguments, link.args_span) else {
        return Ok(None);
    };
    if appended_url(args).is_none() {
        return Ok(None);
    }
    let kept: Vec<&str> = args
        .split_whitespace()
        .filter(|t| {
            let l = t.trim_matches('"').to_ascii_lowercase();
            !(l.starts_with("http://") || l.starts_with("https://") || l.starts_with("www."))
        })
        .collect();
    let new_args = kept.join(" ");
    let mut out = b[..start].to_vec();
    let mut flags = link.flags;
    if new_args.is_empty() {
        flags &= !HAS_ARGUMENTS;
    } else {
        let unicode = link.flags & IS_UNICODE != 0;
        let enc: Vec<u8> = if unicode {
            new_args
                .encode_utf16()
                .flat_map(|u| u.to_le_bytes())
                .collect()
        } else {
            new_args.as_bytes().to_vec()
        };
        let count = if unicode { enc.len() / 2 } else { enc.len() } as u16;
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&enc);
    }
    out.extend_from_slice(&b[end..]);
    out[0x14..0x18].copy_from_slice(&flags.to_le_bytes());
    Ok(Some(out))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// 构造一个最小的 Unicode 快捷方式：只有 RelativePath 与 Arguments，再接 4 字节终止块。
    pub(crate) fn make_lnk(rel: &str, args: Option<&str>) -> Vec<u8> {
        let mut b = vec![0u8; HEADER_SIZE];
        b[0..4].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
        b[4..20].copy_from_slice(&[1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
        let mut flags = IS_UNICODE | HAS_RELATIVE_PATH;
        if args.is_some() {
            flags |= HAS_ARGUMENTS;
        }
        b[0x14..0x18].copy_from_slice(&flags.to_le_bytes());
        for s in [Some(rel), args].into_iter().flatten() {
            let u: Vec<u16> = s.encode_utf16().collect();
            b.extend_from_slice(&(u.len() as u16).to_le_bytes());
            for x in u {
                b.extend_from_slice(&x.to_le_bytes());
            }
        }
        b.extend_from_slice(&[0, 0, 0, 0]);
        b
    }

    #[test]
    fn parses_and_strips_url() {
        let raw = make_lnk(
            r"..\..\Program Files\Google\Chrome\Application\chrome.exe",
            Some("--profile-directory=Default https://hao.example.com/?tn=1"),
        );
        let l = parse(&raw).unwrap();
        assert_eq!(
            appended_url(l.arguments.as_deref().unwrap()).as_deref(),
            Some("https://hao.example.com/?tn=1")
        );
        let fixed = strip_url_arguments(&raw).unwrap().unwrap();
        let l2 = parse(&fixed).unwrap();
        assert_eq!(l2.arguments.as_deref(), Some("--profile-directory=Default"));
        assert_eq!(l2.relative_path, l.relative_path);
        assert_eq!(&fixed[fixed.len() - 4..], &[0, 0, 0, 0], "尾部数据保留");
    }

    #[test]
    fn removes_arguments_flag_when_only_url() {
        let raw = make_lnk("chrome.exe", Some("http://www.example.com"));
        let fixed = strip_url_arguments(&raw).unwrap().unwrap();
        let l = parse(&fixed).unwrap();
        assert_eq!(l.arguments, None);
        assert_eq!(l.flags & HAS_ARGUMENTS, 0);
    }

    #[test]
    fn untouched_without_url_and_rejects_garbage() {
        assert_eq!(
            strip_url_arguments(&make_lnk("chrome.exe", Some("--incognito"))).unwrap(),
            None
        );
        assert_eq!(
            parse(b"not a link at all, definitely not"),
            Err(LnkError::BadHeader)
        );
        let raw = make_lnk("chrome.exe", Some("x"));
        assert_eq!(parse(&raw[..raw.len() - 8]), Err(LnkError::Truncated));
    }
}
