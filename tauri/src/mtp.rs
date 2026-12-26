use crate::state::{OpGate, fmt_short, sha256_hex};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::Ordering,
};

const KMTP_DEST: &str = "org.kde.kmtpd5";
const KMTP_ROOT: &str = "/modules/kmtpd";
const KMTP_DAEMON_IFACE: &str = "org.kde.kmtp.Daemon";
const KMTP_DEVICE_IFACE: &str = "org.kde.kmtp.Device";
const KMTP_STORAGE_IFACE: &str = "org.kde.kmtp.Storage";

const PY_DOWNLOAD: &str = r#"
import json, os, sys
from gi.repository import Gio, GLib
storage_path, rel_path, out_path, total = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
loop = GLib.MainLoop()
state = {"err": None}
def emit(sent):
    print(json.dumps({"sent": sent, "total": total}), flush=True)
def on_prog(_c, _s, _p, _i, _sig, params):
    sp, sent, tot = params.unpack()
    if sp == rel_path:
        print(json.dumps({"sent": sent, "total": tot or total}), flush=True)
sub = bus.signal_subscribe("org.kde.kmtpd5", "org.kde.kmtp.Storage", "dataReady", storage_path, None, Gio.DBusSignalFlags.NONE, on_prog)
part_path = out_path + ".part"
fd = os.open(part_path, os.O_CREAT | os.O_WRONLY | os.O_TRUNC, 0o600)
try:
    fd_list = Gio.UnixFDList.new_from_array([fd])
    def on_done(_b, res):
        try:
            bus.call_with_unix_fd_list_finish(res)
        except Exception as e:
            state["err"] = str(e)
        finally:
            loop.quit()
    bus.call_with_unix_fd_list("org.kde.kmtpd5", storage_path, "org.kde.kmtp.Storage", "getFileToFileDescriptor", GLib.Variant("(hs)", (0, rel_path)), None, Gio.DBusCallFlags.NONE, -1, fd_list, None, on_done)
    loop.run()
finally:
    bus.signal_unsubscribe(sub)
    os.close(fd)
if state["err"]:
    try: os.unlink(part_path)
    except OSError: pass
    raise SystemExit(state["err"])
os.replace(part_path, out_path)
emit(total or os.path.getsize(out_path))
"#;

const PY_UPLOAD: &str = r#"
import json, os, sys
from gi.repository import Gio, GLib
storage_path, src_path, rel_path, total = sys.argv[1], sys.argv[2], sys.argv[3], int(sys.argv[4])
bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
loop = GLib.MainLoop()
state = {"err": None, "rc": 0}
def on_prog(_c, _s, _p, _i, _sig, params):
    sp, sent, tot = params.unpack()
    if sp == rel_path:
        print(json.dumps({"sent": sent, "total": tot or total}), flush=True)
sub = bus.signal_subscribe("org.kde.kmtpd5", "org.kde.kmtp.Storage", "dataReady", storage_path, None, Gio.DBusSignalFlags.NONE, on_prog)
fd = os.open(src_path, os.O_RDONLY)
try:
    fd_list = Gio.UnixFDList.new_from_array([fd])
    def on_done(_b, res):
        try:
            out, _ = bus.call_with_unix_fd_list_finish(res)
            state["rc"] = out.unpack()[0]
        except Exception as e:
            state["err"] = str(e)
        finally:
            loop.quit()
    bus.call_with_unix_fd_list("org.kde.kmtpd5", storage_path, "org.kde.kmtp.Storage", "sendFileFromFileDescriptor", GLib.Variant("(hs)", (0, rel_path)), GLib.VariantType("(i)"), Gio.DBusCallFlags.NONE, -1, fd_list, None, on_done)
    loop.run()
finally:
    bus.signal_unsubscribe(sub)
    os.close(fd)
if state["err"]:
    raise SystemExit(state["err"])
if state["rc"] != 0:
    raise SystemExit(f"MTP upload failed (code {state['rc']})")
print(json.dumps({"sent": total, "total": total}), flush=True)
"#;

pub fn is_mtp_path(val: &str) -> bool {
    val == "/mtp" || val.starts_with("/mtp/")
}

pub fn mtp_cache_dir() -> PathBuf {
    std::env::temp_dir().join("files-mtp_cache")
}

