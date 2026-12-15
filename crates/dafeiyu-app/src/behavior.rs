//! 桌宠运行时配置解析、106 动作级联菜单、随机动作链、漫游运动与问答窗八方向缩放计算。

use dafeiyu_core::displays::Rect;
use dafeiyu_core::menu::{build_action_groups, is_no_mirror_animation};
use dafeiyu_core::pet_size::resolve_pet_size_px;
use dafeiyu_core::physics::PhysicsParams;
use dafeiyu_core::weights::Weights;
use muda::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct MoveAnimSpec {
    pub name: String,
    pub min_dist: f64,
    pub max_dist: f64,
    pub margin: f64,
    pub lead_sec: f64,
    pub tail_sec: f64,
}

#[derive(Debug, Clone)]
pub struct CategoryPool {
    pub weight: u32,
    pub no_mirror: bool,
    pub actions: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct PetRuntimeConfig {
    pub size: f64,
    pub size_percent: Option<f64>,
    pub corner: String,
    pub margin_x: f64,
    pub margin_y: f64,
    pub fixed_enabled: bool,
    pub whisper_enabled: bool,
    pub whisper_sec: u64,
    pub confine_to_screen: bool,
    pub physics: PhysicsParams,
    pub weights: Weights,
    pub idle_anims: Vec<String>,
    pub turn_anims: Vec<String>,
    pub drag_anims: Vec<String>,
    pub click_anims: Vec<String>,
    pub move_anims: Vec<MoveAnimSpec>,
    pub categories: Vec<CategoryPool>,
}

impl PetRuntimeConfig {
    pub fn from_config(cfg: &Value) -> Self {
        let pet = cfg
            .get("pets")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.first());
        let size = pet
            .and_then(|p| p.get("size"))
            .and_then(|v| v.as_f64())
            .filter(|n| n.is_finite() && *n > 0.0)
            .unwrap_or(462.0);
        let size_percent = pet
            .and_then(|p| p.get("sizePercent"))
            .and_then(|v| v.as_f64())
            .filter(|n| n.is_finite() && *n >= 1.0);
        let pos = pet.and_then(|p| p.get("position"));
        let corner = pos
            .and_then(|p| p.get("corner"))
            .and_then(|v| v.as_str())
            .unwrap_or("bottom-right")
            .to_string();
        let margin_x = pos
            .and_then(|p| p.get("marginX"))
            .and_then(|v| v.as_f64())
            .unwrap_or(24.0);
        let margin_y = pos
            .and_then(|p| p.get("marginY"))
            .and_then(|v| v.as_f64())
            .unwrap_or(36.0);
        let fixed_enabled = pet
            .and_then(|p| p.get("fixedEnabled"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let whisper_enabled = pet
            .and_then(|p| p.get("whisperEnabled"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let whisper_sec = cfg
            .pointer("/eventsRefreshSec/whisper")
            .and_then(|v| v.as_u64())
            .filter(|&s| (30..=86400).contains(&s))
            .unwrap_or(300);
        let confine_to_screen = cfg
            .get("confineToScreen")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let mut physics = PhysicsParams::default();
        if let Some(ph) = cfg.get("physics").and_then(|v| v.as_object()) {
            if let Some(v) = ph.get("gravity").and_then(|x| x.as_f64()) {
                physics.gravity = v.max(0.0);
            }
            if let Some(v) = ph.get("restitution").and_then(|x| x.as_f64()) {
                physics.restitution = v.clamp(0.0, 1.0);
            }
            if let Some(v) = ph.get("groundFriction").and_then(|x| x.as_f64()) {
                physics.ground_friction = v.max(0.0);
            }
            if let Some(v) = ph.get("ceilingBounce").and_then(|x| x.as_bool()) {
                physics.ceiling_bounce = v;
            }
            if let Some(v) = ph.get("throwPower").and_then(|x| x.as_f64()) {
                if v > 0.0 {
                    physics.throw_power = v;
                }
            }
            if let Some(v) = ph.get("dragSpring").and_then(|x| x.as_bool()) {
                physics.drag_spring = v;
            }
        }

        let weights = cfg
            .get("animationWeights")
            .and_then(|v| v.as_object())
            .map(|w| Weights {
                idle: w.get("idle").and_then(|x| x.as_u64()).unwrap_or(10) as u32,
                turn: w.get("turn").and_then(|x| x.as_u64()).unwrap_or(5) as u32,
                move_weight: w.get("move").and_then(|x| x.as_u64()).unwrap_or(5) as u32,
            })
            .filter(|w| w.is_valid())
            .unwrap_or_default();

        let str_list = |ptr: &str| -> Vec<String> {
            cfg.pointer(ptr)
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default()
        };

        let idle_anims = str_list("/animations/idle");
        let turn_anims = str_list("/animations/turn");
        let drag_anims = str_list("/animations/drag");
        let click_anims = str_list("/animations/clicks");

        let def_move = cfg.pointer("/animations/moves/default");
        let def_min = def_move.and_then(|d| d.get("minDist")).and_then(|v| v.as_f64()).unwrap_or(60.0);
        let def_max = def_move.and_then(|d| d.get("maxDist")).and_then(|v| v.as_f64()).unwrap_or(240.0);
        let def_margin = def_move.and_then(|d| d.get("margin")).and_then(|v| v.as_f64()).unwrap_or(20.0);
        let def_lead = def_move.and_then(|d| d.get("leadSec")).and_then(|v| v.as_f64()).unwrap_or(2.0);
        let def_tail = def_move.and_then(|d| d.get("tailSec")).and_then(|v| v.as_f64()).unwrap_or(2.0);

        let move_anims = cfg
            .pointer("/animations/moves/actions")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        let name = item.get("name")?.as_str()?.to_string();
                        let p = item.get("params");
                        Some(MoveAnimSpec {
                            name,
                            min_dist: p.and_then(|x| x.get("minDist")).and_then(|v| v.as_f64()).unwrap_or(def_min),
                            max_dist: p.and_then(|x| x.get("maxDist")).and_then(|v| v.as_f64()).unwrap_or(def_max),
                            margin: p.and_then(|x| x.get("margin")).and_then(|v| v.as_f64()).unwrap_or(def_margin),
                            lead_sec: p.and_then(|x| x.get("leadSec")).and_then(|v| v.as_f64()).unwrap_or(def_lead),
                            tail_sec: p.and_then(|x| x.get("tailSec")).and_then(|v| v.as_f64()).unwrap_or(def_tail),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let categories = cfg
            .pointer("/animations/categories")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|c| {
                        let actions: Vec<String> = c
                            .get("actions")?
                            .as_array()?
                            .iter()
                            .filter_map(|x| x.as_str().map(String::from))
                            .collect();
                        if actions.is_empty() {
                            return None;
                        }
                        Some(CategoryPool {
                            weight: c.get("weight").and_then(|v| v.as_u64()).unwrap_or(10) as u32,
                            no_mirror: c.get("noMirror").and_then(|v| v.as_bool()).unwrap_or(false),
                            actions,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        Self {
            size,
            size_percent,
            corner,
            margin_x,
            margin_y,
            fixed_enabled,
            whisper_enabled,
            whisper_sec,
            confine_to_screen,
            physics,
            weights,
            idle_anims,
            turn_anims,
            drag_anims,
            click_anims,
            move_anims,
            categories,
        }
    }

    pub fn effective_pet_size(&self, primary_width_px: f64) -> (f64, f64) {
        let w = resolve_pet_size_px(self.size, self.size_percent, primary_width_px).clamp(160.0, 960.0);
        (w, w * 9.0 / 16.0)
    }

    pub fn default_idle(&self) -> &str {
        self.idle_anims
            .first()
            .map(String::as_str)
            .unwrap_or("待机呼吸休闲")
    }

    pub fn default_drag(&self) -> Option<&str> {
        self.drag_anims.first().map(String::as_str)
    }
}

pub fn compute_corner_position(area: Rect, pet_w: f64, pet_h: f64, cfg: &PetRuntimeConfig) -> (f64, f64) {
    let x = match cfg.corner.as_str() {
        "top-left" | "bottom-left" => area.x + cfg.margin_x,
        _ => area.x + area.width - pet_w - cfg.margin_x,
    };
    let y = match cfg.corner.as_str() {
        "top-left" | "top-right" => area.y + cfg.margin_y,
        _ => area.y + area.height - pet_h - cfg.margin_y,
    };
    (x, y)
}

#[derive(Debug, Clone)]
pub enum NextRandomAction {
    Idle(String),
    Turn(String),
    Move {
        anim: String,
        dist_px: f64,
        margin: f64,
        lead_sec: f64,
        tail_sec: f64,
    },
    Play {
        anim: String,
        force_face_left: bool,
    },
}

/// 轻量级确定性伪随机数步进器（SplitMix64），免除 rand crate 体积。
pub fn next_rand(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// 根据 animationWeights、fixedEnabled 与当前朝向抽取下一段随机行为。
pub fn pick_next_random_step(
    cfg: &PetRuntimeConfig,
    raw_cfg: &Value,
    facing_right: bool,
    pet_w: f64,
    seed: &mut u64,
) -> NextRandomAction {
    let roll = (next_rand(seed) % 100) as u32;
    let idle_w = cfg.weights.idle;
    let turn_w = if cfg.fixed_enabled { 0 } else { cfg.weights.turn };
    let move_w = if cfg.fixed_enabled { 0 } else { cfg.weights.move_weight };

    if roll < idle_w {
        let name = pick_from(&cfg.idle_anims, seed)
            .unwrap_or_else(|| "待机呼吸休闲".to_string());
        return NextRandomAction::Idle(name);
    }
    if roll < idle_w + turn_w && !cfg.turn_anims.is_empty() {
        let name = pick_from(&cfg.turn_anims, seed).unwrap();
        return NextRandomAction::Turn(name);
    }
    if roll < idle_w + turn_w + move_w && !cfg.move_anims.is_empty() {
        let idx = (next_rand(seed) as usize) % cfg.move_anims.len();
        let spec = &cfg.move_anims[idx];
        let frac = ((next_rand(seed) % 1000) as f64) / 1000.0;
        let base_dist = spec.min_dist + (spec.max_dist - spec.min_dist).max(0.0) * frac;
        let scaled_dist = base_dist * (pet_w / 462.0);
        return NextRandomAction::Move {
            anim: spec.name.clone(),
            dist_px: scaled_dist,
            margin: spec.margin,
            lead_sec: spec.lead_sec,
            tail_sec: spec.tail_sec,
        };
    }

    // 随机小动作分类（朝右时过滤 noMirror 含文字动作）
    let eligible: Vec<&CategoryPool> = cfg
        .categories
        .iter()
        .filter(|c| (!facing_right || !c.no_mirror) && !c.actions.is_empty())
        .collect();
    let total_w: u32 = eligible.iter().map(|c| c.weight.max(1)).sum();
    if total_w > 0 {
        let mut cursor = (next_rand(seed) as u32) % total_w;
        for cat in eligible {
            let w = cat.weight.max(1);
            if cursor < w {
                if let Some(anim) = pick_from(&cat.actions, seed) {
                    let force_face_left = is_no_mirror_animation(raw_cfg, &anim);
                    return NextRandomAction::Play {
                        anim,
                        force_face_left,
                    };
                }
                break;
            }
            cursor -= w;
        }
    }

    NextRandomAction::Idle(cfg.default_idle().to_string())
}

pub fn pick_from(list: &[String], seed: &mut u64) -> Option<String> {
    if list.is_empty() {
        return None;
    }
    let idx = (next_rand(seed) as usize) % list.len();
    Some(list[idx].clone())
}

/// 构建完整原生系统级联右键菜单（覆盖全部 106 动作分类 + 睡眠/唤醒 + 合并对话）。
pub fn build_pet_context_menu(cfg: &Value, all_actions: &[String], sleeping: bool) -> Menu {
    let menu = Menu::new();
    let item_ask = MenuItem::with_id("pet:ask", "快捷问答", true, None);
    let item_chat = MenuItem::with_id("pet:chat", "和大肥鱼聊天（有记忆）", true, None);
    let item_whisper = MenuItem::with_id("pet:whisper", "现在碎碎念一句", !sleeping, None);
    let sleep_label = if sleeping { "唤醒桌宠" } else { "让桌宠休息" };
    let item_sleep = MenuItem::with_id("pet:toggle-sleep", sleep_label, true, None);

    let actions_root = Submenu::new("动作", !sleeping);
    let groups = build_action_groups(cfg);
    if !groups.is_empty() {
        for group in groups {
            let sub = Submenu::new(&group.label, !sleeping);
            let mut added = 0usize;
            for anim in group.actions {
                if all_actions.iter().any(|a| a == &anim) {
                    let _ = sub.append(&MenuItem::with_id(
                        format!("anim:{anim}"),
                        &anim,
                        !sleeping,
                        None,
                    ));
                    added += 1;
                }
            }
            if added > 0 {
                let _ = actions_root.append(&sub);
            }
        }
    } else {
        for anim in all_actions.iter().take(20) {
            let _ = actions_root.append(&MenuItem::with_id(
                format!("anim:{anim}"),
                anim,
                !sleeping,
                None,
            ));
        }
    }

    let item_reset = MenuItem::with_id("pet:reset-pos", "回到初始位置", true, None);
    let item_settings = MenuItem::with_id("pet:settings", "桌宠设置", true, None);
    let item_reload = MenuItem::with_id("pet:reload", "重载配置", true, None);
    let item_quit = MenuItem::with_id("pet:quit", "退出大肥鱼", true, None);

    let _ = menu.append_items(&[
        &item_ask,
        &item_chat,
        &item_whisper,
        &item_sleep,
        &PredefinedMenuItem::separator(),
        &actions_root,
        &PredefinedMenuItem::separator(),
        &item_reset,
        &item_settings,
        &item_reload,
        &PredefinedMenuItem::separator(),
        &item_quit,
    ]);
    menu
}

/// 快捷问答窗八方向拖动缩放状态（最小 440×240，最大高度不超过主屏一半）。
#[derive(Debug, Clone)]
pub struct AssistantResizeDrag {
    pub direction: String,
    pub start_x: f64,
    pub start_y: f64,
    pub orig_x: f64,
    pub orig_y: f64,
    pub orig_w: f64,
    pub orig_h: f64,
}

impl AssistantResizeDrag {
    pub fn compute(&self, cur_x: f64, cur_y: f64, screen: Rect) -> (f64, f64, f64, f64) {
        let min_w = 440.0_f64;
        let min_h = 240.0_f64;
        let max_w = (screen.width - 40.0).max(min_w);
        let max_h = (screen.height * 0.5).max(min_h);

        let dx = cur_x - self.start_x;
        let dy = cur_y - self.start_y;
        let mut x = self.orig_x;
        let mut y = self.orig_y;
        let mut w = self.orig_w;
        let mut h = self.orig_h;

        if self.direction.contains('e') {
            w = (self.orig_w + dx).clamp(min_w, max_w);
        }
        if self.direction.contains('w') {
            let next_w = (self.orig_w - dx).clamp(min_w, max_w);
            x = self.orig_x + (self.orig_w - next_w);
            w = next_w;
        }
        if self.direction.contains('s') {
            h = (self.orig_h + dy).clamp(min_h, max_h);
        }
        if self.direction.contains('n') {
            let next_h = (self.orig_h - dy).clamp(min_h, max_h);
            y = self.orig_y + (self.orig_h - next_h);
            h = next_h;
        }
        (x, y, w, h)
    }
}
