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
pub async fn stats_get(state: State<'_, AppState>, refresh: Option<bool>) -> Result<Value, String> {
    let st = state.inner().clone();
    let force = refresh.unwrap_or(false);
    if !force {
        if let Ok(guard) = st.stats_cache.lock() {
            if let Some(cached) = guard.as_ref() {
                return Ok(cached.clone());
            }
        }
    }
    tokio::task::spawn_blocking(move || {
        let meta_dir = st.cache_subdir("meta");
        let home_json = meta_dir.join("home.json");
        if !home_json.is_file() {
            return Err("Home metadata cache not found".to_string());
        }
        let refined = meta_dir.join("home_refined.json");
        let entries_ndjson = meta_dir.join("home_entries.ndjson");
        let ref_src = if entries_ndjson.is_file() { &entries_ndjson } else { &home_json };
        if !force {
            if let (Ok(sm), Ok(rm)) = (fs::metadata(ref_src), fs::metadata(&refined)) {
                if sm.modified().ok() <= rm.modified().ok() {
                    if let Ok(raw) = fs::read_to_string(&refined) {
                        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                            let _ = st.stats_cache.lock().map(|mut c| *c = Some(val.clone()));
                            return Ok(val);
                        }
                    }
                }
            }
            if !entries_ndjson.is_file() {
                if let Ok(raw) = fs::read_to_string(&refined) {
                    if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                        let _ = st.stats_cache.lock().map(|mut c| *c = Some(val.clone()));
                        return Ok(val);
                    }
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
        let _ = st.stats_cache.lock().map(|mut c| *c = Some(out.clone()));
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

fn load_deleted_paths(meta_dir: &Path, entries_ndjson: &Path) -> std::collections::HashSet<String> {
    let del_file = meta_dir.join("manage_deleted.json");
    if let (Ok(dm), Ok(em)) = (fs::metadata(&del_file), fs::metadata(entries_ndjson)) {
        if em.modified().ok() > dm.modified().ok() {
            let _ = fs::remove_file(&del_file);
            return std::collections::HashSet::new();
        }
    }
    fs::read_to_string(&del_file)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .map(|v| v.into_iter().map(|p| p.replace('\\', "/")).collect())
        .unwrap_or_default()
}

fn save_deleted_paths(meta_dir: &Path, paths: &std::collections::HashSet<String>) {
    let del_file = meta_dir.join("manage_deleted.json");
    if paths.is_empty() {
        let _ = fs::remove_file(&del_file);
        return;
    }
    let list: Vec<&str> = paths.iter().map(|s| s.as_str()).collect();
    let _ = fs::write(&del_file, serde_json::to_string(&list).unwrap_or_default());
}

fn is_under_deleted(path: &str, deleted: &std::collections::HashSet<String>) -> bool {
    if deleted.is_empty() {
        return false;
    }
    let norm = path.replace('\\', "/");
    if deleted.contains(&norm) {
        return true;
    }
    deleted.iter().any(|d| {
        let prefix = if d.ends_with('/') { d.clone() } else { format!("{d}/") };
        norm.starts_with(&prefix)
    })
}

fn build_manage_cache(st: &AppState) -> Result<Value, String> {
    let meta_dir = st.cache_subdir("meta");
    let entries_ndjson = meta_dir.join("home_entries.ndjson");
    let cache = meta_dir.join("manage_cache.json");
    if !entries_ndjson.is_file() {
        let raw = fs::read_to_string(&cache).map_err(|_| "Manage cache not found".to_string())?;
        return serde_json::from_str::<Value>(&raw).map_err(|e| e.to_string());
    }
    let deleted = load_deleted_paths(&meta_dir, &entries_ndjson);

    let specs: [(&str, &str, &str, &str, &str); 14] = [
        ("node_modules", "node_modules", "Developer", "Project dependency folders that can be reinstalled anytime", "code"),
        ("js_caches", "JS Package Caches", "Developer", "npm, pnpm, yarn, and bun package caches", "code"),
        ("build_outputs", "Build Outputs", "Developer", "Compiled dist, build, and framework output folders", "code"),
        ("user_cache", "Caches (~/.cache)", "Developer", "Application and tool caches under ~/.cache", "folder"),
        ("git_meta", "Git Metadata (.git)", "Developer", "Git repository history folders", "code"),
        ("python_venvs", "Python Virtual Envs", "Developer", "Virtual environments and __pycache__ folders", "code"),
        ("rust_targets", "Rust Build Targets", "Developer", "Cargo debug and release build directories", "code"),
        ("containers_vms", "Containers & VMs", "Virtualization", "Docker, Podman, Libvirt, VirtualBox, Vagrant, and WSL data", "squareStack3"),
        ("vm_disks", "VM Disks & VHDs", "Virtualization", "VHD, VHDX, VMDK, VDI, QCOW2, OVA, and ISO images", "drive"),
        ("large_files", "Large Files", "Files", "Single files larger than 250 MB", "textFile"),
        ("old_files", "Older Files (1+ year)", "Files", "Files over 1 MB not modified in over a year", "hourglass"),
        ("gguf", "GGUF Models", "Files", "Local LLM model weight files (.gguf)", "textFile"),
        ("archives", "Archives & Installers", "Files", "Compressed archives and application packages", "archive"),
        ("large_videos", "Large Videos", "Files", "Video files over 100 MB", "videoPlay"),
    ];
    let mut dir_buckets: HashMap<&str, HashMap<String, (u64, u64, u64)>> = HashMap::new();
    let mut file_buckets: HashMap<&str, Vec<Value>> = HashMap::new();
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let one_year_ms: u64 = 365 * 24 * 60 * 60 * 1000;

    let vm_markers: [&str; 12] = [
        "/.local/share/containers",
        "/.local/share/docker",
        "/.docker",
        "/.local/share/libvirt",
        "/.local/share/gnome-boxes",
        "/VirtualBox VMs",
        "/.config/VirtualBox",
        "/.vagrant.d",
        "/.lima",
        "/.colima",
        "/.minikube",
        "/.orbstack",
    ];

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
        let norm = dir_path.replace('\\', "/");
        if is_under_deleted(&norm, &deleted) {
            continue;
        }
        let Some(files) = entry.get("files").and_then(|v| v.as_object()) else {
            continue;
        };
        let dir_cat: Option<(&str, String)> = if let Some(pos) = norm.find("/node_modules") {
            let root = norm[..pos + "/node_modules".len()].to_string();
            if norm[..pos].contains("/node_modules") { None } else { Some(("node_modules", root)) }
        } else if let Some(res) = vm_markers
            .iter()
            .find_map(|p| norm.find(p).map(|pos| ("containers_vms", norm[..pos + p.len()].to_string())))
        {
            Some(res)
        } else if let Some(pos) = norm.find("/.git") {
            let after = &norm[pos + "/.git".len()..];
            if after.is_empty() || after.starts_with('/') { Some(("git_meta", norm[..pos + "/.git".len()].to_string())) } else { None }
        } else if let Some(pos) = norm.find("/target/debug") {
            Some(("rust_targets", norm[..pos + "/target/debug".len()].to_string()))
        } else if let Some(pos) = norm.find("/target/release") {
            Some(("rust_targets", norm[..pos + "/target/release".len()].to_string()))
        } else if ["/.npm", "/.yarn", "/.pnpm-store", "/.local/share/pnpm", "/.bun"].iter().any(|p| norm.contains(p)) {
            ["/.npm", "/.yarn", "/.pnpm-store", "/.local/share/pnpm", "/.bun"]
                .iter()
                .find_map(|p| norm.find(p).map(|pos| ("js_caches", norm[..pos + p.len()].to_string())))
        } else if ["/.venv", "/__pycache__"].iter().any(|p| norm.contains(p)) {
            ["/.venv", "/__pycache__"]
                .iter()
                .find_map(|p| norm.find(p).map(|pos| ("python_venvs", norm[..pos + p.len()].to_string())))
        } else if ["/dist", "/build", "/.next", "/.nuxt", "/.svelte-kit"].iter().any(|p| norm.ends_with(p) || norm.contains(&format!("{p}/"))) {
            ["/dist", "/build", "/.next", "/.nuxt", "/.svelte-kit"]
                .iter()
                .find_map(|p| norm.find(p).map(|pos| ("build_outputs", norm[..pos + p.len()].to_string())))
        } else if let Some(pos) = norm.find("/.cache/") {
            let rest = &norm[pos + "/.cache/".len()..];
            let top = rest.split('/').next().unwrap_or("");
            if !top.is_empty() { Some(("user_cache", format!("{}/.cache/{top}", &norm[..pos]))) } else { None }
        } else {
            None
        };

        let mut push_file = |cat: &'static str, fname: &str, full: &str, size: u64, mtime: u64| {
            let bucket = file_buckets.entry(cat).or_default();
            bucket.push(json!({
                "name": fname,
                "path": full,
                "parent": norm,
                "size": size,
                "files": 1,
                "mtimeMs": mtime,
                "isDirectory": false,
            }));
            if bucket.len() > 2000 {
                bucket.sort_by(|a, b| b.get("size").and_then(|v| v.as_u64()).unwrap_or(0).cmp(&a.get("size").and_then(|v| v.as_u64()).unwrap_or(0)));
                bucket.truncate(500);
            }
        };

        for (fname, fmeta) in files {
            let full = if norm.ends_with('/') { format!("{norm}{fname}") } else { format!("{norm}/{fname}") };
            if is_under_deleted(&full, &deleted) {
                continue;
            }
            let size = fmeta.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            let mtime = fmeta.get("mtimeMs").and_then(|v| v.as_u64()).unwrap_or(0);
            if let Some((cid, ref root)) = dir_cat {
                if !is_under_deleted(root, &deleted) {
                    let b = dir_buckets.entry(cid).or_default().entry(root.clone()).or_insert((0, 0, 0));
                    b.0 += size;
                    b.1 += 1;
                    if mtime > b.2 { b.2 = mtime; }
                }
            }
            let low = fname.to_ascii_lowercase();
            let ext = low.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
            if size >= 250 * 1024 * 1024 {
                push_file("large_files", fname, &full, size, mtime);
            }
            if size >= 1024 * 1024 && mtime > 0 && now_ms.saturating_sub(mtime) >= one_year_ms {
                push_file("old_files", fname, &full, size, mtime);
            }
            if matches!(ext, "vhd" | "vhdx" | "vmdk" | "vdi" | "qcow2" | "qcow" | "ova" | "ovf" | "box")
                || (size >= 25 * 1024 * 1024 && matches!(ext, "iso" | "img" | "raw"))
            {
                push_file("vm_disks", fname, &full, size, mtime);
            } else if ext == "gguf" {
                push_file("gguf", fname, &full, size, mtime);
            } else if size >= 25 * 1024 * 1024 && matches!(ext, "zip" | "rar" | "7z" | "tar" | "gz" | "tgz" | "xz" | "zst" | "apk" | "deb" | "rpm") {
                push_file("archives", fname, &full, size, mtime);
            } else if size >= 100 * 1024 * 1024 && matches!(ext, "mp4" | "mkv" | "avi" | "mov" | "webm") {
                push_file("large_videos", fname, &full, size, mtime);
            }
        }
    }

    let mut categories = Vec::new();
    let mut items_by_cat = Map::new();
    for (id, label, group, desc, icon) in specs {
        let mut items: Vec<Value> = if let Some(map) = dir_buckets.remove(id) {
            map.into_iter()
                .map(|(p, (sz, cnt, mt))| {
                    let path_obj = Path::new(&p);
                    let name = path_obj.file_name().and_then(|n| n.to_str()).unwrap_or(&p).to_string();
                    let parent = path_obj.parent().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
                    json!({ "name": name, "path": p, "parent": parent, "size": sz, "files": cnt, "mtimeMs": mt, "isDirectory": true, "isDir": true })
                })
                .collect()
        } else {
            file_buckets.remove(id).unwrap_or_default()
        };
        items.sort_by(|a, b| b.get("size").and_then(|v| v.as_u64()).unwrap_or(0).cmp(&a.get("size").and_then(|v| v.as_u64()).unwrap_or(0)));
        let total_size: u64 = items.iter().map(|i| i.get("size").and_then(|v| v.as_u64()).unwrap_or(0)).sum();
        let count = items.len();
        items.truncate(500);
        categories.push(json!({
            "id": id,
            "label": label,
            "group": group,
            "description": desc,
            "icon": icon,
            "size": total_size,
            "totalSize": total_size,
            "totalBytes": total_size,
            "sizeLabel": crate::state::fmt_short(Some(total_size)),
            "count": count,
        }));
        items_by_cat.insert(id.to_string(), Value::Array(items));
    }
    let out = json!({ "version": 4, "categories": categories, "itemsByCategory": Value::Object(items_by_cat) });
    let _ = fs::write(&cache, serde_json::to_string(&out).unwrap_or_default());
    Ok(out)
}

fn load_or_build_manage(st: &AppState) -> Result<Value, String> {
    let meta_dir = st.cache_subdir("meta");
    let entries_ndjson = meta_dir.join("home_entries.ndjson");
    let cache = meta_dir.join("manage_cache.json");
    let fresh = match (fs::metadata(&entries_ndjson), fs::metadata(&cache)) {
        (Ok(em), Ok(cm)) => cm.modified().ok() >= em.modified().ok(),
        (Err(_), Ok(_)) => true,
        _ => false,
    };
    if fresh {
        if let Ok(raw) = fs::read_to_string(&cache) {
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                let is_v4 = val.get("version").and_then(|v| v.as_u64()) == Some(4);
                if is_v4 || !entries_ndjson.is_file() {
                    return Ok(val);
                }
            }
        }
    }
    build_manage_cache(st)
}

#[tauri::command]
pub async fn manage_categories(state: State<'_, AppState>, refresh: Option<bool>) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let val = if refresh.unwrap_or(false) {
            build_manage_cache(&st)?
        } else {
            load_or_build_manage(&st)?
        };
        let cats = val.get("categories").cloned().unwrap_or_else(|| json!([]));
        Ok(json!({ "categories": cats }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn manage_items(state: State<'_, AppState>, category: String) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let val = load_or_build_manage(&st)?;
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
    })
    .await
    .map_err(|e| e.to_string())?
}

fn prune_manage_cache(meta_dir: &Path, deleted_set: &std::collections::HashSet<String>) {
    let cache = meta_dir.join("manage_cache.json");
    let Ok(raw) = fs::read_to_string(&cache) else { return };
    let Ok(mut val) = serde_json::from_str::<Value>(&raw) else { return };
    let mut removed_by_cat: HashMap<String, (u64, u64)> = HashMap::new();
    if let Some(items_map) = val.get_mut("itemsByCategory").and_then(|v| v.as_object_mut()) {
        for (cid, arr_val) in items_map.iter_mut() {
            if let Some(arr) = arr_val.as_array_mut() {
                let mut rem_count = 0u64;
                let mut rem_bytes = 0u64;
                arr.retain(|item| {
                    let p = item.get("path").and_then(|v| v.as_str()).unwrap_or("");
                    if is_under_deleted(p, deleted_set) {
                        rem_count += 1;
                        rem_bytes += item.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                        false
                    } else {
                        true
                    }
                });
                if rem_count > 0 {
                    removed_by_cat.insert(cid.clone(), (rem_count, rem_bytes));
                }
            }
        }
    }
    if let Some(cats) = val.get_mut("categories").and_then(|v| v.as_array_mut()) {
        for cat in cats.iter_mut() {
            let cid = cat.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if let Some((rc, rb)) = removed_by_cat.get(&cid) {
                let cur_bytes = cat.get("totalBytes").and_then(|v| v.as_u64()).unwrap_or(0);
                let cur_count = cat.get("count").and_then(|v| v.as_u64()).unwrap_or(0);
                let next_bytes = cur_bytes.saturating_sub(*rb);
                let next_count = cur_count.saturating_sub(*rc);
                if let Some(obj) = cat.as_object_mut() {
                    obj.insert("size".into(), json!(next_bytes));
                    obj.insert("totalSize".into(), json!(next_bytes));
                    obj.insert("totalBytes".into(), json!(next_bytes));
                    obj.insert("sizeLabel".into(), json!(crate::state::fmt_short(Some(next_bytes))));
                    obj.insert("count".into(), json!(next_count));
                }
            }
        }
    }
    let _ = fs::write(&cache, serde_json::to_string(&val).unwrap_or_default());
}

#[tauri::command]
pub fn manage_delete(state: State<'_, AppState>, paths: Vec<String>, permanent: Option<bool>) -> Result<Value, String> {
    if paths.is_empty() {
        return Err("No paths provided".to_string());
    }
    let is_perm = permanent.unwrap_or(false);
    let home = home_dir();
    let mut deleted = Vec::new();
    let mut failed = Vec::new();
    for raw in paths {
        let target = Path::new(&raw).to_path_buf();
        if target.strip_prefix(&home).is_err() || target == home {
            failed.push(json!({ "path": raw, "error": "Path outside the user home is not allowed" }));
            continue;
        }
        let res = if is_perm {
            let meta = fs::symlink_metadata(&target).map_err(|e| e.to_string());
            match meta {
                Ok(m) if m.is_dir() && !m.file_type().is_symlink() => fs::remove_dir_all(&target).map_err(|e| e.to_string()),
                Ok(_) => fs::remove_file(&target).map_err(|e| e.to_string()),
                Err(e) => Err(e),
            }
        } else {
            move_to_trash(&raw).map(|_| ())
        };
        match res {
            Ok(_) => deleted.push(raw),
            Err(e) => failed.push(json!({ "path": raw, "error": e })),
        }
    }
    if !deleted.is_empty() {
        let meta = state.cache_subdir("meta");
        let entries_ndjson = meta.join("home_entries.ndjson");
        let mut all_deleted = load_deleted_paths(&meta, &entries_ndjson);
        let newly_deleted: std::collections::HashSet<String> = deleted.iter().map(|p| p.replace('\\', "/")).collect();
        for p in &newly_deleted {
            all_deleted.insert(p.clone());
        }
        save_deleted_paths(&meta, &all_deleted);
        prune_manage_cache(&meta, &newly_deleted);
        let _ = fs::remove_file(meta.join("home_refined.json"));
        let _ = state.stats_cache.lock().map(|mut c| *c = None);
    }
    Ok(json!({ "deleted": deleted, "failed": failed }))
}
