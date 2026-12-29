use crate::state::{OpGate, fmt_short, run_cmd_timeout, sha256_hex};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, OnceLock, atomic::Ordering},
    time::{Duration, Instant},
};

const KMTP_DEST: &str = "org.kde.kmtpd5";
const KMTP_ROOT: &str = "/modules/kmtpd";
const KMTP_DAEMON_IFACE: &str = "org.kde.kmtp.Daemon";
const KMTP_DEVICE_IFACE: &str = "org.kde.kmtp.Device";
const KMTP_STORAGE_IFACE: &str = "org.kde.kmtp.Storage";

const PY_DOWNLOAD: &str = r#"
import json, os, sys
from gi.repository import Gio, GLib
storage_path, rel_path, out_path = sys.argv[1], sys.argv[2], sys.argv[3]
bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
loop = GLib.MainLoop()
state = {"rc": None, "err": None}

def on_progress(_conn, _sender, _path, _iface, _sig, params):
    sent, total = params.unpack()
    print(json.dumps({"sent": sent, "total": total}), flush=True)

sub = bus.signal_subscribe(
    "org.kde.kmtpd5", "org.kde.kmtp.Storage", "copyProgress", storage_path,
    None, Gio.DBusSignalFlags.NONE, on_progress
)
part_path = out_path + ".part"
fd = os.open(part_path, os.O_CREAT | os.O_WRONLY | os.O_TRUNC, 0o600)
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
    bus.call_with_unix_fd_list(
        "org.kde.kmtpd5", storage_path, "org.kde.kmtp.Storage",
        "getFileToFileDescriptor", GLib.Variant("(hs)", (0, rel_path)),
        GLib.VariantType("(i)"), Gio.DBusCallFlags.NONE, 2147483647, fd_list, None, on_done
    )
    loop.run()
finally:
    bus.signal_unsubscribe(sub)
    os.close(fd)
if state["err"]:
    try: os.unlink(part_path)
    except OSError: pass
    raise SystemExit(state["err"])
if state["rc"] != 0:
    try: os.unlink(part_path)
    except OSError: pass
    raise SystemExit(f"MTP transfer failed (code {state['rc']})")
os.replace(part_path, out_path)
print(json.dumps({"sent": os.path.getsize(out_path), "total": os.path.getsize(out_path)}), flush=True)
"#;

const PY_UPLOAD: &str = r#"
import json, os, sys
from gi.repository import Gio, GLib
storage_path, src_path, rel_path = sys.argv[1], sys.argv[2], sys.argv[3]
bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
loop = GLib.MainLoop()
state = {"rc": None, "err": None}

def on_progress(_conn, _sender, _path, _iface, _sig, params):
    sent, total = params.unpack()
    print(json.dumps({"sent": sent, "total": total}), flush=True)

sub = bus.signal_subscribe(
    "org.kde.kmtpd5", "org.kde.kmtp.Storage", "copyProgress", storage_path,
    None, Gio.DBusSignalFlags.NONE, on_progress
)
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
    bus.call_with_unix_fd_list(
        "org.kde.kmtpd5", storage_path, "org.kde.kmtp.Storage",
        "sendFileFromFileDescriptor", GLib.Variant("(hs)", (0, rel_path)),
        GLib.VariantType("(i)"), Gio.DBusCallFlags.NONE, 2147483647, fd_list, None, on_done
    )
    loop.run()
finally:
    bus.signal_unsubscribe(sub)
    os.close(fd)
if state["err"]:
    raise SystemExit(state["err"])
if state["rc"] != 0:
    raise SystemExit(f"MTP upload failed (code {state['rc']})")
total = os.path.getsize(src_path)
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

fn is_timeout_err(msg: &str) -> bool {
    let low = msg.to_ascii_lowercase();
    low.contains("timed out") || low.contains("timeout")
}

