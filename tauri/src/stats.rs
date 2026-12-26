use crate::{
    state::{AppState, fmt_bytes, home_dir},
    trash::move_to_trash,
};
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};
use tauri::State;

const DEV_CATS: [(&str, &[&str]); 7] = [
    ("npm / node_modules", &["/node_modules", "/.npm", "/.cache/npm"]),
    ("pnpm", &["/.local/share/pnpm", "/.pnpm-store", "/.cache/pnpm"]),
    ("Yarn", &["/.yarn", "/.cache/yarn"]),
    ("Bun", &["/.bun"]),
    ("Git repositories (.git)", &["/.git"]),
    ("Rust (cargo / rustup)", &["/.cargo", "/.rustup", "/target/debug", "/target/release"]),
    ("Other ~/.cache", &["/.cache"]),
];

fn media_group(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "m4v" | "wmv" | "flv" | "mpeg" | "mpg" | "ts" => "videos",
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "svg" | "heic" | "heif" | "raw" => "photos",
        "mp3" | "flac" | "wav" | "ogg" | "opus" | "m4a" | "aac" | "wma" => "audio",
        "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "bz2" | "iso" | "deb" | "rpm" | "apk" => "archives",
        "pdf" | "doc" | "docx" | "txt" | "md" | "rtf" | "odt" | "xls" | "xlsx" | "csv" | "ppt" | "pptx" | "epub" => "docs",
        _ => "other",
    }
}

fn media_label(id: &str) -> (&'static str, &'static str, &'static str, &'static str) {
    match id {
        "videos" => ("Videos", "play", "bg-indigo-400", "bg-indigo-400/70"),
        "photos" => ("Photos & Images", "picture", "bg-emerald-400", "bg-emerald-400/70"),
        "audio" => ("Audio & Music", "music", "bg-amber-400", "bg-amber-400/70"),
        "archives" => ("Archives & ISOs", "code", "bg-rose-400", "bg-rose-400/70"),
        "docs" => ("Documents", "textFile", "bg-sky-400", "bg-sky-400/70"),
        _ => ("Other Files", "folder", "bg-zinc-400", "bg-zinc-400/70"),
    }
}

