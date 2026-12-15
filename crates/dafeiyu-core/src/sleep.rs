//! 会话内睡眠状态（与 src/host/sleep.ts 逐项对齐）：按宠物隔离、幂等、重启后自然醒来。

use std::collections::HashMap;
use serde::{Deserialize, Serialize};

pub const SLEEP_ANIMATION: &str = "原地小憩沉眠";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SleepSnapshot {
    pub sleeping: bool,
    pub animation: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SleepActionResult {
    pub ok: bool,
    pub sleeping: bool,
    pub changed: bool,
    pub animation: Option<String>,
}

#[derive(Debug, Default)]
pub struct SleepStore {
    sleeping: HashMap<String, bool>,
}

impl SleepStore {
    pub fn is_sleeping(&self, pet_id: &str) -> bool {
        self.sleeping.get(pet_id).copied().unwrap_or(false)
    }

    pub fn snapshot(&self, pet_id: &str) -> SleepSnapshot {
        let s = self.is_sleeping(pet_id);
        SleepSnapshot {
            sleeping: s,
            animation: s.then(|| SLEEP_ANIMATION.to_string()),
        }
    }

    pub fn set_sleeping(&mut self, pet_id: &str, target: bool) -> SleepActionResult {
        let prev = self.is_sleeping(pet_id);
        self.sleeping.insert(pet_id.to_string(), target);
        SleepActionResult {
            ok: true,
            sleeping: target,
            changed: prev != target,
            animation: target.then(|| SLEEP_ANIMATION.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_is_idempotent_and_isolated() {
        let mut store = SleepStore::default();
        let first = store.set_sleeping("dafeiyu", true);
        assert!(first.sleeping && first.changed);
        assert_eq!(first.animation.as_deref(), Some(SLEEP_ANIMATION));
        let second = store.set_sleeping("dafeiyu", true);
        assert!(second.sleeping && !second.changed);
        assert!(!store.is_sleeping("other"));
        let wake = store.set_sleeping("dafeiyu", false);
        assert!(!wake.sleeping && wake.changed);
    }
}
