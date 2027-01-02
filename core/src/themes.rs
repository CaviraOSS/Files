use crate::state::AppState;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

fn user_themes_dir(state: &AppState) -> PathBuf {
    let dir = state
        .db_dir()
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("themes");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn bundled_themes_dir() -> Option<PathBuf> {
    let candidates = [
        PathBuf::from("./app/themes"),
        PathBuf::from("../app/themes"),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("../lib/files/backend/app/themes")))
            .unwrap_or_default(),
    ];
    candidates.into_iter().find(|p| !p.as_os_str().is_empty() && p.is_dir())
}

fn active_theme_file(state: &AppState) -> PathBuf {
    state
        .db_dir()
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("theme.txt")
}

fn read_active(state: &AppState) -> String {
    fs::read_to_string(active_theme_file(state))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "default".to_string())
}

fn valid_theme_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
}

fn read_theme_meta(dir: &Path, name: &str, builtin: bool) -> Value {
    let json_path = dir.join("theme.json");
    let meta = fs::read_to_string(&json_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok());
    let has_html = dir.join("index.html").is_file();
    let colors = meta.as_ref().and_then(|m| m.get("theme").or_else(|| m.get("colors")).cloned());
    let display = meta
        .as_ref()
        .and_then(|m| m.get("name").and_then(|v| v.as_str()))
        .unwrap_or(name)
        .to_string();
    let author = meta
        .as_ref()
        .and_then(|m| m.get("author").and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let desc = meta
        .as_ref()
        .and_then(|m| m.get("description").and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    json!({
        "id": name,
        "name": display,
        "author": author,
        "description": desc,
        "path": dir.to_string_lossy(),
        "builtin": builtin,
        "hasHtml": has_html,
        "colors": colors,
    })
}

pub fn themes_list(state: &AppState) -> Value {
    let active = read_active(state);
    let mut list: Vec<Value> = Vec::new();
    let mut seen = std::collections::HashSet::new();

    if let Some(bdir) = bundled_themes_dir() {
        if let Ok(rd) = fs::read_dir(&bdir) {
            for ent in rd.flatten() {
                let p = ent.path();
                if !p.is_dir() {
                    continue;
                }
                let name = ent.file_name().to_string_lossy().into_owned();
                if valid_theme_name(&name) && seen.insert(name.clone()) {
                    list.push(read_theme_meta(&p, &name, true));
                }
            }
        }
    }

    let udir = user_themes_dir(state);
    if let Ok(rd) = fs::read_dir(&udir) {
        for ent in rd.flatten() {
            let p = ent.path();
            if !p.is_dir() {
                continue;
            }
            let name = ent.file_name().to_string_lossy().into_owned();
            if valid_theme_name(&name) && seen.insert(name.clone()) {
                list.push(read_theme_meta(&p, &name, false));
            }
        }
    }

    if !seen.contains("default") {
        list.insert(
            0,
            json!({
                "id": "default",
                "name": "Default",
                "author": "Cavira",
                "description": "Built-in dark frosted theme",
                "path": "",
                "builtin": true,
                "hasHtml": false,
                "colors": Value::Null,
            }),
        );
    }

    list.sort_by(|a, b| {
        let ai = a.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let bi = b.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if ai == "default" {
            std::cmp::Ordering::Less
        } else if bi == "default" {
            std::cmp::Ordering::Greater
        } else {
            ai.cmp(bi)
        }
    });

    json!({
        "active": active,
        "themesDir": udir.to_string_lossy(),
        "themes": list,
    })
}

pub fn themes_set(state: &AppState, name: String) -> Result<Value, String> {
    let clean = name.trim().to_string();
    if !valid_theme_name(&clean) {
        return Err("Invalid theme name".to_string());
    }
    let f = active_theme_file(state);
    if let Some(par) = f.parent() {
        let _ = fs::create_dir_all(par);
    }
    fs::write(&f, format!("{clean}\n")).map_err(|e| e.to_string())?;
    Ok(themes_list(state))
}

fn copy_dir_all(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        let dest_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &dest_path)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), &dest_path).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn themes_import(state: &AppState, source_path: String) -> Result<Value, String> {
    let src = PathBuf::from(source_path.trim());
    if !src.exists() {
        return Err(format!("Theme source not found: {}", src.display()));
    }
    let udir = user_themes_dir(state);
    let raw_name = src
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("custom-theme")
        .trim()
        .to_string();
    let name = raw_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect::<String>();
    if !valid_theme_name(&name) || name == "default" {
        return Err("Invalid theme name".to_string());
    }
    let target = udir.join(&name);
    if target.exists() {
        let _ = fs::remove_dir_all(&target);
    }

    if src.is_dir() {
        copy_dir_all(&src, &target)?;
    } else if src.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("zip")).unwrap_or(false) {
        fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        crate::archive::extract_archive_entries(&src.to_string_lossy(), None, &target)?;
    } else if src.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("json")).unwrap_or(false) {
        let raw = fs::read_to_string(&src).map_err(|e| e.to_string())?;
        let parsed: Value = serde_json::from_str(&raw).map_err(|e| format!("Invalid theme JSON: {e}"))?;
        if !parsed.is_object() {
            return Err("Theme JSON must be an object".to_string());
        }
        fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        fs::write(target.join("theme.json"), raw).map_err(|e| e.to_string())?;
    } else {
        return Err("Select a theme folder, .zip package, or .json color theme".to_string());
    }

    Ok(themes_list(state))
}

pub fn themes_delete(state: &AppState, name: String) -> Result<Value, String> {
    let clean = name.trim().to_string();
    if !valid_theme_name(&clean) || clean == "default" {
        return Err("Cannot delete the default theme".to_string());
    }
    let target = user_themes_dir(state).join(&clean);
    if target.is_dir() {
        fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
    }
    if read_active(state) == clean {
        let _ = fs::write(active_theme_file(state), "default\n");
    }
    Ok(themes_list(state))
}