#[tauri::command]
pub async fn stats_get(state: State<'_, AppState>) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let meta_dir = st.cache_subdir("meta");
        let home_json = meta_dir.join("home.json");
        if !home_json.is_file() {
            return Err("Home metadata cache not found".to_string());
        }
        let refined = meta_dir.join("home_refined.json");
        let entries_ndjson = meta_dir.join("home_entries.ndjson");
        let ref_src = if entries_ndjson.is_file() { &entries_ndjson } else { &home_json };
        if let (Ok(sm), Ok(rm)) = (fs::metadata(ref_src), fs::metadata(&refined)) {
            if sm.modified().ok() <= rm.modified().ok() {
                if let Ok(raw) = fs::read_to_string(&refined) {
                    if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                        return Ok(val);
                    }
                }
            }
        }
        if !entries_ndjson.is_file() {
            if let Ok(raw) = fs::read_to_string(&refined) {
                if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                    return Ok(val);
                }
            }
        }
        let mut seen_ino = HashSet::<u64>::new();
        let mut media: HashMap<&str, (u64, u64, HashSet<String>)> = HashMap::new();
        let mut dev_totals: HashMap<&str, (u64, u64, u64)> = HashMap::new();
        let mut total_bytes = 0_u64;
        let mut total_files = 0_u64;
        let mut hardlinks = 0_u64;

        let mut process_dir = |dir_path: &str, entry: &Value| {
            let norm_dir = dir_path.replace('\\', "/");
            let dev_cat = DEV_CATS
                .iter()
                .find(|(_, needles)| needles.iter().any(|n| norm_dir.contains(n)))
                .map(|(name, _)| *name);
            if let Some(c) = dev_cat {
                dev_totals.entry(c).or_default().2 += 1;
            }
            if let Some(files) = entry.get("files").and_then(|v| v.as_object()) {
                for (fname, fmeta) in files {
                    total_files += 1;
                    let ino = fmeta.get("ino").and_then(|v| v.as_u64()).unwrap_or(0);
                    if ino > 0 && !seen_ino.insert(ino) {
                        hardlinks += 1;
                        continue;
                    }
                    let size = fmeta.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                    total_bytes += size;
                    if let Some(c) = dev_cat {
                        let e = dev_totals.entry(c).or_default();
                        e.0 += size;
                        e.1 += 1;
                    }
                    let mg = media.entry(media_group(fname)).or_default();
                    mg.0 += size;
                    mg.1 += 1;
                    mg.2.insert(dir_path.to_string());
                }
            }
        };

        if entries_ndjson.is_file() {
            use std::io::{BufRead, BufReader};
            let f = fs::File::open(&entries_ndjson).map_err(|e| e.to_string())?;
            let reader = BufReader::with_capacity(256 * 1024, f);
            for line in reader.lines().map_while(Result::ok) {
                let Some((kjson, vjson)) = line.split_once('\t') else {
                    continue;
                };
                let (Ok(dir_path), Ok(entry)) = (serde_json::from_str::<String>(kjson), serde_json::from_str::<Value>(vjson)) else {
                    continue;
                };
                process_dir(&dir_path, &entry);
            }
        } else {
            let raw = fs::read_to_string(&home_json).map_err(|e| e.to_string())?;
            let index: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            let Some(dirs) = index.as_object() else {
                return Err("Invalid metadata index".to_string());
            };
            for (dir_path, entry) in dirs {
                process_dir(dir_path, entry);
            }
        }
        let gb = |b: u64| b as f64 / 1024_f64.powi(3);
        let pct = |b: u64| (b as f64 / total_bytes.max(1) as f64) * 100.0;
        let media_cats: Vec<Value> = ["videos", "photos", "audio", "archives", "docs", "other"]
            .iter()
            .map(|id| {
                let (b, f, d) = media.get(id).map(|(b, f, d)| (*b, *f, d.len())).unwrap_or((0, 0, 0));
                let (label, icon, dot, bar) = media_label(id);
                json!({
                    "id": id, "label": label, "icon": icon, "dot": dot, "bar": bar,
                    "bytes": b, "files": f, "dirs": d,
                    "sizeGB": gb(b), "sizeLabel": fmt_bytes(b, 2), "pct": pct(b),
                })
            })
            .collect();
        let mut dev_cats: Vec<(u64, Value)> = dev_totals
            .into_iter()
            .filter(|(_, (b, _, _))| *b > 0)
            .map(|(cat, (b, f, d))| {
                (b, json!({ "category": cat, "bytes": b, "files": f, "dirs": d, "sizeLabel": fmt_bytes(b, 2), "pct": pct(b) }))
            })
            .collect();
        dev_cats.sort_by(|a, b| b.0.cmp(&a.0));
        let dev_bytes: u64 = dev_cats.iter().map(|(b, _)| *b).sum();
        let dev_list: Vec<Value> = dev_cats.into_iter().map(|(_, v)| v).collect();

        let root_mount = if cfg!(target_os = "windows") {
            let h = home_dir();
            let s = h.to_string_lossy();
            if s.len() >= 2 && s.as_bytes()[1] == b':' {
                format!("{}:\\", &s[..1])
            } else {
                "C:\\".to_string()
            }
        } else {
            "/".to_string()
        };
        let (disk_total, disk_free, disk_avail) = disk_space(&root_mount);
        let disk_used = disk_total.saturating_sub(disk_free);
        let out = json!({
            "disk": {
                "totalBytes": disk_total, "freeBytes": disk_free, "availableBytes": disk_avail,
                "usedBytes": disk_used, "homeBytes": total_bytes,
                "totalGB": gb(disk_total), "freeGB": gb(disk_free), "usedGB": gb(disk_used), "homeGB": gb(total_bytes),
                "homeFiles": total_files, "devCacheBytes": dev_bytes,
            },
            "mediaCategories": media_cats,
            "devCacheCategories": dev_list,
            "diskSegments": [
                { "label": "Home usage", "gb": gb(total_bytes), "color": "bg-cyan-400" },
                { "label": "System (/)", "gb": (gb(disk_used) - gb(total_bytes)).max(0.0), "color": "bg-zinc-700" },
            ],
            "hardlinksSkipped": hardlinks,
            "elapsedMs": "0.0",
        });
        let _ = fs::write(&refined, serde_json::to_string_pretty(&out).unwrap_or_default());
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn disk_stats() -> Value {
    let root_mount = if cfg!(target_os = "windows") {
        let h = home_dir();
        let s = h.to_string_lossy();
        if s.len() >= 2 && s.as_bytes()[1] == b':' {
            format!("{}:\\", &s[..1])
        } else {
            "C:\\".to_string()
        }
    } else {
        "/".to_string()
    };
    let (disk_total, disk_free, disk_avail) = disk_space(&root_mount);
    let disk_used = disk_total.saturating_sub(disk_free);
    let gb = |b: u64| b as f64 / 1024_f64.powi(3);
    json!({
        "mount": root_mount,
        "totalBytes": disk_total,
        "freeBytes": disk_free,
        "availableBytes": disk_avail,
        "usedBytes": disk_used,
        "totalGB": gb(disk_total),
        "freeGB": gb(disk_free),
        "usedGB": gb(disk_used),
    })
}

