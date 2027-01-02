use crate::{
    adb::{
        AdbStat, delete_adb, fetch_adb_file, get_cached_adb_file, is_adb_path, list_adb_dir,
        measure_adb, mkdir_adb, new_file_adb, pull_adb_any, rename_adb, resolve_adb, send_adb_file,
        stat_adb, trash_adb_device, unique_adb_name,
    },
    archive::{extract_archive_entries, is_archive_path, list_archive, parse_archive_path, safe_join, validate_archive_entries},
    mtp::{
        delete_mtp, fetch_mtp_file, get_cached_mtp_file, is_mtp_path, list_mtp_dir, measure_mtp,
        mkdir_mtp, new_file_mtp, rename_mtp, send_mtp_file, stat_mtp, trash_mtp_device,
        unique_mtp_name,
    },
    network::{
        copy_net_same_host, delete_net, fetch_net_file, is_net_path, is_ssh_net_path, list_net_dir,
        measure_net, mkdir_net, move_net_same_host, new_file_net, open_ssh_remote_app, parent_net,
        rename_net, send_net_file, ssh_remote_open_apps, stat_net, unique_net_name,
    },
    state::{AppState, OpGate, home_dir, now_ms, run_cmd_timeout},
    trash::{move_to_host_trash_with_meta, move_to_trash_with_mode, restore_from_trash},
};

fn is_remote(val: &str) -> bool {
    is_mtp_path(val) || is_adb_path(val) || is_net_path(val)
}

fn cached_remote(val: &str, size: u64) -> Option<PathBuf> {
    if is_net_path(val) {
        None
    } else if is_adb_path(val) {
        get_cached_adb_file(val, &AdbStat { is_dir: false, is_file: true, size })
    } else {
        get_cached_mtp_file(val, &crate::mtp::MtpStat { is_dir: false, is_file: true, size })
    }
}

fn fetch_remote<F>(val: &str, gate: Option<&OpGate>, on_progress: F) -> Result<PathBuf, String>
where
    F: FnMut(u64, u64),
{
    if is_net_path(val) {
        fetch_net_file(val, gate, on_progress)
    } else if is_adb_path(val) {
        fetch_adb_file(val, gate, on_progress)
    } else {
        fetch_mtp_file(val, gate, on_progress)
    }
}

fn send_remote<F>(local: &Path, dst: &str, gate: Option<&OpGate>, on_progress: F) -> Result<(), String>
where
    F: FnMut(u64, u64),
{
    if is_net_path(dst) {
        send_net_file(local, dst, gate, on_progress)
    } else if is_adb_path(dst) {
        send_adb_file(local, dst, gate, on_progress)
    } else {
        send_mtp_file(local, dst, gate, on_progress)
    }
}

fn mkdir_remote(parent: &str, name: &str) -> Result<(), String> {
    if is_net_path(parent) { mkdir_net(parent, name) } else if is_adb_path(parent) { mkdir_adb(parent, name) } else { mkdir_mtp(parent, name) }
}

fn new_file_remote(parent: &str, name: &str) -> Result<(), String> {
    if is_net_path(parent) { new_file_net(parent, name) } else if is_adb_path(parent) { new_file_adb(parent, name) } else { new_file_mtp(parent, name) }
}

fn rename_remote(target: &str, name: &str) -> Result<(), String> {
    if is_net_path(target) { rename_net(target, name) } else if is_adb_path(target) { rename_adb(target, name) } else { rename_mtp(target, name) }
}

fn delete_remote(target: &str) -> Result<(), String> {
    if is_net_path(target) { delete_net(target) } else if is_adb_path(target) { delete_adb(target) } else { delete_mtp(target) }
}

fn list_remote(dir: &str) -> Result<Vec<Value>, String> {
    if is_net_path(dir) { list_net_dir(dir) } else if is_adb_path(dir) { list_adb_dir(dir) } else { list_mtp_dir(dir) }
}

fn unique_remote_name(dir: &str, name: &str, is_dir: bool) -> Result<String, String> {
    if is_net_path(dir) { unique_net_name(dir, name, is_dir) } else if is_adb_path(dir) { unique_adb_name(dir, name, is_dir) } else { unique_mtp_name(dir, name, is_dir) }
}

fn parent_any(val: &str) -> String {
    if is_net_path(val) {
        return parent_net(val).unwrap_or_else(|| val.to_string());
    }
    Path::new(val)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| if is_adb_path(val) { "/adb".to_string() } else if is_mtp_path(val) { "/mtp".to_string() } else { "/".to_string() })
}
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, atomic::Ordering},
};
use crate::compat::{AppHandle, Emitter, State};
use zip::{CompressionMethod, write::SimpleFileOptions};

const TABLE: &str = "file_operations";
const KEY: &str = "history";
const ACTIVE: [&str; 5] = ["running", "paused", "pausing", "resuming", "cancelling"];
const METRICS: [&str; 5] = ["bytesTransferred", "completedItems", "totalBytes", "totalItems", "percent"];

fn is_active(status: &str) -> bool {
    ACTIVE.contains(&status)
}

