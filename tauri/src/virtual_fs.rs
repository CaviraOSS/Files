use crate::state::{AppState, fmt_short};
use regex::Regex;
use serde_json::{Value, json};
use std::{path::Path, process::Command, sync::OnceLock};
use tauri::State;

pub fn is_docker_path(val: &str) -> bool {
    val == "/docker" || val.starts_with("/docker/")
}

pub fn is_vhd_path(val: &str) -> bool {
    val == "/vhd" || val.starts_with("/vhd/")
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

fn ls_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([ldrwxstSTcbps-]{10})\+?\s+\d+\s+(\S+)\s+(\S+)\s+(\d+)\s+([A-Za-z]{3}\s+\d+\s+[\d:]+|\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2}(?::\d{2})?(?:\.\d+)?(?:\s+[+-]\d{4}|\s*Z)?)\s+(.+)$").unwrap()
    })
}

fn detect_container_engine() -> Option<&'static str> {
    for bin in ["docker", "podman"] {
        if Command::new(bin)
            .args(["version", "--format", "{{.Client.Version}}"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            return Some(bin);
        }
    }
    None
}

pub fn list_docker_containers() -> Vec<Value> {
    let mut results = Vec::new();
    for engine in ["docker", "podman"] {
        let Ok(out) = Command::new(engine)
            .args(["ps", "-a", "--format", "{{json .}}"])
            .output()
        else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            let name = v
                .get("Names")
                .and_then(|x| match x {
                    Value::String(s) => Some(s.split(',').next().unwrap_or(s).to_string()),
                    Value::Array(a) => a.first().and_then(|i| i.as_str()).map(|s| s.trim_start_matches('/').to_string()),
                    _ => None,
                })
                .unwrap_or_default();
            let id = v
                .get("ID")
                .or_else(|| v.get("Id"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .chars()
                .take(12)
                .collect::<String>();
            let display = if !name.is_empty() { name.clone() } else { id.clone() };
            if display.is_empty() {
                continue;
            }
            let image = v.get("Image").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let status = v.get("Status").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let state = v.get("State").and_then(|x| x.as_str()).unwrap_or("").to_string();
            let running = state.eq_ignore_ascii_case("running") || status.to_ascii_lowercase().starts_with("up ");
            results.push(json!({
                "id": id,
                "name": display,
                "engine": engine,
                "image": image,
                "status": status,
                "state": if state.is_empty() { if running { "running" } else { "exited" } } else { state.as_str() },
                "running": running,
                "path": format!("/docker/{display}"),
            }));
        }
        if !results.is_empty() {
            break;
        }
    }
    results
}

pub fn list_docker_dir(raw: &str) -> Result<Vec<Value>, String> {
    let trimmed = raw.trim_start_matches("/docker").trim_matches('/');
    if trimmed.is_empty() {
        return Ok(list_docker_containers()
            .into_iter()
            .map(|c| {
                let name = c["name"].as_str().unwrap_or("").to_string();
                let path = c["path"].as_str().unwrap_or("").to_string();
                json!({
                    "name": name,
                    "path": path,
                    "isDirectory": true,
                    "isFile": false,
                    "isSymbolicLink": false,
                    "size": 0,
                    "extension": "",
                    "isHidden": false,
                    "createdAt": null,
                    "modifiedAt": null,
                    "accessedAt": null,
                    "permissions": null,
                    "uid": null,
                    "gid": null,
                    "inode": null,
                })
            })
            .collect());
    }
    let mut parts = trimmed.splitn(2, '/');
    let container = parts.next().unwrap_or("").trim();
    let rel = parts.next().unwrap_or("").trim_matches('/');
    let remote = if rel.is_empty() { "/".to_string() } else { format!("/{rel}") };
    let engine = detect_container_engine().ok_or_else(|| "Neither Docker nor Podman is available".to_string())?;
    let qrem = sh_quote(&remote);
    let out = Command::new(engine)
        .args(["exec", container, "sh", "-c", &format!("ls -la {qrem}")])
        .output()
        .map_err(|e| format!("Failed to exec into container '{container}': {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("Container '{container}' is not running or cannot list {remote}")
        } else {
            err
        });
    }
    let base = if rel.is_empty() {
        format!("/docker/{container}")
    } else {
        format!("/docker/{container}/{rel}")
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut items = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with("total ") {
            continue;
        }
        let Some(c) = ls_re().captures(line) else {
            continue;
        };
        let mode = c[1].to_string();
        let owner = c[2].to_string();
        let group = c[3].to_string();
        let size = c[4].parse::<u64>().unwrap_or(0);
        let raw_name = c[6].to_string();
        let is_sym = mode.starts_with('l');
        let name = if is_sym {
            raw_name.split_once(" -> ").map(|(n, _)| n).unwrap_or(&raw_name).to_string()
        } else {
            raw_name
        };
        if name.is_empty() || name == "." || name == ".." || name.contains('/') {
            continue;
        }
        let is_dir = mode.starts_with('d');
        let ext = if is_dir {
            String::new()
        } else {
            Path::new(&name)
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| format!(".{}", s.to_ascii_lowercase()))
                .unwrap_or_default()
        };
        items.push(json!({
            "name": name,
            "path": format!("{base}/{name}"),
            "isDirectory": is_dir,
            "isFile": !is_dir,
            "isSymbolicLink": is_sym,
            "size": if is_dir { 0 } else { size },
            "extension": ext,
            "isHidden": name.starts_with('.'),
            "createdAt": null,
            "modifiedAt": null,
            "accessedAt": null,
            "permissions": mode,
            "owner": owner,
            "group": group,
            "uid": null,
            "gid": null,
            "inode": null,
        }));
    }
    Ok(items)
}

