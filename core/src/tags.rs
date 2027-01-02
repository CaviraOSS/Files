use crate::state::AppState;
use serde_json::{Value, json};
use std::collections::HashSet;

const TABLE: &str = "tags";
const KEY_ITEMS: &str = "items";
const KEY_PALETTE: &str = "palette";

fn default_palette() -> Value {
    json!([
        { "id": "red", "label": "Red", "color": "#f87171" },
        { "id": "orange", "label": "Orange", "color": "#fb923c" },
        { "id": "yellow", "label": "Yellow", "color": "#fbbf24" },
        { "id": "green", "label": "Green", "color": "#34d399" },
        { "id": "blue", "label": "Blue", "color": "#38bdf8" },
        { "id": "purple", "label": "Purple", "color": "#c084fc" },
        { "id": "pink", "label": "Pink", "color": "#f472b6" },
        { "id": "gray", "label": "Gray", "color": "#a1a1aa" }
    ])
}

pub fn tags_get(state: &AppState) -> Value {
    let items = state.db.get(TABLE, KEY_ITEMS).unwrap_or_else(|| json!({}));
    let palette = state.db.get(TABLE, KEY_PALETTE).unwrap_or_else(default_palette);
    json!({
        "items": items,
        "palette": palette,
    })
}

pub fn tags_set(state: &AppState, paths: Vec<String>, tags: Vec<String>) -> Result<Value, String> {
    let mut map = match state.db.get(TABLE, KEY_ITEMS) {
        Some(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    let clean: Vec<String> = {
        let mut seen = HashSet::new();
        tags.into_iter()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty() && seen.insert(t.clone()))
            .collect()
    };
    for p in paths {
        let key = p.trim().to_string();
        if key.is_empty() {
            continue;
        }
        if clean.is_empty() {
            map.remove(&key);
        } else {
            map.insert(key, json!(clean));
        }
    }
    let out = Value::Object(map);
    state.db.set(TABLE, KEY_ITEMS, out.clone());
    state.db.flush_table(TABLE).map_err(|e| e.to_string())?;
    Ok(tags_get(state))
}

pub fn tags_toggle(state: &AppState, paths: Vec<String>, tag: String) -> Result<Value, String> {
    let clean_tag = tag.trim().to_string();
    if clean_tag.is_empty() {
        return Err("Tag cannot be empty".to_string());
    }
    let mut map = match state.db.get(TABLE, KEY_ITEMS) {
        Some(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    let keys: Vec<String> = paths
        .into_iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if keys.is_empty() {
        return Ok(tags_get(state));
    }
    let all_have = keys.iter().all(|k| {
        map.get(k)
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().any(|x| x.as_str() == Some(clean_tag.as_str())))
            .unwrap_or(false)
    });
    for k in keys {
        let mut list: Vec<String> = map
            .get(&k)
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        if all_have {
            list.retain(|t| t != &clean_tag);
        } else if !list.iter().any(|t| t == &clean_tag) {
            list.push(clean_tag.clone());
        }
        if list.is_empty() {
            map.remove(&k);
        } else {
            map.insert(k, json!(list));
        }
    }
    state.db.set(TABLE, KEY_ITEMS, Value::Object(map));
    state.db.flush_table(TABLE).map_err(|e| e.to_string())?;
    Ok(tags_get(state))
}

pub fn tags_palette_set(state: &AppState, palette: Value) -> Result<Value, String> {
    if !palette.is_array() {
        return Err("Palette must be an array".to_string());
    }
    state.db.set(TABLE, KEY_PALETTE, palette);
    state.db.flush_table(TABLE).map_err(|e| e.to_string())?;
    Ok(tags_get(state))
}