fn cache_file_for(path: &str) -> PathBuf {
    mtp_cache_dir().join(sha256_hex(path))
}

fn bus_call(obj: &str, iface: &str, method: &str, args: &[&str]) -> Result<Value, String> {
    let mut cmd = Command::new("busctl");
    cmd.args(["--user", "--json=short", "call", KMTP_DEST, obj, iface, method]);
    cmd.args(args);
    let out = cmd.output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let val: Value = serde_json::from_str(if text.trim().is_empty() { "{}" } else { &text })
        .unwrap_or(Value::Null);
    Ok(val.get("data").cloned().unwrap_or(Value::Null))
}

fn bus_prop(obj: &str, iface: &str, prop: &str) -> Result<Value, String> {
    let out = Command::new("busctl")
        .args(["--user", "--json=short", "get-property", KMTP_DEST, obj, iface, prop])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let val: Value = serde_json::from_str(if text.trim().is_empty() { "{}" } else { &text })
        .unwrap_or(Value::Null);
    Ok(val.get("data").cloned().unwrap_or(Value::Null))
}

#[derive(Clone, Debug)]
struct KmtpStorage {
    path: String,
    name: String,
    max: u64,
    free: u64,
}

#[derive(Clone, Debug)]
struct KmtpDevice {
    id: String,
    obj: String,
    friendly: String,
    model: String,
    manufacturer: String,
    storages: Vec<KmtpStorage>,
}

fn list_kmtp() -> Vec<KmtpDevice> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let Ok(data) = bus_call(KMTP_ROOT, KMTP_DAEMON_IFACE, "listDevices", &[]) else {
        return Vec::new();
    };
    let Some(arr) = data.get(0).and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut devices = Vec::new();
    for item in arr {
        let Some(obj) = item.as_str() else { continue };
        let id = obj.rsplit('/').next().unwrap_or(obj).to_string();
        let friendly = bus_prop(obj, KMTP_DEVICE_IFACE, "friendlyName")
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_else(|| id.clone());
        let model = bus_prop(obj, KMTP_DEVICE_IFACE, "model")
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        let manufacturer = bus_prop(obj, KMTP_DEVICE_IFACE, "manufacturer")
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default();
        let mut storages = Vec::new();
        if let Ok(sdata) = bus_call(obj, KMTP_DEVICE_IFACE, "listStorages", &[]) {
            if let Some(sarr) = sdata.get(0).and_then(|v| v.as_array()) {
                for sitem in sarr {
                    let Some(sp) = sitem.as_str() else { continue };
                    let sname = bus_prop(sp, KMTP_STORAGE_IFACE, "description")
                        .ok()
                        .and_then(|v| v.as_str().map(String::from))
                        .unwrap_or_else(|| "Storage".to_string());
                    let max = bus_prop(sp, KMTP_STORAGE_IFACE, "maxCapacity")
                        .ok()
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    let free = bus_prop(sp, KMTP_STORAGE_IFACE, "freeSpaceInBytes")
                        .ok()
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0);
                    storages.push(KmtpStorage {
                        path: sp.to_string(),
                        name: sname,
                        max,
                        free,
                    });
                }
            }
        }
        devices.push(KmtpDevice {
            id,
            obj: obj.to_string(),
            friendly,
            model,
            manufacturer,
            storages,
        });
    }
    devices
}

