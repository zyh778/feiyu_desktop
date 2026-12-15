//! 桌宠配置（JSONC）读写、合并、首次初始化与校验，100% 兼容 1.3.2 main-config.jsonc。

use std::fs;
use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use jsonc_parser::parse_to_serde_value;
use serde_json::{json, Map, Value};

use crate::pet_size::is_valid_size_percent;

/// 解析带注释的 JSONC 文件为 serde_json::Value。
pub fn parse_jsonc(raw: &str) -> Result<Value> {
    parse_to_serde_value(raw, &Default::default())
        .map_err(|e| anyhow!("JSONC 解析失败：{e}"))?
        .ok_or_else(|| anyhow!("JSONC 内容为空"))
}

/// 首次运行创建用户层 main-config.jsonc（与 desktop/main.mjs prepareConfig 对齐）。
pub fn prepare_user_config(default_file: &Path, user_file: &Path, auto_whisper: bool) -> Result<()> {
    if let Some(parent) = user_file.parent() {
        fs::create_dir_all(parent)?;
        fs::create_dir_all(parent.join("pet"))?;
    }
    if user_file.exists() {
        return Ok(());
    }
    let mut cfg = read_merged_config(default_file, user_file)?;
    if let Some(pets) = cfg.get_mut("pets").and_then(|v| v.as_array_mut()) {
        if let Some(first) = pets.first_mut().and_then(|v| v.as_object_mut()) {
            first.insert("id".into(), json!("dafeiyu"));
            first.insert("name".into(), json!("大肥鱼"));
            first.insert("display".into(), json!("desktop"));
            first.insert("balanceEnabled".into(), json!(false));
            first.insert("whisperEnabled".into(), json!(auto_whisper));
            first.insert("workStatusEnabled".into(), json!(false));
            first.insert(
                "position".into(),
                json!({ "corner": "bottom-right", "marginX": 24, "marginY": 36 }),
            );
            pets.truncate(1);
        }
    }
    if let Some(obj) = cfg.as_object_mut() {
        obj.insert("notificationsEnabled".into(), json!(false));
        obj.insert(
            "whisperPrompt".into(),
            json!("你叫大肥鱼，是主人桌面上的原版蓝发鲸鱼小女仆。自然、温柔、俏皮地用中文说一句日常碎碎念，20字以内。不要解释自己，不提AI，不编造主人的工作成果。"),
        );
    }
    write_json_atomic(user_file, &cfg)
}

/// 读取内置默认 config.jsonc 并叠加用户层 main-config.jsonc（整段顶层合并 + 缺省补齐）。
pub fn read_merged_config(default_file: &Path, user_file: &Path) -> Result<Value> {
    let default_raw = fs::read_to_string(default_file)
        .with_context(|| format!("读取默认配置失败：{}", default_file.display()))?;
    let mut base = parse_jsonc(&default_raw)?;

    if user_file.exists() {
        if let Ok(user_raw) = fs::read_to_string(user_file) {
            if let Ok(Value::Object(user_obj)) = parse_jsonc(&user_raw) {
                if let Some(base_obj) = base.as_object_mut() {
                    for (k, v) in user_obj {
                        base_obj.insert(k, v);
                    }
                }
            }
        }
    }

    ensure_config_defaults(&mut base);
    Ok(base)
}