fn bus_call_timeout(obj: &str, iface: &str, method: &str, args: &[&str], timeout_secs: u64) -> Result<Value, String> {
    let t_arg = format!("--timeout={timeout_secs}");
    let mut cmd = Command::new("busctl");
    cmd.args(["--user", &t_arg, "--json=short", "call", KMTP_DEST, obj, iface, method]);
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

fn bus_call(obj: &str, iface: &str, method: &str, args: &[&str]) -> Result<Value, String> {
    bus_call_timeout(obj, iface, method, args, 15)
}

fn bus_prop(obj: &str, iface: &str, prop: &str) -> Result<Value, String> {
    let out = Command::new("busctl")
        .args(["--user", "--timeout=4", "--json=short", "get-property", KMTP_DEST, obj, iface, prop])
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
    udi: String,
    usb_path: String,
    storages: Vec<KmtpStorage>,
}

fn kmtp_cache() -> &'static Mutex<Option<(Instant, Vec<KmtpDevice>)>> {
    static CACHE: OnceLock<Mutex<Option<(Instant, Vec<KmtpDevice>)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn invalidate_kmtp_cache() {
    if let Ok(mut guard) = kmtp_cache().lock() {
        *guard = None;
    }
}

fn list_kmtp_fresh() -> Vec<KmtpDevice> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let Ok(data) = bus_call_timeout(KMTP_ROOT, KMTP_DAEMON_IFACE, "listDevices", &[], 8) else {
        return Vec::new();
    };
    let Some(arr) = data.get(0).and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut devices = Vec::new();
    for item in arr {
        let Some(obj) = item.as_str() else { continue };
        let id = obj.rsplit('/').next().unwrap_or(obj).to_string();
        let friendly_res = bus_prop(obj, KMTP_DEVICE_IFACE, "friendlyName");
        let timed_out = matches!(&friendly_res, Err(e) if is_timeout_err(e));
        let friendly = friendly_res
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_else(|| id.clone());
        let (model, manufacturer, udi) = if timed_out {
            (String::new(), String::new(), String::new())
        } else {
            let model = bus_prop(obj, KMTP_DEVICE_IFACE, "model")
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_default();
            let manufacturer = bus_prop(obj, KMTP_DEVICE_IFACE, "manufacturer")
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_default();
            let udi = bus_prop(obj, KMTP_DEVICE_IFACE, "udi")
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_default();
            (model, manufacturer, udi)
        };
        let usb_path = udi.rsplit('/').next().unwrap_or("").to_string();
        let mut storages = Vec::new();
        if !timed_out {
            if let Ok(sdata) = bus_call_timeout(obj, KMTP_DEVICE_IFACE, "listStorages", &[], 8) {
                if let Some(sarr) = sdata.get(0).and_then(|v| v.as_array()) {
                    for sitem in sarr {
                        let Some(sp) = sitem.as_str() else { continue };
                        let sname_res = bus_prop(sp, KMTP_STORAGE_IFACE, "description");
                        let s_timed_out = matches!(&sname_res, Err(e) if is_timeout_err(e));
                        let sname = sname_res
                            .ok()
                            .and_then(|v| v.as_str().map(|s| s.trim().to_string()))
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| sp.rsplit('/').next().unwrap_or("Storage").to_string());
                        let (max, free) = if s_timed_out {
                            (0, 0)
                        } else {
                            let max = bus_prop(sp, KMTP_STORAGE_IFACE, "maxCapacity")
                                .ok()
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0);
                            let free = bus_prop(sp, KMTP_STORAGE_IFACE, "freeSpaceInBytes")
                                .ok()
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0);
                            (max, free)
                        };
                        storages.push(KmtpStorage {
                            path: sp.to_string(),
                            name: sname,
                            max,
                            free,
                        });
                        if s_timed_out {
                            break;
                        }
                    }
                }
            }
        }
        devices.push(KmtpDevice {
            id,
            obj: obj.to_string(),
            friendly,
            model,
            manufacturer,
            udi,
            usb_path,
            storages,
        });
    }
    devices
}

fn list_kmtp() -> Vec<KmtpDevice> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    if let Ok(guard) = kmtp_cache().lock() {
        if let Some((at, ref devs)) = *guard {
            if at.elapsed() < Duration::from_secs(4) {
                return devs.clone();
            }
        }
    }
    let devs = list_kmtp_fresh();
    if let Ok(mut guard) = kmtp_cache().lock() {
        *guard = Some((Instant::now(), devs.clone()));
    }
    devs
}

pub fn list_mtp_devices() -> Vec<Value> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let devs = list_kmtp();
    devs.into_iter()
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
                "uri": format!("kmtp://{}", d.obj),
                "display": display,
                "name": display,
                "model": d.model,
                "manufacturer": d.manufacturer,
                "usbPath": d.usb_path,
                "backend": "kmtpd",
                "isMounted": true,
                "canMount": false,
                "canUnmount": false,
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
    invalidate_kmtp_cache();
    if uri.starts_with("kmtp://") {
        return Ok(json!({ "mtp": list_mtp_devices() }));
    }
    let mut cmd = Command::new("gio");
    cmd.args(["mount", uri]);
    let out = run_cmd_timeout(cmd, Duration::from_secs(12))
        .map_err(|_| "MTP mount timed out — unlock the device and ensure File Transfer (MTP) is enabled".to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(json!({ "mtp": list_mtp_devices() }))
}

