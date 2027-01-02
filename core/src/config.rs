use crate::state::{AppState, home_dir};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{collections::HashSet, fs, path::Path, sync::OnceLock};
use crate::compat::State;

const TABLE: &str = "config";
const ALL_KEY: &str = "all";
const KEYS: [&str; 8] = [
    "appearance",
    "files",
    "general",
    "keybinds",
    "theme",
    "blur",
    "animations",
    "places",
];

const VIEW_MODES: [&str; 3] = ["list", "grid", "columns"];
const SORT_KEYS: [&str; 9] = [
    "name",
    "modified",
    "created",
    "accessed",
    "size",
    "type",
    "extension",
    "permissions",
    "owner",
];
const GROUP_KEYS: [&str; 10] = [
    "none",
    "name",
    "type",
    "extension",
    "date",
    "created",
    "accessed",
    "size",
    "permissions",
    "owner",
];
const SEARCH_SCOPES: [&str; 2] = ["here", "all"];
const TRASH_MODES: [&str; 2] = ["device", "host"];
const SIDEBAR_STYLES: [&str; 2] = ["classic", "tree"];
const SIZE_UNITS: [&str; 4] = ["iec", "si", "bit-iec", "bit-si"];
const UPDATE_CHANNELS: [&str; 2] = ["releases", "commits"];

fn color_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(transparent|#[0-9a-fA-F]{3,4}|#[0-9a-fA-F]{6}|#[0-9a-fA-F]{8}|rgba?\([^)]+\))$")
            .unwrap()
    })
}

pub fn defaults() -> Value {
    let keybinds = json!({
        "navBack": "Alt+ArrowLeft", "navForward": "Alt+ArrowRight", "navUp": "Backspace",
        "editPath": "Ctrl+L", "focusPath": "F6", "refresh": "F5", "openItem": "Enter",
        "newTab": "Ctrl+T", "closeTab": "Ctrl+W", "selectAll": "Ctrl+A", "copy": "Ctrl+C",
        "cut": "Ctrl+X", "trash": "Delete", "deletePermanent": "Shift+Delete",
        "openTerminal": "Shift+F4", "toggleEmbeddedTerminal": "F4", "newFolder": "Ctrl+Shift+N", "rename": "F2", "undo": "Ctrl+Z", "redo": "Ctrl+Y", "toggleHidden": "Ctrl+H", "toggleSearch": "Ctrl+F",
        "toggleDetails": "Alt+Enter", "viewList": "Ctrl+1", "viewGrid": "Ctrl+2",
        "viewColumns": "Ctrl+3", "zoomIn": "Ctrl+=", "zoomOut": "Ctrl+-",
        "zoomReset": "Ctrl+0", "reloadApp": "Ctrl+R",
        "splitRight": "Ctrl+Shift+D", "splitDown": "Ctrl+Shift+E", "closePanel": "Ctrl+Shift+W",
        "focusPanelLeft": "Ctrl+Alt+ArrowLeft", "focusPanelRight": "Ctrl+Alt+ArrowRight",
        "focusPanelUp": "Ctrl+Alt+ArrowUp", "focusPanelDown": "Ctrl+Alt+ArrowDown",
        "swapPanelNext": "Ctrl+Shift+S", "balancePanels": "Ctrl+Shift+B"
    });
    json!({
        "appearance": { "zoom": 1.0, "sidebarWidth": 256, "detailsWidth": 320, "windowOpacity": 1, "modalOpacity": 0.5, "brightness": 100, "sidebarStyle": "classic" },
        "files": {
            "viewMode": "grid", "gridDisplaySize": 150, "sortKey": "name", "sortDir": 1,
            "foldersFirst": true, "naturalSort": true, "hiddenLast": false, "groupBy": "none",
            "showHidden": true, "showDotFiles": true, "showFolders": true, "showExtensions": true,
            "showThumbnails": true, "showApkIcons": true, "showHoverPreviews": true, "loopGifs": false, "openMediaInApp": true, "showHiddenBadges": true,
            "showSearch": false, "searchScope": "here", "doubleClickOpen": true, "perDirConfig": false, "showCommandBar": true
        },
        "general": { "defaultHome": "", "confirmPermanentDelete": true, "restoreTabs": true, "showRecentFiles": false, "modalsInNewWindow": false, "autoHideOpsModal": true, "preferredTerminal": "", "terminalOrder": [], "preferAdb": true, "trashModeMtp": "device", "trashModeAdb": "device", "trashModeDrives": "device", "sizeUnit": "iec", "updateChannel": "releases", "checkUpdatesOnBoot": true, "autoUpdate": false, "indexEnabled": true, "indexBackground": false, "indexThreads": 2, "indexDelayMs": 5, "indexIntervalMins": 30 },
        "keybinds": keybinds,
        "theme": {
            "bgWindow": "#000000", "bgModal": "#000000", "bgCanvas": "#09090b", "bgSurface": "#18181b",
            "bgRaised": "#27272a", "bgBorder": "#3f3f46", "bgOverlay": "#ffffff",
            "textBright": "#f4f4f5", "textStrong": "#e4e4e7", "textPrimary": "#d4d4d8",
            "textSecondary": "#a1a1aa", "textMuted": "#71717a", "textFaint": "#52525b",
            "accentDanger": "#f87171", "accentWarning": "#fbbf24",
            "accentSuccess": "#34d399", "accentInfo": "#38bdf8"
        },
        "blur": { "enabled": true, "windowEnabled": false, "window": 16, "modal": 24, "canvas": 0, "md": 12, "lg": 16, "xl": 24 },
        "animations": { "enabled": true, "pulse": true, "scale": 1.0, "fast": 100, "normal": 150, "slow": 200, "slower": 300 },
        "places": { "order": [], "custom": [] }
    })
}

