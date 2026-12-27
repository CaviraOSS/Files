use crate::state::{AppState, fmt_short, home_dir};
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::Command,
};
use tauri::State;

fn parse_size_str(raw: &str) -> u64 {
    let mut parts = raw.split_whitespace();
    let Some(num_s) = parts.next() else { return 0 };
    let num: f64 = num_s.replace(',', "").parse().unwrap_or(0.0);
    let unit = parts.next().unwrap_or("B").to_ascii_lowercase();
    let mult = match unit.as_str() {
        "b" | "bytes" => 1.0,
        "k" | "kb" | "kib" => 1024.0,
        "m" | "mb" | "mib" => 1024.0 * 1024.0,
        "g" | "gb" | "gib" => 1024.0 * 1024.0 * 1024.0,
        "t" | "tb" | "tib" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => 1.0,
    };
    (num * mult).max(0.0) as u64
}

fn norm_key(raw: &str) -> String {
    let low = raw.to_ascii_lowercase();
    let stripped = low
        .strip_suffix("-bin")
        .or_else(|| low.strip_suffix("-git"))
        .or_else(|| low.strip_suffix("-appimage"))
        .or_else(|| low.strip_suffix("-desktop"))
        .or_else(|| low.strip_suffix("-nightly"))
        .or_else(|| low.strip_suffix("-beta"))
        .or_else(|| low.strip_suffix("-stable"))
        .or_else(|| low.strip_suffix("-oss"))
        .unwrap_or(&low);
    stripped
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

fn url_host(url: &str) -> String {
    let clean = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))
        .unwrap_or(url.trim());
    let host = clean.split('/').next().unwrap_or("");
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

fn clean_publisher(raw: &str, url: &str, is_aur: bool) -> String {
    let trimmed = raw.trim();
    if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("unknown packager") && !trimmed.eq_ignore_ascii_case("none") {
        if let Some((name, _)) = trimmed.split_once('<') {
            let n = name.trim();
            if !n.is_empty() {
                return n.to_string();
            }
        }
        return trimmed.to_string();
    }
    let host = url_host(url);
    if !host.is_empty() {
        return host;
    }
    if is_aur {
        return "AUR".to_string();
    }
    String::new()
}

