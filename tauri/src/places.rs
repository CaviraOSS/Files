use crate::{
    adb::list_adb_devices,
    mtp::{list_mtp_devices, mount_mtp, unmount_mtp},
    state::{AppState, fmt_short, home_dir, sha256_hex},
};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Command, Stdio},
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, State};

const DEFAULT_PLACES_JSON: &str = include_str!("../../app/config/places.json");
const LSBLK_COLS: &str = "NAME,KNAME,PATH,FSTYPE,FSVER,SIZE,FSUSED,FSAVAIL,FSUSE%,MOUNTPOINT,MOUNTPOINTS,LABEL,PARTLABEL,UUID,PARTUUID,PTTYPE,PARTTYPE,PARTTYPENAME,PARTFLAGS,RO,RM,HOTPLUG,ROTA,MODEL,VENDOR,SERIAL,TRAN,TYPE,STATE,PKNAME";
const SYS_MOUNTS: [&str; 8] = ["/boot", "/boot/efi", "/efi", "/swap", "/var/log", "/nix", "/recovery", "/snap"];
const EXT_FS: [&str; 10] = ["ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs", "zfs", "nilfs2", "reiserfs", "bcachefs"];
const WIN_FS: [&str; 3] = ["ntfs", "exfat", "refs"];
const FAT_FS: [&str; 4] = ["vfat", "fat32", "fat", "msdos"];
const SYS_TYPES: [&str; 10] = [
    "c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "e3c9e316-0b5c-4db8-817d-f92df00215ae",
    "de94bba4-06d1-4d40-a16a-bfd50179d6ac", "21686148-6449-6e6f-744e-656564454649",
    "0657fd6d-a4ab-43c4-84e5-0933c84b4f4f", "0x27", "0xef", "0x82", "0x12", "0xde",
];

fn hide_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)recovery|reserved|oem|diag|efi|boot|msr|bios|esp|swap|system|restore|lenovo_part|hp_tools|dellutility").unwrap()
    })
}

fn nvme_base_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"n\d+(?:p\d+)?$").unwrap())
}

fn str_field(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
}

fn bool_field(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64() == Some(1),
        Some(Value::String(s)) => s == "1" || s == "true",
        _ => false,
    }
}

fn num_field(v: Option<&Value>) -> Option<u64> {
    match v {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::String(s)) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn pick_str(dev: &Value, par: Option<&Value>, key: &str) -> Option<String> {
    let a = str_field(dev, key);
    if !a.is_empty() {
        return Some(a);
    }
    par.map(|p| str_field(p, key)).filter(|s| !s.is_empty())
}

#[derive(Clone)]
struct SmartDev {
    path: String,
    dtype: Option<String>,
    protocol: Option<String>,
}

fn smart_devices() -> Vec<SmartDev> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let Ok(out) = Command::new("smartctl").args(["--scan-open", "-j"]).output() else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_slice::<Value>(&out.stdout) else {
        return Vec::new();
    };
    let Some(arr) = json.get("devices").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|d| {
            let name = d.get("name").and_then(|v| v.as_str())?;
            if !name.starts_with("/dev/") {
                return None;
            }
            let dtype = d.get("type").and_then(|v| v.as_str()).map(String::from);
            let proto = d
                .get("protocol")
                .and_then(|v| v.as_str())
                .map(String::from)
                .or_else(|| dtype.as_ref().map(|t| t.to_ascii_uppercase()));
            Some(SmartDev {
                path: name.to_string(),
                dtype,
                protocol: proto,
            })
        })
        .collect()
}

fn match_smart<'a>(node: &str, list: &'a [SmartDev]) -> Option<&'a SmartDev> {
    if node.is_empty() || list.is_empty() {
        return None;
    }
    let base = if node.starts_with("/dev/nvme") {
        nvme_base_re().replace(node, "").into_owned()
    } else {
        node.to_string()
    };
    list.iter().find(|s| s.path == node || s.path == base)
}

