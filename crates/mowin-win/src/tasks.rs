//! 计划任务 XML（`%SystemRoot%\System32\Tasks\…`）解析。读文件比 COM 接口更快，也能看到隐藏任务。

use roxmltree::Document;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TaskInfo {
    pub enabled: bool,
    pub hidden: bool,
    pub author: Option<String>,
    pub command: Option<String>,
    pub arguments: Option<String>,
    /// 规范化后的触发器：`every_30m`、`logon`、`boot`、`daily`、`idle`、`event`、`once`、`weekly`……多个用逗号连接。
    pub trigger: String,
}

/// 解码任务文件：通常是带 BOM 的 UTF-16 LE，也兼容 UTF-8。
pub fn decode(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) || (bytes.len() > 1 && bytes[1] == 0) {
        let start = if bytes.starts_with(&[0xFF, 0xFE]) {
            2
        } else {
            0
        };
        let u: Vec<u16> = bytes[start..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        String::from_utf16_lossy(&u)
    } else {
        String::from_utf8_lossy(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes))
            .into_owned()
    }
}

/// ISO 8601 时长（PT30M、PT1H、P1D）→ 分钟。
fn duration_minutes(d: &str) -> Option<u64> {
    let re = regex::Regex::new(r"^P(?:(\d+)D)?(?:T(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?)?$").ok()?;
    let c = re.captures(d.trim())?;
    let n = |i| {
        c.get(i)
            .map_or(0, |m| m.as_str().parse::<u64>().unwrap_or(0))
    };
    Some(n(1) * 1440 + n(2) * 60 + n(3) + n(4) / 60)
}

pub fn parse(xml: &str) -> Result<TaskInfo, roxmltree::Error> {
    let doc = Document::parse(xml)?;
    let find = |name: &str| doc.descendants().find(|n| n.has_tag_name(name));
    let text = |name: &str| {
        find(name)
            .and_then(|n| n.text())
            .map(|s| s.trim().to_string())
    };
    let mut info = TaskInfo {
        enabled: text("Enabled").is_none_or(|s| s != "false"),
        hidden: text("Hidden").is_some_and(|s| s == "true"),
        author: text("Author"),
        command: find("Exec")
            .and_then(|e| e.children().find(|c| c.has_tag_name("Command")))
            .and_then(|c| c.text())
            .map(|s| s.trim().to_string()),
        arguments: find("Exec")
            .and_then(|e| e.children().find(|c| c.has_tag_name("Arguments")))
            .and_then(|c| c.text())
            .map(|s| s.trim().to_string()),
        trigger: String::new(),
    };
    let mut trig = vec![];
    if let Some(ts) = find("Triggers") {
        for t in ts.children().filter(|c| c.is_element()) {
            let interval = t
                .descendants()
                .find(|n| n.has_tag_name("Interval"))
                .and_then(|n| n.text())
                .and_then(duration_minutes);
            let base = match t.tag_name().name() {
                "LogonTrigger" => "logon",
                "BootTrigger" => "boot",
                "IdleTrigger" => "idle",
                "EventTrigger" => "event",
                "TimeTrigger" => "once",
                "SessionStateChangeTrigger" => "session",
                "RegistrationTrigger" => "registration",
                "CalendarTrigger" => {
                    if t.descendants().any(|n| n.has_tag_name("ScheduleByWeek")) {
                        "weekly"
                    } else if t.descendants().any(|n| n.has_tag_name("ScheduleByMonth")) {
                        "monthly"
                    } else {
                        "daily"
                    }
                }
                other => other,
            };
            match interval {
                Some(m) if m > 0 => trig.push(format!("every_{m}m")),
                _ => trig.push(base.to_string()),
            }
        }
    }
    info.trigger = trig.join(",");
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Author>Microsoft Corporation</Author></RegistrationInfo>
  <Triggers>
    <TimeTrigger><Repetition><Interval>PT30M</Interval></Repetition><StartBoundary>2026-01-01T00:00:00</StartBoundary></TimeTrigger>
    <LogonTrigger/>
  </Triggers>
  <Settings><Enabled>true</Enabled><Hidden>true</Hidden></Settings>
  <Actions Context="Author"><Exec><Command>%APPDATA%\kx8\run.exe</Command><Arguments>-silent</Arguments></Exec></Actions>
</Task>"#;

    #[test]
    fn parses_utf16_task() {
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend(XML.encode_utf16().flat_map(|u| u.to_le_bytes()));
        let t = parse(&decode(&bytes)).unwrap();
        assert!(t.enabled && t.hidden);
        assert_eq!(t.command.as_deref(), Some(r"%APPDATA%\kx8\run.exe"));
        assert_eq!(t.arguments.as_deref(), Some("-silent"));
        assert_eq!(t.trigger, "every_30m,logon");
    }

    #[test]
    fn durations() {
        assert_eq!(duration_minutes("PT1H"), Some(60));
        assert_eq!(duration_minutes("P1D"), Some(1440));
        assert_eq!(duration_minutes("PT5M30S"), Some(5));
    }
}