pub fn list_vhd_images(st: &AppState) -> Vec<Value> {
    let cache = st.cache_subdir("meta").join("manage_cache.json");
    let Ok(raw) = std::fs::read_to_string(&cache) else {
        return Vec::new();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let Some(arr) = val.pointer("/itemsByCategory/vm_disks").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .take(100)
        .filter_map(|item| {
            let p = item.get("path")?.as_str()?;
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or(p);
            let parent = item.get("parent").and_then(|v| v.as_str()).unwrap_or("");
            let size = item.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            let ext = Path::new(name)
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_uppercase())
                .unwrap_or_default();
            let vpath = format!("{p}!");
            Some(json!({
                "name": name,
                "path": p,
                "parent": parent,
                "sizeBytes": size,
                "size": fmt_short(Some(size)),
                "format": ext,
                "openPath": vpath,
            }))
        })
        .collect()
}

pub fn list_vhd_dir(st: &AppState, raw: &str) -> Result<Vec<Value>, String> {
    let trimmed = raw.trim_start_matches("/vhd");
    if trimmed.trim_matches('/').is_empty() {
        return Ok(list_vhd_images(st)
            .into_iter()
            .map(|d| {
                json!({
                    "name": d["name"],
                    "path": d["openPath"],
                    "isDirectory": true,
                    "isFile": false,
                    "isSymbolicLink": false,
                    "size": d["sizeBytes"],
                    "extension": "",
                    "isHidden": false,
                    "createdAt": null,
                    "modifiedAt": null,
                    "accessedAt": null,
                    "permissions": null,
                    "uid": null,
                    "gid": null,
                    "inode": null,
                })
            })
            .collect());
    }
    let clean = trimmed.replace('\\', "/");
    let (img_path, rel) = if let Some((a, b)) = clean.split_once("!/") {
        (a.to_string(), b.trim_matches('/').to_string())
    } else {
        (clean.to_string(), String::new())
    };
    let abs = if Path::new(&img_path).exists() {
        img_path.clone()
    } else if Path::new(&format!("/{img_path}")).exists() {
        format!("/{img_path}")
    } else {
        return Err(format!("ENOENT: Disk image not found: {img_path}"));
    };
    let out = Command::new("7z")
        .args(["l", "-slt", &abs])
        .output()
        .map_err(|_| "7z is required to browse VHD/VM disk image contents".to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("Unable to list contents of {abs} (unsupported format or encrypted image)")
        } else {
            err
        });
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let prefix = if rel.is_empty() {
        String::new()
    } else {
        format!("{rel}/")
    };
    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut cur_path = String::new();
    let mut cur_size: u64 = 0;
    let mut cur_dir = false;
    let mut in_entries = false;
    let flush = |cur_path: &str, cur_size: u64, cur_dir: bool, items: &mut Vec<Value>, seen: &mut std::collections::HashSet<String>| {
        if cur_path.is_empty() {
            return;
        }
        let p = cur_path.replace('\\', "/");
        let p = p.trim_matches('/');
        if !prefix.is_empty() && !p.starts_with(&prefix) {
            return;
        }
        let rest = if prefix.is_empty() { p } else { &p[prefix.len()..] };
        if rest.is_empty() {
            return;
        }
        let (name, is_dir) = if let Some((head, _)) = rest.split_once('/') {
            (head.to_string(), true)
        } else {
            (rest.to_string(), cur_dir)
        };
        if name.is_empty() || !seen.insert(name.clone()) {
            return;
        }
        let vbase = if rel.is_empty() {
            format!("/vhd{abs}!")
        } else {
            format!("/vhd{abs}!/{rel}")
        };
        let ext = if is_dir {
            String::new()
        } else {
            Path::new(&name)
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| format!(".{}", s.to_ascii_lowercase()))
                .unwrap_or_default()
        };
        items.push(json!({
            "name": name,
            "path": format!("{vbase}/{name}"),
            "isDirectory": is_dir,
            "isFile": !is_dir,
            "isSymbolicLink": false,
            "size": if is_dir { 0 } else { cur_size },
            "extension": ext,
            "isHidden": name.starts_with('.'),
            "createdAt": null,
            "modifiedAt": null,
            "accessedAt": null,
            "permissions": null,
            "uid": null,
            "gid": null,
            "inode": null,
        }));
    };
    for line in text.lines() {
        let t = line.trim();
        if t == "----------" {
            in_entries = true;
            continue;
        }
        if !in_entries {
            continue;
        }
        if t.is_empty() {
            flush(&cur_path, cur_size, cur_dir, &mut items, &mut seen);
            cur_path.clear();
            cur_size = 0;
            cur_dir = false;
            continue;
        }
        if let Some(v) = t.strip_prefix("Path = ") {
            cur_path = v.trim().to_string();
        } else if let Some(v) = t.strip_prefix("Size = ") {
            cur_size = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = t.strip_prefix("Folder = ") {
            cur_dir = v.trim() == "+";
        }
    }
    flush(&cur_path, cur_size, cur_dir, &mut items, &mut seen);
    Ok(items)
}

#[tauri::command]
pub async fn virtual_devices(state: State<'_, AppState>) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        Ok(json!({
            "containers": list_docker_containers(),
            "vhds": list_vhd_images(&st),
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}