fn parse_smart_json(json: &Value, device: &str, protocol: Option<&str>) -> Value {
    let msgs = json
        .pointer("/smartctl/messages")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let errs: Vec<String> = msgs
        .iter()
        .filter(|m| m.get("severity").and_then(|v| v.as_str()) == Some("error"))
        .filter_map(|m| m.get("string").and_then(|v| v.as_str()).map(String::from))
        .collect();
    let perm_denied = errs.iter().any(|m| m.to_ascii_lowercase().contains("permission denied"));
    if !errs.is_empty() && json.get("device").is_none() && json.get("model_name").is_none() {
        return json!({
            "ok": false,
            "device": device,
            "protocol": protocol,
            "permissionDenied": perm_denied,
            "error": errs[0],
            "hint": if perm_denied { Some("Use Request access to authenticate via the system prompt (PolicyKit) and read SMART telemetry.") } else { None },
            "messages": msgs,
        });
    }
    let nvme = json.get("nvme_smart_health_information_log").and_then(|v| v.as_object());
    let ata = json.pointer("/ata_smart_attributes/table").and_then(|v| v.as_array());
    let data_unit = 512_u64 * 1000;
    let nvme_out = nvme.map(|n| {
        let mut m = n.clone();
        m.insert("criticalWarning".into(), n.get("critical_warning").cloned().unwrap_or(json!(0)));
        m.insert("percentageUsed".into(), n.get("percentage_used").cloned().unwrap_or(Value::Null));
        m.insert("availableSpare".into(), n.get("available_spare").cloned().unwrap_or(Value::Null));
        m.insert("availableSpareThreshold".into(), n.get("available_spare_threshold").cloned().unwrap_or(Value::Null));
        let dr = n.get("data_units_read").and_then(|v| v.as_u64()).map(|u| fmt_short(Some(u.saturating_mul(data_unit))));
        let dw = n.get("data_units_written").and_then(|v| v.as_u64()).map(|u| fmt_short(Some(u.saturating_mul(data_unit))));
        m.insert("dataRead".into(), json!(dr.flatten()));
        m.insert("dataWritten".into(), json!(dw.flatten()));
        m.insert("unsafeShutdowns".into(), n.get("unsafe_shutdowns").cloned().unwrap_or(Value::Null));
        m.insert("mediaErrors".into(), n.get("media_errors").cloned().unwrap_or(Value::Null));
        m.insert("numErrLogEntries".into(), n.get("num_err_log_entries").cloned().unwrap_or(Value::Null));
        m.insert("controllerBusyTime".into(), n.get("controller_busy_time").cloned().unwrap_or(Value::Null));
        Value::Object(m)
    });
    let ata_out: Option<Vec<Value>> = ata.map(|rows| {
        rows.iter()
            .map(|a| {
                let prefail = a.pointer("/flags/prefailure").and_then(|v| v.as_bool()).unwrap_or(false);
                let online = a.pointer("/flags/updated_online").and_then(|v| v.as_bool()).unwrap_or(false);
                let when = a.get("when_failed").and_then(|v| v.as_str()).unwrap_or("");
                let raw = a.pointer("/raw/string").and_then(|v| v.as_str()).map(String::from)
                    .unwrap_or_else(|| a.pointer("/raw/value").map(|v| v.to_string()).unwrap_or_default());
                json!({
                    "id": a.get("id"), "name": a.get("name"), "value": a.get("value"),
                    "worst": a.get("worst"), "thresh": a.get("thresh"), "raw": raw,
                    "type": if prefail { "Pre-fail" } else { "Old_age" },
                    "updated": if online { "Always" } else { "Offline" },
                    "prefail": prefail, "whenFailed": when, "failed": !when.is_empty(),
                })
            })
            .collect()
    });
    let self_raw = json
        .pointer("/nvme_self_test_log/table")
        .or_else(|| json.pointer("/ata_smart_self_test_log/standard/table"))
        .and_then(|v| v.as_array());
    let self_tests: Vec<Value> = self_raw
        .map(|rows| {
            rows.iter()
                .map(|t| {
                    json!({
                        "type": t.pointer("/type/string").or_else(|| t.pointer("/self_test_code/string")).and_then(|v| v.as_str()).unwrap_or("Test"),
                        "status": t.pointer("/status/string").or_else(|| t.pointer("/self_test_result/string")).and_then(|v| v.as_str()).unwrap_or("—"),
                        "hours": t.get("lifetime_hours").or_else(|| t.get("power_on_hours")),
                        "remaining": t.pointer("/status/remaining_percent"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let lb = json.get("logical_block_size").and_then(|v| v.as_u64());
    let pb = json.get("physical_block_size").and_then(|v| v.as_u64());
    let sector = lb.map(|l| match pb {
        Some(p) => format!("{l} B / {p} B"),
        None => format!("{l} B"),
    });
    let cap_bytes = json.pointer("/user_capacity/bytes").and_then(|v| v.as_u64());
    json!({
        "ok": true,
        "device": device,
        "protocol": json.pointer("/device/protocol").and_then(|v| v.as_str()).or(protocol),
        "model": json.get("model_name").or_else(|| json.get("scsi_model_name")),
        "family": json.get("model_family"),
        "serial": json.get("serial_number"),
        "firmware": json.get("firmware_version"),
        "capacityBytes": cap_bytes,
        "capacity": fmt_short(cap_bytes),
        "sectorSize": sector,
        "interfaceSpeed": json.pointer("/interface_speed/current/string").or_else(|| json.pointer("/interface_speed/max/string")),
        "version": json.pointer("/nvme_version/string").or_else(|| json.pointer("/sata_version/string")).or_else(|| json.pointer("/ata_version/string")),
        "formFactor": json.pointer("/form_factor/name"),
        "rotationRate": json.get("rotation_rate").filter(|v| v.is_number()),
        "passed": json.pointer("/smart_status/passed").filter(|v| v.is_boolean()),
        "temperature": json.pointer("/temperature/current").or_else(|| nvme.and_then(|n| n.get("temperature"))),
        "powerOnHours": json.pointer("/power_on_time/hours").or_else(|| nvme.and_then(|n| n.get("power_on_hours"))),
        "powerCycles": json.get("power_cycle_count").or_else(|| nvme.and_then(|n| n.get("power_cycles"))),
        "nvme": nvme_out,
        "ata": ata_out,
        "selfTests": self_tests,
        "messages": msgs,
        "raw": json,
    })
}

fn read_smart(state: &AppState, device: &str, elevated: bool, refresh: bool) -> Result<Value, String> {
    if !cfg!(target_os = "linux") {
        return Err("SMART inspection is only supported on Linux".to_string());
    }
    if !device.starts_with("/dev/") {
        return Err("Invalid device path".to_string());
    }
    let devs = smart_devices();
    let matched = match_smart(device, &devs)
        .ok_or_else(|| format!("Device does not support SMART or was not detected: {device}"))?;
    let cache_path = state.cache_subdir("smart").join(format!("{}.json", sha256_hex(&matched.path)));
    let cached: Option<Value> = fs::read_to_string(&cache_path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .filter(|v: &Value| v.pointer("/data/ok").and_then(|b| b.as_bool()) == Some(true));
    if let Some(ref c) = cached {
        if !elevated && !refresh {
            let mut d = c["data"].clone();
            if let Some(m) = d.as_object_mut() {
                m.insert("cached".into(), json!(true));
                m.insert("fetchedAt".into(), c["fetchedAt"].clone());
            }
            return Ok(d);
        }
    }
    let mut args = vec!["-a".to_string(), "-j".to_string()];
    if let Some(ref t) = matched.dtype {
        args.push("-d".to_string());
        args.push(t.clone());
    }
    args.push(matched.path.clone());
    let output = if elevated {
        Command::new("pkexec").arg("/usr/bin/smartctl").args(&args).output()
    } else {
        Command::new("smartctl").args(&args).output()
    }
    .map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json_text = if stdout.trim_start().starts_with('{') {
        stdout.as_ref()
    } else if elevated && output.status.code() == Some(126) {
        return Ok(json!({
            "ok": false, "device": matched.path, "protocol": matched.protocol,
            "permissionDenied": true, "cancelled": true,
            "error": "Authentication was cancelled.",
            "hint": "Use Request access to try again via the system prompt (PolicyKit).",
        }));
    } else if elevated && output.status.code() == Some(127) {
        return Ok(json!({
            "ok": false, "device": matched.path, "protocol": matched.protocol,
            "permissionDenied": true,
            "error": String::from_utf8_lossy(&output.stderr).trim().to_string(),
            "hint": "Use Request access to try again via the system prompt (PolicyKit).",
        }));
    } else {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    };
    let raw: Value = serde_json::from_str(json_text).map_err(|e| e.to_string())?;
    let mut parsed = parse_smart_json(&raw, &matched.path, matched.protocol.as_deref());
    if parsed.get("ok").and_then(|v| v.as_bool()) == Some(true) {
        let fetched_at = crate::state::system_time_iso(std::time::SystemTime::now());
        let _ = fs::create_dir_all(state.cache_subdir("smart"));
        let _ = fs::write(&cache_path, serde_json::to_string(&json!({ "fetchedAt": fetched_at, "data": parsed })).unwrap_or_default());
        if let Some(m) = parsed.as_object_mut() {
            m.insert("cached".into(), json!(false));
            m.insert("fetchedAt".into(), json!(fetched_at));
        }
        return Ok(parsed);
    }
    if let Some(ref c) = cached {
        if parsed.get("permissionDenied").and_then(|v| v.as_bool()) == Some(true) && !elevated {
            let mut d = c["data"].clone();
            if let Some(m) = d.as_object_mut() {
                m.insert("cached".into(), json!(true));
                m.insert("fetchedAt".into(), c["fetchedAt"].clone());
                m.insert("refreshNeedsAuth".into(), json!(true));
            }
            return Ok(d);
        }
    }
    Ok(parsed)
}

fn read_drives(smart: &[SmartDev]) -> Vec<Value> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let Ok(out) = Command::new("lsblk").args(["-b", "-o", LSBLK_COLS, "-J"]).output() else {
        return Vec::new();
    };
    let Ok(root) = serde_json::from_slice::<Value>(&out.stdout) else {
        return Vec::new();
    };
    let Some(list) = root.get("blockdevices").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut result = Vec::new();

    fn walk(devs: &[Value], par: Option<&Value>, smart: &[SmartDev], seen: &mut HashSet<String>, out: &mut Vec<Value>) {
        for dev in devs {
            let name = str_field(dev, "name");
            let kname = str_field(dev, "kname");
            let node = {
                let p = str_field(dev, "path");
                if !p.is_empty() { p } else { format!("/dev/{}", if kname.is_empty() { &name } else { &kname }) }
            };
            let dtype = str_field(dev, "type");
            let fstype = str_field(dev, "fstype");
            let kind = fstype.to_ascii_lowercase();
            let mounts: Vec<String> = match dev.get("mountpoints").and_then(|v| v.as_array()) {
                Some(arr) => arr.iter().filter_map(|x| x.as_str()).filter(|s| !s.is_empty()).map(String::from).collect(),
                None => {
                    let mp = str_field(dev, "mountpoint");
                    if mp.is_empty() { Vec::new() } else { vec![mp] }
                }
            };
            let mount = mounts.first().cloned().unwrap_or_default();
            let ptype = str_field(dev, "parttype").to_ascii_lowercase();
            let is_swap = kind == "swap"
                || mount == "[SWAP]"
                || name.starts_with("zram")
                || ptype == "0657fd6d-a4ab-43c4-84e5-0933c84b4f4f"
                || ptype == "0x82";

            if dtype != "loop" && !name.starts_with("loop") && !fstype.is_empty() && !is_swap && seen.insert(node.clone()) {
                let label = str_field(dev, "label");
                let plabel = str_field(dev, "partlabel");
                let pname = str_field(dev, "parttypename");
                let uuid = {
                    let u = str_field(dev, "uuid");
                    if u.is_empty() { None } else { Some(u) }
                };
                let size_bytes = num_field(dev.get("size")).unwrap_or(0);
                let megs = size_bytes as f64 / 1_048_576.0;
                let size = fmt_short(Some(size_bytes)).unwrap_or_else(|| "Unknown".to_string());
                let fs_used_bytes = num_field(dev.get("fsused"));
                let fs_avail_bytes = num_field(dev.get("fsavail"));
                let rota = bool_field(dev.get("rota").or_else(|| par.and_then(|p| p.get("rota"))));
                let tran = pick_str(dev, par, "tran").unwrap_or_else(|| "internal".to_string());
                let parent_name = {
                    let pk = str_field(dev, "pkname");
                    if !pk.is_empty() { Some(pk) } else { par.map(|p| str_field(p, "name")).filter(|s| !s.is_empty()) }
                };
                let parent_path = parent_name.map(|p| format!("/dev/{p}"));
                let smart_hit = match_smart(parent_path.as_deref().unwrap_or(&node), smart);
                let system = if EXT_FS.contains(&kind.as_str()) {
                    Some("Linux")
                } else if WIN_FS.contains(&kind.as_str()) || uuid.as_ref().map(|u| !u.contains('-')).unwrap_or(false) {
                    Some("Windows")
                } else if kind == "apfs" || kind == "hfsplus" {
                    Some("macOS")
                } else {
                    None
                };
                let hidden = SYS_TYPES.contains(&ptype.as_str())
                    || SYS_MOUNTS.iter().any(|s| mount == *s || mount.starts_with(&format!("{s}/")))
                    || (FAT_FS.contains(&kind.as_str()) && megs < 1024.0 && !label.to_ascii_lowercase().contains("data"))
                    || (kind == "ntfs" && megs < 2048.0 && (label.is_empty() || hide_re().is_match(&label)))
                    || [&label, &plabel, &pname].iter().any(|v| hide_re().is_match(v));
                let display = if mount == "/" {
                    "Internal Storage (/)".to_string()
                } else if system == Some("Windows") {
                    format!("Windows Drive ({size})")
                } else if system == Some("Linux") {
                    format!("Linux Partition ({size})")
                } else if !label.is_empty() {
                    label.clone()
                } else if !plabel.is_empty() {
                    plabel.clone()
                } else {
                    format!("Drive {name} ({size})")
                };
                let dname = if !label.is_empty() {
                    label.clone()
                } else if !plabel.is_empty() {
                    plabel.clone()
                } else {
                    let m = str_field(dev, "model");
                    if !m.is_empty() { m } else { name.clone() }
                };
                let media_type = if tran == "nvme" { "NVMe" } else if rota { "HDD" } else { "SSD" };
                let use_pct = {
                    let p = str_field(dev, "fsuse%");
                    if p.is_empty() { None } else { Some(p) }
                };
                out.push(json!({
                    "name": dname,
                    "display": display,
                    "path": if mount.is_empty() { None } else { Some(mount.clone()) },
                    "mountpoints": mounts,
                    "isMounted": !mount.is_empty(),
                    "detectedOS": system,
                    "hideFromUI": hidden,
                    "deviceNode": node,
                    "parentDevice": parent_path,
                    "smartSupported": smart_hit.is_some(),
                    "smartDevice": smart_hit.map(|s| &s.path),
                    "smartProtocol": smart_hit.and_then(|s| s.protocol.as_deref()),
                    "size": size,
                    "sizeBytes": size_bytes,
                    "fsUsed": fmt_short(fs_used_bytes),
                    "fsUsedBytes": fs_used_bytes,
                    "fsAvail": fmt_short(fs_avail_bytes),
                    "fsAvailBytes": fs_avail_bytes,
                    "fsUsePercent": use_pct,
                    "fsType": fstype,
                    "fsVersion": pick_str(dev, None, "fsver"),
                    "label": if label.is_empty() { None } else { Some(label) },
                    "partitionLabel": if plabel.is_empty() { None } else { Some(plabel) },
                    "partitionType": if ptype.is_empty() { None } else { Some(ptype) },
                    "partitionTypeName": if pname.is_empty() { None } else { Some(pname) },
                    "partitionTableType": pick_str(dev, par, "pttype"),
                    "partitionFlags": pick_str(dev, None, "partflags"),
                    "uuid": uuid,
                    "partitionUuid": pick_str(dev, None, "partuuid"),
                    "model": pick_str(dev, par, "model"),
                    "vendor": pick_str(dev, par, "vendor"),
                    "serial": pick_str(dev, par, "serial"),
                    "readOnly": bool_field(dev.get("ro")),
                    "removable": bool_field(dev.get("rm")),
                    "hotplug": bool_field(dev.get("hotplug").or_else(|| par.and_then(|p| p.get("hotplug")))),
                    "rotational": rota,
                    "mediaType": media_type,
                    "transport": tran,
                    "type": dtype,
                    "state": pick_str(dev, par, "state").unwrap_or_else(|| "running".to_string()),
                }));
            }
            if let Some(children) = dev.get("children").and_then(|v| v.as_array()) {
                walk(children, Some(dev), smart, seen, out);
            }
        }
    }

    walk(list, None, smart, &mut seen, &mut result);
    result
}

fn read_swaps() -> Vec<Value> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let Ok(raw) = fs::read_to_string("/proc/swaps") else {
        return Vec::new();
    };
    raw.lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let file = parts.next()?;
            let stype = parts.next().unwrap_or("unknown");
            let size_bytes = parts.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) * 1024;
            let used_bytes = parts.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) * 1024;
            let prio = parts.next().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
            let avail_bytes = size_bytes.saturating_sub(used_bytes);
            let pct = if size_bytes > 0 {
                ((used_bytes as f64 / size_bytes as f64) * 100.0).min(100.0)
            } else {
                0.0
            };
            let pct_s = if pct > 0.0 && pct < 1.0 {
                format!("{pct:.1}%")
            } else {
                format!("{pct:.0}%")
            };
            Some(json!({
                "path": file,
                "type": stype,
                "isFile": stype == "file",
                "priority": prio,
                "size": fmt_short(Some(size_bytes)).unwrap_or_else(|| "0B".into()),
                "sizeBytes": size_bytes,
                "used": fmt_short(Some(used_bytes)).unwrap_or_else(|| "0B".into()),
                "usedBytes": used_bytes,
                "avail": fmt_short(Some(avail_bytes)).unwrap_or_else(|| "0B".into()),
                "availBytes": avail_bytes,
                "usePercent": pct_s,
            }))
        })
        .collect()
}

fn read_places(user: &str) -> Value {
    let cfg: Value = serde_json::from_str(DEFAULT_PLACES_JSON).unwrap_or_else(|_| json!({}));
    let Some(map) = cfg.as_object() else {
        return json!({});
    };
    let mut cache: HashMap<String, Vec<String>> = HashMap::new();
    let mut out = Map::new();
    for (key, item) in map {
        let Some(raw) = item.pointer("/path/linux").and_then(|v| v.as_str()) else {
            continue;
        };
        let target = raw.replace("$USER", user);
        let target_clean = target.trim_end_matches('/');
        let p = Path::new(target_clean);
        let Some(dir) = p.parent() else { continue };
        let Some(base) = p.file_name().and_then(|n| n.to_str()) else { continue };
        let dir_s = dir.to_string_lossy().into_owned();
        let entries = cache.entry(dir_s.clone()).or_insert_with(|| {
            fs::read_dir(dir)
                .map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
                .unwrap_or_default()
        });
        let pat = format!("^{base}$");
        let Ok(re) = Regex::new(&pat) else { continue };
        if let Some(hit) = entries.iter().find(|n| re.is_match(n)) {
            out.insert(
                key.clone(),
                json!({
                    "icon": item.get("icon").and_then(|v| v.as_str()).unwrap_or("folder"),
                    "path": dir.join(hit).to_string_lossy(),
                }),
            );
        }
    }
    Value::Object(out)
}

fn read_places_win() -> Value {
    let mut out = Map::new();
    let items: [(&str, &str, Option<std::path::PathBuf>); 6] = [
        ("desktop", "monitor", dirs::desktop_dir()),
        ("downloads", "download", dirs::download_dir()),
        ("documents", "textFileWrite", dirs::document_dir()),
        ("music", "music", dirs::audio_dir()),
        ("pictures", "picture", dirs::picture_dir()),
        ("videos", "videoPlay", dirs::video_dir()),
    ];
    for (key, icon, p_opt) in items {
        if let Some(p) = p_opt {
            if p.exists() {
                out.insert(
                    key.to_string(),
                    json!({ "icon": icon, "path": p.to_string_lossy().replace('\\', "/") }),
                );
            }
        }
    }
    Value::Object(out)
}

fn read_drives_win() -> Vec<Value> {
    let script = "Get-CimInstance Win32_LogicalDisk | Select-Object DeviceID,VolumeName,FileSystem,Size,FreeSpace,DriveType | ConvertTo-Json -Compress";
    let Ok(out) = Command::new("powershell")
        .args(["-NoProfile", "-Command", script])
        .output()
    else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(parsed) = serde_json::from_str::<Value>(trimmed) else {
        return Vec::new();
    };
    let rows = match parsed {
        Value::Array(arr) => arr,
        obj @ Value::Object(_) => vec![obj],
        _ => Vec::new(),
    };
    rows.into_iter()
        .filter_map(|d| {
            let id = d.get("DeviceID").and_then(|v| v.as_str()).unwrap_or("").trim();
            if id.is_empty() {
                return None;
            }
            let vol = d.get("VolumeName").and_then(|v| v.as_str()).unwrap_or("").trim();
            let fs_type = d.get("FileSystem").and_then(|v| v.as_str()).unwrap_or("").trim();
            let dtype = d.get("DriveType").and_then(|v| v.as_u64()).unwrap_or(0);
            let total = d.get("Size").and_then(|v| v.as_u64()).unwrap_or(0);
            let free = d.get("FreeSpace").and_then(|v| v.as_u64()).unwrap_or(0);
            let used = total.saturating_sub(free);
            let pct = if total > 0 {
                Some(format!("{}%", ((used as f64 / total as f64) * 100.0).round() as u64))
            } else {
                None
            };
            let mount = format!("{id}/");
            let label = if !vol.is_empty() {
                format!("{vol} ({id})")
            } else if id.eq_ignore_ascii_case("C:") {
                format!("Local Disk ({id})")
            } else {
                format!("Drive ({id})")
            };
            let removable = dtype == 2;
            let media_type = match dtype {
                2 => "Removable",
                3 => "Fixed",
                4 => "Network",
                5 => "Optical",
                _ => "Disk",
            };
            let size = fmt_short(Some(total)).unwrap_or_else(|| "Unknown".to_string());
            Some(json!({
                "name": if vol.is_empty() { id } else { vol },
                "display": label,
                "path": mount,
                "mountpoints": [mount],
                "isMounted": total > 0 || dtype != 5,
                "detectedOS": if id.eq_ignore_ascii_case("C:") { Some("Windows") } else { None },
                "hideFromUI": false,
                "deviceNode": id,
                "parentDevice": Value::Null,
                "smartSupported": false,
                "smartDevice": Value::Null,
                "smartProtocol": Value::Null,
                "size": size,
                "sizeBytes": total,
                "fsUsed": fmt_short(Some(used)),
                "fsUsedBytes": used,
                "fsAvail": fmt_short(Some(free)),
                "fsAvailBytes": free,
                "fsUsePercent": pct,
                "fsType": fs_type,
                "fsVersion": Value::Null,
                "label": if vol.is_empty() { Value::Null } else { json!(vol) },
                "partitionLabel": Value::Null,
                "partitionType": Value::Null,
                "partitionTypeName": Value::Null,
                "partitionTableType": Value::Null,
                "partitionFlags": Value::Null,
                "uuid": Value::Null,
                "partitionUuid": Value::Null,
                "model": Value::Null,
                "vendor": Value::Null,
                "serial": Value::Null,
                "readOnly": dtype == 5,
                "removable": removable,
                "hotplug": removable,
                "rotational": false,
                "mediaType": media_type,
                "transport": if removable { "usb" } else if dtype == 4 { "network" } else { "internal" },
                "type": "part",
                "state": "running",
            }))
        })
        .collect()
}

fn read_swaps_win() -> Vec<Value> {
    let script = "Get-CimInstance Win32_PageFileUsage | Select-Object Name,AllocatedBaseSize,CurrentUsage | ConvertTo-Json -Compress";
    let Ok(out) = Command::new("powershell")
        .args(["-NoProfile", "-Command", script])
        .output()
    else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let Ok(parsed) = serde_json::from_str::<Value>(trimmed) else {
        return Vec::new();
    };
    let rows = match parsed {
        Value::Array(arr) => arr,
        obj @ Value::Object(_) => vec![obj],
        _ => Vec::new(),
    };
    rows.into_iter()
        .filter_map(|s| {
            let file = s.get("Name").and_then(|v| v.as_str()).unwrap_or("").trim();
            if file.is_empty() {
                return None;
            }
            let size_bytes = s.get("AllocatedBaseSize").and_then(|v| v.as_u64()).unwrap_or(0) * 1024 * 1024;
            let used_bytes = s.get("CurrentUsage").and_then(|v| v.as_u64()).unwrap_or(0) * 1024 * 1024;
            let avail_bytes = size_bytes.saturating_sub(used_bytes);
            let pct = if size_bytes > 0 {
                ((used_bytes as f64 / size_bytes as f64) * 100.0).min(100.0)
            } else {
                0.0
            };
            Some(json!({
                "path": file.replace('\\', "/"),
                "type": "file",
                "isFile": true,
                "priority": 0,
                "size": fmt_short(Some(size_bytes)).unwrap_or_else(|| "0B".into()),
                "sizeBytes": size_bytes,
                "used": fmt_short(Some(used_bytes)).unwrap_or_else(|| "0B".into()),
                "usedBytes": used_bytes,
                "avail": fmt_short(Some(avail_bytes)).unwrap_or_else(|| "0B".into()),
                "availBytes": avail_bytes,
                "usePercent": format!("{pct:.0}%"),
            }))
        })
        .collect()
}

pub fn places_snapshot() -> Value {
    if cfg!(target_os = "windows") {
        let home = home_dir();
        let user = std::env::var("USERNAME")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                home.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("user")
                    .to_string()
            });
        return json!({
            "places": read_places_win(),
            "user": { "home": home.to_string_lossy().replace('\\', "/"), "name": user },
            "drives": read_drives_win(),
            "swaps": read_swaps_win(),
            "mtp": [],
            "adb": list_adb_devices(),
        });
    }
    if !cfg!(target_os = "linux") {
        return json!({});
    }
    let home = home_dir();
    let user = std::env::var("USER")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            home.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("user")
                .to_string()
        });
    let smart = smart_devices();
    let places = read_places(&user);
    let drives = read_drives(&smart);
    let swaps = read_swaps();
    let mtp = list_mtp_devices();
    let adb = list_adb_devices();
    json!({
        "places": places,
        "user": { "home": home.to_string_lossy(), "name": user },
        "drives": drives,
        "swaps": swaps,
        "mtp": mtp,
        "adb": adb,
    })
}