fn history(state: &AppState) -> Vec<Value> {
    state
        .db
        .get(TABLE, KEY)
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

fn save_record(state: &AppState, rec: Value, flush: bool) {
    let id = rec.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let mut list: Vec<Value> = history(state)
        .into_iter()
        .filter(|x| x.get("id").and_then(|v| v.as_str()) != Some(&id))
        .collect();
    list.insert(0, rec);
    list.truncate(100);
    state.db.set(TABLE, KEY, Value::Array(list));
    if flush {
        let _ = state.db.flush_table(TABLE);
    }
}

fn patch_record(state: &AppState, id: &str, patch: &Value, flush: bool) {
    let list = history(state);
    let Some(mut cur) = list.into_iter().find(|x| x.get("id").and_then(|v| v.as_str()) == Some(id)) else {
        return;
    };
    if let (Some(cm), Some(pm)) = (cur.as_object_mut(), patch.as_object()) {
        let prev = cm.clone();
        for (k, v) in pm {
            cm.insert(k.clone(), v.clone());
        }
        for k in METRICS {
            if let (Some(nv), Some(pv)) = (cm.get(k).and_then(|v| v.as_f64()), prev.get(k).and_then(|v| v.as_f64())) {
                cm.insert(k.to_string(), json!(nv.max(pv)));
            }
        }
        cm.insert("updatedAt".into(), json!(now_ms()));
    }
    save_record(state, cur, flush);
}

fn gate_for(state: &AppState, id: &str) -> Arc<OpGate> {
    let mut map = state.ops.lock().unwrap();
    Arc::clone(map.entry(id.to_string()).or_insert_with(|| Arc::new(OpGate::new())))
}

fn emit_progress(app: &AppHandle, state: &AppState, id: Option<&str>, data: Value) {
    let Some(id) = id else { return };
    let gate = gate_for(state, id);
    let merged = {
        let mut cur = gate.data.lock().unwrap();
        if let (Some(cm), Some(pm)) = (cur.as_object_mut(), data.as_object()) {
            for (k, v) in pm {
                cm.insert(k.clone(), v.clone());
            }
        }
        cur.clone()
    };
    let flush = data.get("status").is_some();
    patch_record(state, id, &merged, flush);
    let _ = app.emit(&format!("fs-progress:{id}"), merged);
}

fn finish_op(app: &AppHandle, state: &AppState, id: Option<&str>, status: &str) {
    let Some(id) = id else { return };
    let gate = gate_for(state, id);
    gate.completed.store(true, Ordering::SeqCst);
    gate.paused.store(false, Ordering::SeqCst);
    gate.wake();
    let err = gate.error.lock().unwrap().clone();
    emit_progress(app, state, Some(id), json!({ "status": status, "complete": true, "error": err }));
    patch_record(state, id, &json!({ "status": status, "error": err, "finishedAt": now_ms() }), true);
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
        && Path::new(name).file_name().and_then(|n| n.to_str()) == Some(name)
}

fn unique_path(dir: &Path, name: &str, is_dir: bool) -> PathBuf {
    let cand = dir.join(name);
    if fs::symlink_metadata(&cand).is_err() {
        return cand;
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
        let next = dir.join(format!("{stem} ({i}){ext}"));
        if fs::symlink_metadata(&next).is_err() {
            return next;
        }
    }
    dir.join(format!("{stem} ({}){ext}", now_ms()))
}

fn join_any(dir: &str, name: &str) -> String {
    if is_remote(dir) {
        format!("{}/{}", dir.trim_end_matches('/'), name)
    } else {
        Path::new(dir).join(name).to_string_lossy().into_owned()
    }
}

fn stat_any(target: &str) -> Result<Option<(bool, bool, u64)>, String> {
    if is_net_path(target) {
        return stat_net(target);
    }
    if is_mtp_path(target) {
        return Ok(stat_mtp(target)?.map(|s| (s.is_dir, s.is_file, s.size)));
    }
    if is_adb_path(target) {
        return Ok(stat_adb(target)?.map(|s| (s.is_dir, s.is_file, s.size)));
    }
    match fs::symlink_metadata(target) {
        Ok(m) => Ok(Some((m.is_dir(), m.is_file(), m.len()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn rm_any(target: &str) -> Result<(), String> {
    if is_remote(target) {
        return delete_remote(target);
    }
    let p = Path::new(target);
    match fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(p).map_err(|e| e.to_string()),
        Ok(_) => fs::remove_file(p).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

fn unique_any(dir: &str, name: &str, is_dir: bool) -> Result<String, String> {
    if is_remote(dir) {
        Ok(join_any(dir, &unique_remote_name(dir, name, is_dir)?))
    } else {
        Ok(unique_path(Path::new(dir), name, is_dir).to_string_lossy().into_owned())
    }
}

fn avail_any(dir: &str, name: &str, is_dir: bool) -> Result<String, String> {
    let target = join_any(dir, name);
    if stat_any(&target)?.is_some() {
        unique_any(dir, name, is_dir)
    } else {
        Ok(target)
    }
}

fn measure_local(src: &Path, total_bytes: &mut u64, total_items: &mut u64) -> Result<(), String> {
    let meta = fs::symlink_metadata(src).map_err(|e| e.to_string())?;
    *total_items += 1;
    if meta.is_file() {
        *total_bytes += meta.len();
    } else if meta.is_dir() {
        for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            measure_local(&entry.path(), total_bytes, total_items)?;
        }
    }
    Ok(())
}

fn measure_any(src: &str, total_bytes: &mut u64, total_items: &mut u64) -> Result<(), String> {
    if is_net_path(src) {
        measure_net(src, total_bytes, total_items)
    } else if is_mtp_path(src) {
        measure_mtp(src, total_bytes, total_items)
    } else if is_adb_path(src) {
        measure_adb(src, total_bytes, total_items)
    } else {
        measure_local(Path::new(src), total_bytes, total_items)
    }
}

fn same_local_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

fn is_descendant_dir(src: &Path, dst: &Path) -> bool {
    match (fs::canonicalize(src), fs::canonicalize(dst)) {
        (Ok(cs), Ok(cd)) => cd != cs && cd.starts_with(&cs),
        _ => dst != src && dst.starts_with(src),
    }
}

fn copy_file_progress<F>(src: &Path, dst: &Path, gate: Option<&OpGate>, on_bytes: &mut F) -> Result<u64, String>
where
    F: FnMut(u64),
{
    if same_local_path(src, dst) {
        return Ok(0);
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut reader = File::open(src).map_err(|e| e.to_string())?;
    let mut writer = File::create(dst).map_err(|e| e.to_string())?;
    let mut buf = vec![0_u8; 262144];
    let mut total = 0_u64;
    loop {
        if let Some(g) = gate {
            if g.cancelled.load(Ordering::SeqCst) {
                drop(writer);
                let _ = fs::remove_file(dst);
                return Err("Operation cancelled".to_string());
            }
            while g.paused.load(Ordering::SeqCst) && !g.cancelled.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        total += n as u64;
        on_bytes(n as u64);
    }
    Ok(total)
}

fn copy_any<F>(src: &str, dst: &str, overwrite: bool, gate: Option<&OpGate>, bytes: &mut u64, items: &mut u64, report: &mut F) -> Result<(), String>
where
    F: FnMut(u64, u64, bool),
{
    if let Some(g) = gate {
        if g.cancelled.load(Ordering::SeqCst) {
            return Err("Operation cancelled".to_string());
        }
    }
    let src_rem = is_remote(src);
    let dst_rem = is_remote(dst);
    let (is_dir, _is_file, size) = stat_any(src)?.ok_or_else(|| format!("ENOENT: no such file or directory, stat '{src}'"))?;

    if is_dir {
        if !src_rem && !dst_rem {
            let sp = Path::new(src);
            let dp = Path::new(dst);
            if same_local_path(sp, dp) {
                return Ok(());
            }
            if is_descendant_dir(sp, dp) {
                return Err(format!("Cannot copy folder '{src}' into itself"));
            }
        } else if src_rem && dst_rem && src.trim_end_matches('/') == dst.trim_end_matches('/') {
            return Ok(());
        }
        if dst_rem {
            if stat_any(dst)?.is_none() {
                let par = parent_any(dst);
                let nm = Path::new(dst.trim_end_matches('/')).file_name().and_then(|x| x.to_str()).unwrap_or("");
                mkdir_remote(&par, nm)?;
            }
        } else {
            fs::create_dir_all(dst).map_err(|e| e.to_string())?;
        }
        let children: Vec<(String, String)> = if src_rem {
            list_remote(src)?
                .into_iter()
                .filter_map(|v| {
                    Some((
                        v.get("name")?.as_str()?.to_string(),
                        v.get("path")?.as_str()?.to_string(),
                    ))
                })
                .collect()
        } else {
            fs::read_dir(src)
                .map_err(|e| e.to_string())?
                .flatten()
                .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path().to_string_lossy().into_owned()))
                .collect()
        };
        for (nm, cp) in children {
            let child_dst = join_any(dst, &nm);
            copy_any(&cp, &child_dst, overwrite, gate, bytes, items, report)?;
        }
        *items += 1;
        report(*bytes, *items, false);
        return Ok(());
    }

    if !src_rem && !dst_rem {
        if same_local_path(Path::new(src), Path::new(dst)) {
            return Ok(());
        }
        let meta = fs::symlink_metadata(src).map_err(|e| e.to_string())?;
        if overwrite {
            rm_any(dst)?;
        }
        if meta.file_type().is_symlink() {
            let target = fs::read_link(src).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(target, dst).map_err(|e| e.to_string())?;
            #[cfg(windows)]
            {
                let res = if target.is_dir() {
                    std::os::windows::fs::symlink_dir(&target, dst)
                } else {
                    std::os::windows::fs::symlink_file(&target, dst)
                };
                res.map_err(|e| e.to_string())?;
            }
        } else {
            let mut cur = *bytes;
            copy_file_progress(Path::new(src), Path::new(dst), gate, &mut |n| {
                cur += n;
                report(cur, *items, false);
            })?;
            *bytes = cur;
        }
        *items += 1;
        report(*bytes, *items, false);
        return Ok(());
    }

    let base_bytes = *bytes;
    if src_rem && !dst_rem {
        let local_tmp = fetch_remote(src, gate, |sent, _| report(base_bytes + sent, *items, false))?;
        if overwrite {
            rm_any(dst)?;
        }
        if let Some(par) = Path::new(dst).parent() {
            fs::create_dir_all(par).map_err(|e| e.to_string())?;
        }
        fs::copy(&local_tmp, dst).map_err(|e| e.to_string())?;
        *bytes = base_bytes + size;
    } else if !src_rem && dst_rem {
        if overwrite && stat_any(dst)?.is_some() {
            delete_remote(dst)?;
        }
        send_remote(Path::new(src), dst, gate, |sent, _| report(base_bytes + sent, *items, false))?;
        *bytes = base_bytes + size;
    } else if is_net_path(src) && is_net_path(dst) && copy_net_same_host(src, dst)? {
        *bytes = base_bytes + size;
    } else {
        let cached = cached_remote(src, size);
        let local_tmp = match &cached {
            Some(c) => c.clone(),
            None => fetch_remote(src, gate, |sent, _| report(base_bytes + sent / 2, *items, false))?,
        };
        if overwrite && stat_any(dst)?.is_some() {
            delete_remote(dst)?;
        }
        let has_cache = cached.is_some();
        send_remote(&local_tmp, dst, gate, |sent, _| {
            let offset = if has_cache { sent } else { size / 2 + sent / 2 };
            report(base_bytes + offset, *items, false);
        })?;
        *bytes = base_bytes + size;
    }
    *items += 1;
    report(*bytes, *items, false);
    Ok(())
}

fn create_zip<F>(targets: &[PathBuf], out_path: &Path, gate: Option<&OpGate>, bytes: &mut u64, items: &mut u64, report: &mut F) -> Result<(), String>
where
    F: FnMut(u64, u64, bool),
{
    let file = File::create(out_path).map_err(|e| e.to_string())?;
    let mut writer = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    for target in targets {
        let root_name = target.file_name().and_then(|n| n.to_str()).unwrap_or("item");
        for entry in walkdir::WalkDir::new(target).follow_links(false) {
            if let Some(g) = gate {
                if g.cancelled.load(Ordering::SeqCst) {
                    return Err("Operation cancelled".to_string());
                }
            }
            let entry = entry.map_err(|e| e.to_string())?;
            let p = entry.path();
            let rel = p.strip_prefix(target).unwrap_or(p);
            let arc_name = if rel.as_os_str().is_empty() {
                root_name.to_string()
            } else {
                format!("{root_name}/{}", rel.to_string_lossy().replace('\\', "/"))
            };
            if entry.file_type().is_dir() {
                writer.add_directory(format!("{arc_name}/"), opts).map_err(|e| e.to_string())?;
                *items += 1;
                report(*bytes, *items, false);
            } else if entry.file_type().is_file() {
                writer.start_file(&arc_name, opts).map_err(|e| e.to_string())?;
                let mut f = File::open(p).map_err(|e| e.to_string())?;
                let mut buf = vec![0_u8; 262144];
                loop {
                    let n = f.read(&mut buf).map_err(|e| e.to_string())?;
                    if n == 0 {
                        break;
                    }
                    writer.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                    *bytes += n as u64;
                    report(*bytes, *items, false);
                }
                *items += 1;
                report(*bytes, *items, false);
            }
        }
    }
    writer.finish().map_err(|e| e.to_string())?;
    Ok(())
}
pub fn fs_operations_get(state: State<'_, AppState>) -> Result<Value, String> {
    let mut changed = false;
    let mut list = history(&state);
    for item in &mut list {
        let status = item.get("status").and_then(|v| v.as_str()).unwrap_or("");
        if !is_active(status) {
            continue;
        }
        let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let active_in_mem = state
            .ops
            .lock()
            .ok()
            .and_then(|m| m.get(id).cloned())
            .map(|g| !g.completed.load(Ordering::SeqCst))
            .unwrap_or(false);
        if active_in_mem {
            continue;
        }
        if let Some(m) = item.as_object_mut() {
            m.insert("status".into(), json!("failed"));
            m.insert("error".into(), json!("Operation was interrupted"));
            m.insert("finishedAt".into(), json!(now_ms()));
            m.insert("updatedAt".into(), json!(now_ms()));
            changed = true;
        }
    }
    if changed {
        state.db.set(TABLE, KEY, Value::Array(list.clone()));
        let _ = state.db.flush_table(TABLE);
    }
    list.sort_by(|a, b| {
        b.get("startedAt").and_then(|v| v.as_u64()).unwrap_or(0)
            .cmp(&a.get("startedAt").and_then(|v| v.as_u64()).unwrap_or(0))
    });
    let mut out: Vec<Value> = list.iter().filter(|x| is_active(x.get("status").and_then(|v| v.as_str()).unwrap_or(""))).cloned().collect();
    out.extend(list.into_iter().filter(|x| !is_active(x.get("status").and_then(|v| v.as_str()).unwrap_or(""))).take(12));
    Ok(json!({ "operations": out }))
}
pub fn fs_operations_post(state: State<'_, AppState>, body: Value) -> Result<Value, String> {
    if body.get("clearFinished").and_then(|v| v.as_bool()) == Some(true) {
        let kept: Vec<Value> = history(&state)
            .into_iter()
            .filter(|x| is_active(x.get("status").and_then(|v| v.as_str()).unwrap_or("")))
            .collect();
        state.db.set(TABLE, KEY, Value::Array(kept));
        state.db.flush_table(TABLE).map_err(|e| e.to_string())?;
        return Ok(json!({ "ok": true }));
    }
    let Some(list) = body.get("operations").and_then(|v| v.as_array()) else {
        return Err("Invalid operation list".to_string());
    };
    let mut flush = false;
    for raw in list {
        let Some(id) = raw.get("id").and_then(|v| v.as_str()) else { continue };
        if id.is_empty() || id.len() > 128 {
            continue;
        }
        let mut rec = raw.clone();
        if let Some(m) = rec.as_object_mut() {
            m.insert("updatedAt".into(), json!(now_ms()));
        }
        let status = rec.get("status").and_then(|v| v.as_str()).unwrap_or("");
        if !is_active(status) {
            flush = true;
        }
        save_record(&state, rec, false);
    }
    if flush {
        let _ = state.db.flush_table(TABLE);
    }
    Ok(json!({ "ok": true }))
}
pub fn fs_suggest(dir: String, name: String, directory: Option<bool>) -> Result<Value, String> {
    if dir.is_empty() || !valid_name(&name) {
        return Err("Invalid destination or name".to_string());
    }
    let is_dir = directory.unwrap_or(false);
    if is_remote(&dir) {
        let st = stat_any(&dir)?.ok_or_else(|| "Destination is not a directory".to_string())?;
        if !st.0 {
            return Err("Destination is not a directory".to_string());
        }
        return Ok(json!({ "name": unique_remote_name(&dir, &name, is_dir)? }));
    }
    let st = fs::metadata(&dir).map_err(|e| e.to_string())?;
    if !st.is_dir() {
        return Err("Destination is not a directory".to_string());
    }
    let p = unique_path(Path::new(&dir), &name, is_dir);
    Ok(json!({ "name": p.file_name().and_then(|n| n.to_str()).unwrap_or(&name) }))
}
pub fn fs_control(app: AppHandle, state: State<'_, AppState>, id: String, action: String) -> Result<Value, String> {
    if id.is_empty() || id.len() > 128 {
        return Err("Invalid operation id".to_string());
    }
    let gate = state
        .ops
        .lock()
        .ok()
        .and_then(|m| m.get(&id).cloned())
        .ok_or_else(|| "Operation not found".to_string())?;
    if gate.completed.load(Ordering::SeqCst) {
        return Err("Operation has already finished".to_string());
    }
    match action.as_str() {
        "pause" => {
            if gate.cancelled.load(Ordering::SeqCst) {
                return Err("Operation is being cancelled".to_string());
            }
            gate.paused.store(true, Ordering::SeqCst);
            emit_progress(&app, &state, Some(&id), json!({ "status": "paused" }));
        }
        "resume" => {
            if gate.cancelled.load(Ordering::SeqCst) {
                return Err("Operation is being cancelled".to_string());
            }
            gate.paused.store(false, Ordering::SeqCst);
            gate.wake();
            emit_progress(&app, &state, Some(&id), json!({ "status": "running" }));
        }
        "cancel" => {
            gate.cancelled.store(true, Ordering::SeqCst);
            gate.paused.store(false, Ordering::SeqCst);
            gate.wake();
            emit_progress(&app, &state, Some(&id), json!({ "status": "cancelling" }));
        }
        _ => return Err("Invalid operation control".to_string()),
    }
    Ok(json!({ "ok": true }))
}
pub async fn fs_action(app: AppHandle, state: State<'_, AppState>, body: Value) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let action = body.get("action").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let targets: Vec<String> = match body.get("paths").and_then(|v| v.as_array()) {
            Some(arr) => arr.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
            None => body.get("path").and_then(|v| v.as_str()).map(|s| vec![s.to_string()]).unwrap_or_default(),
        };
        let dest = body.get("destPath").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let name = body.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let res_mode = body.get("conflictResolution").and_then(|v| v.as_str()).map(String::from);
        let choices = body.get("conflictChoices").and_then(|v| v.as_object()).cloned();
        let op_id = body.get("operationId").and_then(|v| v.as_str()).filter(|s| !s.is_empty() && s.len() <= 128).map(String::from);
        let gate = op_id.as_deref().map(|id| gate_for(&st, id));

        if let (Some(id), Some(g)) = (op_id.as_deref(), gate.as_ref()) {
            g.started.store(true, Ordering::SeqCst);
            let rec = json!({
                "id": id, "action": action, "paths": targets, "status": "running",
                "title": format!("{action} {}", targets.len()), "details": "",
                "startedAt": now_ms(), "updatedAt": now_ms(),
                "bytesTransferred": 0, "totalBytes": Value::Null, "completedItems": 0, "totalItems": targets.len(),
            });
            save_record(&st, rec, true);
        }

        let mut last_at = 0_u64;
        let totals = Arc::new(std::sync::Mutex::new((None::<u64>, targets.len() as u64)));
        let totals_r = Arc::clone(&totals);
        let mut report = |bt: u64, ci: u64, force: bool| {
            let now = now_ms();
            if !force && now.saturating_sub(last_at) < 100 {
                return;
            }
            last_at = now;
            let (tb, ti) = *totals_r.lock().unwrap();
            emit_progress(&app, &st, op_id.as_deref(), json!({
                "bytesTransferred": bt,
                "totalBytes": tb,
                "completedItems": ci,
                "totalItems": ti,
            }));
        };
        let set_totals = |tb: Option<u64>, ti: u64| {
            *totals.lock().unwrap() = (tb, ti);
        };

        let result: Result<Value, String> = (|| {
            if action.is_empty() || targets.is_empty() {
                return Err("Missing action or path".to_string());
            }
            let choice_for = |p: &str| -> Option<(String, Option<String>)> {
                if let Some(c) = choices.as_ref().and_then(|m| m.get(p)) {
                    let r = c.get("resolution").and_then(|v| v.as_str())?.to_string();
                    let n = c.get("name").and_then(|v| v.as_str()).map(String::from);
                    return Some((r, n));
                }
                res_mode.as_ref().map(|r| (r.clone(), None))
            };

            if action == "copy-temp" {
                let p = &targets[0];
                if !is_remote(p) {
                    return Ok(json!({ "ok": true, "tempPath": p }));
                }
                let (is_dir, is_file, size) = stat_any(p)?.ok_or_else(|| format!("ENOENT: {p}"))?;
                if is_dir || !is_file {
                    return Err("Item is not a file".to_string());
                }
                set_totals(Some(size), 1);
                report(0, 0, true);
                if let Some(c) = cached_remote(p, size) {
                    report(size, 1, true);
                    return Ok(json!({ "ok": true, "tempPath": c.to_string_lossy(), "cached": true }));
                }
                let tmp = fetch_remote(p, gate.as_deref(), |sent, _| report(sent, 0, false))?;
                report(size, 1, true);
                return Ok(json!({ "ok": true, "tempPath": tmp.to_string_lossy(), "cached": false }));
            }

            if matches!(action.as_str(), "copy" | "move" | "link") {
                if dest.is_empty() {
                    return Err("Missing destination path".to_string());
                }
                let dest_st = stat_any(&dest)?.ok_or_else(|| "Destination is not a directory".to_string())?;
                if !dest_st.0 {
                    return Err("Destination is not a directory".to_string());
                }
                let mut conflicts = Vec::new();
                for p in &targets {
                    let bn = Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or("");
                    let dst = join_any(&dest, bn);
                    if action == "move" && Path::new(p) == Path::new(&dst) {
                        continue;
                    }
                    if let Some((ex_dir, _, _)) = stat_any(&dst)? {
                        let (src_dir, _, _) = stat_any(p)?.ok_or_else(|| format!("ENOENT: {p}"))?;
                        let sug = unique_any(&dest, bn, src_dir)?;
                        let sug_name = Path::new(&sug).file_name().and_then(|n| n.to_str()).unwrap_or(bn);
                        if choice_for(p).is_none() {
                            conflicts.push(json!({
                                "name": bn, "sourcePath": p, "destinationPath": dst,
                                "sourceIsDirectory": src_dir, "existingIsDirectory": ex_dir,
                                "suggestedName": sug_name,
                            }));
                        }
                    }
                }
                if !conflicts.is_empty() {
                    return Err(json!({ "status": 409, "error": "Destination name conflict", "conflicts": conflicts }).to_string());
                }
                if action == "copy" || (action == "move" && (is_remote(&dest) || targets.iter().any(|t| is_remote(t)))) {
                    let (mut tb, mut ti) = (0_u64, 0_u64);
                    for p in &targets {
                        if choice_for(p).map(|(r, _)| r == "skip").unwrap_or(false) {
                            continue;
                        }
                        measure_any(p, &mut tb, &mut ti)?;
                    }
                    set_totals(Some(tb), ti);
                    report(0, 0, true);
                }
            }

            if action == "compress" {
                let mut staged = Vec::new();
                for t in &targets {
                    staged.push(if is_remote(t) { fetch_remote(t, gate.as_deref(), |_, _| {})? } else { PathBuf::from(t) });
                }
                let parent = Path::new(&targets[0]).parent().unwrap_or_else(|| Path::new("/"));
                let out_name = if targets.len() == 1 {
                    format!("{}.zip", Path::new(&targets[0]).file_name().and_then(|n| n.to_str()).unwrap_or("archive"))
                } else {
                    format!("Archive_{}.zip", now_ms())
                };
                let (mut tb, mut ti) = (0_u64, 0_u64);
                for s in &staged {
                    measure_local(s, &mut tb, &mut ti)?;
                }
                set_totals(Some(tb), ti);
                report(0, 0, true);
                let local_out = parent.join(&out_name);
                let (mut bt, mut ci) = (0_u64, 0_u64);
                create_zip(&staged, &local_out, gate.as_deref(), &mut bt, &mut ci, &mut report)?;
                report(bt, ci, true);
                return Ok(json!({ "ok": true }));
            }

            if action == "extract" {
                let mode = body.get("mode").and_then(|v| v.as_str()).unwrap_or("folder");
                let override_dest = body.get("destPath").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()).map(PathBuf::from);
                let mut items = Vec::new();
                for src in &targets {
                    if !is_archive_path(src) {
                        return Err(format!("Unsupported archive format: {src}"));
                    }
                    let local = if is_remote(src) { fetch_remote(src, gate.as_deref(), |_, _| {})? } else { PathBuf::from(src) };
                    let (entries, _) = list_archive(&local.to_string_lossy())?;
                    items.push((src.clone(), local, entries));
                }
                set_totals(None, items.iter().map(|(_, _, e)| e.len().max(1) as u64).sum());
                report(0, 0, true);
                let mut done = 0_u64;
                for (src, local, entries) in items {
                    let count = entries.len().max(1) as u64;
                    let bn = Path::new(&src).file_stem().and_then(|n| n.to_str()).unwrap_or("Extracted");
                    let par = override_dest
                        .as_deref()
                        .unwrap_or_else(|| Path::new(&src).parent().unwrap_or_else(|| Path::new("/")));
                    let dst = match mode {
                        "here" => par.to_path_buf(),
                        "smart" => {
                            let mut tops = HashSet::new();
                            let mut all_nested = !entries.is_empty();
                            for e in &entries {
                                let trimmed = e.trim_start_matches("./");
                                let is_dir_entry = trimmed.ends_with('/');
                                let p = trimmed.trim_matches('/');
                                if p.is_empty() {
                                    continue;
                                }
                                if let Some((first, _)) = p.split_once('/') {
                                    tops.insert(first.to_string());
                                } else {
                                    tops.insert(p.to_string());
                                    if !is_dir_entry {
                                        all_nested = false;
                                    }
                                }
                            }
                            if all_nested && tops.len() == 1 {
                                par.to_path_buf()
                            } else {
                                unique_path(par, bn, true)
                            }
                        }
                        _ => unique_path(par, bn, true),
                    };
                    fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
                    extract_archive_entries(&local.to_string_lossy(), None, &dst)?;
                    done += count;
                    report(0, done, true);
                }
                return Ok(json!({ "ok": true }));
            }

            let mut skipped = Vec::new();
            let (mut bytes, mut items) = (0_u64, 0_u64);
            for p in &targets {
                if matches!(action.as_str(), "copy" | "move" | "link") {
                    let bn = Path::new(p).file_name().and_then(|n| n.to_str()).unwrap_or("");
                    let mut dst = join_any(&dest, bn);
                    if action == "move" && Path::new(p) == Path::new(&dst) {
                        skipped.push(p.clone());
                        continue;
                    }
                    if let Some((ex_dir, _, _)) = stat_any(&dst)? {
                        let Some((res_kind, ren_name)) = choice_for(p) else {
                            return Err("Destination name conflict".to_string());
                        };
                        match res_kind.as_str() {
                            "skip" => {
                                skipped.push(p.clone());
                                continue;
                            }
                            "rename" => {
                                let (src_dir, _, _) = stat_any(p)?.ok_or_else(|| format!("ENOENT: {p}"))?;
                                dst = match ren_name {
                                    Some(n) if valid_name(&n) => avail_any(&dest, &n, src_dir)?,
                                    _ => unique_any(&dest, bn, src_dir)?,
                                };
                            }
                            "replace" => {
                                let same = (!is_remote(p) && !is_remote(&dst) && same_local_path(Path::new(p), Path::new(&dst)))
                                    || p.trim_end_matches('/') == dst.trim_end_matches('/');
                                if same {
                                    skipped.push(p.clone());
                                    continue;
                                }
                                rm_any(&dst)?;
                            }
                            "write" => {
                                let same = (!is_remote(p) && !is_remote(&dst) && same_local_path(Path::new(p), Path::new(&dst)))
                                    || p.trim_end_matches('/') == dst.trim_end_matches('/');
                                if same {
                                    skipped.push(p.clone());
                                    continue;
                                }
                                let (src_dir, _, _) = stat_any(p)?.ok_or_else(|| format!("ENOENT: {p}"))?;
                                if src_dir && ex_dir {
                                    copy_any(p, &dst, true, gate.as_deref(), &mut bytes, &mut items, &mut report)?;
                                    if action == "move" {
                                        rm_any(p)?;
                                    }
                                    continue;
                                }
                                rm_any(&dst)?;
                            }
                            _ => {}
                        }
                    }
                    if action == "copy" {
                        copy_any(p, &dst, false, gate.as_deref(), &mut bytes, &mut items, &mut report)?;
                    } else if action == "move" {
                        if is_net_path(p) && is_net_path(&dest) && move_net_same_host(p, &dst)? {
                            items += 1;
                            report(bytes, items, false);
                            continue;
                        }
                        let cross = is_remote(p) || is_remote(&dest);
                        if cross {
                            copy_any(p, &dst, false, gate.as_deref(), &mut bytes, &mut items, &mut report)?;
                            rm_any(p)?;
                        } else if fs::rename(p, &dst).is_err() {
                            copy_any(p, &dst, false, gate.as_deref(), &mut bytes, &mut items, &mut report)?;
                            rm_any(p)?;
                        } else {
                            items += 1;
                            report(bytes, items, false);
                        }
                    } else {
                        #[cfg(unix)]
                        std::os::unix::fs::symlink(p, &dst).map_err(|e| e.to_string())?;
                        #[cfg(windows)]
                        {
                            let res = if Path::new(p).is_dir() {
                                std::os::windows::fs::symlink_dir(p, &dst)
                            } else {
                                std::os::windows::fs::symlink_file(p, &dst)
                            };
                            res.map_err(|e| e.to_string())?;
                        }
                        items += 1;
                        report(bytes, items, false);
                    }
                    continue;
                }
                match action.as_str() {
                    "new-folder" => {
                        if is_remote(p) { mkdir_remote(p, &name)?; } else { fs::create_dir(Path::new(p).join(&name)).map_err(|e| e.to_string())?; }
                    }
                    "new-file" => {
                        if is_remote(p) { new_file_remote(p, &name)?; } else { File::create_new(Path::new(p).join(&name)).map_err(|e| e.to_string())?; }
                    }
                    "rename" => {
                        if is_remote(p) { rename_remote(p, &name)?; } else {
                            let par = Path::new(p).parent().unwrap_or_else(|| Path::new("/"));
                            fs::rename(p, par.join(&name)).map_err(|e| e.to_string())?;
                        }
                    }
                    "trash" => {
                        let cfg = st.db.get("config", "general").unwrap_or(Value::Null);
                        let mode_key = |k: &str| cfg.get(k).and_then(|v| v.as_str()).unwrap_or("device").to_string();
                        if is_mtp_path(p) {
                            if mode_key("trashModeMtp") == "host" {
                                let tmp = fetch_mtp_file(p, gate.as_deref(), |_, _| {})?;
                                move_to_host_trash_with_meta(&tmp, p)?;
                                delete_mtp(p)?;
                            } else {
                                trash_mtp_device(p)?;
                            }
                        } else if is_adb_path(p) {
                            if mode_key("trashModeAdb") == "host" {
                                let stage = std::env::temp_dir().join(format!("files-adb-trash-{}", now_ms()));
                                let pulled = pull_adb_any(p, &stage)?;
                                let res = move_to_host_trash_with_meta(&pulled, p);
                                let _ = fs::remove_dir_all(&stage);
                                res?;
                                delete_adb(p)?;
                            } else {
                                trash_adb_device(p)?;
                            }
                        } else if is_net_path(p) {
                            return Err("Network hosts do not support Trash. Use Delete permanently (Shift+Del).".to_string());
                        } else {
                            let dmode = mode_key("trashModeDrives");
                            move_to_trash_with_mode(p, &dmode)?;
                        }
                    }
                    "restore" => { restore_from_trash(p)?; }
                    "delete-permanent" => { rm_any(p)?; }
                    "duplicate" => {
                        let par = parent_any(p);
                        let is_d = stat_any(p)?.map(|(d, _, _)| d).unwrap_or(false);
                        let pp = Path::new(p.trim_end_matches('/'));
                        let stem = pp.file_stem().and_then(|n| n.to_str()).unwrap_or("item");
                        let ext = if is_d { String::new() } else { pp.extension().and_then(|n| n.to_str()).map(|s| format!(".{s}")).unwrap_or_default() };
                        let copy_dst = avail_any(&par, &format!("{stem} (copy){ext}"), is_d)?;
                        copy_any(p, &copy_dst, true, gate.as_deref(), &mut bytes, &mut items, &mut report)?;
                    }
                    _ => return Err(format!("Unknown action: {action}")),
                }
                if action != "duplicate" {
                    items += 1;
                    report(bytes, items, false);
                }
            }
            Ok(json!({ "ok": true, "skipped": skipped }))
        })();

        match &result {
            Ok(_) => finish_op(&app, &st, op_id.as_deref(), "completed"),
            Err(e) => {
                if let Some(g) = &gate {
                    *g.error.lock().unwrap() = Some(e.clone());
                }
                let st_label = if e.contains("cancelled") { "cancelled" } else if e.contains("\"status\":409") { "waiting" } else { "failed" };
                finish_op(&app, &st, op_id.as_deref(), st_label);
            }
        }
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

fn defaults_path() -> PathBuf {
    home_dir().join(".explorer-defaults.json")
}

fn read_defaults() -> Value {
    fs::read_to_string(defaults_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}))
}
pub fn defaults_get() -> Result<Value, String> {
    Ok(read_defaults())
}
pub fn defaults_post(body: Value) -> Result<Value, String> {
    let ext = body.get("ext").and_then(|v| v.as_str()).unwrap_or("").trim().trim_start_matches('.').to_ascii_lowercase();
    if ext.is_empty() {
        return Err("Missing extension".to_string());
    }
    let mut defs = read_defaults().as_object().cloned().unwrap_or_default();
    if let Some(apps) = body.get("apps").and_then(|v| v.as_array()) {
        if apps.is_empty() {
            defs.remove(&ext);
        } else {
            defs.insert(ext, Value::Array(apps.clone()));
        }
    } else if let Some(one) = body.get("app") {
        let one_id = one.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let mut list = vec![one.clone()];
        if let Some(prev) = defs.get(&ext).and_then(|v| v.as_array()) {
            for a in prev {
                if a.get("id").and_then(|v| v.as_str()).unwrap_or("") != one_id {
                    list.push(a.clone());
                }
            }
        }
        defs.insert(ext, Value::Array(list));
    } else {
        defs.remove(&ext);
    }
    let out = Value::Object(defs);
    fs::write(defaults_path(), serde_json::to_string_pretty(&out).unwrap_or_default()).map_err(|e| e.to_string())?;
    Ok(out)
}

fn desktop_apps(dirs: &[PathBuf], filter_mime: Option<&str>) -> Vec<Value> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if !file_name.ends_with(".desktop") {
                continue;
            }
            let Ok(txt) = fs::read_to_string(entry.path()) else { continue };
            if txt.lines().any(|l| l.trim() == "NoDisplay=true") {
                continue;
            }
            if let Some(m) = filter_mime {
                if !m.is_empty() && !txt.contains(m) {
                    continue;
                }
            }
            let name = txt.lines().find_map(|l| l.strip_prefix("Name=")).map(|s| s.trim());
            let exec = txt.lines().find_map(|l| l.strip_prefix("Exec=")).map(|s| s.trim());
            if let (Some(n), Some(e)) = (name, exec) {
                if seen.insert(n.to_string()) {
                    let clean: String = e
                        .split_whitespace()
                        .filter(|tok| !matches!(*tok, "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%i" | "%c" | "%k" | "%v" | "%m"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    out.push(json!({ "id": file_name, "name": n, "command": clean }));
                }
            }
        }
    }
    out
}
pub async fn apps_list() -> Result<Value, String> {
    tokio::task::spawn_blocking(|| {
        if cfg!(target_os = "windows") {
            let out = Command::new("powershell")
                .args(["-NoProfile", "-Command", "Get-StartApps | Select-Object Name, AppID | ConvertTo-Json -Compress"])
                .output()
                .map_err(|e| e.to_string())?;
            let text = String::from_utf8_lossy(&out.stdout);
            let parsed: Value = serde_json::from_str(text.trim()).unwrap_or(json!([]));
            let rows = match parsed {
                Value::Array(a) => a,
                o @ Value::Object(_) => vec![o],
                _ => Vec::new(),
            };
            let mut apps: Vec<Value> = rows
                .into_iter()
                .filter_map(|i| {
                    let name = i.get("Name").and_then(|v| v.as_str())?;
                    let id = i.get("AppID").and_then(|v| v.as_str())?;
                    Some(json!({ "id": id, "name": name, "command": format!("shell:AppsFolder\\{id}") }))
                })
                .collect();
            apps.sort_by(|a, b| {
                a.get("name").and_then(|v| v.as_str()).unwrap_or("")
                    .cmp(b.get("name").and_then(|v| v.as_str()).unwrap_or(""))
            });
            return Ok(json!({ "apps": apps }));
        }
        let dirs = vec![
            PathBuf::from("/usr/share/applications"),
            home_dir().join(".local/share/applications"),
        ];
        let mut apps = desktop_apps(&dirs, None);
        apps.sort_by(|a, b| {
            a.get("name").and_then(|v| v.as_str()).unwrap_or("")
                .cmp(b.get("name").and_then(|v| v.as_str()).unwrap_or(""))
        });
        Ok(json!({ "apps": apps }))
    })
    .await
    .map_err(|e| e.to_string())?
}
pub async fn open_with_list(path: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let archive = parse_archive_path(&path);
        let lookup = archive.as_ref().map(|a| a.entry_path.as_str()).unwrap_or(path.as_str());
        if cfg!(target_os = "windows") {
            let ext = Path::new(lookup).extension().and_then(|e| e.to_str()).unwrap_or("");
            let mut apps = Vec::new();
            if !ext.is_empty() {
                let assoc = Command::new("cmd").args(["/c", "assoc", &format!(".{ext}")]).output().ok();
                let prog = assoc
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                    .and_then(|s| s.split_once('=').map(|(_, p)| p.trim().to_string()))
                    .unwrap_or_default();
                if !prog.is_empty() {
                    let ftype = Command::new("cmd").args(["/c", "ftype", &prog]).output().ok();
                    let exe = ftype
                        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                        .and_then(|s| s.split_once('=').map(|(_, e)| e.trim().to_string()))
                        .unwrap_or_default();
                    if !exe.is_empty() {
                        apps.push(json!({ "id": prog, "name": prog, "command": exe }));
                    }
                }
            }
            return Ok(json!({ "apps": apps }));
        }
        let mime = if archive.is_some() {
            let ext = Path::new(lookup).extension().and_then(|e| e.to_str()).unwrap_or("");
            crate::state::mime_from_ext(ext).to_string()
        } else {
            Command::new("xdg-mime")
                .args(["query", "filetype", &path])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_default()
        };
        let mut apps = if is_ssh_net_path(&path) {
            ssh_remote_open_apps(&path)
        } else {
            Vec::new()
        };
        let dirs = vec![
            PathBuf::from("/usr/share/applications"),
            home_dir().join(".local/share/applications"),
        ];
        let filter = if mime.is_empty() || mime == "application/octet-stream" || is_ssh_net_path(&path) { None } else { Some(mime.as_str()) };
        apps.extend(desktop_apps(&dirs, filter));
        Ok(json!({ "apps": apps }))
    })
    .await
    .map_err(|e| e.to_string())?
}