fn clamp_f64(val: Option<&Value>, min: f64, max: f64, fallback: f64, dec: i32) -> f64 {
    let n = val.and_then(|v| v.as_f64()).unwrap_or(fallback);
    if !n.is_finite() {
        return fallback;
    }
    let out = n.clamp(min, max);
    if dec > 0 {
        let p = 10_f64.powi(dec);
        (out * p).round() / p
    } else {
        out.round()
    }
}

fn clamp_i64(val: Option<&Value>, min: i64, max: i64, fallback: i64) -> i64 {
    let n = val
        .and_then(|v| v.as_f64())
        .filter(|n| n.is_finite())
        .map(|n| n.round() as i64)
        .unwrap_or(fallback);
    n.clamp(min, max)
}

fn get_bool(val: Option<&Value>, fallback: bool) -> bool {
    val.and_then(|v| v.as_bool()).unwrap_or(fallback)
}

fn norm_path_str(raw: &str) -> String {
    let s = raw.trim().replace('\\', "/");
    let mut out = String::new();
    let mut prev = false;
    for ch in s.chars() {
        if ch == '/' {
            if !prev {
                out.push(ch);
            }
            prev = true;
        } else {
            out.push(ch);
            prev = false;
        }
    }
    if out.len() == 2 && out.as_bytes()[0].is_ascii_alphabetic() && out.as_bytes()[1] == b':' {
        out.push('/');
        return out;
    }
    if out.len() == 3 && out.as_bytes()[0].is_ascii_alphabetic() && &out[1..3] == ":/" {
        return out;
    }
    let trimmed = out.trim_end_matches('/');
    if trimmed.is_empty() { "/".to_string() } else { trimmed.to_string() }
}

fn pick_str(val: Option<&Value>, allowed: &[&str], fallback: &str) -> String {
    match val.and_then(|v| v.as_str()) {
        Some(s) if allowed.contains(&s) => s.to_string(),
        _ => fallback.to_string(),
    }
}

