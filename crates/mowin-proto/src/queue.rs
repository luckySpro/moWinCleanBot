//! 离线队列：联网失败或额度不足时，未知项排队，按指数退避重试。

use crate::Item;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Queued {
    pub item: Item,
    pub attempts: u32,
    pub next_retry_unix: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OfflineQueue {
    pub entries: Vec<Queued>,
}

const BASE_DELAY: u64 = 60;
const MAX_DELAY: u64 = 6 * 3600;

impl OfflineQueue {
    /// 入队；同一指纹只保留一条。
    pub fn push(&mut self, item: Item, now: u64) {
        if self
            .entries
            .iter()
            .any(|q| q.item.fingerprint == item.fingerprint)
        {
            return;
        }
        self.entries.push(Queued {
            item,
            attempts: 0,
            next_retry_unix: now,
        });
    }

    /// 取出到期的条目。
    pub fn due(&self, now: u64) -> Vec<Item> {
        self.entries
            .iter()
            .filter(|q| q.next_retry_unix <= now)
            .map(|q| q.item.clone())
            .collect()
    }

    pub fn mark_failed(&mut self, item_id: &str, now: u64) {
        if let Some(q) = self.entries.iter_mut().find(|q| q.item.item_id == item_id) {
            q.attempts += 1;
            let delay = BASE_DELAY
                .saturating_mul(1 << q.attempts.min(16))
                .min(MAX_DELAY);
            q.next_retry_unix = now + delay;
        }
    }

    pub fn remove(&mut self, item_id: &str) {
        self.entries.retain(|q| q.item.item_id != item_id);
    }

    pub fn load(path: &Path) -> std::io::Result<Self> {
        match std::fs::read(path) {
            Ok(b) => serde_json::from_slice(&b).map_err(std::io::Error::other),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }

    /// 原子写入：同目录临时文件 + rename。
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let tmp = path.with_extension("tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mowin_core::model::{Finding, ItemKind};
    use mowin_core::normalize::PathEnv;

    #[test]
    fn backoff_dedup_and_persist() {
        let env = PathEnv::example("u");
        let item = Item::from_finding(&Finding::new(ItemKind::RunKey, "k", "n"), &env);
        let mut q = OfflineQueue::default();
        q.push(item.clone(), 100);
        q.push(item.clone(), 100);
        assert_eq!(q.entries.len(), 1);
        assert_eq!(q.due(100).len(), 1);
        q.mark_failed(&item.item_id, 100);
        assert!(q.due(100).is_empty());
        assert_eq!(q.entries[0].next_retry_unix, 100 + 120);
        for _ in 0..20 {
            q.mark_failed(&item.item_id, 0);
        }
        assert_eq!(q.entries[0].next_retry_unix, MAX_DELAY);

        let dir = std::env::temp_dir().join(format!("mowin-q-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("queue.json");
        q.save(&p).unwrap();
        assert_eq!(OfflineQueue::load(&p).unwrap(), q);
        q.remove(&item.item_id);
        assert!(q.entries.is_empty());
        std::fs::remove_dir_all(dir).ok();
    }
}