pub fn boot_watch(app: AppHandle) {
    if cfg!(target_os = "windows") {
        std::thread::spawn(move || {
            let mut last_sig = String::new();
            loop {
                let snap = places_snapshot();
                let sig = json!({
                    "drives": snap.get("drives"),
                    "adb": snap.get("adb"),
                })
                .to_string();
                if sig != last_sig {
                    let first = last_sig.is_empty();
                    last_sig = sig;
                    if !first {
                        let _ = app.emit("places:changed", snap);
                    }
                }
                std::thread::sleep(Duration::from_secs(4));
            }
        });
        return;
    }
    if !cfg!(target_os = "linux") {
        return;
    }
    std::thread::spawn(move || {
        let (tx, rx) = mpsc::channel::<()>();
        let tx_udev = tx.clone();
        std::thread::spawn(move || {
            loop {
                let child = Command::new("udevadm")
                    .args(["monitor", "--udev", "--subsystem-match=block", "--subsystem-match=usb"])
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn();
                let Ok(mut proc) = child else {
                    std::thread::sleep(Duration::from_secs(5));
                    continue;
                };
                if let Some(out) = proc.stdout.take() {
                    let reader = BufReader::new(out);
                    for line in reader.lines().map_while(Result::ok) {
                        if line.starts_with("UDEV") {
                            let _ = tx_udev.send(());
                        }
                    }
                }
                let _ = proc.wait();
                std::thread::sleep(Duration::from_secs(2));
            }
        });

        let mut last_mounts = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
        let mut last_sig = String::new();
        let mut last_mtp_poll = Instant::now();

        loop {
            let mut dirty = match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(()) => {
                    while rx.recv_timeout(Duration::from_millis(600)).is_ok() {}
                    true
                }
                Err(mpsc::RecvTimeoutError::Timeout) => false,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };

            let mounts = fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
            if mounts != last_mounts {
                last_mounts = mounts;
                dirty = true;
            }
            if !dirty && last_mtp_poll.elapsed() >= Duration::from_secs(6) {
                dirty = true;
            }
            if !dirty {
                continue;
            }
            last_mtp_poll = Instant::now();
            let snap = places_snapshot();
            let sig = json!({
                "drives": snap.get("drives"),
                "mtp": snap.get("mtp"),
                "adb": snap.get("adb"),
                "swaps": snap.get("swaps"),
            })
            .to_string();
            if sig != last_sig {
                let first = last_sig.is_empty();
                last_sig = sig;
                if !first {
                    let _ = app.emit("places:changed", snap);
                }
            }
        }
    });
}