fn sanitize(key: &str, raw: &Value, base: &Value) -> Value {
    let src = raw.as_object();
    let b = base.as_object();
    let def = defaults();
    let d = def.get(key).and_then(|v| v.as_object());

    let get_s = |k: &str| src.and_then(|m| m.get(k)).or_else(|| b.and_then(|m| m.get(k)));
    let fb_f = |k: &str| b.and_then(|m| m.get(k)).and_then(|v| v.as_f64()).unwrap_or(0.0);
    let fb_i = |k: &str| b.and_then(|m| m.get(k)).and_then(|v| v.as_i64()).unwrap_or(0);
    let fb_b = |k: &str| b.and_then(|m| m.get(k)).and_then(|v| v.as_bool()).unwrap_or(false);
    let fb_str = |k: &str| b.and_then(|m| m.get(k)).and_then(|v| v.as_str()).unwrap_or("");

    match key {
        "appearance" => json!({
            "zoom": clamp_f64(get_s("zoom"), 0.7, 1.5, fb_f("zoom"), 2),
            "sidebarWidth": clamp_i64(get_s("sidebarWidth"), 160, 600, fb_i("sidebarWidth")),
            "detailsWidth": clamp_i64(get_s("detailsWidth"), 220, 640, fb_i("detailsWidth")),
            "windowOpacity": clamp_f64(get_s("windowOpacity"), 0.0, 1.0, fb_f("windowOpacity"), 2),
            "modalOpacity": clamp_f64(get_s("modalOpacity"), 0.0, 1.0, fb_f("modalOpacity"), 2),
            "brightness": clamp_i64(get_s("brightness"), 50, 200, fb_i("brightness")),
            "sidebarStyle": pick_str(get_s("sidebarStyle"), &SIDEBAR_STYLES, fb_str("sidebarStyle")),
        }),
        "files" => {
            let sort_dir = match get_s("sortDir").and_then(|v| v.as_i64()) {
                Some(-1) => -1,
                Some(1) => 1,
                _ => fb_i("sortDir"),
            };
            json!({
                "viewMode": pick_str(get_s("viewMode"), &VIEW_MODES, fb_str("viewMode")),
                "gridDisplaySize": clamp_i64(get_s("gridDisplaySize"), 120, 500, fb_i("gridDisplaySize")),
                "sortKey": pick_str(get_s("sortKey"), &SORT_KEYS, fb_str("sortKey")),
                "sortDir": sort_dir,
                "foldersFirst": get_bool(get_s("foldersFirst"), fb_b("foldersFirst")),
                "naturalSort": get_bool(get_s("naturalSort"), fb_b("naturalSort")),
                "hiddenLast": get_bool(get_s("hiddenLast"), fb_b("hiddenLast")),
                "groupBy": pick_str(get_s("groupBy"), &GROUP_KEYS, fb_str("groupBy")),
                "showHidden": get_bool(get_s("showHidden"), fb_b("showHidden")),
                "showDotFiles": get_bool(get_s("showDotFiles"), fb_b("showDotFiles")),
                "showFolders": get_bool(get_s("showFolders"), fb_b("showFolders")),
                "showExtensions": get_bool(get_s("showExtensions"), fb_b("showExtensions")),
                "showThumbnails": get_bool(get_s("showThumbnails"), fb_b("showThumbnails")),
                "showApkIcons": get_bool(get_s("showApkIcons"), fb_b("showApkIcons")),
                "showHoverPreviews": get_bool(get_s("showHoverPreviews"), fb_b("showHoverPreviews")),
                "loopGifs": get_bool(get_s("loopGifs"), fb_b("loopGifs")),
                "openMediaInApp": get_bool(get_s("openMediaInApp"), fb_b("openMediaInApp")),
                "showHiddenBadges": get_bool(get_s("showHiddenBadges"), fb_b("showHiddenBadges")),
                "showSearch": get_bool(get_s("showSearch"), fb_b("showSearch")),
                "searchScope": pick_str(get_s("searchScope"), &SEARCH_SCOPES, fb_str("searchScope")),
                "doubleClickOpen": get_bool(get_s("doubleClickOpen"), fb_b("doubleClickOpen")),
                "perDirConfig": get_bool(get_s("perDirConfig"), fb_b("perDirConfig")),
                "showCommandBar": get_bool(get_s("showCommandBar"), fb_b("showCommandBar")),
            })
        }
        "general" => {
            let raw_home = get_s("defaultHome")
                .and_then(|v| v.as_str())
                .unwrap_or(fb_str("defaultHome"))
                .trim();
            let clean_home = if raw_home.is_empty() {
                String::new()
            } else {
                norm_path_str(raw_home)
            };
            json!({
                "defaultHome": clean_home,
                "confirmPermanentDelete": get_bool(get_s("confirmPermanentDelete"), fb_b("confirmPermanentDelete")),
                "restoreTabs": get_bool(get_s("restoreTabs"), fb_b("restoreTabs")),
                "showRecentFiles": get_bool(get_s("showRecentFiles"), fb_b("showRecentFiles")),
                "modalsInNewWindow": get_bool(get_s("modalsInNewWindow"), fb_b("modalsInNewWindow")),
                "autoHideOpsModal": get_bool(get_s("autoHideOpsModal"), fb_b("autoHideOpsModal")),
                "updateChannel": get_s("updateChannel").and_then(|v| v.as_str()).filter(|s| UPDATE_CHANNELS.contains(s)).unwrap_or("releases"),
                "checkUpdatesOnBoot": get_bool(get_s("checkUpdatesOnBoot"), fb_b("checkUpdatesOnBoot")),
                "autoUpdate": get_bool(get_s("autoUpdate"), fb_b("autoUpdate")),
                "indexEnabled": get_bool(get_s("indexEnabled"), fb_b("indexEnabled")),
                "indexBackground": get_bool(get_s("indexBackground"), fb_b("indexBackground")),
                "indexThreads": clamp_f64(get_s("indexThreads"), 1.0, 16.0, 2.0, 0) as i64,
                "indexDelayMs": clamp_f64(get_s("indexDelayMs"), 0.0, 200.0, 5.0, 0) as i64,
                "indexIntervalMins": clamp_f64(get_s("indexIntervalMins"), 5.0, 1440.0, 30.0, 0) as i64,
                "preferredTerminal": get_s("preferredTerminal")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().chars().take(64).collect::<String>())
                    .unwrap_or_else(|| fb_str("preferredTerminal").to_string()),
                "terminalOrder": get_s("terminalOrder")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        let mut seen = HashSet::new();
                        arr.iter()
                            .filter_map(|x| x.as_str().map(|s| s.trim().chars().take(64).collect::<String>()))
                            .filter(|s| !s.is_empty() && seen.insert(s.clone()))
                            .take(50)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
                "preferAdb": get_bool(get_s("preferAdb"), fb_b("preferAdb")),
                "trashModeMtp": pick_str(get_s("trashModeMtp"), &TRASH_MODES, if fb_str("trashModeMtp").is_empty() { "device" } else { fb_str("trashModeMtp") }),
                "trashModeAdb": pick_str(get_s("trashModeAdb"), &TRASH_MODES, if fb_str("trashModeAdb").is_empty() { "device" } else { fb_str("trashModeAdb") }),
                "trashModeDrives": pick_str(get_s("trashModeDrives"), &TRASH_MODES, if fb_str("trashModeDrives").is_empty() { "device" } else { fb_str("trashModeDrives") }),
                "sizeUnit": pick_str(get_s("sizeUnit"), &SIZE_UNITS, if fb_str("sizeUnit").is_empty() { "iec" } else { fb_str("sizeUnit") }),
            })
        }
        "keybinds" => {
            let mut out = Map::new();
            if let Some(dm) = d {
                for (id, dv) in dm {
                    let val = src
                        .and_then(|m| m.get(id))
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().chars().take(64).collect::<String>())
                        .unwrap_or_else(|| {
                            b.and_then(|m| m.get(id))
                                .and_then(|v| v.as_str())
                                .or_else(|| dv.as_str())
                                .unwrap_or("")
                                .to_string()
                        });
                    out.insert(id.clone(), Value::String(val));
                }
            }
            Value::Object(out)
        }
        "theme" => {
            let mut out = Map::new();
            if let Some(dm) = d {
                for (id, dv) in dm {
                    let cand = src
                        .and_then(|m| m.get(id))
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_ascii_lowercase())
                        .unwrap_or_default();
                    let chosen = if color_re().is_match(&cand) {
                        cand
                    } else {
                        b.and_then(|m| m.get(id))
                            .and_then(|v| v.as_str())
                            .or_else(|| dv.as_str())
                            .unwrap_or("#000000")
                            .to_string()
                    };
                    out.insert(id.clone(), Value::String(chosen));
                }
            }
            Value::Object(out)
        }
        "blur" => json!({
            "enabled": get_bool(get_s("enabled"), fb_b("enabled")),
            "windowEnabled": get_bool(get_s("windowEnabled"), fb_b("windowEnabled")),
            "window": clamp_i64(get_s("window"), 0, 48, fb_i("window")),
            "modal": clamp_i64(get_s("modal"), 0, 48, fb_i("modal")),
            "canvas": clamp_i64(get_s("canvas"), 0, 48, fb_i("canvas")),
            "md": clamp_i64(get_s("md"), 0, 32, fb_i("md")),
            "lg": clamp_i64(get_s("lg"), 0, 40, fb_i("lg")),
            "xl": clamp_i64(get_s("xl"), 0, 48, fb_i("xl")),
        }),
        "animations" => json!({
            "enabled": get_bool(get_s("enabled"), fb_b("enabled")),
            "pulse": get_bool(get_s("pulse"), fb_b("pulse")),
            "scale": clamp_f64(get_s("scale"), 0.25, 2.0, fb_f("scale"), 2),
            "fast": clamp_i64(get_s("fast"), 0, 400, fb_i("fast")),
            "normal": clamp_i64(get_s("normal"), 0, 500, fb_i("normal")),
            "slow": clamp_i64(get_s("slow"), 0, 600, fb_i("slow")),
            "slower": clamp_i64(get_s("slower"), 0, 800, fb_i("slower")),
        }),
        "places" => {
            let order: Vec<Value> = match src.and_then(|m| m.get("order")).and_then(|v| v.as_array()) {
                Some(arr) => {
                    let mut seen = HashSet::new();
                    let mut list = Vec::new();
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            let clean: String = s.trim().chars().take(512).collect();
                            if !clean.is_empty() && seen.insert(clean.clone()) {
                                list.push(Value::String(clean));
                                if list.len() >= 200 {
                                    break;
                                }
                            }
                        }
                    }
                    list
                }
                None => b
                    .and_then(|m| m.get("order"))
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default(),
            };
            let mut seen_paths = HashSet::new();
            let mut custom = Vec::new();
            if let Some(arr) = src.and_then(|m| m.get("custom")).and_then(|v| v.as_array()) {
                for entry in arr {
                    let Some(obj) = entry.as_object() else { continue };
                    let raw_p = obj.get("path").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if raw_p.is_empty() {
                        continue;
                    }
                    let norm = norm_path_str(raw_p);
                    if !seen_paths.insert(norm.clone()) {
                        continue;
                    }
                    let key_val = obj
                        .get("key")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| format!("custom:{norm}"));
                    let name = obj
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().chars().take(128).collect::<String>())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| {
                            norm.split('/').filter(|s| !s.is_empty()).last().unwrap_or("/").to_string()
                        });
                    let icon = obj
                        .get("icon")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().chars().take(64).collect::<String>())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "folder".to_string());
                    custom.push(json!({ "key": key_val, "name": name, "path": norm, "icon": icon }));
                    if custom.len() >= 100 {
                        break;
                    }
                }
            }
            json!({ "order": order, "custom": custom })
        }
        _ => base.clone(),
    }
}

