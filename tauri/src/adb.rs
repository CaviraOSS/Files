use crate::state::{OpGate, fmt_short, sha256_hex};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, OnceLock, atomic::Ordering},
    time::{Duration, Instant},
};

const ROOT: &str = "/sdcard";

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
    let clean = raw.trim_matches('/');
    if clean.is_empty() {
        String::new()
    } else {
        clean.to_string()
    }
}

pub fn parse_adb_path(raw: &str) -> Option<(String, String)> {
    if !is_adb_path(raw) {
        return None;
    }
    let rest = raw.trim_start_matches("/adb").trim_matches('/');
    if rest.is_empty() {
        return Some((String::new(), String::new()));
    }
    let mut parts = rest.splitn(2, '/');
    let serial = parts.next().unwrap_or("").to_string();
    let rel = norm_rel(parts.next().unwrap_or(""));
    Some((serial, rel))
}

fn remote_path(rel: &str) -> String {
    let r = norm_rel(rel);
    if r.is_empty() {
        ROOT.to_string()
    } else {
        format!("{ROOT}/{r}")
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
struct AdbDev {
    serial: String,
    state: String,
    model: String,
    product: String,
    manufacturer: String,
    transport: String,
    total: u64,
    used: u64,
    free: u64,
}

fn dev_cache() -> &'static Mutex<Option<(Instant, Vec<AdbDev>)>> {
    static CACHE: OnceLock<Mutex<Option<(Instant, Vec<AdbDev>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn list_raw() -> Vec<AdbDev> {
    if !cfg!(target_os = "linux") {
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
        let mut transport = String::new();
        for tok in parts {
            if let Some(v) = tok.strip_prefix("model:") {
                model = v.replace('_', " ");
            } else if let Some(v) = tok.strip_prefix("product:") {
                product = v.to_string();
            } else if let Some(v) = tok.strip_prefix("transport_id:") {
                transport = v.to_string();
            }
        }
        let mut manufacturer = String::new();
        let (mut total, mut used, mut free) = (0_u64, 0_u64, 0_u64);
        if state == "device" {
            if let Ok(info) = adb_shell(
                serial,
                "df -k /sdcard 2>/dev/null | tail -n 1; echo __SEP__; getprop ro.product.manufacturer; echo __SEP__; getprop ro.product.model",
            ) {
                let mut segs = info.split("__SEP__");
                if let Some(df) = segs.next() {
                    let cols: Vec<&str> = df.split_whitespace().collect();
                    if cols.len() >= 4 {
                        total = cols[1].parse::<u64>().unwrap_or(0).saturating_mul(1024);
                        used = cols[2].parse::<u64>().unwrap_or(0).saturating_mul(1024);
                        free = cols[3].parse::<u64>().unwrap_or(0).saturating_mul(1024);
                    }
                }
                if let Some(m) = segs.next() {
                    manufacturer = m.trim().to_string();
                }
                if let Some(m) = segs.next() {
                    let trimmed = m.trim();
                    if !trimmed.is_empty() {
                        model = trimmed.to_string();
                    }
                }
            }
        }
        devs.push(AdbDev {
            serial: serial.to_string(),
            state: state.to_string(),
            model,
            product,
            manufacturer,
            transport,
            total,
            used,
            free,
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
            let pct = if d.total > 0 {
                Some(format!("{}%", ((d.used as f64 / d.total as f64) * 100.0).round() as u64))
            } else {
                None
            };
            let storages = if ready {
                vec![json!({
                    "name": "Internal storage",
                    "path": format!("/adb/{}", d.serial),
                    "sizeBytes": d.total,
                    "usedBytes": d.used,
                    "freeBytes": d.free,
                    "size": fmt_short(Some(d.total)),
                    "used": fmt_short(Some(d.used)),
                    "free": fmt_short(Some(d.free)),
                    "usePercent": pct,
                })]
            } else {
                Vec::new()
            };
            json!({
                "id": format!("adb:{}", d.serial),
                "serial": d.serial,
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
                "sizeBytes": d.total,
                "usedBytes": d.used,
                "freeBytes": d.free,
                "size": fmt_short(Some(d.total)),
                "used": fmt_short(Some(d.used)),
                "free": fmt_short(Some(d.free)),
                "storages": storages,
            })
        })
        .collect()
}

fn ensure_ready(serial: &str) -> Result<(), String> {
    let devs = list_cached(false);
    if let Some(d) = devs.into_iter().find(|x| x.serial == serial) {
        if d.state == "device" {
            return Ok(());
        }
        if d.state == "unauthorized" {
            return Err("ADB device is unauthorized — unlock your device and allow USB debugging".to_string());
        }
        return Err(format!("ADB device is {} ({})", d.state, d.serial));
    }
    Ok(())
}

fn ls_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([ldrwxstSTcbps-]{10})\+?\s+\d+\s+\S+\s+\S+\s+(\d+)\s+(\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2}(?::\d{2})?(?:\.\d+)?(?:\s+[+-]\d{4})?)\s+(.+)$").unwrap()
    })
}

fn ls_alt_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([ldrwxstSTcbps-]{10})\+?\s+\d+\s+\S+\s+\S+\s+(\d+)\s+([A-Za-z]{3}\s+\d+\s+[\d:]+)\s+(.+)$").unwrap()
    })
}