const TERMINALS: [(&str, &str); 26] = [
    ("wt", "Windows Terminal"),
    ("pwsh", "PowerShell"),
    ("powershell", "Windows PowerShell"),
    ("cmd", "Command Prompt"),
    ("kitty", "Kitty"),
    ("ghostty", "Ghostty"),
    ("alacritty", "Alacritty"),
    ("wezterm", "WezTerm"),
    ("foot", "Foot"),
    ("rio", "Rio"),
    ("warp-terminal", "Warp"),
    ("ptyxis", "Ptyxis"),
    ("gnome-terminal", "GNOME Terminal"),
    ("konsole", "Konsole"),
    ("xfce4-terminal", "Xfce Terminal"),
    ("tilix", "Tilix"),
    ("terminator", "Terminator"),
    ("mate-terminal", "MATE Terminal"),
    ("lxterminal", "LXTerminal"),
    ("qterminal", "QTerminal"),
    ("sakura", "Sakura"),
    ("urxvt", "rxvt-unicode"),
    ("rxvt-unicode", "rxvt-unicode"),
    ("st", "st"),
    ("xterm", "XTerm"),
    ("xdg-terminal-exec", "System Default (xdg-terminal-exec)"),
];

fn has_bin(bin: &str) -> bool {
    if bin.is_empty() {
        return false;
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for p in std::env::split_paths(&paths) {
            if p.join(bin).is_file() {
                return true;
            }
            #[cfg(windows)]
            for ext in ["exe", "cmd", "bat"] {
                if p.join(format!("{bin}.{ext}")).is_file() {
                    return true;
                }
            }
        }
    }
    false
}

