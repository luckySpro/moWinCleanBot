//! 内存版系统，用于测试执行器与撤销（任何平台可运行）。

use crate::{OpResult, RegBackup, SystemOps};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcState {
    Running,
    Suspended,
    Killed,
}

#[derive(Debug, Default, Clone)]
pub struct FakeOps {
    pub procs: HashMap<u32, ProcState>,
    pub images: HashMap<u32, String>,
    pub reg: HashMap<(String, String), (u32, Vec<u8>)>,
    pub tasks: HashMap<String, (bool, Vec<u8>)>,
    pub services: HashMap<String, u32>,
    pub files: HashMap<String, Vec<u8>>,
    pub browsers_running: HashSet<String>,
    pub restore_point_fails: bool,
    pub restore_points: Vec<String>,
    pub uninstalled: Vec<String>,
}

fn k(key: &str, value: &str) -> (String, String) {
    (key.to_lowercase(), value.to_lowercase())
}

pub fn sha(bytes: &[u8]) -> String {
    // 测试用：简单稳定的摘要（FNV-1a 64 位），无需额外依赖
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

impl SystemOps for FakeOps {
    fn suspend(&mut self, pid: u32) -> OpResult<()> {
        match self.procs.get_mut(&pid) {
            Some(s @ ProcState::Running) => {
                *s = ProcState::Suspended;
                Ok(())
            }
            _ => Err("进程不存在".into()),
        }
    }
    fn resume(&mut self, pid: u32) -> OpResult<()> {
        match self.procs.get_mut(&pid) {
            Some(s) if *s != ProcState::Killed => {
                *s = ProcState::Running;
                Ok(())
            }
            _ => Err("进程不存在".into()),
        }
    }
    fn kill(&mut self, pid: u32) -> OpResult<()> {
        self.procs
            .insert(pid, ProcState::Killed)
            .map(|_| ())
            .ok_or_else(|| "进程不存在".into())
    }
    fn process_image(&self, pid: u32) -> Option<String> {
        self.images.get(&pid).cloned()
    }
    fn reg_backup(&self, key: &str, value: &str) -> OpResult<RegBackup> {
        Ok(match self.reg.get(&k(key, value)) {
            Some((t, b)) => RegBackup {
                key: key.into(),
                value: value.into(),
                vtype: Some(*t),
                bytes: b.clone(),
            },
            None => RegBackup {
                key: key.into(),
                value: value.into(),
                vtype: None,
                bytes: vec![],
            },
        })
    }
    fn reg_restore(&mut self, b: &RegBackup) -> OpResult<()> {
        match b.vtype {
            Some(t) => {
                self.reg.insert(k(&b.key, &b.value), (t, b.bytes.clone()));
            }
            None => {
                self.reg.remove(&k(&b.key, &b.value));
            }
        }
        Ok(())
    }
    fn reg_delete(&mut self, key: &str, value: &str) -> OpResult<()> {
        self.reg
            .remove(&k(key, value))
            .map(|_| ())
            .ok_or_else(|| "值不存在".into())
    }
    fn reg_set_string(&mut self, key: &str, value: &str, data: &str) -> OpResult<()> {
        self.reg
            .insert(k(key, value), (1, data.as_bytes().to_vec()));
        Ok(())
    }
    fn reg_set_dword(&mut self, key: &str, value: &str, data: u32) -> OpResult<()> {
        self.reg
            .insert(k(key, value), (4, data.to_le_bytes().to_vec()));
        Ok(())
    }
    fn task_xml(&self, path: &str) -> OpResult<Vec<u8>> {
        self.tasks
            .get(path)
            .map(|t| t.1.clone())
            .ok_or_else(|| "任务不存在".into())
    }
    fn task_set_enabled(&mut self, path: &str, enabled: bool) -> OpResult<()> {
        self.tasks
            .get_mut(path)
            .map(|t| t.0 = enabled)
            .ok_or_else(|| "任务不存在".into())
    }
    fn task_delete(&mut self, path: &str) -> OpResult<()> {
        self.tasks
            .remove(path)
            .map(|_| ())
            .ok_or_else(|| "任务不存在".into())
    }
    fn task_recreate(&mut self, path: &str, xml: &[u8]) -> OpResult<()> {
        self.tasks.insert(path.into(), (true, xml.to_vec()));
        Ok(())
    }
    fn service_start_type(&self, name: &str) -> OpResult<u32> {
        self.services
            .get(name)
            .copied()
            .ok_or_else(|| "服务不存在".into())
    }
    fn service_set_start_type(&mut self, name: &str, start: u32) -> OpResult<()> {
        self.services
            .get_mut(name)
            .map(|s| *s = start)
            .ok_or_else(|| "服务不存在".into())
    }
    fn service_stop(&mut self, _name: &str) -> OpResult<()> {
        Ok(())
    }
    fn run_uninstaller(&mut self, key: &str) -> OpResult<()> {
        self.uninstalled.push(key.into());
        Ok(())
    }
    fn read_file(&self, path: &str) -> OpResult<Vec<u8>> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| format!("文件不存在：{path}"))
    }
    fn write_file(&mut self, path: &str, bytes: &[u8]) -> OpResult<()> {
        self.files.insert(path.into(), bytes.to_vec());
        Ok(())
    }
    fn remove_file(&mut self, path: &str) -> OpResult<()> {
        self.files
            .remove(path)
            .map(|_| ())
            .ok_or_else(|| "文件不存在".into())
    }
    fn sha256(&self, path: &str) -> OpResult<String> {
        self.read_file(path).map(|b| sha(&b))
    }
    fn hosts_path(&self) -> String {
        r"C:\Windows\System32\drivers\etc\hosts".into()
    }
    fn browser_prefs_path(&self, browser: &str, profile: &str) -> Option<String> {
        Some(format!(r"C:\prefs\{browser}\{profile}\Preferences"))
    }
    fn browser_running(&self, browser: &str) -> bool {
        self.browsers_running.contains(browser)
    }
    fn proxy_key(&self) -> String {
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings".into()
    }
    fn create_restore_point(&mut self, description: &str) -> OpResult<()> {
        if self.restore_point_fails {
            return Err("系统还原已关闭".into());
        }
        self.restore_points.push(description.into());
        Ok(())
    }
}