fn parse_ls_time(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y-%m-%d %H:%M") {
        return Some(chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(dt, chrono::Utc)
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    }
    let clean = trimmed.split('.').next().unwrap_or(trimmed);
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(clean, "%Y-%m-%d %H:%M:%S") {
        return Some(chrono::DateTime::<chrono::Utc>::from_naive_utc_and_offset(dt, chrono::Utc)
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    }
    None
}

pub fn list_adb_dir(raw: &str) -> Result<Vec<Value>, String> {
    let (serial, rel) = parse_adb_path(raw).ok_or_else(|| "Invalid ADB path".to_string())?;
    if serial.is_empty() {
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
    }
    ensure_ready(&serial)?;
    let rem = remote_path(&rel);
    let out = adb_shell(&serial, &format!("ls -la {}", sh_quote(&rem)))?;
    let base = if rel.is_empty() {
        format!("/adb/{serial}")
    } else {
        format!("/adb/{serial}/{rel}")
    };
    let mut items = Vec::new();
    for line in out.lines() {
        let line = line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with("total ") {
            continue;
        }
        let (mode, size, time_s, raw_name) = if let Some(c) = ls_re().captures(line) {
            (
                c[1].to_string(),
                c[2].parse::<u64>().unwrap_or(0),
                c[3].to_string(),
                c[4].to_string(),
            )
        } else if let Some(c) = ls_alt_re().captures(line) {
            (
                c[1].to_string(),
                c[2].parse::<u64>().unwrap_or(0),
                c[3].to_string(),
                c[4].to_string(),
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
        if name.is_empty() || name == "." || name == ".." {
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
    let (serial, rel) = parse_adb_path(raw).ok_or_else(|| "Invalid ADB path".to_string())?;
    if serial.is_empty() || rel.is_empty() {
        return Ok(Some(AdbStat { is_dir: true, is_file: false, size: 0 }));
    }
    ensure_ready(&serial)?;
    let rem = remote_path(&rel);
    let cmd = format!("stat -c '%F|%s' {} 2>/dev/null", sh_quote(&rem));
    let Ok(out) = adb_shell(&serial, &cmd) else {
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
    let (serial, rel) = parse_adb_path(raw).ok_or_else(|| "Invalid ADB path".to_string())?;
    if serial.is_empty() || rel.is_empty() {
        return Err("Cannot read an ADB root as a file".to_string());
    }
    ensure_ready(&serial)?;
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
    let rem = remote_path(&rel);
    let mut child = Command::new("adb")
        .args(["-s", &serial, "pull", &rem, &part.to_string_lossy()])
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
    let (serial, rel) = parse_adb_path(dst).ok_or_else(|| "Invalid ADB destination".to_string())?;
    if serial.is_empty() || rel.is_empty() {
        return Err("Invalid ADB destination".to_string());
    }
    ensure_ready(&serial)?;
    let total = fs::metadata(local).map(|m| m.len()).unwrap_or(0);
    let rem = remote_path(&rel);
    let mut child = Command::new("adb")
        .args(["-s", &serial, "push", &local.to_string_lossy(), &rem])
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
    let (serial, rel) = parse_adb_path(parent).ok_or_else(|| "Invalid ADB folder".to_string())?;
    if serial.is_empty() {
        return Err("Invalid ADB folder".to_string());
    }
    ensure_ready(&serial)?;
    let rem = format!("{}/{}", remote_path(&rel), name);
    adb_shell(&serial, &format!("mkdir -p {}", sh_quote(&rem)))?;
    Ok(())
}

pub fn new_file_adb(parent: &str, name: &str) -> Result<(), String> {
    let (serial, rel) = parse_adb_path(parent).ok_or_else(|| "Invalid ADB folder".to_string())?;
    if serial.is_empty() {
        return Err("Invalid ADB folder".to_string());
    }
    ensure_ready(&serial)?;
    let rem = format!("{}/{}", remote_path(&rel), name);
    adb_shell(&serial, &format!("touch {}", sh_quote(&rem)))?;
    Ok(())
}

pub fn rename_adb(raw: &str, new_name: &str) -> Result<(), String> {
    let (serial, rel) = parse_adb_path(raw).ok_or_else(|| "Invalid ADB item".to_string())?;
    if serial.is_empty() || rel.is_empty() {
        return Err("Invalid ADB item".to_string());
    }
    ensure_ready(&serial)?;
    let old_rem = remote_path(&rel);
    let parent_rel = match rel.rsplit_once('/') {
        Some((p, _)) => p,
        None => "",
    };
    let new_rem = format!("{}/{}", remote_path(parent_rel), new_name);
    adb_shell(&serial, &format!("mv {} {}", sh_quote(&old_rem), sh_quote(&new_rem)))?;
    Ok(())
}

pub fn delete_adb(raw: &str) -> Result<(), String> {
    let (serial, rel) = parse_adb_path(raw).ok_or_else(|| "Invalid ADB item".to_string())?;
    if serial.is_empty() || rel.is_empty() {
        return Err("Cannot delete ADB root".to_string());
    }
    ensure_ready(&serial)?;
    let rem = remote_path(&rel);
    adb_shell(&serial, &format!("rm -rf {}", sh_quote(&rem)))?;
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