fn disk_space(mount: &str) -> (u64, u64, u64) {
    if cfg!(target_os = "windows") {
        let drive = mount.chars().next().unwrap_or('C');
        let script = format!(
            "$d = Get-PSDrive -Name '{drive}' -ErrorAction SilentlyContinue; if ($d) {{ \"$($d.Used + $d.Free)|$($d.Free)\" }}"
        );
        let Ok(out) = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &script])
            .output()
        else {
            return (0, 0, 0);
        };
        let text = String::from_utf8_lossy(&out.stdout);
        let Some((t, f)) = text.trim().split_once('|') else {
            return (0, 0, 0);
        };
        let total = t.trim().parse::<u64>().unwrap_or(0);
        let free = f.trim().parse::<u64>().unwrap_or(0);
        return (total, free, free);
    }
    let Ok(out) = std::process::Command::new("df").args(["-B1", mount]).output() else {
        return (0, 0, 0);
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let Some(line) = text.lines().nth(1) else {
        return (0, 0, 0);
    };
    let parts: Vec<&str> = line.split_whitespace().collect();
    if parts.len() < 4 {
        return (0, 0, 0);
    }
    let total = parts[1].parse().unwrap_or(0);
    let avail = parts[3].parse().unwrap_or(0);
    (total, avail, avail)
}

#[tauri::command]
pub fn manage_categories(state: State<'_, AppState>) -> Result<Value, String> {
    let cache = state.cache_subdir("meta").join("manage_cache.json");
    if let Ok(raw) = fs::read_to_string(&cache) {
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            if let Some(cats) = val.get("categories") {
                return Ok(json!({ "categories": cats }));
            }
        }
    }
    Ok(json!({ "categories": [] }))
}

#[tauri::command]
pub fn manage_items(state: State<'_, AppState>, category: String) -> Result<Value, String> {
    let cache = state.cache_subdir("meta").join("manage_cache.json");
    let raw = fs::read_to_string(&cache).map_err(|_| "Manage cache not found".to_string())?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let cat = val
        .get("categories")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.iter().find(|c| c.get("id").and_then(|v| v.as_str()) == Some(&category)))
        .cloned()
        .ok_or_else(|| "Invalid category".to_string())?;
    let items = val
        .pointer(&format!("/itemsByCategory/{category}"))
        .cloned()
        .unwrap_or_else(|| json!([]));
    Ok(json!({ "category": cat, "items": items }))
}

#[tauri::command]
pub fn manage_delete(state: State<'_, AppState>, paths: Vec<String>) -> Result<Value, String> {
    if paths.is_empty() {
        return Err("No paths provided".to_string());
    }
    let home = home_dir();
    let mut deleted = Vec::new();
    let mut failed = Vec::new();
    for raw in paths {
        let target = Path::new(&raw).to_path_buf();
        if target.strip_prefix(&home).is_err() || target == home {
            failed.push(json!({ "path": raw, "error": "Path outside the user home is not allowed" }));
            continue;
        }
        match move_to_trash(&raw) {
            Ok(_) => deleted.push(raw),
            Err(e) => failed.push(json!({ "path": raw, "error": e })),
        }
    }
    if !deleted.is_empty() {
        let _ = fs::remove_file(state.cache_subdir("meta").join("home_refined.json"));
        let mut _m = Map::new();
        let _ = state.stats_cache.lock().map(|mut c| *c = None);
    }
    Ok(json!({ "deleted": deleted, "failed": failed }))
}
