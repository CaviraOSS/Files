use crate::state::{OpGate, fmt_short, sha256_hex};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, OnceLock, atomic::Ordering},
    time::{Duration, Instant},
};

pub fn is_adb_path(val: &str) -> bool {
    val == "/adb" || val.starts_with("/adb/")
}

pub fn adb_cache_dir() -> PathBuf {
    std::env::temp_dir().join("files-adb_cache")
}

fn cache_file(raw: &str) -> PathBuf {
    adb_cache_dir().join(sha256_hex(raw))
}

fn sh_quote(val: &str) -> String {
    let mut out = String::with_capacity(val.len() + 2);
    out.push('\'');
    for ch in val.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn norm_rel(raw: &str) -> String {
    raw.trim_matches('/').to_string()
}

fn join_remote(base: &str, rel: &str) -> String {
    let b = base.trim_end_matches('/');
    let r = norm_rel(rel);
    if r.is_empty() {
        if b.is_empty() {
            "/".to_string()
        } else {
            b.to_string()
        }
    } else {
        format!("{b}/{r}")
    }
}

fn adb_cmd(args: &[&str]) -> Result<String, String> {
    let out = Command::new("adb")
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("adb unavailable: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        let low = stderr.to_ascii_lowercase();
        if low.contains("unauthorized") {
            return Err("ADB device is unauthorized — unlock your device and allow USB debugging".to_string());
        }
        if low.contains("offline") {
            return Err("ADB device is offline — reconnect the cable or toggle USB debugging".to_string());
        }
        return Err(if stderr.is_empty() { stdout.trim().to_string() } else { stderr });
    }
    Ok(stdout)
}

fn adb_shell(serial: &str, cmd: &str) -> Result<String, String> {
    adb_cmd(&["-s", serial, "shell", cmd])
}

#[derive(Clone, Debug)]
pub(crate) struct AdbStorage {
    pub(crate) name: String,
    pub(crate) remote: String,
    total: u64,
    used: u64,
    free: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct AdbDev {
    pub(crate) serial: String,
    pub(crate) state: String,
    model: String,
    product: String,
    manufacturer: String,
    usb_path: String,
    transport: String,
    pub(crate) storages: Vec<AdbStorage>,
}

fn dev_cache() -> &'static Mutex<Option<(Instant, Vec<AdbDev>)>> {
    static CACHE: OnceLock<Mutex<Option<(Instant, Vec<AdbDev>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn parse_df_map(df_text: &str) -> HashMap<String, (u64, u64, u64)> {
    let mut map = HashMap::new();
    for line in df_text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 6 || cols[0] == "Filesystem" {
            continue;
        }
        let total = cols[1].parse::<u64>().unwrap_or(0).saturating_mul(1024);
        let used = cols[2].parse::<u64>().unwrap_or(0).saturating_mul(1024);
        let free = cols[3].parse::<u64>().unwrap_or(0).saturating_mul(1024);
        let raw_mount = cols[cols.len() - 1];
        let mount = if raw_mount == "/" {
            "/".to_string()
        } else {
            raw_mount.trim_end_matches('/').to_string()
        };
        map.insert(mount, (total, used, free));
    }
    map
}

fn probe_storages(serial: &str, ls_text: &str, df_text: &str) -> Vec<AdbStorage> {
    let df_map = parse_df_map(df_text);
    let internal_stats = df_map
        .get("/storage/emulated")
        .or_else(|| df_map.get("/storage/emulated/0"))
        .or_else(|| df_map.get("/sdcard"))
        .copied()
        .unwrap_or((0, 0, 0));
    let mut out = vec![AdbStorage {
        name: "Internal storage".to_string(),
        remote: "/storage/emulated/0".to_string(),
        total: internal_stats.0,
        used: internal_stats.1,
        free: internal_stats.2,
    }];
    let mut extras = Vec::new();
    for line in ls_text.lines() {
        let entry = line.trim().trim_end_matches('/');
        if entry.is_empty()
            || entry == "emulated"
            || entry == "self"
            || entry == "enc_emulated"
            || entry.starts_with('.')
            || entry.contains('/')
        {
            continue;
        }
        extras.push(entry.to_string());
    }
    let multi = extras.len() > 1;
    for vol in extras {
        let remote = format!("/storage/{vol}");
        let stats = df_map.get(&remote).copied().unwrap_or((0, 0, 0));
        let name = if multi {
            format!("SD card ({vol})")
        } else {
            "SD card".to_string()
        };
        out.push(AdbStorage {
            name,
            remote,
            total: stats.0,
            used: stats.1,
            free: stats.2,
        });
    }
    out.push(AdbStorage {
        name: "root".to_string(),
        remote: "/".to_string(),
        total: 0,
        used: 0,
        free: 0,
    });
    let _ = serial;
    out
}

fn list_raw() -> Vec<AdbDev> {
    if !cfg!(any(target_os = "linux", target_os = "windows", target_os = "macos")) {
        return Vec::new();
    }
    let Ok(out) = adb_cmd(&["devices", "-l"]) else {
        return Vec::new();
    };
    let mut devs = Vec::new();
    for line in out.lines().skip(1) {
        let line = line.trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(serial) = parts.next() else { continue };
        let Some(state) = parts.next() else { continue };
        let mut model = String::new();
        let mut product = String::new();
        let mut usb_path = String::new();
        let mut transport = String::new();
        for tok in parts {
            if let Some(v) = tok.strip_prefix("model:") {
                model = v.replace('_', " ");
            } else if let Some(v) = tok.strip_prefix("product:") {
                product = v.to_string();
            } else if let Some(v) = tok.strip_prefix("usb:") {
                usb_path = v.to_string();
            } else if let Some(v) = tok.strip_prefix("transport_id:") {
                transport = v.to_string();
            }
        }
        let mut manufacturer = String::new();
        let mut storages = Vec::new();
        if state == "device" {
            if let Ok(info) = adb_shell(
                serial,
                "ls -1 /storage 2>/dev/null; echo __SEP__; df -k / /storage/emulated/0 /storage/* 2>/dev/null; echo __SEP__; getprop ro.product.manufacturer; echo __SEP__; getprop ro.product.model",
            ) {
                let mut segs = info.split("__SEP__");
                let ls_text = segs.next().unwrap_or("");
                let df_text = segs.next().unwrap_or("");
                manufacturer = segs.next().unwrap_or("").trim().to_string();
                let prop_model = segs.next().unwrap_or("").trim();
                if !prop_model.is_empty() {
                    model = prop_model.to_string();
                }
                storages = probe_storages(serial, ls_text, df_text);
            } else {
                storages.push(AdbStorage {
                    name: "Internal storage".to_string(),
                    remote: "/sdcard".to_string(),
                    total: 0,
                    used: 0,
                    free: 0,
                });
            }
        }
        devs.push(AdbDev {
            serial: serial.to_string(),
            state: state.to_string(),
            model,
            product,
            manufacturer,
            usb_path,
            transport,
            storages,
        });
    }
    devs
}

fn list_cached(fresh: bool) -> Vec<AdbDev> {
    if !fresh {
        if let Ok(guard) = dev_cache().lock() {
            if let Some((at, ref devs)) = *guard {
                if at.elapsed() < Duration::from_secs(4) {
                    return devs.clone();
                }
            }
        }
    }
    let devs = list_raw();
    if let Ok(mut guard) = dev_cache().lock() {
        *guard = Some((Instant::now(), devs.clone()));
    }
    devs
}

pub fn list_adb_devices() -> Vec<Value> {
    list_cached(true)
        .into_iter()
        .map(|d| {
            let ready = d.state == "device";
            let display = if !d.model.is_empty() {
                d.model.clone()
            } else if !d.product.is_empty() {
                d.product.clone()
            } else {
                d.serial.clone()
            };
            let total: u64 = d.storages.iter().map(|s| s.total).sum();
            let used: u64 = d.storages.iter().map(|s| s.used).sum();
            let free: u64 = d.storages.iter().map(|s| s.free).sum();
            let storages: Vec<Value> = d
                .storages
                .iter()
                .map(|s| {
                    let pct = if s.total > 0 {
                        Some(format!("{}%", ((s.used as f64 / s.total as f64) * 100.0).round() as u64))
                    } else {
                        None
                    };
                    json!({
                        "name": s.name,
                        "path": format!("/adb/{}/{}", d.serial, s.name),
                        "sizeBytes": s.total,
                        "usedBytes": s.used,
                        "freeBytes": s.free,
                        "size": fmt_short(Some(s.total)),
                        "used": fmt_short(Some(s.used)),
                        "free": fmt_short(Some(s.free)),
                        "usePercent": pct,
                    })
                })
                .collect();
            json!({
                "id": format!("adb:{}", d.serial),
                "serial": d.serial,
                "usbPath": d.usb_path,
                "state": d.state,
                "authorized": ready,
                "display": display,
                "name": display,
                "model": d.model,
                "product": d.product,
                "manufacturer": d.manufacturer,
                "transportId": d.transport,
                "backend": "adb",
                "isMounted": ready,
                "path": if ready { Some(format!("/adb/{}", d.serial)) } else { None },
                "sizeBytes": total,
                "usedBytes": used,
                "freeBytes": free,
                "size": fmt_short(Some(total)),
                "used": fmt_short(Some(used)),
                "free": fmt_short(Some(free)),
                "storages": storages,
            })
        })
        .collect()
}

pub(crate) fn resolve_adb(raw: &str) -> Result<(Option<AdbDev>, Option<AdbStorage>, String), String> {
    if !is_adb_path(raw) {
        return Err("Invalid ADB path".to_string());
    }
    let rest = raw.trim_start_matches("/adb").trim_matches('/');
    if rest.is_empty() {
        return Ok((None, None, String::new()));
    }
    let mut parts = rest.splitn(3, '/');
    let serial = parts.next().unwrap_or("");
    let stor_name = parts.next().unwrap_or("");
    let rel = norm_rel(parts.next().unwrap_or(""));
    let devs = list_cached(false);
    let dev = devs
        .into_iter()
        .find(|d| d.serial == serial)
        .ok_or_else(|| format!("ENOENT: ADB device not found: {serial}"))?;
    if dev.state != "device" {
        if dev.state == "unauthorized" {
            return Err("ADB device is unauthorized — unlock your device and allow USB debugging".to_string());
        }
        return Err(format!("ADB device is {} ({})", dev.state, dev.serial));
    }
    if stor_name.is_empty() {
        return Ok((Some(dev), None, String::new()));
    }
    let stor = dev
        .storages
        .iter()
        .find(|s| s.name == stor_name)
        .cloned()
        .ok_or_else(|| format!("ENOENT: ADB storage not found: {stor_name}"))?;
    Ok((Some(dev), Some(stor), rel))
}

fn ls_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([ldrwxstSTcbps-]{10})\+?\s+\d+\s+(\S+)\s+(\S+)\s+(\d+)\s+(\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2}(?::\d{2})?(?:\.\d+)?(?:\s+[+-]\d{4}|\s*Z)?)\s+(.+)$").unwrap()
    })
}