fn read_all(state: &AppState) -> Value {
    let map = state.db.get(TABLE, ALL_KEY);
    let def = defaults();
    let mut out = Map::new();
    for key in KEYS {
        let stored = state
            .db
            .get(TABLE, key)
            .or_else(|| map.as_ref().and_then(|m| m.get(key)).cloned())
            .unwrap_or(Value::Null);
        let base = def.get(key).cloned().unwrap_or(Value::Null);
        out.insert(key.to_string(), sanitize(key, &stored, &base));
    }
    Value::Object(out)
}

fn cache_dirs(state: &AppState) -> Vec<(&'static str, std::path::PathBuf)> {
    let tmp = std::env::temp_dir();
    vec![
        ("thumbnails", state.cache_subdir("thumbnails")),
        ("smart", state.cache_subdir("smart")),
        ("mtp", tmp.join("files-mtp_cache")),
        ("adb", tmp.join("files-adb_cache")),
        ("archives", tmp.join("files-idkMan-someRandomArchiveFile")),
    ]
}

fn measure_dir(dir: &Path) -> (u64, u64) {
    let mut files = 0_u64;
    let mut bytes = 0_u64;
    if !dir.exists() {
        return (0, 0);
    }
    for entry in walkdir::WalkDir::new(dir).follow_links(false).into_iter().flatten() {
        if entry.file_type().is_file() {
            if let Ok(meta) = entry.metadata() {
                files += 1;
                bytes += meta.len();
            }
        }
    }
    (files, bytes)
}