fn dir_size_maps_from_index(meta_dir: &Path) -> (HashMap<String, (u64, HashSet<String>)>, HashMap<String, (u64, HashSet<String>)>, HashMap<String, (u64, HashSet<String>)>) {
    let mut data_map: HashMap<String, (u64, HashSet<String>)> = HashMap::new();
    let mut cache_map: HashMap<String, (u64, HashSet<String>)> = HashMap::new();
    let mut var_app_map: HashMap<String, (u64, HashSet<String>)> = HashMap::new();
    let entries_ndjson = meta_dir.join("home_entries.ndjson");
    let Ok(f) = fs::File::open(&entries_ndjson) else {
        return (data_map, cache_map, var_app_map);
    };
    let home = home_dir().to_string_lossy().replace('\\', "/");
    let home_prefix = if home.ends_with('/') { home.clone() } else { format!("{home}/") };
    let reader = BufReader::with_capacity(256 * 1024, f);
    for line in reader.lines().map_while(Result::ok) {
        let Some((kjson, vjson)) = line.split_once('\t') else { continue };
        let (Ok(dir_path), Ok(entry)) = (serde_json::from_str::<String>(kjson), serde_json::from_str::<Value>(vjson)) else {
            continue;
        };
        let Some(files) = entry.get("files").and_then(|v| v.as_object()) else { continue };
        let norm = dir_path.replace('\\', "/");
        let bucket = if let Some(pos) = norm.find("/.cache/") {
            let top = norm[pos + "/.cache/".len()..].split('/').next().unwrap_or("");
            if !top.is_empty() {
                Some(("cache", top.to_ascii_lowercase(), format!("{}/.cache/{top}", &norm[..pos])))
            } else {
                None
            }
        } else if let Some(pos) = norm.find("/.config/") {
            let top = norm[pos + "/.config/".len()..].split('/').next().unwrap_or("");
            if !top.is_empty() {
                Some(("data", top.to_ascii_lowercase(), format!("{}/.config/{top}", &norm[..pos])))
            } else {
                None
            }
        } else if let Some(pos) = norm.find("/.local/share/") {
            let top = norm[pos + "/.local/share/".len()..].split('/').next().unwrap_or("");
            if !top.is_empty() {
                Some(("data", top.to_ascii_lowercase(), format!("{}/.local/share/{top}", &norm[..pos])))
            } else {
                None
            }
        } else if let Some(pos) = norm.find("/.local/state/") {
            let top = norm[pos + "/.local/state/".len()..].split('/').next().unwrap_or("");
            if !top.is_empty() {
                Some(("data", top.to_ascii_lowercase(), format!("{}/.local/state/{top}", &norm[..pos])))
            } else {
                None
            }
        } else if let Some(pos) = norm.find("/.var/app/") {
            let top = norm[pos + "/.var/app/".len()..].split('/').next().unwrap_or("");
            if !top.is_empty() {
                Some(("varapp", top.to_ascii_lowercase(), format!("{}/.var/app/{top}", &norm[..pos])))
            } else {
                None
            }
        } else if let Some(rest) = norm.strip_prefix(&home_prefix) {
            if let Some(dot) = rest.split('/').next() {
                if dot.starts_with('.')
                    && !matches!(dot, ".config" | ".local" | ".cache" | ".var" | ".ssh" | ".gnupg" | ".pki" | ".Trash")
                {
                    Some(("data", dot.trim_start_matches('.').to_ascii_lowercase(), format!("{home_prefix}{dot}")))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        let Some((kind, raw_key, root_dir)) = bucket else { continue };
        let sz: u64 = files
            .values()
            .map(|m| m.get("size").and_then(|v| v.as_u64()).unwrap_or(0))
            .sum();
        if sz == 0 {
            continue;
        }
        let nkey = norm_key(&raw_key);
        let add_entry = |map: &mut HashMap<String, (u64, HashSet<String>)>, k: String, r: &str, s: u64| {
            let e = map.entry(k).or_insert_with(|| (0, HashSet::new()));
            e.0 += s;
            e.1.insert(r.to_string());
        };
        match kind {
            "cache" => {
                add_entry(&mut cache_map, raw_key.clone(), &root_dir, sz);
                if !nkey.is_empty() && nkey != raw_key {
                    add_entry(&mut cache_map, nkey, &root_dir, sz);
                }
            }
            "data" => {
                add_entry(&mut data_map, raw_key.clone(), &root_dir, sz);
                if !nkey.is_empty() && nkey != raw_key {
                    add_entry(&mut data_map, nkey, &root_dir, sz);
                }
            }
            "varapp" => {
                add_entry(&mut var_app_map, raw_key, &root_dir, sz);
            }
            _ => {}
        }
    }
    (data_map, cache_map, var_app_map)
}

fn candidate_keys(pkg: &str, name: &str, src: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let mut push = |s: &str| {
        let low = s.to_ascii_lowercase();
        if !low.is_empty() && !keys.contains(&low) {
            keys.push(low.clone());
        }
        let nk = norm_key(s);
        if nk.len() >= 3 && !keys.contains(&nk) {
            keys.push(nk);
        }
    };
    push(pkg);
    push(name);
    if src == "flatpak" {
        if let Some(last) = pkg.rsplit('.').next() {
            push(last);
        }
    }
    let low = pkg.to_ascii_lowercase();
    let aliases: &[(&str, &str)] = &[
        ("visual-studio-code", "code"),
        ("vscode", "code"),
        ("google-chrome", "google-chrome"),
        ("firefox", "mozilla"),
        ("thunderbird", "thunderbird"),
        ("brave", "bravesoftware"),
        ("chromium", "chromium"),
        ("obsidian", "obsidian"),
        ("telegram-desktop", "telegram"),
        ("nodejs", "npm"),
        ("rust", "rustup"),
        ("cargo", "cargo"),
        ("docker", "docker"),
        ("podman", "containers"),
        ("steam", "steam"),
    ];
    for (needle, target) in aliases {
        if low.contains(needle) {
            push(target);
        }
    }
    keys
}

#[cfg(target_os = "linux")]
fn command_exists(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn pacman_repo_map() -> (HashMap<String, String>, HashSet<String>, &'static str) {
    let mut repos: HashMap<String, String> = HashMap::new();
    if let Ok(out) = Command::new("pacman").args(["-Sl"]).output() {
        if out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if !line.contains("[installed") {
                    continue;
                }
                let mut parts = line.split_whitespace();
                if let (Some(repo), Some(pkg)) = (parts.next(), parts.next()) {
                    repos.insert(pkg.to_string(), repo.to_string());
                }
            }
        }
    }
    let mut foreign: HashSet<String> = HashSet::new();
    if let Ok(out) = Command::new("pacman").args(["-Qm"]).output() {
        if out.status.success() {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                if let Some(pkg) = line.split_whitespace().next() {
                    foreign.insert(pkg.to_string());
                }
            }
        }
    }
    let helper = if command_exists("yay") {
        "yay"
    } else if command_exists("paru") {
        "paru"
    } else {
        "aur"
    };
    (repos, foreign, helper)
}

#[cfg(target_os = "linux")]
fn collect_pacman_apps() -> Vec<Value> {
    let Ok(out) = Command::new("pacman").args(["-Qi"]).output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let (repo_map, foreign_set, aur_helper) = pacman_repo_map();
    let text = String::from_utf8_lossy(&out.stdout);
    let mut apps = Vec::new();
    let mut fields: HashMap<String, String> = HashMap::new();
    let mut last_key = String::new();
    let flush = |fields: &HashMap<String, String>, apps: &mut Vec<Value>| {
        let Some(name) = fields.get("Name") else { return };
        if name.is_empty() {
            return;
        }
        let reason = fields.get("Install Reason").map(|s| s.as_str()).unwrap_or("");
        let explicit = reason.to_ascii_lowercase().contains("explicitly");
        let install_bytes = fields.get("Installed Size").map(|s| parse_size_str(s)).unwrap_or(0);
        let is_foreign = foreign_set.contains(name);
        let repo = if let Some(r) = repo_map.get(name) {
            r.clone()
        } else if is_foreign {
            "aur".to_string()
        } else {
            String::new()
        };
        let source = if is_foreign { aur_helper } else { "pacman" };
        let url = fields.get("URL").filter(|u| *u != "None").cloned().unwrap_or_default();
        let raw_pub = fields.get("Packager").cloned().unwrap_or_default();
        let publisher = clean_publisher(&raw_pub, &url, is_foreign);
        apps.push(json!({
            "id": format!("{source}:{name}"),
            "pkgName": name,
            "name": name,
            "version": fields.get("Version").cloned().unwrap_or_default(),
            "source": source,
            "repo": repo,
            "explicit": explicit,
            "description": fields.get("Description").cloned().unwrap_or_default(),
            "publisher": publisher,
            "installDate": fields.get("Install Date").cloned().unwrap_or_default(),
            "url": url,
            "licenses": fields.get("Licenses").cloned().unwrap_or_default(),
            "location": "",
            "installBytes": install_bytes,
        }));
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            flush(&fields, &mut apps);
            fields.clear();
            last_key.clear();
            continue;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if !last_key.is_empty() {
                if let Some(v) = fields.get_mut(&last_key) {
                    v.push(' ');
                    v.push_str(line.trim());
                }
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_string();
            fields.insert(key.clone(), v.trim().to_string());
            last_key = key;
        }
    }
    flush(&fields, &mut apps);
    apps
}

#[cfg(target_os = "linux")]
fn collect_dpkg_apps() -> Vec<Value> {
    let Ok(out) = Command::new("dpkg-query")
        .args(["-W", "-f=${Package}\t${Version}\t${Installed-Size}\t${Maintainer}\t${Homepage}\t${binary:Summary}\n"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut apps = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 3 || parts[0].is_empty() {
            continue;
        }
        let kb = parts[2].trim().parse::<u64>().unwrap_or(0);
        let raw_pub = parts.get(3).copied().unwrap_or("");
        let url = parts.get(4).copied().unwrap_or("");
        apps.push(json!({
            "id": format!("dpkg:{}", parts[0]),
            "pkgName": parts[0],
            "name": parts[0],
            "version": parts[1],
            "source": "dpkg",
            "repo": "",
            "explicit": true,
            "description": parts.get(5).copied().unwrap_or(""),
            "publisher": clean_publisher(raw_pub, url, false),
            "installDate": "",
            "url": url,
            "licenses": "",
            "location": "",
            "installBytes": kb.saturating_mul(1024),
        }));
    }
    apps
}

#[cfg(target_os = "linux")]
fn collect_flatpak_apps() -> Vec<Value> {
    let Ok(out) = Command::new("flatpak")
        .args(["list", "--app", "--columns=application,name,version,size,origin"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut apps = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() < 2 || parts[0].is_empty() {
            continue;
        }
        let app_id = parts[0].trim();
        let name = parts[1].trim();
        let version = parts.get(2).copied().unwrap_or("").trim();
        let size_s = parts.get(3).copied().unwrap_or("").replace('\u{00a0}', " ");
        let origin = parts.get(4).copied().unwrap_or("").trim();
        apps.push(json!({
            "id": format!("flatpak:{app_id}"),
            "pkgName": app_id,
            "name": if name.is_empty() { app_id } else { name },
            "version": version,
            "source": "flatpak",
            "repo": origin,
            "explicit": true,
            "description": "",
            "publisher": origin,
            "installDate": "",
            "url": "",
            "licenses": "",
            "location": "",
            "installBytes": parse_size_str(&size_s),
        }));
    }
    apps
}

#[cfg(target_os = "linux")]
fn collect_appimages() -> Vec<Value> {
    let home = home_dir();
    let dirs = [
        home.join("Applications"),
        home.join(".local/bin"),
        home.join("Downloads"),
    ];
    let mut apps = Vec::new();
    for dir in dirs {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            let p = ent.path();
            if !p.is_file() {
                continue;
            }
            let name = ent.file_name().to_string_lossy().into_owned();
            if !name.to_ascii_lowercase().ends_with(".appimage") {
                continue;
            }
            let Ok(meta) = ent.metadata() else { continue };
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|d| chrono::DateTime::from_timestamp(d.as_secs() as i64, 0))
                .map(|dt| dt.format("%Y-%m-%d").to_string())
                .unwrap_or_default();
            let clean_name = name.trim_end_matches(".AppImage").trim_end_matches(".appimage").to_string();
            apps.push(json!({
                "id": format!("appimage:{}", p.to_string_lossy()),
                "pkgName": clean_name,
                "name": clean_name,
                "version": "",
                "source": "appimage",
                "repo": "local",
                "explicit": true,
                "description": "Portable AppImage executable",
                "publisher": "Local",
                "installDate": mtime,
                "url": "",
                "licenses": "",
                "location": p.to_string_lossy().into_owned(),
                "installBytes": meta.len(),
            }));
        }
    }
    apps
}

#[cfg(target_os = "windows")]
fn collect_windows_apps() -> Vec<Value> {
    let script = r#"
$paths = @(
  'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*',
  'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*',
  'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
)
Get-ItemProperty $paths -ErrorAction SilentlyContinue |
  Where-Object { $_.DisplayName } |
  Select-Object DisplayName, DisplayVersion, Publisher, EstimatedSize, InstallDate, InstallLocation, URLInfoAbout |
  ConvertTo-Json -Compress -Depth 2
"#;
    let Ok(out) = Command::new("powershell")
        .args(["-NoProfile", "-Command", script])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let Ok(val) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let arr = match val {
        Value::Array(a) => a,
        obj @ Value::Object(_) => vec![obj],
        _ => return Vec::new(),
    };
    let mut apps = Vec::new();
    for item in arr {
        let name = item.get("DisplayName").and_then(|v| v.as_str()).unwrap_or("").trim();
        if name.is_empty() {
            continue;
        }
        let kb = item.get("EstimatedSize").and_then(|v| v.as_u64()).unwrap_or(0);
        apps.push(json!({
            "id": format!("win:{name}"),
            "pkgName": name,
            "name": name,
            "version": item.get("DisplayVersion").and_then(|v| v.as_str()).unwrap_or(""),
            "source": "windows",
            "repo": "",
            "explicit": true,
            "description": "",
            "publisher": item.get("Publisher").and_then(|v| v.as_str()).unwrap_or(""),
            "installDate": item.get("InstallDate").and_then(|v| v.as_str()).unwrap_or(""),
            "url": item.get("URLInfoAbout").and_then(|v| v.as_str()).unwrap_or(""),
            "licenses": "",
            "location": item.get("InstallLocation").and_then(|v| v.as_str()).unwrap_or(""),
            "installBytes": kb.saturating_mul(1024),
        }));
    }
    apps
}

fn build_app_usage(st: &AppState) -> Value {
    let meta_dir = st.cache_subdir("meta");
    let (data_map, cache_map, var_app_map) = dir_size_maps_from_index(&meta_dir);

    #[cfg(target_os = "linux")]
    let mut apps = {
        let mut all = collect_pacman_apps();
        if all.is_empty() {
            all = collect_dpkg_apps();
        }
        all.extend(collect_flatpak_apps());
        all.extend(collect_appimages());
        all
    };

    #[cfg(target_os = "windows")]
    let mut apps = collect_windows_apps();

    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let mut apps: Vec<Value> = Vec::new();

    let mut total_bytes: u64 = 0;
    let mut sources: Map<String, Value> = Map::new();
    for app in apps.iter_mut() {
        let Some(obj) = app.as_object_mut() else { continue };
        let pkg = obj.get("pkgName").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let name = obj.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let src = obj.get("source").and_then(|v| v.as_str()).unwrap_or("other").to_string();
        let install_bytes = obj.get("installBytes").and_then(|v| v.as_u64()).unwrap_or(0);
        let keys = candidate_keys(&pkg, &name, &src);
        let (data_bytes, data_paths): (u64, Vec<String>) = if src == "flatpak" {
            let low = pkg.to_ascii_lowercase();
            var_app_map
                .get(&low)
                .map(|(s, p)| (*s, p.iter().cloned().collect()))
                .unwrap_or((0, Vec::new()))
        } else {
            keys.iter()
                .filter_map(|k| data_map.get(k))
                .max_by_key(|(s, _)| *s)
                .map(|(s, p)| (*s, p.iter().cloned().collect()))
                .unwrap_or((0, Vec::new()))
        };
        let (cache_bytes, cache_paths): (u64, Vec<String>) = if src == "flatpak" {
            (0, Vec::new())
        } else {
            keys.iter()
                .filter_map(|k| cache_map.get(k))
                .max_by_key(|(s, _)| *s)
                .map(|(s, p)| (*s, p.iter().cloned().collect()))
                .unwrap_or((0, Vec::new()))
        };
        let tot = install_bytes.saturating_add(data_bytes).saturating_add(cache_bytes);
        total_bytes = total_bytes.saturating_add(tot);
        let cur = sources.get(&src).and_then(|v| v.as_u64()).unwrap_or(0);
        sources.insert(src, json!(cur + 1));

        obj.insert("dataBytes".into(), json!(data_bytes));
        obj.insert("cacheBytes".into(), json!(cache_bytes));
        obj.insert("dataPaths".into(), json!(data_paths));
        obj.insert("cachePaths".into(), json!(cache_paths));
        obj.insert("totalBytes".into(), json!(tot));
        obj.insert("installLabel".into(), json!(fmt_short(Some(install_bytes))));
        obj.insert("dataLabel".into(), json!(fmt_short(Some(data_bytes.saturating_add(cache_bytes)))));
        obj.insert("totalLabel".into(), json!(fmt_short(Some(tot))));
    }

    apps.sort_by(|a, b| {
        b.get("totalBytes")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            .cmp(&a.get("totalBytes").and_then(|v| v.as_u64()).unwrap_or(0))
    });

    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let out = json!({
        "version": 3,
        "apps": apps,
        "count": apps.len(),
        "totalBytes": total_bytes,
        "totalLabel": fmt_short(Some(total_bytes)),
        "sources": Value::Object(sources),
        "generatedAt": now_ms,
    });
    let cache = meta_dir.join("app_usage.json");
    let _ = fs::write(&cache, serde_json::to_string(&out).unwrap_or_default());
    out
}

#[tauri::command]
pub async fn apps_storage_usage(state: State<'_, AppState>, refresh: Option<bool>) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let cache = st.cache_subdir("meta").join("app_usage.json");
        if !refresh.unwrap_or(false) {
            if let Ok(raw) = fs::read_to_string(&cache) {
                if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                    if val.get("version").and_then(|v| v.as_u64()) == Some(3)
                        && val.get("apps").and_then(|v| v.as_array()).is_some()
                    {
                        return Ok(val);
                    }
                }
            }
        }
        Ok(build_app_usage(&st))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn dir_bytes(p: &Path) -> u64 {
    let Ok(rd) = fs::read_dir(p) else {
        return fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    };
    let mut sum = 0u64;
    for ent in rd.flatten() {
        let Ok(ft) = ent.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            sum = sum.saturating_add(dir_bytes(&ent.path()));
        } else if let Ok(m) = ent.metadata() {
            sum = sum.saturating_add(m.len());
        }
    }
    sum
}