fn general_config(state: &AppState) -> (String, Vec<String>) {
    let cfg = state.db.get("config", "general").unwrap_or(Value::Null);
    let pref = cfg
        .get("preferredTerminal")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let order = cfg
        .get("terminalOrder")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    (pref, order)
}

fn installed_terminals(order: &[String]) -> Vec<Value> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for id in order {
        if has_bin(id) && seen.insert(id.clone()) {
            let name = TERMINALS
                .iter()
                .find(|(b, _)| b == id)
                .map(|(_, n)| *n)
                .unwrap_or(id.as_str());
            found.push(json!({ "id": id, "name": name, "bin": id }));
        }
    }
    for (bin, name) in TERMINALS {
        if has_bin(bin) && seen.insert(bin.to_string()) {
            found.push(json!({ "id": bin, "name": name, "bin": bin }));
        }
    }
    if let Ok(env_term) = std::env::var("TERMINAL") {
        let bin = env_term.trim().to_string();
        if !bin.is_empty() && has_bin(&bin) && seen.insert(bin.clone()) {
            found.push(json!({ "id": bin, "name": bin, "bin": bin }));
        }
    }
    found
}
pub fn list_terminals(state: State<'_, AppState>) -> Result<Value, String> {
    let (pref, order) = general_config(&state);
    let terminals = installed_terminals(&order);
    Ok(json!({ "terminals": terminals, "preferred": pref }))
}

