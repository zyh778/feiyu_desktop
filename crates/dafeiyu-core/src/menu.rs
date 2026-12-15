//! 右键菜单动作分类树构建（与 src/shared/menu.ts 的 buildMenuTree 对齐，覆盖全部 106 动作）。

use serde_json::Value;

#[derive(Debug, Clone)]
pub struct AnimGroup {
    pub label: String,
    pub actions: Vec<String>,
}

/// 从合并后的 config.animations 构建二级分类与三级动画列表，自动过滤空池。
pub fn build_action_groups(config: &Value) -> Vec<AnimGroup> {
    let Some(anims) = config.get("animations") else {
        return Vec::new();
    };
    let mut groups = Vec::new();

    let extract_str_list = |v: Option<&Value>| -> Vec<String> {
        v.and_then(|a| a.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };

    for (label, key) in [
        ("待机", "idle"),
        ("转向", "turn"),
        ("拖拽", "drag"),
        ("点击回应", "clicks"),
    ] {
        let list = extract_str_list(anims.get(key));
        if !list.is_empty() {
            groups.push(AnimGroup {
                label: label.to_string(),
                actions: list,
            });
        }
    }

    if let Some(moves) = anims
        .get("moves")
        .and_then(|m| m.get("actions"))
        .and_then(|a| a.as_array())
    {
        let names: Vec<String> = moves
            .iter()
            .filter_map(|m| m.get("name").and_then(|n| n.as_str()).map(String::from))
            .collect();
        if !names.is_empty() {
            groups.push(AnimGroup {
                label: "移动".to_string(),
                actions: names,
            });
        }
    }

    if let Some(cats) = anims.get("categories").and_then(|c| c.as_array()) {
        for cat in cats {
            let Some(id) = cat.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let actions = extract_str_list(cat.get("actions"));
            if !actions.is_empty() {
                groups.push(AnimGroup {
                    label: id.to_string(),
                    actions,
                });
            }
        }
    }

    if let Some(events) = anims.get("events").and_then(|e| e.as_object()) {
        for (key, slots) in events {
            let label = match key.as_str() {
                "balance" => "余额档位",
                "whisper" => "碎碎念",
                "workStatus" => "工作状态",
                other => other,
            };
            let mut names = Vec::new();
            if let Some(arr) = slots.as_array() {
                for slot in arr {
                    if let Some(s) = slot.as_str() {
                        names.push(s.to_string());
                    } else if let Some(sub) = slot.as_array() {
                        for item in sub {
                            if let Some(s) = item.as_str() {
                                names.push(s.to_string());
                            }
                        }
                    }
                }
            }
            if !names.is_empty() {
                groups.push(AnimGroup {
                    label: label.to_string(),
                    actions: names,
                });
            }
        }
    }

    groups
}

/// 判断动画是否属于 noMirror 分类（含文字的动画朝右时强制翻回朝左）。
pub fn is_no_mirror_animation(config: &Value, anim: &str) -> bool {
    config
        .get("animations")
        .and_then(|a| a.get("categories"))
        .and_then(|c| c.as_array())
        .is_some_and(|cats| {
            cats.iter().any(|c| {
                c.get("noMirror").and_then(|v| v.as_bool()) == Some(true)
                    && c.get("actions")
                        .and_then(|a| a.as_array())
                        .is_some_and(|arr| arr.iter().any(|x| x.as_str() == Some(anim)))
            })
        })
}
