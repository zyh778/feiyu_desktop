//! 多显示器工作区并集几何（与 src/shared/displays.ts 逐项对齐）。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasMargin {
    pub l: f64,
    pub r: f64,
    pub t: f64,
    pub b: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FittedCanvas {
    pub window: Rect,
    pub margin: CanvasMargin,
}

#[inline]
pub fn rect_right(r: Rect) -> f64 {
    r.x + r.width
}

#[inline]
pub fn rect_bottom(r: Rect) -> f64 {
    r.y + r.height
}

#[inline]
pub fn point_in_rect(r: Rect, x: f64, y: f64) -> bool {
    x >= r.x && x < rect_right(r) && y >= r.y && y < rect_bottom(r)
}

pub fn index_at_point(rects: &[Rect], x: f64, y: f64) -> Option<usize> {
    rects.iter().position(|&r| point_in_rect(r, x, y))
}

pub fn dist_to_rect_sq(r: Rect, x: f64, y: f64) -> f64 {
    let dx = (r.x - x).max(0.0).max(x - rect_right(r));
    let dy = (r.y - y).max(0.0).max(y - rect_bottom(r));
    dx * dx + dy * dy
}

pub fn nearest_index(rects: &[Rect], x: f64, y: f64) -> Option<usize> {
    let mut best = None;
    let mut best_d = f64::INFINITY;
    for (i, &r) in rects.iter().enumerate() {
        let d = dist_to_rect_sq(r, x, y);
        if d < best_d {
            best_d = d;
            best = Some(i);
        }
    }
    best
}

pub fn fit_desktop_canvas(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    padding: f64,
    area: Rect,
) -> Option<FittedCanvas> {
    if ![x, y, width, height, padding, area.x, area.y, area.width, area.height]
        .iter()
        .all(|v| v.is_finite())
        || width <= 0.0
        || height <= 0.0
        || padding < 0.0
        || area.width <= 0.0
        || area.height <= 0.0
    {
        return None;
    }
    let w = (width + 2.0 * padding).min(area.width);
    let h = (height + 2.0 * padding).min(area.height);
    let wx = (x - padding).min(area.x + area.width - w).max(area.x);
    let wy = (y - padding).min(area.y + area.height - h).max(area.y);
    Some(FittedCanvas {
        window: Rect {
            x: wx,
            y: wy,
            width: w,
            height: h,
        },
        margin: CanvasMargin {
            l: x - wx,
            r: wx + w - x - width,
            t: y - wy,
            b: wy + h - y - height,
        },
    })
}