fn terminal_exec_args(bin: &str, dir: &str, command: &[String]) -> Vec<String> {
    let name = Path::new(bin).file_name().and_then(|n| n.to_str()).unwrap_or(bin).to_ascii_lowercase();
    let stem = name.strip_suffix(".exe").unwrap_or(&name);
    let mut args = match stem {
        "wt" => {
            let mut v = vec!["-d".into(), dir.into()];
            v.extend(command.iter().cloned());
            return v;
        }
        "pwsh" | "powershell" => {
            let mut v = vec!["-NoExit".into(), "-WorkingDirectory".into(), dir.into()];
            if !command.is_empty() {
                v.push("-Command".into());
                v.push(command.join(" "));
            }
            return v;
        }
        "cmd" => {
            let mut v = vec!["/K".into(), "cd".into(), "/d".into(), dir.into()];
            if !command.is_empty() {
                v.push("&&".into());
                v.extend(command.iter().cloned());
            }
            return v;
        }
        "kitty" => {
            let mut v = vec!["--directory".into(), dir.into()];
            v.extend(command.iter().cloned());
            return v;
        }
        "konsole" => vec!["--workdir".into(), dir.into()],
        "wezterm" => {
            let mut v = vec!["start".into(), "--cwd".into(), dir.into()];
            if !command.is_empty() {
                v.push("--".into());
                v.extend(command.iter().cloned());
            }
            return v;
        }
        "ghostty" | "gnome-terminal" | "xfce4-terminal" | "terminator" | "mate-terminal" | "lxterminal" => {
            vec![format!("--working-directory={dir}")]
        }
        "ptyxis" => {
            let mut v = vec!["--new-window".into(), "--working-directory".into(), dir.into()];
            if !command.is_empty() {
                v.push("-x".into());
                v.extend(command.iter().cloned());
            }
            return v;
        }
        "alacritty" | "foot" | "tilix" => vec!["--working-directory".into(), dir.into()],
        "qterminal" => vec!["-w".into(), dir.into()],
        "sakura" => vec!["-d".into(), dir.into()],
        "rio" => vec!["--working-dir".into(), dir.into()],
        "urxvt" | "rxvt-unicode" => vec!["-cd".into(), dir.into()],
        _ => Vec::new(),
    };
    if !command.is_empty() {
        args.push("-e".into());
        args.extend(command.iter().cloned());
    }
    args
}

fn resolve_terminal(state: &AppState, preferred: Option<&str>) -> Option<String> {
    let (saved_pref, order) = general_config(state);
    let list = installed_terminals(&order);
    preferred
        .map(str::trim)
        .filter(|s| !s.is_empty() && has_bin(s))
        .map(String::from)
        .or_else(|| {
            let s = saved_pref.trim();
            if !s.is_empty() && has_bin(s) {
                Some(s.to_string())
            } else {
                None
            }
        })
        .or_else(|| {
            list.first()
                .and_then(|v| v.get("bin").and_then(|b| b.as_str()).map(String::from))
        })
}