fn ls_alt_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([ldrwxstSTcbps-]{10})\+?\s+\d+\s+(\S+)\s+(\S+)\s+(\d+)\s+([A-Za-z]{3}\s+\d+\s+[\d:]+)\s+(.+)$").unwrap()
    })
}

fn parse_ls_time(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Ok(dt) = chrono::DateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S%.f %z") {
        return Some(dt.with_timezone(&chrono::Utc).to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    }
    if let Ok(dt) = chrono::DateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M:%S %z") {
        return Some(dt.with_timezone(&chrono::Utc).to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    }
    if let Ok(dt) = chrono::DateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M %z") {
        return Some(dt.with_timezone(&chrono::Utc).to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    }
    let no_tz = trimmed.trim_end_matches('Z').trim();
    let no_tz_head = if let Some(idx) = no_tz.rfind(" +").or_else(|| no_tz.rfind(" -")) {
        no_tz[..idx].trim()
    } else {
        no_tz
    };
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(no_tz_head, "%Y-%m-%d %H:%M") {
        return Some(chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(dt, chrono::Utc)
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    }
    let clean = no_tz_head.split('.').next().unwrap_or(no_tz_head);
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(clean, "%Y-%m-%d %H:%M:%S") {
        return Some(chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(dt, chrono::Utc)
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    }
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if parts.len() == 3 {
        let mon = parts[0];
        let day = parts[1];
        let t_or_y = parts[2];
        if t_or_y.contains(':') {
            let year = chrono::Datelike::year(&chrono::Utc::now());
            let s = format!("{year} {mon} {day} {t_or_y}:00");
            if let Ok(mut dt) = chrono::NaiveDateTime::parse_from_str(&s, "%Y %b %e %H:%M:%S") {
                if dt > chrono::Utc::now().naive_utc() + chrono::Duration::days(1) {
                    let prev = format!("{} {mon} {day} {t_or_y}:00", year - 1);
                    if let Ok(pdt) = chrono::NaiveDateTime::parse_from_str(&prev, "%Y %b %e %H:%M:%S") {
                        dt = pdt;
                    }
                }
                return Some(chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(dt, chrono::Utc)
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
            }
        } else {
            let s = format!("{t_or_y} {mon} {day} 00:00:00");
            if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(&s, "%Y %b %e %H:%M:%S") {
                return Some(chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(dt, chrono::Utc)
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
            }
        }
    }
    None
}

pub fn list_adb_dir(raw: &str) -> Result<Vec<Value>, String> {
    let (dev_opt, stor_opt, rel) = resolve_adb(raw)?;
    let Some(dev) = dev_opt else {
        return Ok(list_adb_devices()
            .into_iter()
            .map(|d| {
                let s = d["serial"].as_str().unwrap_or("");
                let name = d["display"].as_str().unwrap_or(s);
                json!({
                    "name": name,
                    "path": format!("/adb/{s}"),
                    "isDirectory": true, "isFile": false, "isSymbolicLink": false,
                    "size": 0, "extension": "", "isHidden": false,
                    "createdAt": null, "modifiedAt": null, "accessedAt": null,
                    "permissions": null, "uid": null, "gid": null, "inode": null,
                })
            })
            .collect());
    };
    let Some(stor) = stor_opt else {
        return Ok(dev
            .storages
            .iter()
            .map(|s| {
                json!({
                    "name": s.name,
                    "path": format!("/adb/{}/{}", dev.serial, s.name),
                    "isDirectory": true, "isFile": false, "isSymbolicLink": false,
                    "size": 0, "extension": "", "isHidden": false,
                    "createdAt": null, "modifiedAt": null, "accessedAt": null,
                    "permissions": null, "uid": null, "gid": null, "inode": null,
                })
            })
            .collect());
    };
    let rem = join_remote(&stor.remote, &rel);
    let qrem = sh_quote(&if rem == "/" { "/".to_string() } else { format!("{rem}/") });
    let qdir = sh_quote(&rem);
    let out = adb_shell(
        &dev.serial,
        &format!("ls -la {qrem} 2>/dev/null; echo __SYMLINK_DIRS__; for p in {qdir}/*; do [ -L \"$p\" ] && [ -d \"$p\" ] && printf '%s\\n' \"${{p##*/}}\"; done 2>/dev/null; true"),
    )?;
    let (ls_part, sym_part) = out.split_once("__SYMLINK_DIRS__").unwrap_or((&out, ""));
    let sym_dirs: HashSet<&str> = sym_part.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    if ls_part.trim().is_empty() {
        let chk = adb_shell(&dev.serial, &format!("ls -d {qrem} >/dev/null"));
        if let Err(e) = chk {
            return Err(e);
        }
    }
    let base = if rel.is_empty() {
        format!("/adb/{}/{}", dev.serial, stor.name)
    } else {
        format!("/adb/{}/{}/{}", dev.serial, stor.name, rel)
    };
    let mut items = Vec::new();
    for line in ls_part.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with("total ") {
            continue;
        }
        let (mode, owner, group, size, time_s, raw_name) = if let Some(c) = ls_re().captures(line) {
            (
                c[1].to_string(),
                c[2].to_string(),
                c[3].to_string(),
                c[4].parse::<u64>().unwrap_or(0),
                c[5].to_string(),
                c[6].to_string(),
            )
        } else if let Some(c) = ls_alt_re().captures(line) {
            (
                c[1].to_string(),
                c[2].to_string(),
                c[3].to_string(),
                c[4].parse::<u64>().unwrap_or(0),
                c[5].to_string(),
                c[6].to_string(),
            )
        } else {
            continue;
        };
        let is_sym = mode.starts_with('l');
        let name = if is_sym {
            raw_name.split_once(" -> ").map(|(n, _)| n).unwrap_or(&raw_name).to_string()
        } else {
            raw_name
        };
        if name.is_empty() || name == "." || name == ".." || name.contains('/') {
            continue;
        }
        let is_dir = mode.starts_with('d') || (is_sym && sym_dirs.contains(name.as_str()));
        let ext = if is_dir {
            String::new()
        } else {
            Path::new(&name)
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| format!(".{}", s.to_ascii_lowercase()))
                .unwrap_or_default()
        };
        let modified = parse_ls_time(&time_s);
        items.push(json!({
            "name": name,
            "path": format!("{base}/{name}"),
            "isDirectory": is_dir,
            "isFile": !is_dir,
            "isSymbolicLink": is_sym,
            "size": if is_dir { 0 } else { size },
            "extension": ext,
            "isHidden": name.starts_with('.'),
            "createdAt": modified,
            "modifiedAt": modified,
            "accessedAt": modified,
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

#[derive(Clone, Debug)]
pub struct AdbStat {
    pub is_dir: bool,
    pub is_file: bool,
    pub size: u64,
}

pub fn stat_adb(raw: &str) -> Result<Option<AdbStat>, String> {
    let Ok((dev_opt, stor_opt, rel)) = resolve_adb(raw) else {
        return Ok(None);
    };
    let Some(dev) = dev_opt else {
        return Ok(Some(AdbStat { is_dir: true, is_file: false, size: 0 }));
    };
    let Some(stor) = stor_opt else {
        return Ok(Some(AdbStat { is_dir: true, is_file: false, size: 0 }));
    };
    if rel.is_empty() {
        return Ok(Some(AdbStat { is_dir: true, is_file: false, size: 0 }));
    }
    let rem = join_remote(&stor.remote, &rel);
    let cmd = format!("stat -L -c '%F|%s' {} 2>/dev/null", sh_quote(&rem));
    let Ok(out) = adb_shell(&dev.serial, &cmd) else {
        return Ok(None);
    };
    let line = out.lines().next().unwrap_or("").trim();
    if line.is_empty() {
        return Ok(None);
    }
    let Some((kind, sz)) = line.split_once('|') else {
        return Ok(None);
    };
    let is_dir = kind.contains("directory");
    let size = if is_dir { 0 } else { sz.trim().parse::<u64>().unwrap_or(0) };
    Ok(Some(AdbStat { is_dir, is_file: !is_dir, size }))
}

pub fn get_cached_adb_file(raw: &str, st: &AdbStat) -> Option<PathBuf> {
    let p = cache_file(raw);
    let meta = fs::metadata(&p).ok()?;
    if meta.is_file() && meta.len() == st.size {
        Some(p)
    } else {
        None
    }
}

pub fn fetch_adb_file<F>(raw: &str, gate: Option<&OpGate>, mut on_progress: F) -> Result<PathBuf, String>
where
    F: FnMut(u64, u64),
{
    let (dev_opt, stor_opt, rel) = resolve_adb(raw)?;
    let (Some(dev), Some(stor)) = (dev_opt, stor_opt) else {
        return Err("Cannot read an ADB storage root as a file".to_string());
    };
    if rel.is_empty() {
        return Err("Cannot read an ADB storage root as a file".to_string());
    }
    let st = stat_adb(raw)?.ok_or_else(|| format!("ENOENT: {raw}"))?;
    if !st.is_file {
        return Err("Item is not a file".to_string());
    }
    if let Some(cached) = get_cached_adb_file(raw, &st) {
        on_progress(st.size, st.size);
        return Ok(cached);
    }
    fs::create_dir_all(adb_cache_dir()).map_err(|e| e.to_string())?;
    let out_path = cache_file(raw);
    let part = out_path.with_extension(format!("{}.part", crate::state::now_ms()));
    let rem = join_remote(&stor.remote, &rel);
    let mut child = Command::new("adb")
        .args(["-s", &dev.serial, "pull", &rem, &part.to_string_lossy()])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("adb pull failed: {e}"))?;

    loop {
        if gate.map(|g| g.cancelled.load(Ordering::SeqCst)).unwrap_or(false) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(&part);
            return Err("Operation cancelled".to_string());
        }
        if let Ok(m) = fs::metadata(&part) {
            on_progress(m.len(), st.size);
        }
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => {
                if !status.success() {
                    let out = child.wait_with_output().map_err(|e| e.to_string())?;
                    let _ = fs::remove_file(&part);
                    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    return Err(if err.is_empty() { "ADB pull failed".to_string() } else { err });
                }
                break;
            }
            None => std::thread::sleep(Duration::from_millis(120)),
        }
    }
    fs::rename(&part, &out_path).map_err(|e| e.to_string())?;
    on_progress(st.size, st.size);
    Ok(out_path)
}

pub fn send_adb_file<F>(local: &Path, dst: &str, gate: Option<&OpGate>, mut on_progress: F) -> Result<(), String>
where
    F: FnMut(u64, u64),
{
    let (dev_opt, stor_opt, rel) = resolve_adb(dst)?;
    let (Some(dev), Some(stor)) = (dev_opt, stor_opt) else {
        return Err("Invalid ADB destination".to_string());
    };
    if rel.is_empty() {
        return Err("Invalid ADB destination".to_string());
    }
    let total = fs::metadata(local).map(|m| m.len()).unwrap_or(0);
    let rem = join_remote(&stor.remote, &rel);
    let mut child = Command::new("adb")
        .args(["-s", &dev.serial, "push", &local.to_string_lossy(), &rem])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("adb push failed: {e}"))?;

    loop {
        if gate.map(|g| g.cancelled.load(Ordering::SeqCst)).unwrap_or(false) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Operation cancelled".to_string());
        }
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => {
                if !status.success() {
                    let out = child.wait_with_output().map_err(|e| e.to_string())?;
                    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    return Err(if err.is_empty() { "ADB push failed".to_string() } else { err });
                }
                break;
            }
            None => std::thread::sleep(Duration::from_millis(120)),
        }
    }
    on_progress(total, total);
    Ok(())
}

pub fn mkdir_adb(parent: &str, name: &str) -> Result<(), String> {
    let (dev_opt, stor_opt, rel) = resolve_adb(parent)?;
    let (Some(dev), Some(stor)) = (dev_opt, stor_opt) else {
        return Err("Cannot create folder at ADB device root".to_string());
    };
    let rem = format!("{}/{}", join_remote(&stor.remote, &rel).trim_end_matches('/'), name);
    adb_shell(&dev.serial, &format!("mkdir -p {}", sh_quote(&rem)))?;
    Ok(())
}

pub fn new_file_adb(parent: &str, name: &str) -> Result<(), String> {
    let (dev_opt, stor_opt, rel) = resolve_adb(parent)?;
    let (Some(dev), Some(stor)) = (dev_opt, stor_opt) else {
        return Err("Cannot create file at ADB device root".to_string());
    };
    let rem = format!("{}/{}", join_remote(&stor.remote, &rel).trim_end_matches('/'), name);
    adb_shell(&dev.serial, &format!("touch {}", sh_quote(&rem)))?;
    Ok(())
}

pub fn rename_adb(raw: &str, new_name: &str) -> Result<(), String> {
    let (dev_opt, stor_opt, rel) = resolve_adb(raw)?;
    let (Some(dev), Some(stor)) = (dev_opt, stor_opt) else {
        return Err("Invalid ADB item".to_string());
    };
    if rel.is_empty() {
        return Err("Cannot rename ADB storage root".to_string());
    }
    let old_rem = join_remote(&stor.remote, &rel);
    let parent_rel = match rel.rsplit_once('/') {
        Some((p, _)) => p,
        None => "",
    };
    let new_rem = format!("{}/{}", join_remote(&stor.remote, parent_rel).trim_end_matches('/'), new_name);
    adb_shell(&dev.serial, &format!("mv {} {}", sh_quote(&old_rem), sh_quote(&new_rem)))?;
    Ok(())
}

pub fn pull_adb_any(raw: &str, local_dir: &Path) -> Result<PathBuf, String> {
    let (dev_opt, stor_opt, rel) = resolve_adb(raw)?;
    let (Some(dev), Some(stor)) = (dev_opt, stor_opt) else {
        return Err("Cannot pull an ADB storage root".to_string());
    };
    if rel.is_empty() {
        return Err("Cannot pull an ADB storage root".to_string());
    }
    fs::create_dir_all(local_dir).map_err(|e| e.to_string())?;
    let rem = join_remote(&stor.remote, &rel);
    let name = Path::new(&rel).file_name().and_then(|n| n.to_str()).unwrap_or("item");
    let dest = local_dir.join(name);
    adb_cmd(&["-s", &dev.serial, "pull", &rem, &dest.to_string_lossy()])?;
    Ok(dest)
}

pub fn trash_adb_device(raw: &str) -> Result<(), String> {
    let (dev_opt, stor_opt, rel) = resolve_adb(raw)?;
    let (Some(dev), Some(stor)) = (dev_opt, stor_opt) else {
        return Err("Cannot trash an ADB storage root".to_string());
    };
    if rel.is_empty() {
        return Err("Cannot trash an ADB storage root".to_string());
    }
    if rel == ".trash-storage" || rel.starts_with(".trash-storage/") {
        return delete_adb(raw);
    }
    if stor.remote == "/" {
        return Err("Device trash is not available under ADB root; delete permanently or switch ADB trash to Host trash in Settings".to_string());
    }
    let old_rem = join_remote(&stor.remote, &rel);
    let base = Path::new(&rel).file_name().and_then(|n| n.to_str()).unwrap_or("item");
    let trash_dir = format!("{}/.trash-storage", stor.remote.trim_end_matches('/'));
    let info_dir = format!("{trash_dir}/.info");
    let expiry = (crate::state::now_ms() / 1000) + 30 * 86400;
    let mut name = if base.starts_with(".trashed-") {
        base.to_string()
    } else {
        format!(".trashed-{expiry}-{base}")
    };
    let check = adb_shell(&dev.serial, &format!("test -e {} && echo EXISTS", sh_quote(&format!("{trash_dir}/{name}")))).unwrap_or_default();
    if check.contains("EXISTS") {
        name = format!(".trashed-{}-{base}", expiry + (crate::state::now_ms() % 1000));
    }
    let dst_rem = format!("{trash_dir}/{name}");
    let info_rem = format!("{info_dir}/{name}.trashinfo");
    let date = crate::state::system_time_iso(std::time::SystemTime::now()).chars().take(19).collect::<String>();
    let device_path = rel.trim_start_matches('/');
    let meta = format!("[Trash Info]\nPath={device_path}\nDeletionDate={date}\n");
    adb_shell(
        &dev.serial,
        &format!(
            "mkdir -p {} {} && mv {} {} && printf '%s' {} > {} && am broadcast -a android.intent.action.MEDIA_SCANNER_SCAN_FILE -d {} >/dev/null 2>&1 || true",
            sh_quote(&trash_dir),
            sh_quote(&info_dir),
            sh_quote(&old_rem),
            sh_quote(&dst_rem),
            sh_quote(&meta),
            sh_quote(&info_rem),
            sh_quote(&format!("file://{dst_rem}")),
        ),
    )?;
    Ok(())
}

pub fn read_adb_trash_info(raw: &str) -> Option<Value> {
    let (dev_opt, stor_opt, rel) = resolve_adb(raw).ok()?;
    let (Some(dev), Some(stor)) = (dev_opt, stor_opt) else {
        return None;
    };
    let rest = rel.strip_prefix(".trash-storage/")?;
    if rest.is_empty() || rest == ".info" || rest.starts_with(".info/") {
        return None;
    }
    let (top, nested) = match rest.split_once('/') {
        Some((t, r)) => (t, r),
        None => (rest, ""),
    };
    let info_rem = format!("{}/.trash-storage/.info/{top}.trashinfo", stor.remote.trim_end_matches('/'));
    let content = adb_shell(&dev.serial, &format!("cat {} 2>/dev/null", sh_quote(&info_rem))).ok()?;
    let mut orig = None;
    let mut del_date = None;
    for line in content.lines() {
        if let Some(v) = line.strip_prefix("Path=") {
            orig = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("DeletionDate=") {
            del_date = Some(v.trim().to_string());
        }
    }
    let base_raw = orig?;
    let base_orig = if base_raw.starts_with("/adb/") {
        base_raw
    } else {
        let trimmed = base_raw
            .strip_prefix(&format!("{}/", stor.remote.trim_end_matches('/')))
            .unwrap_or(base_raw.trim_start_matches('/'));
        format!("/adb/{}/{}/{}", dev.serial, stor.name, trimmed)
    };
    let original_path = if nested.is_empty() {
        base_orig
    } else {
        format!("{}/{}", base_orig.trim_end_matches('/'), nested)
    };
    let original_dir = Path::new(&original_path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    Some(json!({
        "source": "adb",
        "originalPath": original_path,
        "originalDir": original_dir,
        "deletionDate": del_date,
        "trashName": top,
        "trashRoot": format!("/adb/{}/{}/.trash-storage", dev.serial, stor.name),
        "infoPath": info_rem,
    }))
}

pub fn delete_adb(raw: &str) -> Result<(), String> {
    let (dev_opt, stor_opt, rel) = resolve_adb(raw)?;
    let (Some(dev), Some(stor)) = (dev_opt, stor_opt) else {
        return Err("Cannot delete ADB root".to_string());
    };
    if rel.is_empty() {
        return Err("Cannot delete ADB storage root".to_string());
    }
    let rem = join_remote(&stor.remote, &rel);
    adb_shell(&dev.serial, &format!("rm -rf {}", sh_quote(&rem)))?;
    Ok(())
}

pub fn unique_adb_name(dir: &str, name: &str, is_dir: bool) -> Result<String, String> {
    let rows = list_adb_dir(dir)?;
    let existing: HashSet<String> = rows
        .into_iter()
        .filter_map(|v| v.get("name").and_then(|n| n.as_str()).map(String::from))
        .collect();
    if !existing.contains(name) {
        return Ok(name.to_string());
    }
    let (stem, ext) = if !is_dir {
        match name.rsplit_once('.') {
            Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
            _ => (name.to_string(), String::new()),
        }
    } else {
        (name.to_string(), String::new())
    };
    for i in 1..10000 {
        let cand = format!("{stem} ({i}){ext}");
        if !existing.contains(&cand) {
            return Ok(cand);
        }
    }
    Err("Could not find a unique name".to_string())
}

pub fn measure_adb(raw: &str, total_bytes: &mut u64, total_items: &mut u64) -> Result<(), String> {
    let st = stat_adb(raw)?.ok_or_else(|| format!("ENOENT: {raw}"))?;
    *total_items += 1;
    if st.is_file {
        *total_bytes += st.size;
        return Ok(());
    }
    for entry in list_adb_dir(raw)? {
        if let Some(p) = entry.get("path").and_then(|v| v.as_str()) {
            measure_adb(p, total_bytes, total_items)?;
        }
    }
    Ok(())
}

pub fn summarize_adb(raw: &str) -> Value {
    let Ok(Some(st)) = stat_adb(raw) else {
        return json!({ "path": raw, "contents": 0, "isDirectory": false });
    };
    if !st.is_dir {
        return json!({ "path": raw, "contents": 0, "isDirectory": false });
    }
    let mut contents = 0_u64;
    let mut stack = vec![raw.to_string()];
    while let Some(cur) = stack.pop() {
        if let Ok(rows) = list_adb_dir(&cur) {
            contents += rows.len() as u64;
            for r in rows {
                if r.get("isDirectory").and_then(|v| v.as_bool()).unwrap_or(false) {
                    if let Some(p) = r.get("path").and_then(|v| v.as_str()) {
                        stack.push(p.to_string());
                    }
                }
            }
        }
    }
    json!({ "path": raw, "contents": contents, "isDirectory": true })
}