fn cache_stats(state: &AppState) -> Value {
    let mut out = Map::new();
    for (name, dir) in cache_dirs(state) {
        let (files, bytes) = measure_dir(&dir);
        out.insert(
            name.to_string(),
            json!({ "path": dir.to_string_lossy(), "files": files, "bytes": bytes }),
        );
    }
    Value::Object(out)
}

fn clear_dir(dir: &Path) -> (u64, u64) {
    let (bf, bb) = measure_dir(dir);
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let _ = fs::remove_dir_all(&p);
            } else {
                let _ = fs::remove_file(&p);
            }
        }
    }
    let (af, ab) = measure_dir(dir);
    (bf.saturating_sub(af), bb.saturating_sub(ab))
}

fn app_info(state: &AppState) -> Value {
    let host = fs::read_to_string("/etc/hostname")
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .unwrap_or_default();
    json!({
        "platform": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "node": format!("rust-native ({})", env!("CARGO_PKG_VERSION")),
        "hostname": host,
        "home": home_dir().to_string_lossy(),
        "cacheDir": state.cache_dir.to_string_lossy(),
        "dataDir": state.db_dir().to_string_lossy(),
    })
}

fn merge_objects(base: &Value, patch: &Value) -> Value {
    let mut map = base.as_object().cloned().unwrap_or_default();
    if let Some(pm) = patch.as_object() {
        for (k, v) in pm {
            map.insert(k.clone(), v.clone());
        }
    }
    Value::Object(map)
}
pub fn config_get(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(json!({
        "config": read_all(&state),
        "keys": KEYS,
        "defaults": defaults(),
        "cache": cache_stats(&state),
        "info": app_info(&state),
    }))
}
pub fn config_post(state: State<'_, AppState>, body: Value) -> Result<Value, String> {
    let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("");
    if action == "clear-cache" {
        let target = body.get("target").and_then(|v| v.as_str()).unwrap_or("all");
        let dirs = cache_dirs(&state);
        let picked: Vec<_> = if target == "all" {
            dirs.into_iter().collect()
        } else {
            let found: Vec<_> = dirs.into_iter().filter(|(n, _)| *n == target).collect();
            if found.is_empty() {
                return Err("Invalid cache target".to_string());
            }
            found
        };
        let mut files = 0_u64;
        let mut bytes = 0_u64;
        for (_, dir) in picked {
            let (f, b) = clear_dir(&dir);
            files += f;
            bytes += b;
        }
        return Ok(json!({
            "ok": true,
            "cleared": { "target": target, "files": files, "bytes": bytes },
            "cache": cache_stats(&state),
        }));
    }

    if action == "reset" {
        let def = defaults();
        let mut current = read_all(&state);
        if let Some(key) = body.get("key").and_then(|v| v.as_str()) {
            if !KEYS.contains(&key) {
                return Err("Unknown settings key".to_string());
            }
            let val = def.get(key).cloned().unwrap_or(Value::Null);
            current[key] = val.clone();
            state.db.set(TABLE, key, val);
            state.db.set(TABLE, ALL_KEY, current.clone());
            state.db.flush_table(TABLE).map_err(|e| e.to_string())?;
        } else {
            for k in KEYS {
                state.db.set(TABLE, k, def[k].clone());
            }
            state.db.set(TABLE, ALL_KEY, def.clone());
            state.db.flush_table(TABLE).map_err(|e| e.to_string())?;
            current = def.clone();
        }
        return Ok(json!({
            "ok": true,
            "config": current,
            "keys": KEYS,
            "defaults": def,
            "cache": cache_stats(&state),
            "info": app_info(&state),
        }));
    }

    let mut current = read_all(&state);
    if let Some(values) = body.get("values").and_then(|v| v.as_object()) {
        let mut changed = false;
        for (k, v) in values {
            if !KEYS.contains(&k.as_str()) {
                continue;
            }
            let merged = merge_objects(&current[k.as_str()], v);
            let next = sanitize(k, &merged, &current[k.as_str()]);
            current[k.as_str()] = next.clone();
            state.db.set(TABLE, k, next);
            changed = true;
        }
        if !changed {
            return Err("No valid settings keys provided".to_string());
        }
        state.db.set(TABLE, ALL_KEY, current.clone());
        state.db.flush_table(TABLE).map_err(|e| e.to_string())?;
        return Ok(json!({ "ok": true, "config": current, "keys": KEYS }));
    }

    let key = body.get("key").and_then(|v| v.as_str()).unwrap_or("");
    if !KEYS.contains(&key) {
        return Err("Invalid settings key".to_string());
    }
    let val = body.get("value").cloned().unwrap_or(Value::Null);
    let merged = merge_objects(&current[key], &val);
    let next = sanitize(key, &merged, &current[key]);
    current[key] = next.clone();
    state.db.set(TABLE, key, next.clone());
    state.db.set(TABLE, ALL_KEY, current.clone());
    state.db.flush_table(TABLE).map_err(|e| e.to_string())?;
    Ok(json!({ "ok": true, "key": key, "value": next, "config": current, "keys": KEYS }))
}