fn is_terminal_editor(bin: &str, id: &str) -> bool {
    let base = Path::new(bin)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(bin)
        .to_ascii_lowercase();
    let id_base = id.trim_end_matches(".desktop").to_ascii_lowercase();
    matches!(
        base.as_str(),
        "nvim" | "neovim" | "vim" | "vi" | "nano" | "micro" | "hx" | "helix" | "kak"
    ) || matches!(id_base.as_str(), "nvim" | "neovim" | "vim" | "nano" | "micro" | "helix")
}
fn spawn_reaped(mut cmd: Command) -> Result<(), String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub fn open_item(state: State<'_, AppState>, path: String, app: Option<Value>) -> Result<Value, String> {
    if is_ssh_net_path(&path) {
        if let Some(app_id) = app.as_ref().and_then(|v| v.get("id")).and_then(|v| v.as_str()) {
            if app_id.starts_with("ssh-remote:") {
                let term = resolve_terminal(&state, None);
                if open_ssh_remote_app(&path, app_id, term.as_deref())? {
                    return Ok(json!({ "ok": true }));
                }
            }
        }
    }
    let mut target = path.clone();
    if let Some(arch) = parse_archive_path(&path) {
        if arch.entry_path.is_empty() {
            return Err("Cannot open an archive root directly".to_string());
        }
        validate_archive_entries(std::slice::from_ref(&arch.entry_path))?;
        let local_arc = if is_remote(&arch.archive_path) {
            fetch_remote(&arch.archive_path, None, |_, _| {})?
        } else {
            PathBuf::from(&arch.archive_path)
        };
        let st = fs::metadata(&local_arc).map_err(|e| e.to_string())?;
        let mtime = st.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0);
        let key = &crate::state::sha256_hex(&format!("{}|{}|{}|{}", arch.archive_path, st.len(), mtime, arch.entry_path))[..20];
        let tmp_dir = std::env::temp_dir().join("files-idkMan-someRandomArchiveFile").join(key);
        let extracted = safe_join(&tmp_dir, &arch.entry_path)?;
        if !extracted.is_file() {
            fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
            extract_archive_entries(&local_arc.to_string_lossy(), Some(std::slice::from_ref(&arch.entry_path)), &tmp_dir)?;
        }
        if !extracted.is_file() {
            return Err("Cannot open a folder from an archive".to_string());
        }
        target = extracted.to_string_lossy().into_owned();
    } else if is_remote(&path) {
        target = fetch_remote(&path, None, |_, _| {})?.to_string_lossy().into_owned();
    }
    let cfg = match app {
        Some(Value::String(s)) => json!({ "command": s }),
        Some(v) => v,
        None => {
            let ext = Path::new(&target).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            let defs = read_defaults();
            match defs.get(&ext) {
                Some(Value::Array(arr)) => arr.first().cloned().unwrap_or(Value::Null),
                Some(v) => v.clone(),
                None => Value::Null,
            }
        }
    };
    let cmd = cfg.get("command").and_then(|v| v.as_str()).unwrap_or("").trim();
    let id = cfg.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
    let parts: Vec<String> = cmd
        .split_whitespace()
        .filter(|p| !matches!(*p, "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%i" | "%c" | "%k"))
        .map(String::from)
        .collect();
    let first_bin = parts.first().map(String::as_str).unwrap_or("");
    if is_terminal_editor(first_bin, id) {
        let term = resolve_terminal(&state, None)
            .ok_or_else(|| "No supported terminal emulator is installed to launch this editor".to_string())?;
        let dir = Path::new(&target)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/".to_string());
        let mut launch_cmd = if !parts.is_empty() {
            parts.clone()
        } else {
            vec![id.trim_end_matches(".desktop").to_string()]
        };
        launch_cmd.push(target.clone());
        let args = terminal_exec_args(&term, &dir, &launch_cmd);
        let mut c = Command::new(&term);
        c.args(&args).current_dir(&dir);
        spawn_reaped(c).map_err(|e| format!("Failed to launch {term}: {e}"))?;
    } else if id.ends_with(".desktop") {
        let app_id = id.trim_end_matches(".desktop");
        let mut c = Command::new("gtk-launch");
        c.args([app_id, &target]);
        spawn_reaped(c)?;
    } else if cfg!(target_os = "windows") && cmd.starts_with("shell:") {
        let mut c = Command::new("cmd");
        c.args(["/c", "start", "", cmd, &target]);
        spawn_reaped(c)?;
    } else if let Some((bin, args)) = parts.split_first() {
        let mut c = Command::new(bin);
        c.args(args).arg(&target);
        spawn_reaped(c)?;
    } else if cfg!(target_os = "windows") {
        let mut c = Command::new("cmd");
        c.args(["/c", "start", "", &target]);
        spawn_reaped(c)?;
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(&target);
        spawn_reaped(c)?;
    }
    Ok(json!({ "ok": true }))
}
pub fn run_executable(path: String) -> Result<Value, String> {
    let target = Path::new(&path);
    if !target.is_file() {
        return Err(format!("Executable not found: {path}"));
    }
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let cwd = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("/"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = fs::metadata(target) {
            let mode = meta.permissions().mode();
            if mode & 0o111 == 0 {
                let mut perms = meta.permissions();
                perms.set_mode(mode | 0o755);
                let _ = fs::set_permissions(target, perms);
            }
        }
        if matches!(ext.as_str(), "sh" | "bash") {
            let mut c = Command::new("sh");
            c.arg(target).current_dir(cwd);
            spawn_reaped(c).map_err(|e| format!("Failed to run script: {e}"))?;
        } else {
            let mut c = Command::new(target);
            c.current_dir(cwd);
            spawn_reaped(c).map_err(|e| format!("Failed to execute: {e}"))?;
        }
    }
    #[cfg(windows)]
    {
        if matches!(ext.as_str(), "bat" | "cmd") {
            let mut c = Command::new("cmd");
            c.args(["/c", &path]).current_dir(cwd);
            spawn_reaped(c).map_err(|e| format!("Failed to run script: {e}"))?;
        } else {
            let mut c = Command::new(target);
            c.current_dir(cwd);
            spawn_reaped(c).map_err(|e| format!("Failed to execute: {e}"))?;
        }
    }
    Ok(json!({ "ok": true }))
}
#[cfg(unix)]
fn runtime_mount_root() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_RUNTIME_DIR") {
        let p = PathBuf::from(xdg).join("files");
        if fs::create_dir_all(&p).is_ok() {
            return p;
        }
    }
    let uid = std::process::Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "1000".to_string());
    let run_dir = PathBuf::from(format!("/run/user/{uid}/files"));
    if fs::create_dir_all(&run_dir).is_ok() {
        return run_dir;
    }
    let fallback = std::env::temp_dir().join(format!("files-runtime-{uid}"));
    let _ = fs::create_dir_all(&fallback);
    fallback
}

#[cfg(unix)]
fn sanitize_mount_seg(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect();
    let trimmed = clean.trim_matches('_');
    if trimmed.is_empty() { "device".to_string() } else { trimmed.to_string() }
}

#[cfg(unix)]
fn is_mountpoint(p: &Path) -> bool {
    Command::new("mountpoint")
        .args(["-q", &p.to_string_lossy()])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(unix)]
