//! 与 640×360 原版素材绑定的运行期几何常量（与 src/shared/constants.ts 逐项对齐）。

pub const CANVAS_W: f64 = 640.0;
pub const CANVAS_H: f64 = 360.0;
pub const FEET_Y: f64 = 330.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HitBox {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

pub const HIT_BOX: HitBox = HitBox {
    x0: 200.0,
    y0: 50.0,
    x1: 440.0,
    y1: 335.0,
};

pub const DRAG_THRESHOLD: f64 = 5.0;
pub const PET_REF_WIDTH: f64 = 462.0;
pub const ANIMATION_EXT: &str = ".webm";