fn has_bin_places(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|p| p.join(bin).is_file()))
        .unwrap_or(false)
}

fn is_ntfs_hibernated_msg(msg: &str) -> bool {
    let low = msg.to_ascii_lowercase();
    low.contains("hibernat")
        || low.contains("windows is cached")
        || low.contains("unclean")
        || low.contains("dirty")
        || low.contains("wrong fs type")
        || low.contains("bad superblock")
        || low.contains("metadata kept")
}

fn ntfs_mount_target(drive: &Value, device: &str) -> String {
    let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
    let base = if Path::new("/run/media").exists() {
        format!("/run/media/{user}")
    } else {
        format!("/media/{user}")
    };
    let raw_name = drive
        .get("label")
        .or_else(|| drive.get("uuid"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            Path::new(device)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("ntfs")
                .to_string()
        });
    let safe: String = raw_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '_' })
        .collect();
    format!("{base}/{safe}")
}

#[tauri::command]
pub async fn places_get() -> Result<Value, String> {
    tokio::task::spawn_blocking(|| Ok(places_snapshot()))
        .await
        .map_err(|e| e.to_string())?
}

fn is_unmount_busy_msg(msg: &str) -> bool {
    let low = msg.to_ascii_lowercase();
    low.contains("busy") || low.contains("in use") || low.contains("errorunmounting") || low.contains("target is busy")
}

