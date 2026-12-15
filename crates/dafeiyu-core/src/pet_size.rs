//! 人物占主屏宽度上限换算（与 src/shared/pet-size.ts 逐项对齐）。

use crate::constants::{CANVAS_W, HIT_BOX};

pub const SIZE_PERCENT_DEFAULT: f64 = 20.0;
const BODY_WIDTH_RATIO: f64 = (HIT_BOX.x1 - HIT_BOX.x0) / CANVAS_W;

pub fn is_valid_size_percent(value: f64) -> bool {
    value.is_finite() && value >= 1.0
}

pub fn resolve_pet_size_px(size_px: f64, size_percent: Option<f64>, viewport_width_px: f64) -> f64 {
    let percent = size_percent.unwrap_or(SIZE_PERCENT_DEFAULT);
    if !is_valid_size_percent(percent) || !viewport_width_px.is_finite() || viewport_width_px <= 0.0 {
        return size_px;
    }
    size_px.min(viewport_width_px * percent / 100.0 / BODY_WIDTH_RATIO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_body_percent_with_pixel_cap() {
        let actual = resolve_pet_size_px(900.0, Some(20.0), 1920.0);
        // 1920 * 0.2 / (240 / 640) = 1024 -> capped by 900
        assert!((actual - 900.0).abs() < 1e-6);
        let scaled = resolve_pet_size_px(900.0, Some(10.0), 1920.0);
        assert!((scaled - 512.0).abs() < 1e-6);
    }
}