/// 校验前端 PUT /dsh-pet-7340/config 提交的配置体；不合法直接报错且不写盘。
pub fn validate_and_save_config(default_file: &Path, user_file: &Path, input: &Value) -> Result<Value> {
    let obj = input
        .as_object()
        .ok_or_else(|| anyhow!("配置必须是 JSON 对象"))?;

    if let Some(weights) = obj.get("animationWeights") {
        let w = weights
            .as_object()
            .ok_or_else(|| anyhow!("animationWeights 必须是对象"))?;
        let idle = w.get("idle").and_then(|v| v.as_f64()).unwrap_or(-1.0);
        let turn = w.get("turn").and_then(|v| v.as_f64()).unwrap_or(-1.0);
        let mv = w.get("move").and_then(|v| v.as_f64()).unwrap_or(-1.0);
        if ![idle, turn, mv].iter().all(|n| n.is_finite() && *n >= 0.0) || idle + turn + mv > 100.0 {
            bail!("animationWeights 各项必须为非负数且合计不超过 100");
        }
    }

    if let Some(pets) = obj.get("pets").and_then(|v| v.as_array()) {
        if pets.is_empty() {
            bail!("pets 不能为空");
        }
        for pet in pets {
            let p = pet.as_object().ok_or_else(|| anyhow!("pet 条目必须是对象"))?;
            if let Some(sp) = p.get("sizePercent") {
                let n = sp.as_f64().unwrap_or(f64::NAN);
                if !is_valid_size_percent(n) {
                    bail!("人物占屏比例必须是不小于 1 的有限数字");
                }
            }
            if let Some(size) = p.get("size") {
                let n = size.as_f64().unwrap_or(f64::NAN);
                if !n.is_finite() || n <= 0.0 {
                    bail!("宠物大小必须是正数");
                }
            }
        }
    }

    if let Some(physics) = obj.get("physics") {
        let ph = physics
            .as_object()
            .ok_or_else(|| anyhow!("physics 必须是对象"))?;
        if let Some(ds) = ph.get("dragSpring") {
            if !ds.is_boolean() {
                bail!("physics.dragSpring 必须是布尔值");
            }
        }
    }

    // 保留已有用户层未知字段，再叠加新提交内容
    let mut existing = if user_file.exists() {
        fs::read_to_string(user_file)
            .ok()
            .and_then(|raw| parse_jsonc(&raw).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
    } else {
        Map::new()
    };
    for (k, v) in obj {
        existing.insert(k.clone(), v.clone());
    }

    let to_write = Value::Object(existing);
    write_json_atomic(user_file, &to_write)?;
    read_merged_config(default_file, user_file)
}

fn ensure_config_defaults(cfg: &mut Value) {
    let Some(obj) = cfg.as_object_mut() else {
        return;
    };
    if !obj.contains_key("animationWeights") {
        obj.insert(
            "animationWeights".into(),
            json!({ "idle": 10, "turn": 5, "move": 5 }),
        );
    }
    if let Some(ph) = obj.get_mut("physics").and_then(|v| v.as_object_mut()) {
        ph.entry("dragSpring").or_insert(json!(true));
    }
    if let Some(pets) = obj.get_mut("pets").and_then(|v| v.as_array_mut()) {
        for pet in pets {
            if let Some(p) = pet.as_object_mut() {
                p.entry("sizePercent").or_insert(json!(20));
            }
        }
    }
}

pub fn write_json_atomic(path: &Path, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    let text = serde_json::to_string_pretty(value)? + "\n";
    fs::write(&tmp, text)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn loads_upstream_config_jsonc_and_rejects_invalid_weights() {
        let default_cfg = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/config.jsonc");
        let tmp = std::env::temp_dir().join(format!("dafeiyu-cfg-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let user_cfg = tmp.join("main-config.jsonc");
        prepare_user_config(&default_cfg, &user_cfg, false).unwrap();
        let merged = read_merged_config(&default_cfg, &user_cfg).unwrap();
        assert_eq!(merged["pets"][0]["id"], "dafeiyu");
        assert_eq!(merged["pets"][0]["sizePercent"], 20);
        assert_eq!(merged["physics"]["dragSpring"], true);

        let mut bad = merged.clone();
        bad["animationWeights"] = json!({ "idle": 90, "turn": 20, "move": 5 });
        assert!(validate_and_save_config(&default_cfg, &user_cfg, &bad).is_err());
        let _ = fs::remove_dir_all(&tmp);
    }
}