fn materialize_for_terminal(raw: &str) -> Result<String, String> {
    let root = runtime_mount_root();

    if let Some(arch) = parse_archive_path(raw) {
        let local_arc = if is_remote(&arch.archive_path) {
            fetch_remote(&arch.archive_path, None, |_, _| {})?
        } else {
            PathBuf::from(&arch.archive_path)
        };
        let key = {
            use sha1::{Digest, Sha1};
            let mut h = Sha1::new();
            h.update(arch.archive_path.as_bytes());
            let hex: String = h.finalize().iter().take(6).map(|b| format!("{b:02x}")).collect();
            hex
        };
        let mdir = root.join("archive").join(key);
        if !mdir.exists() || fs::read_dir(&mdir).map(|mut d| d.next().is_none()).unwrap_or(true) {
            fs::create_dir_all(&mdir).map_err(|e| e.to_string())?;
            extract_archive_entries(&local_arc.to_string_lossy(), None, &mdir)?;
        }
        let sub = arch.entry_path.trim_start_matches('/');
        let target = if sub.is_empty() { mdir.clone() } else { safe_join(&mdir, sub)? };
        let final_dir = if target.is_file() { target.parent().unwrap_or(&mdir).to_path_buf() } else { target };
        let _ = fs::create_dir_all(&final_dir);
        return Ok(final_dir.to_string_lossy().into_owned());
    }

    if is_adb_path(raw) {
        let (dev_opt, stor_opt, rel) = resolve_adb(raw)?;
        let Some(dev) = dev_opt else {
            return Err("Select an ADB device storage to open in terminal".to_string());
        };
        let Some(stor) = stor_opt else {
            return Err(format!("__ADB_SHELL__:{}:/sdcard", dev.serial));
        };
        let safe_serial = sanitize_mount_seg(&dev.serial);
        let base = root.join("adb").join(&safe_serial);
        fs::create_dir_all(&base).map_err(|e| e.to_string())?;

        if has_bin("adbfs") {
            if !is_mountpoint(&base) {
                let mut cmd = Command::new("adbfs");
                cmd.arg(&base).env("ANDROID_SERIAL", &dev.serial);
                let _ = run_cmd_timeout(cmd, std::time::Duration::from_secs(6));
            }
            if is_mountpoint(&base) {
                let full_rem = if rel.is_empty() {
                    stor.remote.clone()
                } else {
                    format!("{}/{}", stor.remote.trim_end_matches('/'), rel)
                };
                let mut target = base.join(full_rem.trim_start_matches('/'));
                if !target.exists() && stor.remote == "/storage/emulated/0" {
                    let alt = if rel.is_empty() {
                        base.join("sdcard")
                    } else {
                        base.join("sdcard").join(&rel)
                    };
                    if alt.exists() {
                        target = alt;
                    }
                }
                if target.is_dir() {
                    return Ok(target.to_string_lossy().into_owned());
                }
                if let Some(par) = target.parent() {
                    if par.is_dir() {
                        return Ok(par.to_string_lossy().into_owned());
                    }
                }
            }
        }

        if rel.is_empty() {
            return Err(format!("__ADB_SHELL__:{}:{}", dev.serial, stor.remote));
        }

        let target_parent = {
            let mut out = base.clone();
            out.push(sanitize_mount_seg(&stor.name));
            let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty() && *p != "." && *p != "..").collect();
            for part in parts.iter().take(parts.len().saturating_sub(1)) {
                out.push(part);
            }
            out
        };
        fs::create_dir_all(&target_parent).map_err(|e| e.to_string())?;
        let pulled = pull_adb_any(raw, &target_parent)?;
        let final_dir = if pulled.is_file() {
            pulled.parent().unwrap_or(&base).to_path_buf()
        } else {
            pulled
        };
        return Ok(final_dir.to_string_lossy().into_owned());
    }

    if is_mtp_path(raw) {
        let rest = raw.trim_start_matches("/mtp/").trim_start_matches("/mtp");
        let (id, rel) = match rest.split_once('/') {
            Some((s, r)) => (s, r.trim_matches('/')),
            None => (rest.trim_matches('/'), ""),
        };
        let safe_id = sanitize_mount_seg(id);
        let base = root.join("mtp").join(&safe_id);
        let _ = fs::create_dir_all(root.join("mtp"));

        if has_bin("busctl") {
            if let Ok(urls) = crate::mtp::mtp_kio_mount_urls(raw) {
                for url in urls {
                    let mut cmd = Command::new("busctl");
                    cmd.args([
                        "--user",
                        "--timeout=10",
                        "--json=short",
                        "call",
                        "org.kde.KIOFuse",
                        "/org/kde/KIOFuse",
                        "org.kde.KIOFuse.VFS",
                        "mountUrl",
                        "s",
                        &url,
                    ]);
                    if let Ok(out) = run_cmd_timeout(cmd, std::time::Duration::from_secs(12)) {
                        if out.status.success() {
                            if let Ok(val) = serde_json::from_slice::<Value>(&out.stdout) {
                                if let Some(mounted) = val.get("data").and_then(|d| d.get(0)).and_then(|v| v.as_str()) {
                                    let local = PathBuf::from(mounted);
                                    if local.exists() {
                                        let final_dir = if local.is_file() {
                                            local.parent().unwrap_or(&local).to_path_buf()
                                        } else {
                                            local
                                        };
                                        if rel.is_empty() && (!base.exists() || base.symlink_metadata().map(|m| m.file_type().is_symlink()).unwrap_or(false)) {
                                            let _ = fs::remove_file(&base);
                                            let _ = std::os::unix::fs::symlink(&final_dir, &base);
                                        }
                                        return Ok(final_dir.to_string_lossy().into_owned());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut local_candidates = Vec::new();
        if let Some(run_parent) = root.parent() {
            local_candidates.push(run_parent.join("gvfs"));
            if let Ok(entries) = fs::read_dir(run_parent) {
                for entry in entries.flatten() {
                    let nm = entry.file_name().to_string_lossy().into_owned();
                    if nm.starts_with("kio-fuse-") {
                        let mtp_dir = entry.path().join("mtp");
                        if mtp_dir.is_dir() {
                            local_candidates.push(mtp_dir);
                        }
                    }
                }
            }
        }
        for cand_root in local_candidates {
            if let Ok(entries) = fs::read_dir(&cand_root) {
                let mtp_entries: Vec<_> = entries
                    .flatten()
                    .filter(|e| {
                        let fname = e.file_name();
                        let nm = fname.to_string_lossy();
                        nm.starts_with("mtp:") || cand_root.ends_with("mtp")
                    })
                    .collect();
                let picked = mtp_entries
                    .iter()
                    .find(|e| {
                        let nm = e.file_name().to_string_lossy().to_ascii_lowercase();
                        !id.is_empty() && nm.contains(&id.to_ascii_lowercase())
                    })
                    .or_else(|| if mtp_entries.len() == 1 { mtp_entries.first() } else { None });
                if let Some(entry) = picked {
                    let _ = fs::remove_file(&base);
                    if !base.exists() {
                        let _ = std::os::unix::fs::symlink(entry.path(), &base);
                    }
                    let mut target = if base.exists() { base.clone() } else { entry.path() };
                    if !rel.is_empty() {
                        let clean_rel = rel.strip_prefix("Internal shared storage").unwrap_or(rel).trim_start_matches('/');
                        let direct = target.join(rel);
                        target = if direct.exists() {
                            direct
                        } else if !clean_rel.is_empty() {
                            let alt = target.join(clean_rel);
                            if alt.exists() { alt } else { target }
                        } else {
                            target
                        };
                    }
                    if target.exists() {
                        let final_dir = if target.is_file() { target.parent().unwrap_or(&base).to_path_buf() } else { target };
                        return Ok(final_dir.to_string_lossy().into_owned());
                    }
                }
            }
        }

        if !base.exists() {
            fs::create_dir_all(&base).map_err(|e| e.to_string())?;
        }
        let mut last_err = String::new();
        if !is_mountpoint(&base) {
            for bin in ["jmtpfs", "simple-mtpfs", "go-mtpfs"] {
                if has_bin(bin) {
                    let mut cmd = Command::new(bin);
                    cmd.arg(&base);
                    match run_cmd_timeout(cmd, std::time::Duration::from_secs(6)) {
                        Ok(out) => {
                            if is_mountpoint(&base) {
                                break;
                            }
                            let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
                            if !msg.is_empty() {
                                last_err = msg;
                            }
                        }
                        Err(e) => {
                            last_err = e;
                        }
                    }
                }
            }
        }
        if is_mountpoint(&base) {
            let target = if rel.is_empty() { base.clone() } else { base.join(rel) };
            let final_dir = if target.is_file() {
                target.parent().unwrap_or(&base).to_path_buf()
            } else if target.is_dir() {
                target
            } else {
                base.clone()
            };
            return Ok(final_dir.to_string_lossy().into_owned());
        }
        if !last_err.is_empty() {
            return Err(format!("MTP terminal mount failed ({last_err}). Switch to ADB or install gvfs-mtp / kio-fuse."));
        }
        return Err("MTP device is not mounted at /run/user for terminal access. Install jmtpfs, simple-mtpfs, gvfs-mtp, or kio-fuse (or switch to ADB).".to_string());
    }

    if raw.starts_with("/docker/") || raw == "/docker" {
        let rest = raw.trim_start_matches("/docker/").trim_start_matches("/docker");
        let (cid, rel) = match rest.split_once('/') {
            Some((c, r)) => (c, r.trim_matches('/')),
            None => (rest.trim_matches('/'), ""),
        };
        if cid.is_empty() {
            return Err("Select a container folder to open in terminal".to_string());
        }
        let base = root.join("docker").join(sanitize_mount_seg(cid));
        let target = if rel.is_empty() { base.clone() } else { base.join(rel) };
        fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        let src = format!("{cid}:/{}", if rel.is_empty() { "." } else { rel });
        let _ = Command::new("docker")
            .args(["cp", &src, &target.to_string_lossy()])
            .status();
        return Ok(target.to_string_lossy().into_owned());
    }

    let p = Path::new(raw);
    if p.is_file() {
        return Ok(p.parent().unwrap_or_else(|| Path::new("/")).to_string_lossy().into_owned());
    }
    Ok(raw.to_string())
}

#[cfg(not(unix))]
fn materialize_for_terminal(raw: &str) -> Result<String, String> {
    if is_remote(raw) || parse_archive_path(raw).is_some() || raw.starts_with("/docker") {
        return Err("Open in terminal is not available for this location on Windows".to_string());
    }
    let p = Path::new(raw);
    if p.is_file() {
        return Ok(p.parent().unwrap_or_else(|| Path::new(".")).to_string_lossy().into_owned());
    }
    Ok(raw.to_string())
}

pub fn open_terminal(state: State<'_, AppState>, path: String, preferred: Option<String>) -> Result<Value, String> {
    let chosen = resolve_terminal(&state, preferred.as_deref())
        .ok_or_else(|| "No supported terminal emulator is installed".to_string())?;
    let local_dir = match materialize_for_terminal(&path) {
        Ok(d) => d,
        Err(sentinel) if sentinel.starts_with("__ADB_SHELL__:") => {
            let rest = sentinel.trim_start_matches("__ADB_SHELL__:");
            let (serial, rem_dir) = rest.split_once(':').unwrap_or((rest, "/sdcard"));
            let home = home_dir().to_string_lossy().into_owned();
            let escaped_dir = rem_dir.replace('\'', "'\\''");
            let shell_cmd = format!("cd '{escaped_dir}' 2>/dev/null; exec sh");
            let cmd = vec![
                "adb".to_string(),
                "-s".to_string(),
                serial.to_string(),
                "shell".to_string(),
                "-t".to_string(),
                shell_cmd,
            ];
            let args = terminal_exec_args(&chosen, &home, &cmd);
            let mut c = Command::new(&chosen);
            c.args(&args).current_dir(&home);
            spawn_reaped(c).map_err(|e| format!("Failed to launch {chosen}: {e}"))?;
            return Ok(json!({ "ok": true, "terminal": chosen, "mode": "adb-shell" }));
        }
        Err(e) => return Err(e),
    };
    let args = terminal_exec_args(&chosen, &local_dir, &[]);
    let mut c = Command::new(&chosen);
    c.args(&args).current_dir(&local_dir);
    spawn_reaped(c).map_err(|e| format!("Failed to launch {chosen}: {e}"))?;
    Ok(json!({ "ok": true, "terminal": chosen, "mountedPath": local_dir }))
}
pub fn clipboard_copy(paths: Vec<String>) -> Result<Value, String> {
    if paths.is_empty() {
        return Err("No paths".to_string());
    }
    if cfg!(target_os = "windows") {
        let list = paths
            .iter()
            .map(|p| format!("'{}'", p.replace('\'', "''")))
            .collect::<Vec<_>>()
            .join(",");
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; $c = New-Object System.Collections.Specialized.StringCollection; @({list}) | ForEach-Object {{ [void]$c.Add($_) }}; [System.Windows.Forms.Clipboard]::SetFileDropList($c)"
        );
        let out = Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", &script])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
        }
        return Ok(json!({ "ok": true }));
    }
    let uris = paths
        .iter()
        .map(|p| format!("file://{}", percent_encoding::utf8_percent_encode(p, percent_encoding::CONTROLS)))
        .collect::<Vec<_>>()
        .join("\r\n")
        + "\r\n";
    let (bin, args): (&str, &[&str]) = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        ("wl-copy", &["--type", "text/uri-list"])
    } else {
        ("xclip", &["-selection", "clipboard", "-t", "text/uri-list"])
    };
    let mut child = Command::new(bin).args(args).stdin(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(uris.as_bytes());
    }
    Ok(json!({ "ok": true }))
}
pub fn upload_file(dir: String, name: String, data: Vec<u8>) -> Result<Value, String> {
    if dir.is_empty() || !valid_name(&name) {
        return Err("Invalid directory or filename".to_string());
    }
    if is_remote(&dir) {
        let tmp = std::env::temp_dir().join(format!("files-rem-up-{}-{}", std::process::id(), now_ms()));
        fs::write(&tmp, &data).map_err(|e| e.to_string())?;
        let dest = join_any(&dir, &name);
        let res = send_remote(&tmp, &dest, None, |_, _| {});
        let _ = fs::remove_file(&tmp);
        res?;
        return Ok(json!({ "ok": true, "name": name }));
    }
    let target = Path::new(&dir).join(&name);
    let mut f = File::create_new(&target).map_err(|e| e.to_string())?;
    f.write_all(&data).map_err(|e| {
        let _ = fs::remove_file(&target);
        e.to_string()
    })?;
    Ok(json!({ "ok": true, "name": name }))
}

fn filename_from_url(raw: &str) -> String {
    let fallback = format!("download-{}", now_ms());
    let parsed = match url::Url::parse(raw) {
        Ok(u) => u,
        Err(_) => return fallback,
    };
    let seg = parsed
        .path_segments()
        .and_then(|mut s| s.rfind(|part| !part.is_empty()))
        .unwrap_or("");
    if seg.is_empty() {
        return fallback;
    }
    let decoded = percent_encoding::percent_decode_str(seg)
        .decode_utf8_lossy()
        .to_string();
    let cleaned: String = decoded
        .chars()
        .map(|c| match c {
            '/' | '\\' | '\0' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        fallback
    } else {
        trimmed.chars().take(180).collect()
    }
}
pub async fn download_urls(
    app: AppHandle,
    state: State<'_, AppState>,
    urls: Vec<String>,
    dest_path: String,
    operation_id: Option<String>,
) -> Result<Value, String> {
    let st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let clean_urls: Vec<String> = urls
            .into_iter()
            .map(|u| u.trim().to_string())
            .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
            .collect();
        if clean_urls.is_empty() {
            return Err("No valid http/https URLs to download".to_string());
        }
        if dest_path.is_empty() || dest_path.contains("!/") {
            return Err("Cannot download into an archive path".to_string());
        }
        let op_id = operation_id.filter(|s| !s.is_empty() && s.len() <= 128);
        let gate = op_id.as_deref().map(|id| gate_for(&st, id));
        if let (Some(id), Some(g)) = (op_id.as_deref(), gate.as_ref()) {
            g.started.store(true, Ordering::SeqCst);
            let rec = json!({
                "id": id,
                "action": "download",
                "paths": clean_urls,
                "status": "running",
                "title": format!("Downloading {}", clean_urls.len()),
                "details": "",
                "startedAt": now_ms(),
                "updatedAt": now_ms(),
                "bytesTransferred": 0,
                "totalBytes": Value::Null,
                "completedItems": 0,
                "totalItems": clean_urls.len(),
            });
            save_record(&st, rec, true);
        }

        let total_items = clean_urls.len() as u64;
        let dest_is_remote = is_remote(&dest_path);
        let mut downloaded_paths = Vec::new();
        let mut total_done_bytes = 0_u64;
        let mut completed = 0_u64;

        let result: Result<Value, String> = (|| {
            for raw_url in &clean_urls {
                if let Some(g) = &gate {
                    if g.cancelled.load(Ordering::SeqCst) {
                        return Err("Operation cancelled".to_string());
                    }
                }
                let fname = filename_from_url(raw_url);
                let target_dst = unique_any(&dest_path, &fname, false)?;
                let local_target = if dest_is_remote {
                    std::env::temp_dir().join(format!("files-url-dl-{}-{}", std::process::id(), now_ms()))
                } else {
                    if let Some(parent) = Path::new(&target_dst).parent() {
                        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    PathBuf::from(&target_dst)
                };

                let mut child = if cfg!(target_os = "windows") {
                    let ps = format!(
                        "$ProgressPreference='SilentlyContinue'; Invoke-WebRequest -Uri '{}' -OutFile '{}' -UseBasicParsing -UserAgent 'Cavira-Files'",
                        raw_url.replace('\'', "''"),
                        local_target.to_string_lossy().replace('\'', "''")
                    );
                    Command::new("powershell")
                        .args(["-NoProfile", "-Command", &ps])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::piped())
                        .spawn()
                        .map_err(|e| e.to_string())?
                } else {
                    Command::new("curl")
                        .args([
                            "-sSL",
                            "--fail",
                            "--max-time",
                            "600",
                            "-A",
                            "Cavira-Files",
                            "-o",
                            &local_target.to_string_lossy(),
                            raw_url,
                        ])
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::piped())
                        .spawn()
                        .map_err(|e| e.to_string())?
                };

                let status = loop {
                    if let Some(g) = &gate {
                        if g.cancelled.load(Ordering::SeqCst) {
                            let _ = child.kill();
                            let _ = child.wait();
                            let _ = fs::remove_file(&local_target);
                            return Err("Operation cancelled".to_string());
                        }
                    }
                    match child.try_wait().map_err(|e| e.to_string())? {
                        Some(st_code) => break st_code,
                        None => {
                            let cur_sz = fs::metadata(&local_target).map(|m| m.len()).unwrap_or(0);
                            emit_progress(
                                &app,
                                &st,
                                op_id.as_deref(),
                                json!({
                                    "bytesTransferred": total_done_bytes + cur_sz,
                                    "completedItems": completed,
                                    "totalItems": total_items,
                                    "status": "running",
                                }),
                            );
                            std::thread::sleep(std::time::Duration::from_millis(120));
                        }
                    }
                };

                if !status.success() {
                    let mut err_buf = String::new();
                    if let Some(mut err_pipe) = child.stderr.take() {
                        let _ = err_pipe.read_to_string(&mut err_buf);
                    }
                    let _ = fs::remove_file(&local_target);
                    let msg = err_buf.trim();
                    return Err(if msg.is_empty() {
                        format!("Failed to download {raw_url}")
                    } else {
                        msg.to_string()
                    });
                }

                let file_bytes = fs::metadata(&local_target).map(|m| m.len()).unwrap_or(0);
                if dest_is_remote {
                    let send_res = send_remote(&local_target, &target_dst, gate.as_deref(), |_, _| {});
                    let _ = fs::remove_file(&local_target);
                    send_res?;
                }
                total_done_bytes += file_bytes;
                completed += 1;
                downloaded_paths.push(target_dst);
                emit_progress(
                    &app,
                    &st,
                    op_id.as_deref(),
                    json!({
                        "bytesTransferred": total_done_bytes,
                        "completedItems": completed,
                        "totalItems": total_items,
                        "status": "running",
                    }),
                );
            }
            Ok(json!({ "ok": true, "files": downloaded_paths }))
        })();

        match &result {
            Ok(_) => finish_op(&app, &st, op_id.as_deref(), "completed"),
            Err(e) => {
                if let Some(g) = &gate {
                    *g.error.lock().unwrap() = Some(e.clone());
                }
                let st_label = if e.contains("cancelled") { "cancelled" } else { "failed" };
                finish_op(&app, &st, op_id.as_deref(), st_label);
            }
        }
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

fn strip_jpeg_metadata(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(&data[0..2]);
    let mut i = 2;
    while i < data.len() {
        if data[i] != 0xFF {
            return None;
        }
        while i < data.len() && data[i] == 0xFF {
            i += 1;
        }
        if i >= data.len() {
            break;
        }
        let marker = data[i];
        i += 1;
        if marker == 0xD9 {
            out.extend_from_slice(&[0xFF, 0xD9]);
            break;
        }
        if marker == 0xDA {
            out.extend_from_slice(&[0xFF, 0xDA]);
            out.extend_from_slice(&data[i..]);
            break;
        }
        if matches!(marker, 0xD0..=0xD7 | 0x01) {
            out.extend_from_slice(&[0xFF, marker]);
            continue;
        }
        if i + 2 > data.len() {
            return None;
        }
        let seg_len = u16::from_be_bytes([data[i], data[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > data.len() {
            return None;
        }
        let drop = matches!(marker, 0xE1..=0xEF | 0xFE);
        if !drop {
            out.extend_from_slice(&[0xFF, marker]);
            out.extend_from_slice(&data[i..i + seg_len]);
        }
        i += seg_len;
    }
    Some(out)
}

fn strip_png_metadata(data: &[u8]) -> Option<Vec<u8>> {
    const SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if data.len() < 8 || &data[0..8] != SIG {
        return None;
    }
    let mut out = Vec::with_capacity(data.len());
    out.extend_from_slice(SIG);
    let mut i = 8;
    while i + 12 <= data.len() {
        let len = u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        let ctype = &data[i + 4..i + 8];
        let total = 12usize.checked_add(len)?;
        if i + total > data.len() {
            return None;
        }
        let keep = matches!(ctype, b"IHDR" | b"PLTE" | b"IDAT" | b"IEND" | b"tRNS" | b"gAMA" | b"cHRM" | b"sRGB" | b"pHYs" | b"acTL" | b"fcTL" | b"fdAT");
        if keep {
            out.extend_from_slice(&data[i..i + total]);
        }
        i += total;
        if ctype == b"IEND" {
            break;
        }
    }
    Some(out)
}

fn cleaned_output_path(src: &Path) -> PathBuf {
    let parent = src.parent().unwrap_or_else(|| Path::new("/"));
    let file_name = src.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let (stem, ext) = match file_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (file_name.to_string(), String::new()),
    };
    let primary = parent.join(format!("{stem}.cleaned{ext}"));
    if !primary.exists() {
        return primary;
    }
    for i in 1..10000 {
        let cand = parent.join(format!("{stem}.cleaned ({i}){ext}"));
        if !cand.exists() {
            return cand;
        }
    }
    primary
}

pub async fn clean_metadata(path: String) -> Result<Value, String> {
    if is_remote(&path) || parse_archive_path(&path).is_some() {
        return Err("Metadata cleaning is only supported for local files".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let src = PathBuf::from(&path);
        if !src.is_file() {
            return Err("File not found".to_string());
        }
        let dst = cleaned_output_path(&src);
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let method = if has_bin("exiftool") {
            let out = Command::new("exiftool")
                .args(["-all=", "-o"])
                .arg(&dst)
                .arg(&src)
                .output()
                .map_err(|e| e.to_string())?;
            if !out.status.success() {
                let _ = fs::remove_file(&dst);
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if err.is_empty() { "exiftool failed to clean metadata".to_string() } else { err });
            }
            "exiftool"
        } else if matches!(ext.as_str(), "jpg" | "jpeg" | "jfif") {
            let raw = fs::read(&src).map_err(|e| e.to_string())?;
            let cleaned = strip_jpeg_metadata(&raw)
                .ok_or_else(|| "Unsupported or invalid JPEG file".to_string())?;
            fs::write(&dst, cleaned).map_err(|e| e.to_string())?;
            "builtin-jpeg"
        } else if ext == "png" {
            let raw = fs::read(&src).map_err(|e| e.to_string())?;
            let cleaned = strip_png_metadata(&raw)
                .ok_or_else(|| "Unsupported or invalid PNG file".to_string())?;
            fs::write(&dst, cleaned).map_err(|e| e.to_string())?;
            "builtin-png"
        } else if has_bin("ffmpeg") && matches!(ext.as_str(), "mp4" | "m4v" | "mkv" | "mov" | "avi" | "webm" | "ogv" | "3gp" | "mp3" | "flac" | "wav" | "ogg" | "opus" | "m4a" | "aac" | "webp" | "tiff" | "tif" | "bmp" | "gif") {
            let out = Command::new("ffmpeg")
                .args(["-v", "error", "-y", "-i"])
                .arg(&src)
                .args(["-map_metadata", "-1", "-c", "copy"])
                .arg(&dst)
                .output()
                .map_err(|e| e.to_string())?;
            if !out.status.success() {
                let _ = fs::remove_file(&dst);
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if err.is_empty() { "ffmpeg failed to clean metadata".to_string() } else { err });
            }
            "ffmpeg"
        } else {
            return Err(format!("No metadata cleaner available for .{ext} — install exiftool or ffmpeg"));
        };

        let out_name = dst.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        Ok(json!({
            "ok": true,
            "path": dst.to_string_lossy().into_owned(),
            "name": out_name,
            "method": method,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}