pub fn list_mtp_devices() -> Vec<Value> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    list_kmtp()
        .into_iter()
        .map(|d| {
            let total: u64 = d.storages.iter().map(|s| s.max).sum();
            let free: u64 = d.storages.iter().map(|s| s.free).sum();
            let used = total.saturating_sub(free);
            let storages: Vec<Value> = d
                .storages
                .iter()
                .map(|s| {
                    let sused = s.max.saturating_sub(s.free);
                    json!({
                        "name": s.name,
                        "path": format!("/mtp/{}/{}", d.id, s.name),
                        "sizeBytes": s.max,
                        "freeBytes": s.free,
                        "usedBytes": sused,
                        "size": fmt_short(Some(s.max)),
                        "used": fmt_short(Some(sused)),
                        "free": fmt_short(Some(s.free)),
                    })
                })
                .collect();
            let display = if !d.friendly.trim().is_empty() {
                d.friendly.clone()
            } else if !d.model.trim().is_empty() {
                d.model.clone()
            } else {
                d.id.clone()
            };
            json!({
                "id": d.id,
                "uri": format!("kmtp://{}", d.id),
                "display": display,
                "name": display,
                "model": d.model,
                "manufacturer": d.manufacturer,
                "backend": "KMTPD5",
                "isMounted": true,
                "path": format!("/mtp/{}", d.id),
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

pub fn mount_mtp(uri: &str) -> Result<Value, String> {
    if uri.starts_with("kmtp://") {
        return Ok(json!({ "mtp": list_mtp_devices() }));
    }
    let out = Command::new("gio")
        .args(["mount", uri])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(json!({ "mtp": list_mtp_devices() }))
}

pub fn unmount_mtp(target: &str) -> Result<Value, String> {
    if target.starts_with("kmtp://") || is_mtp_path(target) {
        return Ok(json!({ "mtp": list_mtp_devices() }));
    }
    let out = Command::new("gio")
        .args(["mount", "-u", target])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(json!({ "mtp": list_mtp_devices() }))
}

fn resolve_mtp(raw: &str) -> Result<(KmtpDevice, Option<KmtpStorage>, String), String> {
    let trimmed = raw.trim_start_matches("/mtp").trim_matches('/');
    let mut parts = trimmed.splitn(3, '/');
    let dev_id = parts.next().unwrap_or("");
    let stor_name = parts.next().unwrap_or("");
    let rel = parts.next().unwrap_or("").trim_matches('/').to_string();
    let devs = list_kmtp();
    let dev = devs
        .into_iter()
        .find(|d| d.id == dev_id)
        .ok_or_else(|| format!("ENOENT: MTP device not found: {dev_id}"))?;
    if stor_name.is_empty() {
        return Ok((dev, None, String::new()));
    }
    let stor = dev
        .storages
        .iter()
        .find(|s| s.name == stor_name)
        .cloned()
        .ok_or_else(|| format!("ENOENT: MTP storage not found: {stor_name}"))?;
    Ok((dev, Some(stor), rel))
}

fn list_kmtp_files(storage: &str, rel: &str) -> Result<Vec<(String, bool, u64, u64)>, String> {
    let arg = if rel.is_empty() { "" } else { rel };
    let data = bus_call(storage, KMTP_STORAGE_IFACE, "getFilesAndFolders", &["s", arg])?;
    let Some(arr) = data.get(0).and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for item in arr {
        let Some(row) = item.as_array() else { continue };
        let name = row.get(5).and_then(|v| v.as_str()).unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let size = row.get(2).and_then(|v| v.as_u64()).unwrap_or(0);
        let mtime = row.get(3).and_then(|v| v.as_u64()).unwrap_or(0);
        let ftype = row.get(4).and_then(|v| v.as_str()).unwrap_or("");
        let is_dir = ftype == "inode/directory";
        out.push((name, is_dir, size, mtime));
    }
    Ok(out)
}

pub fn list_mtp_dir(raw: &str) -> Result<Vec<Value>, String> {
    let trimmed = raw.trim_start_matches("/mtp").trim_matches('/');
    if trimmed.is_empty() {
        return Ok(list_mtp_devices()
            .into_iter()
            .map(|d| {
                let id = d["id"].as_str().unwrap_or("");
                let name = d["display"].as_str().unwrap_or(id);
                json!({
                    "name": name,
                    "path": format!("/mtp/{id}"),
                    "isDirectory": true, "isFile": false, "isSymbolicLink": false,
                    "size": 0, "extension": "", "isHidden": false,
                    "createdAt": null, "modifiedAt": null, "accessedAt": null,
                    "permissions": null, "uid": null, "gid": null, "inode": null
                })
            })
            .collect());
    }
    let (dev, stor_opt, rel) = resolve_mtp(raw)?;
    let Some(stor) = stor_opt else {
        return Ok(dev
            .storages
            .iter()
            .map(|s| {
                json!({
                    "name": s.name,
                    "path": format!("/mtp/{}/{}", dev.id, s.name),
                    "isDirectory": true, "isFile": false, "isSymbolicLink": false,
                    "size": 0, "extension": "", "isHidden": false,
                    "createdAt": null, "modifiedAt": null, "accessedAt": null,
                    "permissions": null, "uid": null, "gid": null, "inode": null
                })
            })
            .collect());
    };
    let rows = list_kmtp_files(&stor.path, &rel)?;
    Ok(rows
        .into_iter()
        .map(|(name, is_dir, size, mtime)| {
            let full = if rel.is_empty() {
                format!("/mtp/{}/{}/{}", dev.id, stor.name, name)
            } else {
                format!("/mtp/{}/{}/{}/{}", dev.id, stor.name, rel, name)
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
            let modified = if mtime > 0 {
                chrono::DateTime::from_timestamp(mtime as i64, 0)
                    .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
            } else {
                None
            };
            json!({
                "name": name,
                "path": full,
                "isDirectory": is_dir,
                "isFile": !is_dir,
                "isSymbolicLink": false,
                "size": if is_dir { 0 } else { size },
                "extension": ext,
                "isHidden": name.starts_with('.'),
                "createdAt": modified,
                "modifiedAt": modified,
                "accessedAt": modified,
                "permissions": null,
                "uid": null,
                "gid": null,
                "inode": null,
            })
        })
        .collect())
}

#[derive(Clone, Debug)]
pub struct MtpStat {
    pub is_dir: bool,
    pub is_file: bool,
    pub size: u64,
}

pub fn stat_mtp(raw: &str) -> Result<Option<MtpStat>, String> {
    let trimmed = raw.trim_start_matches("/mtp").trim_matches('/');
    if trimmed.is_empty() {
        return Ok(Some(MtpStat { is_dir: true, is_file: false, size: 0 }));
    }
    let Ok((_, stor_opt, rel)) = resolve_mtp(raw) else {
        return Ok(None);
    };
    let Some(stor) = stor_opt else {
        return Ok(Some(MtpStat { is_dir: true, is_file: false, size: 0 }));
    };
    if rel.is_empty() {
        return Ok(Some(MtpStat { is_dir: true, is_file: false, size: 0 }));
    }
    let (parent, name) = match rel.rsplit_once('/') {
        Some((p, n)) => (p, n),
        None => ("", rel.as_str()),
    };
    let rows = list_kmtp_files(&stor.path, parent)?;
    Ok(rows
        .into_iter()
        .find(|(n, _, _, _)| n == name)
        .map(|(_, is_dir, size, _)| MtpStat {
            is_dir,
            is_file: !is_dir,
            size,
        }))
}

pub fn get_cached_mtp_file(raw: &str, st: &MtpStat) -> Option<PathBuf> {
    let p = cache_file_for(raw);
    let meta = fs::metadata(&p).ok()?;
    if meta.is_file() && meta.len() == st.size {
        Some(p)
    } else {
        None
    }
}

pub fn fetch_mtp_file<F>(raw: &str, gate: Option<&OpGate>, mut on_progress: F) -> Result<PathBuf, String>
where
    F: FnMut(u64, u64),
{
    let (_, stor_opt, rel) = resolve_mtp(raw)?;
    let stor = stor_opt.ok_or_else(|| "Cannot read an MTP device root as a file".to_string())?;
    let st = stat_mtp(raw)?.ok_or_else(|| format!("ENOENT: {raw}"))?;
    if !st.is_file {
        return Err("Item is not a file".to_string());
    }
    let out_path = cache_file_for(raw);
    if let Some(cached) = get_cached_mtp_file(raw, &st) {
        on_progress(st.size, st.size);
        return Ok(cached);
    }
    fs::create_dir_all(mtp_cache_dir()).map_err(|e| e.to_string())?;
    run_py_transfer(
        PY_DOWNLOAD,
        &[&stor.path, &rel, &out_path.to_string_lossy(), &st.size.to_string()],
        gate,
        &mut on_progress,
    )?;
    Ok(out_path)
}

pub fn send_mtp_file<F>(local: &Path, dst: &str, gate: Option<&OpGate>, mut on_progress: F) -> Result<(), String>
where
    F: FnMut(u64, u64),
{
    let (_, stor_opt, rel) = resolve_mtp(dst)?;
    let stor = stor_opt.ok_or_else(|| "Invalid MTP destination".to_string())?;
    let total = fs::metadata(local).map_err(|e| e.to_string())?.len();
    run_py_transfer(
        PY_UPLOAD,
        &[&stor.path, &local.to_string_lossy(), &rel, &total.to_string()],
        gate,
        &mut on_progress,
    )
}

fn run_py_transfer<F>(script: &str, args: &[&str], gate: Option<&OpGate>, on_progress: &mut F) -> Result<(), String>
where
    F: FnMut(u64, u64),
{
    let mut child = Command::new("python3")
        .arg("-c")
        .arg(script)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("python3 transfer failed: {e}"))?;

    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines().flatten() {
            if gate.map(|g| g.cancelled.load(Ordering::SeqCst)).unwrap_or(false) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Operation cancelled".to_string());
            }
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                let sent = v.get("sent").and_then(|x| x.as_u64()).unwrap_or(0);
                let tot = v.get("total").and_then(|x| x.as_u64()).unwrap_or(0);
                on_progress(sent, tot);
            }
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() { "MTP transfer failed".to_string() } else { err });
    }
    Ok(())
}

pub fn mkdir_mtp(parent: &str, name: &str) -> Result<(), String> {
    let (_, stor_opt, rel) = resolve_mtp(parent)?;
    let stor = stor_opt.ok_or_else(|| "Invalid MTP folder".to_string())?;
    let target = if rel.is_empty() { name.to_string() } else { format!("{rel}/{name}") };
    bus_call(&stor.path, KMTP_STORAGE_IFACE, "createFolder", &["s", &target])?;
    Ok(())
}

pub fn new_file_mtp(parent: &str, name: &str) -> Result<(), String> {
    let tmp = std::env::temp_dir().join(format!("files-mtp-empty-{}", crate::state::now_ms()));
    fs::write(&tmp, []).map_err(|e| e.to_string())?;
    let dst = format!("{}/{}", parent.trim_end_matches('/'), name);
    let res = send_mtp_file(&tmp, &dst, None, |_, _| {});
    let _ = fs::remove_file(&tmp);
    res
}

pub fn rename_mtp(raw: &str, new_name: &str) -> Result<(), String> {
    let (_, stor_opt, rel) = resolve_mtp(raw)?;
    let stor = stor_opt.ok_or_else(|| "Invalid MTP item".to_string())?;
    bus_call(&stor.path, KMTP_STORAGE_IFACE, "setFileName", &["ss", &rel, new_name])?;
    Ok(())
}

pub fn delete_mtp(raw: &str) -> Result<(), String> {
    let (_, stor_opt, rel) = resolve_mtp(raw)?;
    let stor = stor_opt.ok_or_else(|| "Invalid MTP item".to_string())?;
    bus_call(&stor.path, KMTP_STORAGE_IFACE, "deleteObject", &["s", &rel])?;
    Ok(())
}

pub fn unique_mtp_name(dir: &str, name: &str, is_dir: bool) -> Result<String, String> {
    let rows = list_mtp_dir(dir)?;
    let existing: std::collections::HashSet<String> = rows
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

pub fn measure_mtp(raw: &str, total_bytes: &mut u64, total_items: &mut u64) -> Result<(), String> {
    let st = stat_mtp(raw)?.ok_or_else(|| format!("ENOENT: {raw}"))?;
    *total_items += 1;
    if st.is_file {
        *total_bytes += st.size;
        return Ok(());
    }
    for entry in list_mtp_dir(raw)? {
        if let Some(p) = entry.get("path").and_then(|v| v.as_str()) {
            measure_mtp(p, total_bytes, total_items)?;
        }
    }
    Ok(())
}

pub fn summarize_mtp(raw: &str) -> Value {
    let Ok(Some(st)) = stat_mtp(raw) else {
        return json!({ "path": raw, "contents": 0, "isDirectory": false });
    };
    if !st.is_dir {
        return json!({ "path": raw, "contents": 0, "isDirectory": false });
    }
    let mut contents = 0_u64;
    let mut stack = vec![raw.to_string()];
    while let Some(cur) = stack.pop() {
        if let Ok(rows) = list_mtp_dir(&cur) {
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