#[tauri::command]
pub async fn app_clear_data(state: State<'_, AppState>, id: String, kind: String) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let cache_file = st.cache_subdir("meta").join("app_usage.json");
        let raw = fs::read_to_string(&cache_file).map_err(|_| "App usage cache not found".to_string())?;
        let mut val: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        let home = home_dir();
        let path_key = if kind == "cache" { "cachePaths" } else { "dataPaths" };
        let byte_key = if kind == "cache" { "cacheBytes" } else { "dataBytes" };
        let mut freed = 0u64;
        let mut cleared: Vec<String> = Vec::new();
        if let Some(apps) = val.get_mut("apps").and_then(|v| v.as_array_mut()) {
            if let Some(app) = apps.iter_mut().find(|a| a.get("id").and_then(|v| v.as_str()) == Some(&id)) {
                let targets: Vec<String> = app
                    .get(path_key)
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                    .unwrap_or_default();
                for t in targets {
                    let p = Path::new(&t);
                    if p.strip_prefix(&home).is_err() || p == home || !p.exists() {
                        continue;
                    }
                    let sz = dir_bytes(p);
                    let res = if p.is_dir() { fs::remove_dir_all(p) } else { fs::remove_file(p) };
                    if res.is_ok() {
                        freed = freed.saturating_add(sz);
                        cleared.push(t);
                    }
                }
                if let Some(obj) = app.as_object_mut() {
                    let cur_inst = obj.get("installBytes").and_then(|v| v.as_u64()).unwrap_or(0);
                    let other_key = if kind == "cache" { "dataBytes" } else { "cacheBytes" };
                    let other_bytes = obj.get(other_key).and_then(|v| v.as_u64()).unwrap_or(0);
                    let prev_target = obj.get(byte_key).and_then(|v| v.as_u64()).unwrap_or(0);
                    let next_target = if cleared.is_empty() { prev_target } else { 0 };
                    obj.insert(byte_key.into(), json!(next_target));
                    if !cleared.is_empty() {
                        obj.insert(path_key.into(), json!([]));
                    }
                    let next_tot = cur_inst.saturating_add(other_bytes).saturating_add(next_target);
                    obj.insert("totalBytes".into(), json!(next_tot));
                    obj.insert("totalLabel".into(), json!(fmt_short(Some(next_tot))));
                    let next_dc = other_bytes.saturating_add(next_target);
                    obj.insert("dataLabel".into(), json!(fmt_short(Some(next_dc))));
                }
            }
        }
        let _ = fs::write(&cache_file, serde_json::to_string(&val).unwrap_or_default());
        Ok(json!({ "cleared": cleared, "freedBytes": freed }))
    })
    .await
    .map_err(|e| e.to_string())?
}
