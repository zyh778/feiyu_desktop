//! 拖拽弹簧、甩抛反弹、多屏边界与 Q 弹挤压物理（与 src/shared/physics.ts 逐项对齐）。

use serde::{Deserialize, Serialize};

use crate::displays::{index_at_point, nearest_index, rect_bottom, rect_right, Rect};

pub const SPRING_K: f64 = 200.0;
pub const SPRING_C: f64 = 30.0;
pub const TRAIL_KEEP_MS: f64 = 200.0;
pub const RELEASE_WINDOW_MS: f64 = 150.0;
pub const RELEASE_STALE_MS: f64 = 150.0;
pub const MIN_SPAN_MS: f64 = 20.0;
pub const SEG_MIN_DT_MS: f64 = 8.0;
pub const DEAD_ZONE_SPEED: f64 = 500.0;
pub const MAX_THROW_SPEED: f64 = 3600.0;
pub const PEAK_WEIGHT: f64 = 0.5;
pub const ACCEL_REF: f64 = 8000.0;
pub const ACCEL_GAIN_MAX: f64 = 0.6;

pub const GRAVITY: f64 = 1400.0;
pub const RESTITUTION: f64 = 0.78;
pub const GROUND_FRICTION: f64 = 2.5;
pub const REST_VY: f64 = 40.0;
pub const REST_VX: f64 = 15.0;
pub const MAX_STEP_DT: f64 = 0.05;

pub const SQ_SQUASH: f64 = 0.55;
pub const SQ_DURATION_MS: f64 = 220.0;
pub const SQ_SOFT_SPEED: f64 = 300.0;
pub const SQ_HARD_SPEED: f64 = 1500.0;
pub const SQ_MAX_SQUASH: f64 = 0.55;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhysicsParams {
    pub gravity: f64,
    pub restitution: f64,
    pub ground_friction: f64,
    pub ceiling_bounce: bool,
    pub throw_power: f64,
    pub pet_collision: bool,
    #[serde(default = "default_drag_spring")]
    pub drag_spring: bool,
}

fn default_drag_spring() -> bool {
    true
}