fn path_under_mount(p: &str, mnt: &str) -> bool {
    let pn = p.replace('\\', "/");
    let pn = pn.trim_end_matches('/');
    let mn = mnt.replace('\\', "/");
    let mn = mn.trim_end_matches('/');
    if mn.is_empty() {
        return false;
    }
    pn == mn || pn.starts_with(&format!("{mn}/"))
}

fn stop_watchers_for_mounts(state: &AppState, mountpoints: &[String]) -> usize {
    let mut stopped = 0;
    if let Ok(mut map) = state.watchers.lock() {
        let ids: Vec<String> = map
            .iter()
            .filter(|(_, (dir, _))| mountpoints.iter().any(|m| path_under_mount(dir, m)))
            .map(|(k, _)| k.clone())
            .collect();
        for id in ids {
            if let Some((_, flag)) = map.remove(&id) {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
                stopped += 1;
            }
        }
    }
    stopped
}

fn proc_cmdline(pid: u32) -> Option<String> {
    let raw = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let text = raw
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

fn find_mount_blockers(mountpoints: &[String]) -> Vec<Value> {
    let self_pid = std::process::id();
    let mut seen = std::collections::HashSet::<u32>::new();
    let mut out = Vec::new();
    for mnt in mountpoints {
        if mnt.trim().is_empty() {
            continue;
        }
        if let Ok(o) = Command::new("lsof").args(["-F", "pcu", "+f", "--", mnt]).output() {
            let text = String::from_utf8_lossy(&o.stdout);
            let mut cur_pid: Option<u32> = None;
            let mut cur_cmd = String::new();
            let mut cur_user = String::new();
            let flush = |pid_opt: Option<u32>, cmd: &str, user: &str, seen: &mut std::collections::HashSet<u32>, out: &mut Vec<Value>| {
                if let Some(pid) = pid_opt {
                    if seen.insert(pid) {
                        let name = if cmd.is_empty() {
                            fs::read_to_string(format!("/proc/{pid}/comm")).map(|s| s.trim().to_string()).unwrap_or_else(|_| format!("PID {pid}"))
                        } else {
                            cmd.to_string()
                        };
                        out.push(json!({
                            "pid": pid,
                            "command": name,
                            "cmdline": proc_cmdline(pid),
                            "user": user,
                            "isSelf": pid == self_pid,
                        }));
                    }
                }
            };
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix('p') {
                    flush(cur_pid, &cur_cmd, &cur_user, &mut seen, &mut out);
                    cur_pid = rest.trim().parse::<u32>().ok();
                    cur_cmd.clear();
                    cur_user.clear();
                } else if let Some(rest) = line.strip_prefix('c') {
                    cur_cmd = rest.trim().to_string();
                } else if let Some(rest) = line.strip_prefix('L') {
                    cur_user = rest.trim().to_string();
                } else if let Some(rest) = line.strip_prefix('u') {
                    if cur_user.is_empty() {
                        cur_user = rest.trim().to_string();
                    }
                }
            }
            flush(cur_pid, &cur_cmd, &cur_user, &mut seen, &mut out);
        }
        if out.is_empty() {
            if let Ok(o) = Command::new("fuser").args(["-m", mnt]).output() {
                let text = format!(
                    "{} {}",
                    String::from_utf8_lossy(&o.stdout),
                    String::from_utf8_lossy(&o.stderr)
                );
                for tok in text.split_whitespace() {
                    let clean = tok.trim_end_matches(|c: char| !c.is_ascii_digit());
                    if let Ok(pid) = clean.parse::<u32>() {
                        if seen.insert(pid) {
                            let name = fs::read_to_string(format!("/proc/{pid}/comm"))
                                .map(|s| s.trim().to_string())
                                .unwrap_or_else(|_| format!("PID {pid}"));
                            out.push(json!({
                                "pid": pid,
                                "command": name,
                                "cmdline": proc_cmdline(pid),
                                "user": "",
                                "isSelf": pid == self_pid,
                            }));
                        }
                    }
                }
            }
        }
    }
    out.truncate(20);
    out
}

