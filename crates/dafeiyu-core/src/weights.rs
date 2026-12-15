//! 动作频率百分比计算（与 src/shared/weights.ts 逐项对齐）。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Weights {
    pub idle: u32,
    pub turn: u32,
    pub move_weight: u32,
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            idle: 10,
            turn: 5,
            move_weight: 5,
        }
    }
}

impl Weights {
    pub fn is_valid(self) -> bool {
        self.idle.saturating_add(self.turn).saturating_add(self.move_weight) <= 100
    }

    pub fn action_percent(self) -> u32 {
        100u32.saturating_sub(self.idle.saturating_add(self.turn).saturating_add(self.move_weight))
    }
}