pub fn unmount_mtp(target: &str) -> Result<Value, String> {
    invalidate_kmtp_cache();
    if target.starts_with("kmtp://") || is_mtp_path(target) {
        return Ok(json!({ "mtp": list_mtp_devices() }));
    }
    let mut cmd = Command::new("gio");
    cmd.args(["mount", "-u", target]);
    let out = run_cmd_timeout(cmd, Duration::from_secs(12))
        .map_err(|_| "MTP unmount timed out".to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(json!({ "mtp": list_mtp_devices() }))
}

fn norm_rel(raw: &str) -> String {
    let clean = raw.trim_matches('/');
    if clean.is_empty() {
        "/".to_string()
    } else {
        format!("/{clean}")
    }
}

fn encode_uri_seg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

fn encode_uri_path(rel: &str) -> String {
    rel.split('/')
        .filter(|s| !s.is_empty())
        .map(encode_uri_seg)
        .collect::<Vec<_>>()
        .join("/")
}

pub(crate) fn mtp_kio_mount_urls(raw: &str) -> Result<Vec<String>, String> {
    let (dev, stor_opt, rel) = resolve_mtp(raw)?;
    let mut roots = Vec::new();
    for label in [dev.friendly.trim(), dev.model.trim()] {
        if !label.is_empty() && !roots.iter().any(|r: &String| r == label) {
            roots.push(label.to_string());
        }
    }
    let rel_clean = rel.trim_matches('/');
    let mut urls = Vec::new();
    let mut push_uniq = |u: String| {
        if !urls.iter().any(|x: &String| x == &u) {
            urls.push(u);
        }
    };
    for label in &roots {
        let enc_label = encode_uri_seg(label);
        if let Some(ref stor) = stor_opt {
            let enc_stor = encode_uri_seg(&stor.name);
            if !rel_clean.is_empty() {
                push_uniq(format!("mtp:/{enc_label}/{enc_stor}/{}", encode_uri_path(rel_clean)));
            }
            push_uniq(format!("mtp:/{enc_label}/{enc_stor}"));
        }
        push_uniq(format!("mtp:/{enc_label}"));
    }
    if !dev.udi.trim().is_empty() {
        let enc_udi = encode_uri_seg(dev.udi.trim());
        if let Some(ref stor) = stor_opt {
            let enc_stor = encode_uri_seg(&stor.name);
            if !rel_clean.is_empty() {
                push_uniq(format!("mtp:/udi={enc_udi}/{enc_stor}/{}", encode_uri_path(rel_clean)));
            }
            push_uniq(format!("mtp:/udi={enc_udi}/{enc_stor}"));
        }
        push_uniq(format!("mtp:/udi={enc_udi}"));
    }
    Ok(urls)
}

fn resolve_mtp(raw: &str) -> Result<(KmtpDevice, Option<KmtpStorage>, String), String> {
    let trimmed = raw.trim_start_matches("/mtp").trim_matches('/');
    let mut parts = trimmed.splitn(3, '/');
    let dev_id = parts.next().unwrap_or("");
    let stor_name = parts.next().unwrap_or("");
    let rel = norm_rel(parts.next().unwrap_or(""));
    let devs = list_kmtp();
    let dev = match devs.into_iter().find(|d| d.id == dev_id) {
        Some(d) => d,
        None => {
            invalidate_kmtp_cache();
            list_kmtp()
                .into_iter()
                .find(|d| d.id == dev_id)
                .ok_or_else(|| format!("ENOENT: MTP device not found: {dev_id}"))?
        }
    };
    if stor_name.is_empty() {
        return Ok((dev, None, "/".to_string()));
    }
    let stor = dev
        .storages
        .iter()
        .find(|s| s.name == stor_name)
        .cloned()
        .ok_or_else(|| format!("ENOENT: MTP storage not found: {stor_name}"))?;
    Ok((dev, Some(stor), rel))
}

fn list_kmtp_files(storage: &str, rel: &str) -> Result<Vec<(String, bool, u64, u64, String)>, String> {
    let arg = norm_rel(rel);
    let data = bus_call_timeout(storage, KMTP_STORAGE_IFACE, "getFilesAndFolders", &["s", &arg], 15)
        .map_err(|e| {
            if is_timeout_err(&e) {
                "MTP connection timed out while reading folder — unlock the device or switch to ADB".to_string()
            } else {
                e
            }
        })?;
    let Some(arr) = data.get(0).and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for item in arr {
        let Some(row) = item.as_array() else { continue };
        let name = row.get(3).and_then(|v| v.as_str()).unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let size = row
            .get(4)
            .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)).or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            .unwrap_or(0);
        let mtime = row
            .get(5)
            .and_then(|v| v.as_u64().or_else(|| v.as_i64().map(|i| i.max(0) as u64)).or_else(|| v.as_f64().map(|f| f.max(0.0) as u64)).or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            .unwrap_or(0);
        let mime = row.get(6).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let is_dir = mime == "inode/directory";
        out.push((name, is_dir, size, mtime, mime));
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
    let base = if rel == "/" {
        format!("/mtp/{}/{}", dev.id, stor.name)
    } else {
        format!("/mtp/{}/{}{}", dev.id, stor.name, rel)
    };
    Ok(rows
        .into_iter()
        .map(|(name, is_dir, size, mtime, mime)| {
            let full = format!("{base}/{name}");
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
            let mut obj = json!({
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
            });
            if !is_dir && !mime.is_empty() {
                if let Some(m) = obj.as_object_mut() {
                    m.insert("mime".into(), json!(mime));
                }
            }
            obj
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
    if rel == "/" {
        return Ok(Some(MtpStat { is_dir: true, is_file: false, size: 0 }));
    }
    if let Ok(data) = bus_call_timeout(&stor.path, KMTP_STORAGE_IFACE, "getFileMetadata", &["s", &rel], 8) {
        if let Some(row) = data.get(0).and_then(|v| v.as_array()) {
            let name = row.get(3).and_then(|v| v.as_str()).unwrap_or("");
            if !name.is_empty() {
                let size = row.get(4).and_then(|v| v.as_u64()).unwrap_or(0);
                let mime = row.get(6).and_then(|v| v.as_str()).unwrap_or("");
                let is_dir = mime == "inode/directory";
                return Ok(Some(MtpStat {
                    is_dir,
                    is_file: !is_dir,
                    size: if is_dir { 0 } else { size },
                }));
            }
        }
    }
    let (parent, name) = match rel.trim_start_matches('/').rsplit_once('/') {
        Some((p, n)) => (format!("/{p}"), n),
        None => ("/".to_string(), rel.trim_start_matches('/')),
    };
    let rows = list_kmtp_files(&stor.path, &parent)?;
    Ok(rows
        .into_iter()
        .find(|(n, _, _, _, _)| n == name)
        .map(|(_, is_dir, size, _, _)| MtpStat {
            is_dir,
            is_file: !is_dir,
            size: if is_dir { 0 } else { size },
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
        &[&stor.path, &rel, &out_path.to_string_lossy()],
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
    run_py_transfer(
        PY_UPLOAD,
        &[&stor.path, &local.to_string_lossy(), &rel],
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
    let target = if rel == "/" {
        format!("/{name}")
    } else {
        format!("{rel}/{name}")
    };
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

pub fn trash_mtp_device(raw: &str) -> Result<(), String> {
    let (dev, stor_opt, rel) = resolve_mtp(raw)?;
    let stor = stor_opt.ok_or_else(|| "Invalid MTP item".to_string())?;
    if rel == "/" || rel.is_empty() {
        return Err("Cannot trash an MTP storage root".to_string());
    }
    if rel == "/.Trash" || rel.starts_with("/.Trash/") {
        return delete_mtp(raw);
    }
    let trash_root = format!("/mtp/{}/{}/.Trash", dev.id, stor.name);
    if stat_mtp(&trash_root)?.is_none() {
        mkdir_mtp(&format!("/mtp/{}/{}", dev.id, stor.name), ".Trash")?;
    }
    let base = Path::new(&rel).file_name().and_then(|n| n.to_str()).unwrap_or("item");
    let expiry = (crate::state::now_ms() / 1000) + 30 * 86400;
    let trashed_base = if base.starts_with(".trashed-") {
        base.to_string()
    } else {
        format!(".trashed-{expiry}-{base}")
    };
    let dst_name = unique_mtp_name(&trash_root, &trashed_base, stat_mtp(raw)?.map(|s| s.is_dir).unwrap_or(false))?;
    let dst = format!("{trash_root}/{dst_name}");
    fn move_rec(src: &str, dst: &str) -> Result<(), String> {
        let st = stat_mtp(src)?.ok_or_else(|| format!("ENOENT: {src}"))?;
        if st.is_dir {
            let p = Path::new(dst);
            let par = p.parent().and_then(|x| x.to_str()).unwrap_or("/mtp");
            let nm = p.file_name().and_then(|x| x.to_str()).unwrap_or("");
            if stat_mtp(dst)?.is_none() {
                mkdir_mtp(par, nm)?;
            }
            for row in list_mtp_dir(src)? {
                if let (Some(cn), Some(cp)) = (row.get("name").and_then(|v| v.as_str()), row.get("path").and_then(|v| v.as_str())) {
                    move_rec(cp, &format!("{dst}/{cn}"))?;
                }
            }
            Ok(())
        } else {
            let tmp = fetch_mtp_file(src, None, |_, _| {})?;
            send_mtp_file(&tmp, dst, None, |_, _| {})
        }
    }
    move_rec(raw, &dst)?;
    delete_mtp(raw)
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