#[tauri::command]
pub async fn places_post(state: State<'_, AppState>, body: Value) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("");
        if action == "kill-blockers" {
            let device = body.get("device").and_then(|v| v.as_str()).unwrap_or("");
            let smart = smart_devices();
            let drive = read_drives(&smart)
                .into_iter()
                .find(|d| d.get("deviceNode").and_then(|v| v.as_str()) == Some(device));
            let mountpoints: Vec<String> = drive
                .as_ref()
                .and_then(|d| d.get("mountpoints"))
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let self_pid = std::process::id();
            let requested: Vec<u32> = body
                .get("pids")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_u64().map(|n| n as u32)).collect())
                .unwrap_or_else(|| {
                    find_mount_blockers(&mountpoints)
                        .into_iter()
                        .filter_map(|b| b.get("pid").and_then(|v| v.as_u64()).map(|n| n as u32))
                        .collect()
                });
            let force = body.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
            let mut killed = Vec::new();
            let mut failed = Vec::new();
            for pid in requested {
                if pid <= 1 || pid == self_pid {
                    continue;
                }
                let sig = if force { "-KILL" } else { "-TERM" };
                let ok = if cfg!(target_os = "windows") {
                    Command::new("taskkill").args(["/PID", &pid.to_string(), "/F"]).status().map(|s| s.success()).unwrap_or(false)
                } else {
                    Command::new("kill").args([sig, &pid.to_string()]).status().map(|s| s.success()).unwrap_or(false)
                };
                if ok {
                    killed.push(pid);
                } else {
                    failed.push(pid);
                }
            }
            if !killed.is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(350));
            }
            let remaining = if mountpoints.is_empty() { Vec::new() } else { find_mount_blockers(&mountpoints) };
            return Ok(json!({ "ok": true, "killed": killed, "failed": failed, "blockers": remaining }));
        }
        if action == "mount-block" || action == "unmount-block" {
            if !cfg!(target_os = "linux") {
                return Err("Desktop Linux only".to_string());
            }
            let device = body.get("device").and_then(|v| v.as_str()).unwrap_or("");
            let list = read_drives(&[]);
            let Some(drive) = list.iter().find(|d| d.get("deviceNode").and_then(|v| v.as_str()) == Some(device)) else {
                return Err("Invalid or protected drive".to_string());
            };
            if drive.get("hideFromUI").and_then(|v| v.as_bool()) == Some(true) {
                return Err("Invalid or protected drive".to_string());
            }
            if let Some(mps) = drive.get("mountpoints").and_then(|v| v.as_array()) {
                for mp in mps {
                    let s = mp.as_str().unwrap_or("").trim();
                    if s.is_empty() {
                        continue;
                    }
                    if s == "/" || (!s.starts_with("/run/media/") && !s.starts_with("/media/") && !s.starts_with("/mnt/")) {
                        return Err("Invalid or protected drive".to_string());
                    }
                }
            }
            let mounting = action == "mount-block";
            let ntfs_mode = body.get("ntfsMode").and_then(|v| v.as_str()).unwrap_or("");
            let is_mounted = drive.get("isMounted").and_then(|v| v.as_bool()).unwrap_or(false);
            if mounting == is_mounted {
                return Err("Drive state changed; refresh and retry".to_string());
            }
            if mounting && !ntfs_mode.is_empty() {
                let mounted_path: Option<String>;
                match ntfs_mode {
                    "ro" => {
                        let out = Command::new("udisksctl")
                            .args(["mount", "-b", device, "-o", "ro"])
                            .output()
                            .map_err(|e| e.to_string())?;
                        if out.status.success() {
                            let stdout = String::from_utf8_lossy(&out.stdout);
                            mounted_path = stdout
                                .split_once(" at ")
                                .map(|(_, p)| p.trim().trim_end_matches('.').to_string())
                                .filter(|s| !s.is_empty());
                        } else {
                            let mnt = ntfs_mount_target(drive, device);
                            let sh = format!("mkdir -p '{}' && mount -t ntfs-3g -o ro '{}' '{}'", mnt.replace('\'', "'\\''"), device.replace('\'', "'\\''"), mnt.replace('\'', "'\\''"));
                            let pout = Command::new("pkexec").args(["sh", "-c", &sh]).output().map_err(|e| e.to_string())?;
                            if !pout.status.success() {
                                let err = String::from_utf8_lossy(&pout.stderr).trim().to_string();
                                return Err(if err.is_empty() { String::from_utf8_lossy(&out.stderr).trim().to_string() } else { err });
                            }
                            mounted_path = Some(mnt);
                        }
                    }
                    "ntfsfix" => {
                        let fout = Command::new("pkexec").args(["ntfsfix", "-d", device]).output().map_err(|e| e.to_string())?;
                        if !fout.status.success() {
                            let err = String::from_utf8_lossy(&fout.stderr).trim().to_string();
                            let out_s = String::from_utf8_lossy(&fout.stdout).trim().to_string();
                            return Err(if !err.is_empty() { err } else { out_s });
                        }
                        let uout = Command::new("udisksctl").args(["mount", "-b", device]).output().map_err(|e| e.to_string())?;
                        if !uout.status.success() {
                            return Err(String::from_utf8_lossy(&uout.stderr).trim().to_string());
                        }
                        let stdout = String::from_utf8_lossy(&uout.stdout);
                        mounted_path = stdout
                            .split_once(" at ")
                            .map(|(_, p)| p.trim().trim_end_matches('.').to_string())
                            .filter(|s| !s.is_empty());
                    }
                    "remove_hiberfile" => {
                        let mnt = ntfs_mount_target(drive, device);
                        let (uid, gid) = fs::read_to_string("/proc/self/status")
                            .ok()
                            .and_then(|s| {
                                let u = s.lines().find_map(|l| l.strip_prefix("Uid:"))?.split_whitespace().next()?.parse::<u32>().ok()?;
                                let g = s.lines().find_map(|l| l.strip_prefix("Gid:"))?.split_whitespace().next()?.parse::<u32>().ok()?;
                                Some((u, g))
                            })
                            .unwrap_or((1000, 1000));
                        let sh = format!(
                            "mkdir -p '{m}' && ntfs-3g -o remove_hiberfile,uid={uid},gid={gid},umask=0022 '{d}' '{m}'",
                            m = mnt.replace('\'', "'\\''"),
                            d = device.replace('\'', "'\\''"),
                        );
                        let pout = Command::new("pkexec").args(["sh", "-c", &sh]).output().map_err(|e| e.to_string())?;
                        if !pout.status.success() {
                            let err = String::from_utf8_lossy(&pout.stderr).trim().to_string();
                            let out_s = String::from_utf8_lossy(&pout.stdout).trim().to_string();
                            return Err(if !err.is_empty() { err } else { out_s });
                        }
                        mounted_path = Some(mnt);
                    }
                    _ => return Err("Invalid NTFS mount mode".to_string()),
                }
                let smart = smart_devices();
                return Ok(json!({ "ok": true, "drives": read_drives(&smart), "mountedPath": mounted_path }));
            }
            let mountpoints: Vec<String> = drive
                .get("mountpoints")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            if !mounting {
                let stopped = stop_watchers_for_mounts(&st, &mountpoints);
                if stopped > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(320));
                }
            }
            let out = Command::new("udisksctl")
                .args([if mounting { "mount" } else { "unmount" }, "-b", device])
                .output()
                .map_err(|e| e.to_string())?;
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            if !out.status.success() {
                let msg = if !stderr.is_empty() {
                    stderr
                } else if !stdout.is_empty() {
                    stdout
                } else {
                    format!("Failed to {} drive", if mounting { "mount" } else { "unmount" })
                };
                let fstype = drive.get("fsType").and_then(|v| v.as_str()).unwrap_or("");
                if mounting && fstype.eq_ignore_ascii_case("ntfs") && is_ntfs_hibernated_msg(&msg) {
                    return Ok(json!({
                        "ok": false,
                        "ntfsBlocked": true,
                        "device": device,
                        "error": msg,
                        "hasNtfs3g": has_bin_places("ntfs-3g"),
                        "hasNtfsfix": has_bin_places("ntfsfix"),
                    }));
                }
                if !mounting && is_unmount_busy_msg(&msg) {
                    let blockers = find_mount_blockers(&mountpoints);
                    return Ok(json!({
                        "ok": false,
                        "unmountBusy": true,
                        "device": device,
                        "mountpoints": mountpoints,
                        "error": msg,
                        "blockers": blockers,
                    }));
                }
                return Err(msg);
            }
            let mounted_path = if mounting {
                stdout
                    .split_once(" at ")
                    .map(|(_, p)| p.trim().trim_end_matches('.').to_string())
                    .filter(|s| !s.is_empty())
            } else {
                None
            };
            let smart = smart_devices();
            return Ok(json!({ "ok": true, "drives": read_drives(&smart), "mountedPath": mounted_path }));
        }
        if action == "mount" {
            let uri = body.get("uri").and_then(|v| v.as_str()).unwrap_or("");
            let mut res = mount_mtp(uri)?;
            if let Some(m) = res.as_object_mut() {
                m.insert("ok".into(), json!(true));
            }
            return Ok(res);
        }
        if action == "unmount" {
            let target = body
                .get("uri")
                .or_else(|| body.get("path"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let mut res = unmount_mtp(target)?;
            if let Some(m) = res.as_object_mut() {
                m.insert("ok".into(), json!(true));
            }
            return Ok(res);
        }
        if action == "smart" {
            let device = body.get("device").and_then(|v| v.as_str()).unwrap_or("");
            let elevated = body.get("elevated").and_then(|v| v.as_bool()).unwrap_or(false);
            let refresh = body.get("refresh").and_then(|v| v.as_bool()).unwrap_or(false);
            return read_smart(&st, device, elevated, refresh);
        }
        Err("Invalid action".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