impl Default for PhysicsParams {
    fn default() -> Self {
        Self {
            gravity: GRAVITY,
            restitution: RESTITUTION,
            ground_friction: GROUND_FRICTION,
            ceiling_bounce: true,
            throw_power: 1.0,
            pet_collision: false,
            drag_spring: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DragSample {
    pub t: f64,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThrowBounds {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThrowState {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThrowStepOutcome {
    pub state: ThrowState,
    pub screen: Option<usize>,
    pub bounced: bool,
    pub at_rest: bool,
}

#[derive(Debug, Clone)]
pub struct ThrowSpace {
    pub bounds: Vec<ThrowBounds>,
    pub areas: Vec<Rect>,
    pub panels: Vec<Rect>,
    pub size: f64,
    pub side_allow: f64,
}

impl ThrowSpace {
    pub fn new(areas: Vec<Rect>, panels: Option<Vec<Rect>>, size: f64, side_allow: f64) -> Self {
        let bounds = areas.iter().map(|&a| throw_bounds_in(a, size, side_allow)).collect();
        let panels = match panels {
            Some(p) if p.len() == areas.len() => p,
            _ => areas.clone(),
        };
        Self {
            bounds,
            areas,
            panels,
            size,
            side_allow,
        }
    }

    pub fn screen_of_box(&self, x: f64, y: f64) -> Option<usize> {
        let cx = x + self.size / 2.0;
        let cy = y + (self.size * 9.0 / 16.0) / 2.0;
        index_at_point(&self.areas, cx, cy).or_else(|| nearest_index(&self.areas, cx, cy))
    }
}

pub fn throw_bounds_in(area: Rect, size: f64, side_allow: f64) -> ThrowBounds {
    let h = size * 9.0 / 16.0;
    ThrowBounds {
        min_x: area.x - side_allow,
        min_y: area.y,
        max_x: rect_right(area) - size + side_allow,
        max_y: rect_bottom(area) - h,
    }
}

pub fn landing_squash(impact_speed: f64) -> f64 {
    let t = ((impact_speed.abs() - SQ_SOFT_SPEED) / (SQ_HARD_SPEED - SQ_SOFT_SPEED)).clamp(0.0, 1.0);
    (1.0 - t * (1.0 - SQ_MAX_SQUASH)).min(0.8)
}

pub fn squash_scale(u: f64, squash: f64) -> f64 {
    if u < 0.45 {
        let p = u / 0.45;
        return 1.0 - (1.0 - squash) * p * p;
    }
    let p = (u - 0.45) / 0.55;
    let c1 = 1.70158;
    let c3 = c1 + 1.0;
    let f = 1.0 + c3 * (p - 1.0).powi(3) + c1 * (p - 1.0).powi(2);
    (squash + (1.0 - squash) * f.max(0.0)).min(1.12)
}

pub fn spring_step(v: f64, x: f64, target: f64, dt: f64, power: f64) -> f64 {
    v + ((target - x) * SPRING_K - v * SPRING_C) * power * dt
}

fn soft_clamp_speed(speed: f64) -> f64 {
    if speed <= 0.0 {
        return 0.0;
    }
    MAX_THROW_SPEED * (1.0 - (-speed / MAX_THROW_SPEED).exp())
}

pub fn estimate_release_velocity(
    trail: &[DragSample],
    now: f64,
    physics: PhysicsParams,
) -> Option<(f64, f64)> {
    let last = *trail.last()?;
    if now - last.t > RELEASE_STALE_MS {
        return None;
    }
    let win: Vec<DragSample> = trail.iter().copied().filter(|s| now - s.t <= RELEASE_WINDOW_MS).collect();
    if win.len() < 2 {
        return None;
    }
    let first = win[0];
    let end = *win.last()?;
    let span_ms = end.t - first.t;
    if span_ms < MIN_SPAN_MS {
        return None;
    }
    let base_vx = ((end.x - first.x) / span_ms) * 1000.0;
    let base_vy = ((end.y - first.y) / span_ms) * 1000.0;
    let base_speed = base_vx.hypot(base_vy);
    if base_speed < 1e-6 {
        return None;
    }
    let mut seg_speeds = Vec::new();
    let (mut px, mut py, mut pt) = (first.x, first.y, first.t);
    for s in &win[1..] {
        let dt = s.t - pt;
        if dt >= SEG_MIN_DT_MS {
            seg_speeds.push(((s.x - px).hypot(s.y - py) / dt * 1000.0, s.t));
            px = s.x;
            py = s.y;
            pt = s.t;
        }
    }
    let peak_speed = seg_speeds.iter().map(|(s, _)| *s).fold(base_speed, f64::max);
    let mut accel = 0.0;
    if seg_speeds.len() >= 2 {
        let (first_s, first_t) = seg_speeds[0];
        let (last_s, last_t) = *seg_speeds.last()?;
        accel = (last_s - first_s) / ((last_t - first_t) / 1000.0).max(MIN_SPAN_MS / 1000.0);
    }
    let speed_before_clamp = ((1.0 - PEAK_WEIGHT) * base_speed + PEAK_WEIGHT * peak_speed)
        * (1.0 + (accel.max(0.0) / ACCEL_REF).min(1.0) * ACCEL_GAIN_MAX);
    let speed = soft_clamp_speed(speed_before_clamp) * physics.throw_power;
    if speed < DEAD_ZONE_SPEED {
        return None;
    }
    Some(((base_vx / base_speed) * speed, (base_vy / base_speed) * speed))
}

pub fn throw_step_region(
    s: ThrowState,
    dt_raw: f64,
    space: &ThrowSpace,
    physics: PhysicsParams,
    lock_screen: Option<usize>,
) -> ThrowStepOutcome {
    let dt = dt_raw.clamp(0.0, MAX_STEP_DT);
    let mut x = s.x;
    let mut y = s.y;
    let mut vx = s.vx;
    let mut vy = s.vy + physics.gravity * dt;
    x += vx * dt;
    y += vy * dt;

    if space.areas.is_empty() {
        return ThrowStepOutcome {
            state: ThrowState { x, y, vx, vy },
            screen: None,
            bounced: false,
            at_rest: false,
        };
    }

    let h = space.size * 9.0 / 16.0;
    let mut bounced = false;
    let locked = lock_screen.filter(|&i| i < space.areas.len());
    let pick = |i: usize| locked.unwrap_or(i);

    let cur = space.screen_of_box(x, y).unwrap_or(0);
    let idx = pick(cur);
    let b = space.bounds[idx];
    let pa = space.panels[idx];
    let cy = y + h / 2.0;
    if x < b.min_x {
        if locked.is_some() || index_at_point(&space.panels, pa.x - 1.0, cy).is_none() {
            x = b.min_x;
            vx = vx.abs() * physics.restitution;
            bounced = true;
        }
    } else if x > b.max_x {
        if locked.is_some() || index_at_point(&space.panels, rect_right(pa), cy).is_none() {
            x = b.max_x;
            vx = -vx.abs() * physics.restitution;
            bounced = true;
        }
    }

    let cur = space.screen_of_box(x, y).unwrap_or(0);
    let idx = pick(cur);
    let b = space.bounds[idx];
    let pa2 = space.panels[idx];
    let cx = x + space.size / 2.0;
    if y < b.min_y {
        if physics.ceiling_bounce
            && (locked.is_some() || index_at_point(&space.panels, cx, pa2.y - 1.0).is_none())
        {
            y = b.min_y;
            vy = vy.abs() * physics.restitution;
            bounced = true;
        }
    } else if y >= b.max_y {
        if locked.is_some() || index_at_point(&space.panels, cx, rect_bottom(pa2)).is_none() {
            y = b.max_y;
            vx *= (1.0 - physics.ground_friction * dt).max(0.0);
            if vy.abs() < REST_VY {
                vy = 0.0;
            } else {
                vy = -vy.abs() * physics.restitution;
            }
            bounced = true;
        }
    }

    let cur = pick(space.screen_of_box(x, y).unwrap_or(0));
    let b = space.bounds[cur];
    let speed = vx.hypot(vy);
    let at_rest = (y >= b.max_y - 1.0 && vy.abs() < 1.0 && vx.abs() < REST_VX)
        || (bounced && speed < REST_VY && vy.abs() < 1.0);
    ThrowStepOutcome {
        state: ThrowState { x, y, vx, vy },
        screen: Some(cur),
        bounced,
        at_rest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounce_on_right_wall_reverses_vx() {
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        };
        let space = ThrowSpace::new(vec![area], None, 306.0, 90.0);
        let out = throw_step_region(
            ThrowState {
                x: 1700.0,
                y: 200.0,
                vx: 800.0,
                vy: 0.0,
            },
            0.05,
            &space,
            PhysicsParams::default(),
            None,
        );
        assert!(out.bounced);
        assert!(out.state.vx < 0.0);
    }

    #[test]
    fn squash_curve_hits_minimum_and_recovers() {
        assert!((squash_scale(0.0, SQ_SQUASH) - 1.0).abs() < 1e-6);
        assert!((squash_scale(0.45, SQ_SQUASH) - SQ_SQUASH).abs() < 1e-6);
        assert!((squash_scale(1.0, SQ_SQUASH) - 1.0).abs() < 1e-6);
    }
}
