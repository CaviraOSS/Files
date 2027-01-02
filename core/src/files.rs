use crate::{
    adb::{fetch_adb_file, is_adb_path, list_adb_dir, read_adb_trash_info, stat_adb, summarize_adb},
    virtual_fs::{is_docker_path, is_vhd_path, list_docker_dir, list_vhd_dir},
    archive::{
        extract_archive_entries, extract_archive_entries_with_password, is_archive_path,
        list_archive_with_password, parse_archive_path,
    },
    mtp::{fetch_mtp_file, is_mtp_path, list_mtp_dir, stat_mtp, summarize_mtp},
    network::{fetch_net_file, is_net_path, list_net_dir, parent_net, stat_net},
    state::{
        AppState, OpGate, hex_encode, is_audio_ext, is_image_ext, is_video_ext, mime_from_ext, now_ms,
        sha256_hex, system_time_iso, expand_tilde,
    },
    trash::read_trash_info,
};
use md5::Md5;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use regex::Regex;
use serde_json::{Map, Value, json};
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha384, Sha512};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use crate::compat::{AppHandle, Emitter, State, http::{Request, Response, StatusCode}};
use tokio::sync::Notify;

const SKIP_DIRS: [&str; 8] = [
    "node_modules", ".git", ".cache", "dist", "build", ".svelte-kit", ".next", "target",
];

#[cfg(unix)]
fn unix_meta(meta: &fs::Metadata) -> (Option<String>, Option<u32>, Option<u32>, Option<u64>) {
    use std::os::unix::fs::MetadataExt;
    (
        Some(format!("{:o}", meta.mode() & 0o777)),
        Some(meta.uid()),
        Some(meta.gid()),
        Some(meta.ino()),
    )
}

#[cfg(not(unix))]
fn unix_meta(_meta: &fs::Metadata) -> (Option<String>, Option<u32>, Option<u32>, Option<u64>) {
    (None, None, None, None)
}

pub fn ts_mime(file: &Path, size: u64) -> &'static str {
    if size < 188 {
        return "text/typescript";
    }
    let Ok(mut f) = File::open(file) else {
        return "text/typescript";
    };
    let mut buf = vec![0_u8; size.min(576) as usize];
    let Ok(len) = f.read(&mut buf) else {
        return "text/typescript";
    };
    if len >= 377 && buf[0] == 0x47 && buf[188] == 0x47 && buf[376] == 0x47 {
        return "video/mp2t";
    }
    if len >= 389 && buf[4] == 0x47 && buf[196] == 0x47 && buf[388] == 0x47 {
        return "video/mp2t";
    }
    if len >= 188 && buf[0] == 0x47 && buf[..188].contains(&0) {
        return "video/mp2t";
    }
    "text/typescript"
}

fn meta_json(name: &str, target: &str, meta: Option<&fs::Metadata>, is_dir: bool, is_sym: bool, archive_size: Option<u64>, mime: Option<&str>) -> Value {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| format!(".{}", s.to_ascii_lowercase()))
        .unwrap_or_default();
    let is_zip = archive_size.is_some();
    let size = if is_dir {
        0
    } else if let Some(s) = archive_size {
        s
    } else {
        meta.map(|m| m.len()).unwrap_or(0)
    };
    let (perms, uid, gid, ino) = meta.map(unix_meta).unwrap_or((None, None, None, None));
    let created = meta.and_then(|m| m.created().ok()).map(system_time_iso);
    let modified = meta.and_then(|m| m.modified().ok()).map(system_time_iso);
    let accessed = meta.and_then(|m| m.accessed().ok()).map(system_time_iso);
    let mut obj = Map::new();
    obj.insert("name".into(), json!(name));
    obj.insert("path".into(), json!(target));
    obj.insert("isDirectory".into(), json!(is_dir));
    obj.insert("isFile".into(), json!(if is_zip { !is_dir } else { meta.map(|m| m.is_file()).unwrap_or(!is_dir) }));
    obj.insert("isSymbolicLink".into(), json!(if is_zip { false } else { is_sym }));
    obj.insert("size".into(), json!(size));
    obj.insert("extension".into(), json!(ext));
    if let Some(m) = mime {
        obj.insert("mime".into(), json!(m));
    }
    obj.insert("isHidden".into(), json!(name.starts_with('.')));
    obj.insert("createdAt".into(), json!(created));
    obj.insert("modifiedAt".into(), json!(modified));
    obj.insert("accessedAt".into(), json!(accessed));
    obj.insert("permissions".into(), json!(perms));
    obj.insert("uid".into(), json!(uid));
    obj.insert("gid".into(), json!(gid));
    obj.insert("inode".into(), json!(ino));
    Value::Object(obj)
}
pub async fn files_list(state: State<'_, AppState>, dir: String) -> Result<Value, String> {
    let app_st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        if let Some(arch) = parse_archive_path(&dir) {
            let orig_src = &arch.archive_path;
            let local_src = if is_mtp_path(orig_src) {
                fetch_mtp_file(orig_src, None, |_, _| {})?
            } else if is_adb_path(orig_src) {
                fetch_adb_file(orig_src, None, |_, _| {})?
            } else {
                PathBuf::from(orig_src)
            };
            let local_str = local_src.to_string_lossy().into_owned();
            let st = fs::metadata(&local_src).map_err(|e| e.to_string())?;
            if !is_archive_path(orig_src) || !st.is_file() {
                return Err("Provided path is not a supported archive file".to_string());
            }
            let cached_pw = app_st
                .archive_passwords
                .lock()
                .ok()
                .and_then(|m| m.get(orig_src).cloned());
            let (entries, sizes) = list_archive_with_password(&local_str, cached_pw.as_deref())?;
            let prefix = if arch.entry_path.is_empty() {
                String::new()
            } else {
                format!("{}/", arch.entry_path)
            };
            let mut map = HashMap::<String, Value>::new();
            for entry in entries {
                let norm = entry.replace('\\', "/");
                if !norm.starts_with(&prefix) {
                    continue;
                }
                let rest = &norm[prefix.len()..];
                if rest.is_empty() {
                    continue;
                }
                let slash = rest.find('/');
                let name = slash.map(|i| &rest[..i]).unwrap_or(rest);
                let is_dir = slash.is_some() || norm.ends_with('/');
                let key = format!("{prefix}{name}");
                let target = format!("{orig_src}!/{key}");
                let sz = if is_dir { 0 } else { *sizes.get(&key).unwrap_or(&0) };
                map.insert(name.to_string(), meta_json(name, &target, None, is_dir, false, Some(sz), None));
            }
            return Ok(Value::Array(map.into_values().collect()));
        }
        if is_mtp_path(&dir) {
            return Ok(Value::Array(list_mtp_dir(&dir)?));
        }
        if is_adb_path(&dir) {
            return Ok(Value::Array(list_adb_dir(&dir)?));
        }
        if is_docker_path(&dir) {
            return Ok(Value::Array(list_docker_dir(&dir)?));
        }
        if is_vhd_path(&dir) {
            return Ok(Value::Array(list_vhd_dir(&app_st, &dir)?));
        }
        if is_net_path(&dir) {
            return Ok(Value::Array(list_net_dir(&dir)?));
        }

        let st = fs::metadata(&dir).map_err(|e| e.to_string())?;
        if !st.is_dir() {
            return Err("Provided path is not a directory".to_string());
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let full = entry.path();
            let full_str = full.to_string_lossy().into_owned();
            let lmeta = fs::symlink_metadata(&full).ok();
            let is_sym = lmeta.as_ref().map(|m| m.file_type().is_symlink()).unwrap_or(false);
            let meta = if is_sym {
                fs::metadata(&full).ok().or(lmeta)
            } else {
                lmeta
            };
            let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            let ext = full.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            let mime = if ext == "ts" && meta.as_ref().map(|m| m.is_file()).unwrap_or(false) {
                Some(ts_mime(&full, meta.as_ref().unwrap().len()))
            } else if ext == "img" && meta.as_ref().map(|m| m.is_file()).unwrap_or(false) {
                Some(sniff_img_mime(&full))
            } else {
                None
            };
            out.push(meta_json(&name, &full_str, meta.as_ref(), is_dir, is_sym, None, mime));
        }
        Ok(Value::Array(out))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn sniff_img_mime(file: &Path) -> &'static str {
    use std::io::Seek;
    let Ok(mut f) = File::open(file) else {
        return "application/octet-stream";
    };
    let mut head = [0_u8; 32];
    let n = f.read(&mut head).unwrap_or(0);
    if n >= 8 && &head[..8] == b"\x89PNG\r\n\x1a\n" {
        return "image/png";
    }
    if n >= 3 && &head[..3] == b"\xff\xd8\xff" {
        return "image/jpeg";
    }
    if n >= 6 && (&head[..6] == b"GIF87a" || &head[..6] == b"GIF89a") {
        return "image/gif";
    }
    if n >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return "image/webp";
    }
    if n >= 2 && &head[..2] == b"BM" {
        return "image/bmp";
    }
    if n >= 4 && (&head[..4] == b"II*\x00" || &head[..4] == b"MM\x00*") {
        return "image/tiff";
    }
    if n >= 4 && &head[..4] == b"\x00\x00\x01\x00" {
        return "image/x-icon";
    }
    if n >= 12 && &head[4..8] == b"ftyp" {
        let brand = &head[8..12];
        if brand == b"avif" || brand == b"avis" {
            return "image/avif";
        }
        if brand == b"heic" || brand == b"heix" || brand == b"mif1" {
            return "image/heif";
        }
    }
    if n >= 4 && &head[..4] == b"\x3a\xff\x26\xed" {
        return "application/x-android-sparse-image";
    }
    if n >= 8 && &head[..8] == b"ANDROID!" {
        return "application/x-android-boot-image";
    }
    if n >= 4 && (&head[..4] == b"hsqs" || &head[..4] == b"sqsh") {
        return "application/x-squashfs";
    }
    if n >= 4 && &head[..4] == b"QFI\xfb" {
        return "application/x-qcow2-image";
    }
    if n >= 4 && &head[..4] == b"KDMV" {
        return "application/x-vmdk-image";
    }
    if n >= 8 && &head[..8] == b"vhdxfile" {
        return "application/x-vhdx-image";
    }
    if n >= 8 && &head[..8] == b"conectix" {
        return "application/x-vhd-image";
    }
    if n >= 14 && &head[..14] == b"<<< Oracle VM " {
        return "application/x-vdi-image";
    }
    let mut sb = [0_u8; 2];
    if f.seek(std::io::SeekFrom::Start(0x400)).is_ok() {
        let mut erofs = [0_u8; 4];
        if f.read_exact(&mut erofs).is_ok() && erofs == [0xE2, 0xE1, 0xF5, 0xE0] {
            return "application/x-erofs";
        }
    }
    if f.seek(std::io::SeekFrom::Start(0x438)).is_ok() && f.read_exact(&mut sb).is_ok() && sb == [0x53, 0xEF] {
        return "application/x-ext-image";
    }
    if f.seek(std::io::SeekFrom::Start(0x8001)).is_ok() {
        let mut iso = [0_u8; 5];
        if f.read_exact(&mut iso).is_ok() && &iso == b"CD001" {
            return "application/x-iso9660-image";
        }
    }
    if f.seek(std::io::SeekFrom::Start(0x1FE)).is_ok() && f.read_exact(&mut sb).is_ok() && sb == [0x55, 0xAA] {
        return "application/x-raw-disk-image";
    }
    "application/octet-stream"
}

fn compute_digest<D: Digest>(file: &Path) -> Result<String, String> {
    let mut f = File::open(file).map_err(|e| e.to_string())?;
    let mut hasher = D::new();
    let mut buf = [0_u8; 65536];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_encode(&hasher.finalize()))
}
pub async fn files_hash(path: String, algo: Option<String>) -> Result<Value, String> {
    let algo = algo.unwrap_or_else(|| "sha256".to_string()).to_ascii_lowercase();
    tokio::task::spawn_blocking(move || {
        let target = if is_mtp_path(&path) {
            fetch_mtp_file(&path, None, |_, _| {})?
        } else if is_adb_path(&path) {
            fetch_adb_file(&path, None, |_, _| {})?
        } else {
            PathBuf::from(&path)
        };
        let hash = match algo.as_str() {
            "md5" => compute_digest::<Md5>(&target)?,
            "sha1" => compute_digest::<Sha1>(&target)?,
            "sha256" => compute_digest::<Sha256>(&target)?,
            "sha384" => compute_digest::<Sha384>(&target)?,
            "sha512" => compute_digest::<Sha512>(&target)?,
            _ => return Err("Invalid path or algorithm".to_string()),
        };
        Ok(json!({ "hash": hash }))
    })
    .await
    .map_err(|e| e.to_string())?
}
pub async fn files_export(
    state: State<'_, AppState>,
    archive_path: String,
    entries: Option<Vec<String>>,
    dest_path: String,
) -> Result<Value, String> {
    let app_st = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        if !is_archive_path(&archive_path) || dest_path.trim().is_empty() {
            return Err("Invalid archive export request".to_string());
        }
        let local_arc = if is_mtp_path(&archive_path) {
            fetch_mtp_file(&archive_path, None, |_, _| {})?
        } else if is_adb_path(&archive_path) {
            fetch_adb_file(&archive_path, None, |_, _| {})?
        } else {
            PathBuf::from(&archive_path)
        };
        let target = expand_tilde(dest_path.trim());
        let from = fs::metadata(&local_arc).map_err(|e| e.to_string())?;
        let to = fs::metadata(&target).map_err(|e| e.to_string())?;
        if !from.is_file() {
            return Err("Archive path is not a file".to_string());
        }
        if !to.is_dir() {
            return Err("Export destination is not a directory".to_string());
        }
        let cached_pw = app_st
            .archive_passwords
            .lock()
            .ok()
            .and_then(|m| m.get(&archive_path).cloned());
        let list = if let Some(pw) = cached_pw {
            extract_archive_entries_with_password(
                &local_arc.to_string_lossy(),
                entries.as_deref(),
                Path::new(&target),
                &pw,
            )?
        } else {
            extract_archive_entries(&local_arc.to_string_lossy(), entries.as_deref(), Path::new(&target))?
        };
        Ok(json!({ "exported": list.len() }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(unix)]
fn mode_symbolic(mode: u32, is_dir: bool, is_sym: bool) -> String {
    let lead = if is_sym { 'l' } else if is_dir { 'd' } else { '-' };
    let flags = [
        (0o400, 'r'), (0o200, 'w'), (0o100, 'x'),
        (0o040, 'r'), (0o020, 'w'), (0o010, 'x'),
        (0o004, 'r'), (0o002, 'w'), (0o001, 'x'),
    ];
    let mut s = String::with_capacity(10);
    s.push(lead);
    for (bit, ch) in flags {
        s.push(if mode & bit != 0 { ch } else { '-' });
    }
    s
}

#[cfg(unix)]
fn lookup_id_name(file: &str, target: u32) -> Option<String> {
    let raw = fs::read_to_string(file).ok()?;
    for line in raw.lines() {
        let mut cols = line.split(':');
        let name = cols.next()?;
        let _pw = cols.next()?;
        let id = cols.next()?.parse::<u32>().ok()?;
        if id == target {
            return Some(name.to_string());
        }
    }
    None
}

fn dir_size_local(root: &Path) -> (u64, u64, u64, u64) {
    let (mut bytes, mut files, mut dirs, mut errors) = (0_u64, 0_u64, 0_u64, 0_u64);
    let mut stack = vec![root.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = fs::read_dir(&cur) else {
            errors += 1;
            continue;
        };
        for entry in rd {
            let Ok(entry) = entry else {
                errors += 1;
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                errors += 1;
                continue;
            };
            if meta.is_dir() {
                dirs += 1;
                stack.push(entry.path());
            } else if meta.is_file() {
                files += 1;
                bytes += meta.len();
            }
        }
    }
    (bytes, files, dirs, errors)
}

fn dir_size_remote(root: &str, is_adb: bool) -> (u64, u64, u64, u64) {
    let (mut bytes, mut files, mut dirs, mut errors) = (0_u64, 0_u64, 0_u64, 0_u64);
    let mut stack = vec![root.to_string()];
    while let Some(cur) = stack.pop() {
        let rows = if is_adb { list_adb_dir(&cur) } else { list_mtp_dir(&cur) };
        let Ok(rows) = rows else {
            errors += 1;
            continue;
        };
        for row in rows {
            let is_dir = row.get("isDirectory").and_then(|v| v.as_bool()).unwrap_or(false);
            let p = row.get("path").and_then(|v| v.as_str()).unwrap_or("");
            if is_dir {
                dirs += 1;
                if !p.is_empty() {
                    stack.push(p.to_string());
                }
            } else {
                files += 1;
                bytes += row.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            }
        }
    }
    (bytes, files, dirs, errors)
}

fn dirsize_cache_path(state: &AppState, path: &str) -> PathBuf {
    state.cache_subdir("dirsize").join(format!("{}.json", sha256_hex(path)))
}

fn dir_times_ms(target: &Path) -> (u64, u64) {
    let Ok(meta) = fs::metadata(target) else {
        return (0, 0);
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    #[cfg(unix)]
    let ctime = {
        use std::os::unix::fs::MetadataExt;
        (meta.ctime() as u64).saturating_mul(1000)
    };
    #[cfg(not(unix))]
    let ctime = mtime;
    (mtime, ctime)
}

fn read_dirsize_cache(state: &AppState, path: &str, mtime_ms: u64, ctime_ms: u64) -> Option<Value> {
    let raw = fs::read_to_string(dirsize_cache_path(state, path)).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let calc_ms = val.get("calculatedAtMs").and_then(|v| v.as_u64()).unwrap_or(0);
    let cm = val.get("dirMtimeMs").and_then(|v| v.as_u64()).unwrap_or(0);
    let cc = val.get("dirCtimeMs").and_then(|v| v.as_u64()).unwrap_or(0);
    if !is_adb_path(path) && !is_mtp_path(path) {
        if mtime_ms > cm || ctime_ms > cc || calc_ms < mtime_ms.max(ctime_ms) {
            return None;
        }
    }
    Some(json!({
        "totalBytes": val.get("totalBytes").and_then(|v| v.as_u64()).unwrap_or(0),
        "totalFiles": val.get("totalFiles").and_then(|v| v.as_u64()).unwrap_or(0),
        "totalDirs": val.get("totalDirs").and_then(|v| v.as_u64()).unwrap_or(0),
        "unreadable": val.get("unreadable").and_then(|v| v.as_u64()).unwrap_or(0),
        "calculatedAt": val.get("calculatedAt"),
        "cached": true,
    }))
}

fn write_dirsize_cache(state: &AppState, path: &str, bytes: u64, files: u64, dirs: u64, unreadable: u64, mtime_ms: u64, ctime_ms: u64) -> String {
    let calc_ms = now_ms();
    let iso = system_time_iso(std::time::SystemTime::now());
    let dir = state.cache_subdir("dirsize");
    let _ = fs::create_dir_all(&dir);
    let payload = json!({
        "path": path,
        "totalBytes": bytes,
        "totalFiles": files,
        "totalDirs": dirs,
        "unreadable": unreadable,
        "calculatedAt": iso,
        "calculatedAtMs": calc_ms,
        "dirMtimeMs": mtime_ms,
        "dirCtimeMs": ctime_ms,
    });
    let _ = fs::write(dirsize_cache_path(state, path), serde_json::to_string(&payload).unwrap_or_default());
    iso
}
pub async fn files_info(state: State<'_, AppState>, path: String, calc_size: Option<bool>) -> Result<Value, String> {
    let do_size = calc_size.unwrap_or(false);
    let st_app = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let parent = Path::new(&path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone());
        if is_adb_path(&path) {
            let st = stat_adb(&path)?.ok_or_else(|| format!("ENOENT: {path}"))?;
            let ext = if st.is_dir {
                String::new()
            } else {
                Path::new(&name).extension().and_then(|e| e.to_str()).map(|s| format!(".{}", s.to_ascii_lowercase())).unwrap_or_default()
            };
            let dir_stats = if st.is_dir {
                if do_size {
                    let (b, f, d, e) = dir_size_remote(&path, true);
                    let iso = write_dirsize_cache(&st_app, &path, b, f, d, e, 0, 0);
                    json!({ "totalBytes": b, "totalFiles": f, "totalDirs": d, "unreadable": e, "calculatedAt": iso, "cached": false })
                } else {
                    read_dirsize_cache(&st_app, &path, 0, 0).unwrap_or(Value::Null)
                }
            } else {
                Value::Null
            };
            return Ok(json!({
                "name": name, "path": path, "location": parent,
                "isDirectory": st.is_dir, "isFile": st.is_file, "isSymbolicLink": false,
                "size": st.size, "extension": ext, "isHidden": name.starts_with('.'),
                "trash": read_adb_trash_info(&path),
                "dirStats": dir_stats,
            }));
        }
        if is_mtp_path(&path) {
            let st = stat_mtp(&path)?.ok_or_else(|| format!("ENOENT: {path}"))?;
            let ext = if st.is_dir {
                String::new()
            } else {
                Path::new(&name).extension().and_then(|e| e.to_str()).map(|s| format!(".{}", s.to_ascii_lowercase())).unwrap_or_default()
            };
            let dir_stats = if st.is_dir {
                if do_size {
                    let (b, f, d, e) = dir_size_remote(&path, false);
                    let iso = write_dirsize_cache(&st_app, &path, b, f, d, e, 0, 0);
                    json!({ "totalBytes": b, "totalFiles": f, "totalDirs": d, "unreadable": e, "calculatedAt": iso, "cached": false })
                } else {
                    read_dirsize_cache(&st_app, &path, 0, 0).unwrap_or(Value::Null)
                }
            } else {
                Value::Null
            };
            return Ok(json!({
                "name": name, "path": path, "location": parent,
                "isDirectory": st.is_dir, "isFile": st.is_file, "isSymbolicLink": false,
                "size": st.size, "extension": ext, "isHidden": name.starts_with('.'),
                "trash": Value::Null,
                "dirStats": dir_stats,
            }));
        }

        if is_net_path(&path) {
            let (is_dir, is_file, size) = stat_net(&path)?.ok_or_else(|| format!("ENOENT: {path}"))?;
            let loc = parent_net(&path).unwrap_or_default();
            let ext = if is_dir {
                String::new()
            } else {
                Path::new(&name).extension().and_then(|e| e.to_str()).map(|s| format!(".{}", s.to_ascii_lowercase())).unwrap_or_default()
            };
            return Ok(json!({
                "name": name, "path": path, "location": loc,
                "isDirectory": is_dir, "isFile": is_file, "isSymbolicLink": false,
                "size": size, "extension": ext, "isHidden": name.starts_with('.'),
                "trash": Value::Null,
                "dirStats": Value::Null,
            }));
        }
        let target = PathBuf::from(&path);
        let lmeta = fs::symlink_metadata(&target).map_err(|e| e.to_string())?;
        let is_sym = lmeta.file_type().is_symlink();
        let meta = fs::metadata(&target).unwrap_or_else(|_| lmeta.clone());
        let is_dir = meta.is_dir();
        let is_file = meta.is_file();
        let target_link = if is_sym {
            fs::read_link(&target).ok().map(|p| p.to_string_lossy().into_owned())
        } else {
            None
        };
        let ext = if is_dir {
            String::new()
        } else {
            target.extension().and_then(|e| e.to_str()).map(|s| format!(".{}", s.to_ascii_lowercase())).unwrap_or_default()
        };
        let mime = if !is_dir {
            let e = ext.trim_start_matches('.');
            if e == "ts" { Some(ts_mime(&target, meta.len())) } else { Some(mime_from_ext(e)) }
        } else {
            None
        };
        #[cfg(unix)]
        let (perms_oct, perms_sym, uid, gid, owner, group, ino, nlink, dev, disk_size, ctime) = {
            use std::os::unix::fs::MetadataExt;
            let m = meta.mode() & 0o777;
            let u = meta.uid();
            let g = meta.gid();
            let ct = chrono::DateTime::from_timestamp(meta.ctime(), 0)
                .map(|dt| dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
            (
                Some(format!("{m:o}")),
                Some(mode_symbolic(m, is_dir, is_sym)),
                Some(u),
                Some(g),
                lookup_id_name("/etc/passwd", u),
                lookup_id_name("/etc/group", g),
                Some(meta.ino()),
                Some(meta.nlink()),
                Some(meta.dev()),
                Some(meta.blocks().saturating_mul(512)),
                ct,
            )
        };
        #[cfg(not(unix))]
        let (perms_oct, perms_sym, uid, gid, owner, group, ino, nlink, dev, disk_size, ctime): (Option<String>, Option<String>, Option<u32>, Option<u32>, Option<String>, Option<String>, Option<u64>, Option<u64>, Option<u64>, Option<u64>, Option<String>) =
            (None, None, None, None, None, None, None, None, None, None, None);

        let (mtime_ms, ctime_ms) = dir_times_ms(&target);
        let dir_stats = if is_dir {
            if do_size {
                let (b, f, d, e) = dir_size_local(&target);
                let iso = write_dirsize_cache(&st_app, &path, b, f, d, e, mtime_ms, ctime_ms);
                json!({ "totalBytes": b, "totalFiles": f, "totalDirs": d, "unreadable": e, "calculatedAt": iso, "cached": false })
            } else {
                read_dirsize_cache(&st_app, &path, mtime_ms, ctime_ms).unwrap_or(Value::Null)
            }
        } else {
            Value::Null
        };

        Ok(json!({
            "name": name,
            "path": path,
            "location": parent,
            "isDirectory": is_dir,
            "isFile": is_file,
            "isSymbolicLink": is_sym,
            "symlinkTarget": target_link,
            "size": if is_dir { 0 } else { meta.len() },
            "diskSize": if is_dir { Value::Null } else { json!(disk_size) },
            "extension": ext,
            "mime": mime,
            "isHidden": name.starts_with('.'),
            "readonly": meta.permissions().readonly(),
            "createdAt": meta.created().ok().map(system_time_iso),
            "modifiedAt": meta.modified().ok().map(system_time_iso),
            "accessedAt": meta.accessed().ok().map(system_time_iso),
            "changedAt": ctime,
            "permissions": perms_oct,
            "permissionsSymbolic": perms_sym,
            "uid": uid,
            "gid": gid,
            "owner": owner,
            "group": group,
            "inode": ino,
            "hardlinks": nlink,
            "deviceId": dev,
            "trash": read_trash_info(&path),
            "dirStats": dir_stats,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}
pub fn dirsize_control(state: State<'_, AppState>, id: String, action: String) -> Result<Value, String> {
    let gate = state
        .dirsize_jobs
        .lock()
        .ok()
        .and_then(|m| m.get(&id).cloned())
        .ok_or_else(|| "Job not found".to_string())?;
    match action.as_str() {
        "pause" => gate.paused.store(true, Ordering::SeqCst),
        "resume" => {
            gate.paused.store(false, Ordering::SeqCst);
            gate.wake();
        }
        "cancel" => {
            gate.cancelled.store(true, Ordering::SeqCst);
            gate.paused.store(false, Ordering::SeqCst);
            gate.wake();
        }
        _ => return Err("Invalid action".to_string()),
    }
    Ok(json!({ "ok": true }))
}
pub fn dirsize_start(app: AppHandle, state: State<'_, AppState>, id: String, path: String) -> Result<Value, String> {
    let gate = Arc::new(OpGate::new());
    if let Ok(mut map) = state.dirsize_jobs.lock() {
        map.insert(id.clone(), Arc::clone(&gate));
    }
    let st_app = state.inner().clone();
    let event = format!("dirsize:{id}");
    std::thread::spawn(move || {
        let (mut bytes, mut files, mut dirs, mut errors) = (0_u64, 0_u64, 0_u64, 0_u64);
        let mut last_emit = 0_u64;
        let is_adb = is_adb_path(&path);
        let is_mtp = is_mtp_path(&path);
        let emit_state = |status: &str, calc_at: Option<&str>, b: u64, f: u64, d: u64, e: u64| {
            let _ = app.emit(&event, json!({
                "id": id,
                "status": status,
                "totalBytes": b,
                "totalFiles": f,
                "totalDirs": d,
                "unreadable": e,
                "calculatedAt": calc_at,
                "cached": false,
            }));
        };
        let (mtime_ms, ctime_ms) = if is_adb || is_mtp { (0, 0) } else { dir_times_ms(Path::new(&path)) };
        emit_state("running", None, bytes, files, dirs, errors);

        let mut stack = vec![path.clone()];
        let mut cancelled = false;
        while let Some(cur) = stack.pop() {
            if gate.cancelled.load(Ordering::SeqCst) {
                cancelled = true;
                break;
            }
            if gate.paused.load(Ordering::SeqCst) {
                emit_state("paused", None, bytes, files, dirs, errors);
                while gate.paused.load(Ordering::SeqCst) && !gate.cancelled.load(Ordering::SeqCst) {
                    std::thread::sleep(std::time::Duration::from_millis(60));
                }
                if gate.cancelled.load(Ordering::SeqCst) {
                    cancelled = true;
                    break;
                }
                emit_state("running", None, bytes, files, dirs, errors);
            }
            if is_adb || is_mtp {
                let rows = if is_adb { list_adb_dir(&cur) } else { list_mtp_dir(&cur) };
                match rows {
                    Ok(list) => {
                        for row in list {
                            if gate.cancelled.load(Ordering::SeqCst) {
                                cancelled = true;
                                break;
                            }
                            if row.get("isDirectory").and_then(|v| v.as_bool()).unwrap_or(false) {
                                dirs += 1;
                                if let Some(p) = row.get("path").and_then(|v| v.as_str()) {
                                    stack.push(p.to_string());
                                }
                            } else {
                                files += 1;
                                bytes += row.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                            }
                            let now = now_ms();
                            if now.saturating_sub(last_emit) >= 50 {
                                last_emit = now;
                                emit_state("running", None, bytes, files, dirs, errors);
                            }
                        }
                    }
                    Err(_) => errors += 1,
                }
            } else {
                let Ok(rd) = fs::read_dir(&cur) else {
                    errors += 1;
                    continue;
                };
                for entry in rd {
                    if gate.cancelled.load(Ordering::SeqCst) {
                        cancelled = true;
                        break;
                    }
                    if gate.paused.load(Ordering::SeqCst) {
                        emit_state("paused", None, bytes, files, dirs, errors);
                        while gate.paused.load(Ordering::SeqCst) && !gate.cancelled.load(Ordering::SeqCst) {
                            std::thread::sleep(std::time::Duration::from_millis(60));
                        }
                        if gate.cancelled.load(Ordering::SeqCst) {
                            cancelled = true;
                            break;
                        }
                        emit_state("running", None, bytes, files, dirs, errors);
                    }
                    let Ok(entry) = entry else {
                        errors += 1;
                        continue;
                    };
                    let Ok(ft) = entry.file_type() else {
                        errors += 1;
                        continue;
                    };
                    if ft.is_symlink() {
                        files += 1;
                        continue;
                    }
                    if ft.is_dir() {
                        dirs += 1;
                        stack.push(entry.path().to_string_lossy().into_owned());
                    } else if ft.is_file() {
                        files += 1;
                        if let Ok(meta) = fs::symlink_metadata(entry.path()) {
                            bytes += meta.len();
                        } else {
                            errors += 1;
                        }
                    }
                    let now = now_ms();
                    if now.saturating_sub(last_emit) >= 50 {
                        last_emit = now;
                        emit_state("running", None, bytes, files, dirs, errors);
                    }
                }
            }
            let now = now_ms();
            if now.saturating_sub(last_emit) >= 50 {
                last_emit = now;
                emit_state("running", None, bytes, files, dirs, errors);
            }
        }
        if let Ok(mut map) = st_app.dirsize_jobs.lock() {
            map.remove(&id);
        }
        gate.completed.store(true, Ordering::SeqCst);
        if cancelled {
            emit_state("cancelled", None, bytes, files, dirs, errors);
        } else {
            let iso = write_dirsize_cache(&st_app, &path, bytes, files, dirs, errors, mtime_ms, ctime_ms);
            emit_state("completed", Some(&iso), bytes, files, dirs, errors);
        }
    });
    Ok(json!({ "ok": true }))
}
pub async fn files_summary(paths: Vec<String>) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let mut summaries = Vec::with_capacity(paths.len());
        for target in paths {
            if is_mtp_path(&target) {
                summaries.push(summarize_mtp(&target));
                continue;
            }
            if is_adb_path(&target) {
                summaries.push(summarize_adb(&target));
                continue;
            }
            let st = fs::metadata(&target).map_err(|e| e.to_string())?;
            if !st.is_dir() {
                summaries.push(json!({ "path": target, "contents": 0, "isDirectory": false }));
                continue;
            }
            let mut contents = 0_u64;
            let mut stack = vec![PathBuf::from(&target)];
            while let Some(cur) = stack.pop() {
                if let Ok(entries) = fs::read_dir(&cur) {
                    for entry in entries.flatten() {
                        contents += 1;
                        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                            stack.push(entry.path());
                        }
                    }
                }
            }
            summaries.push(json!({ "path": target, "contents": contents, "isDirectory": true }));
        }
        Ok(json!({ "summaries": summaries }))
    })
    .await
    .map_err(|e| e.to_string())?
}
pub async fn files_search(
    dir: String,
    query: String,
    recursive: Option<bool>,
    names: Option<bool>,
    content: Option<bool>,
    hidden: Option<bool>,
) -> Result<Value, String> {
    let needle = query.trim().to_ascii_lowercase();
    if dir.is_empty() || needle.is_empty() {
        return Ok(json!({ "files": [] }));
    }
    let rec = recursive.unwrap_or(false);
    let in_names = names.unwrap_or(true);
    let in_content = content.unwrap_or(false);
    let show_hidden = hidden.unwrap_or(true);

    tokio::task::spawn_blocking(move || {
        if is_net_path(&dir) || is_docker_path(&dir) || is_vhd_path(&dir) {
            return Ok(json!({ "files": [] }));
        }
        let st = fs::metadata(&dir).map_err(|e| e.to_string())?;
        if !st.is_dir() {
            return Err("Search root is not a directory".to_string());
        }
        let max_depth = if rec { 6 } else { 0 };
        let max_results = 200;
        let mut found = Vec::new();
        let mut stack = vec![(PathBuf::from(&dir), 0_usize)];

        while let Some((target, depth)) = stack.pop() {
            if found.len() >= max_results {
                break;
            }
            let Ok(entries) = fs::read_dir(&target) else { continue };
            for entry in entries.flatten() {
                if found.len() >= max_results {
                    break;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                if !show_hidden && name.starts_with('.') {
                    continue;
                }
                let full = entry.path();
                let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                let is_file = entry.file_type().map(|t| t.is_file()).unwrap_or(false);
                let mut matched = in_names && name.to_ascii_lowercase().contains(&needle);

                if !matched && in_content && is_file {
                    if let Ok(m) = fs::metadata(&full) {
                        if m.len() > 0 && m.len() <= 512 * 1024 {
                            if let Ok(buf) = fs::read(&full) {
                                let head = &buf[..buf.len().min(512)];
                                if !head.contains(&0) {
                                    if let Ok(txt) = std::str::from_utf8(&buf) {
                                        if txt.to_ascii_lowercase().contains(&needle) {
                                            matched = true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                if matched {
                    let lmeta = fs::symlink_metadata(&full).ok();
                    let is_sym = lmeta.as_ref().map(|m| m.file_type().is_symlink()).unwrap_or(false);
                    let meta = fs::metadata(&full).ok().or(lmeta);
                    let ext = full.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                    let mime = if ext == "ts" && is_file {
                        Some(ts_mime(&full, meta.as_ref().map(|m| m.len()).unwrap_or(0)))
                    } else {
                        None
                    };
                    found.push(meta_json(&name, &full.to_string_lossy(), meta.as_ref(), is_dir, is_sym, None, mime));
                }

                if is_dir && depth < max_depth && !SKIP_DIRS.contains(&name.as_str()) {
                    stack.push((full, depth + 1));
                }
            }
        }
        Ok(json!({ "files": found }))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn git_cmd(cwd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}
pub async fn files_git(
    dir: String,
    cmd: Option<String>,
    branch: Option<String>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        if dir.is_empty() || is_mtp_path(&dir) || is_adb_path(&dir) || parse_archive_path(&dir).is_some() {
            return Ok(json!({ "isRepo": false }));
        }
        let Ok(st) = fs::metadata(&dir) else {
            return Ok(json!({ "isRepo": false }));
        };
        if !st.is_dir() {
            return Ok(json!({ "isRepo": false }));
        }
        let Some(root_raw) = git_cmd(&dir, &["rev-parse", "--show-toplevel"]) else {
            return Ok(json!({ "isRepo": false }));
        };
        let root = root_raw.trim().to_string();
        if root.is_empty() {
            return Ok(json!({ "isRepo": false }));
        }

        let mut action_msg: Option<String> = None;
        if let Some(action) = cmd.as_deref() {
            let out = match action {
                "fetch" => {
                    let o = Command::new("git").args(["-C", &root, "fetch", "--all", "--prune"]).output().map_err(|e| e.to_string())?;
                    action_msg = Some("Fetched latest refs from remotes".to_string());
                    o
                }
                "pull" => {
                    let o = Command::new("git").args(["-C", &root, "pull", "--ff-only"]).output().map_err(|e| e.to_string())?;
                    let msg = String::from_utf8_lossy(&o.stdout).trim().lines().last().unwrap_or("Pulled latest changes").to_string();
                    action_msg = Some(msg);
                    o
                }
                "push" => {
                    let o = Command::new("git").args(["-C", &root, "push"]).output().map_err(|e| e.to_string())?;
                    action_msg = Some("Pushed commits to remote".to_string());
                    o
                }
                "checkout" => {
                    let target_b = branch.as_deref().unwrap_or("");
                    let refs = git_cmd(&root, &["for-each-ref", "--format=%(refname:short)", "refs/heads"]).unwrap_or_default();
                    let valid: Vec<&str> = refs.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
                    if !valid.contains(&target_b) {
                        return Err("Invalid local branch".to_string());
                    }
                    let o = Command::new("git").args(["-C", &root, "checkout", target_b]).output().map_err(|e| e.to_string())?;
                    action_msg = Some(format!("Switched to {target_b}"));
                    o
                }
                _ => return Err("Invalid git action".to_string()),
            };
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                let out_s = String::from_utf8_lossy(&out.stdout);
                let msg = if !err.trim().is_empty() { err.trim() } else { out_s.trim() };
                return Err(msg.lines().next().unwrap_or("Git command failed").to_string());
            }
        }

        let branch_name = git_cmd(&root, &["branch", "--show-current"]).unwrap_or_default().trim().to_string();
        let branches_raw = git_cmd(&root, &["for-each-ref", "--format=%(refname:short)", "refs/heads"]).unwrap_or_default();
        let branches: Vec<String> = branches_raw.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        let short_head = git_cmd(&root, &["rev-parse", "--short", "HEAD"]).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let detached = branch_name.is_empty() && short_head.is_some();

        let log_raw = git_cmd(&root, &["log", "-1", "--format=%H%x1f%h%x1f%an%x1f%ae%x1f%aI%x1f%ar%x1f%s%x1f%b"]);
        let parts: Vec<&str> = log_raw.as_deref().map(|s| s.trim_end().split('\x1f').collect()).unwrap_or_default();
        let pget = |i: usize| parts.get(i).copied().filter(|s| !s.is_empty()).map(String::from);

        let remote_raw = git_cmd(&root, &["remote", "-v"]).unwrap_or_default();
        let rem_re = Regex::new(r"^(\S+)\s+(\S+)\s+\((fetch|push)\)$").unwrap();
        let mut remotes_map = HashMap::<String, (Option<String>, Option<String>)>::new();
        for line in remote_raw.lines() {
            if let Some(c) = rem_re.captures(line.trim()) {
                let entry = remotes_map.entry(c[1].to_string()).or_default();
                if &c[3] == "fetch" {
                    entry.0 = Some(c[2].to_string());
                } else {
                    entry.1 = Some(c[2].to_string());
                }
            }
        }
        let remotes: Vec<Value> = remotes_map
            .into_iter()
            .map(|(name, (f, p))| json!({ "name": name, "fetch": f, "push": p }))
            .collect();

        let status_raw = git_cmd(&root, &["status", "--porcelain=v1", "-b"]).unwrap_or_default();
        let up_re = Regex::new(r"^##\s+[^.\s]+\.\.\.([^\s]+)").unwrap();
        let ah_re = Regex::new(r"ahead (\d+)").unwrap();
        let bh_re = Regex::new(r"behind (\d+)").unwrap();
        let (mut ahead, mut behind) = (0_u64, 0_u64);
        let mut upstream: Option<String> = None;
        let (mut staged, mut modified, mut untracked, mut conflicts, mut total) = (0_u64, 0_u64, 0_u64, 0_u64, 0_u64);
        for line in status_raw.lines() {
            if line.is_empty() {
                continue;
            }
            if line.starts_with("## ") {
                if let Some(c) = up_re.captures(line) {
                    upstream = Some(c[1].to_string());
                }
                if let Some(c) = ah_re.captures(line) {
                    ahead = c[1].parse().unwrap_or(0);
                }
                if let Some(c) = bh_re.captures(line) {
                    behind = c[1].parse().unwrap_or(0);
                }
                continue;
            }
            let bytes = line.as_bytes();
            if bytes.len() < 2 {
                continue;
            }
            let xy = &line[..2];
            if xy == "??" {
                untracked += 1;
            } else if xy == "UU" || xy == "AA" || xy == "DD" || xy.contains('U') {
                conflicts += 1;
            } else {
                if bytes[0] != b' ' {
                    staged += 1;
                }
                if bytes[1] != b' ' {
                    modified += 1;
                }
            }
            total += 1;
        }

        let tag = git_cmd(&root, &["describe", "--tags", "--exact-match"]).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        let commit_count = git_cmd(&root, &["rev-list", "--count", "HEAD"]).and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
        let stash_count = git_cmd(&root, &["stash", "list"]).map(|s| s.lines().filter(|l| !l.is_empty()).count() as u64).unwrap_or(0);
        let hash = pget(0);
        let short_hash = pget(1).or(short_head);
        let display_branch = if !branch_name.is_empty() {
            branch_name
        } else if detached {
            format!("detached@{}", short_hash.as_deref().unwrap_or("HEAD"))
        } else {
            "HEAD".to_string()
        };
        let subject = pget(6).unwrap_or_else(|| if hash.is_some() { String::new() } else { "No commits yet".to_string() });

        Ok(json!({
            "isRepo": true,
            "actionMessage": action_msg,
            "root": root,
            "name": Path::new(&root).file_name().and_then(|n| n.to_str()).unwrap_or(&root),
            "branch": display_branch,
            "branches": branches,
            "detached": detached,
            "upstream": upstream,
            "tag": tag,
            "ahead": ahead,
            "behind": behind,
            "hash": hash,
            "shortHash": short_hash,
            "author": pget(2),
            "email": pget(3),
            "date": pget(4),
            "relativeDate": pget(5),
            "subject": subject,
            "body": pget(7).unwrap_or_default().trim(),
            "commitCount": commit_count,
            "stashCount": stash_count,
            "dirty": { "staged": staged, "modified": modified, "untracked": untracked, "conflicts": conflicts, "total": total },
            "remotes": remotes,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}
pub fn files_watch_start(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    dir: String,
) -> Result<(), String> {
    if is_mtp_path(&dir)
        || is_adb_path(&dir)
        || is_net_path(&dir)
        || is_docker_path(&dir)
        || is_vhd_path(&dir)
        || parse_archive_path(&dir).is_some()
    {
        return Ok(());
    }
    let st = fs::metadata(&dir).map_err(|e| e.to_string())?;
    if !st.is_dir() {
        return Err("Provided path is not a directory".to_string());
    }
    let stop = Arc::new(AtomicBool::new(false));
    if let Ok(mut map) = state.watchers.lock() {
        if let Some((_, prev)) = map.insert(id.clone(), (dir.clone(), Arc::clone(&stop))) {
            prev.store(true, Ordering::SeqCst);
        }
    }
    let event_name = format!("files-watch:{id}");
    std::thread::spawn(move || {
        let app_tx = app.clone();
        let ev_tx = event_name.clone();
        let watcher_res = notify::recommended_watcher(move |res: notify::Result<Event>| {
            if let Ok(ev) = res {
                let name = ev
                    .paths
                    .first()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned());
                let kind = format!("{:?}", ev.kind);
                let _ = app_tx.emit(&ev_tx, json!({ "event": kind, "filename": name }));
            }
        });
        let Ok(mut watcher): Result<RecommendedWatcher, _> = watcher_res else {
            return;
        };
        if watcher.watch(Path::new(&dir), RecursiveMode::NonRecursive).is_err() {
            return;
        }
        while !stop.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    });
    Ok(())
}
pub async fn audio_meta(path: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let local = if is_mtp_path(&path) {
            fetch_mtp_file(&path, None, |_, _| {})?
        } else if is_adb_path(&path) {
            fetch_adb_file(&path, None, |_, _| {})?
        } else if is_net_path(&path) {
            fetch_net_file(&path, None, |_, _| {})?
        } else {
            PathBuf::from(&path)
        };
        if !local.is_file() {
            return Ok(json!({}));
        }
        let out = Command::new("ffprobe")
            .args([
                "-v", "error",
                "-print_format", "json",
                "-show_format",
                "-show_streams",
            ])
            .arg(&local)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Ok(json!({}));
        }
        let parsed: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| json!({}));
        let format = parsed.get("format");
        let stream = parsed
            .get("streams")
            .and_then(|v| v.as_array())
            .and_then(|arr| arr.iter().find(|s| s.get("codec_type").and_then(|c| c.as_str()) == Some("audio")));
        let mut tags = Map::new();
        for src in [stream.and_then(|s| s.get("tags")), format.and_then(|f| f.get("tags"))] {
            if let Some(obj) = src.and_then(|v| v.as_object()) {
                for (k, v) in obj {
                    if let Some(s) = v.as_str() {
                        let clean = s.trim();
                        if !clean.is_empty() {
                            tags.entry(k.to_ascii_lowercase()).or_insert_with(|| json!(clean));
                        }
                    }
                }
            }
        }
        let tag = |keys: &[&str]| -> Option<String> {
            for k in keys {
                if let Some(s) = tags.get(*k).and_then(|v| v.as_str()) {
                    return Some(s.to_string());
                }
            }
            None
        };
        let duration = format
            .and_then(|f| f.get("duration"))
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<f64>().ok())
            .or_else(|| stream.and_then(|s| s.get("duration")).and_then(|v| v.as_str()).and_then(|s| s.parse::<f64>().ok()));
        let bitrate = format
            .and_then(|f| f.get("bit_rate"))
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u64>().ok())
            .or_else(|| stream.and_then(|s| s.get("bit_rate")).and_then(|v| v.as_str()).and_then(|s| s.parse::<u64>().ok()));
        let sample_rate = stream
            .and_then(|s| s.get("sample_rate"))
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u64>().ok());
        let channels = stream.and_then(|s| s.get("channels")).and_then(|v| v.as_u64());
        let channel_layout = stream.and_then(|s| s.get("channel_layout")).and_then(|v| v.as_str()).map(String::from);
        let codec = stream.and_then(|s| s.get("codec_long_name").or_else(|| s.get("codec_name"))).and_then(|v| v.as_str()).map(String::from);
        let format_name = format.and_then(|f| f.get("format_long_name").or_else(|| f.get("format_name"))).and_then(|v| v.as_str()).map(String::from);
        Ok(json!({
            "title": tag(&["title"]),
            "artist": tag(&["artist"]),
            "album": tag(&["album"]),
            "albumArtist": tag(&["album_artist", "albumartist"]),
            "track": tag(&["track", "tracknumber"]),
            "disc": tag(&["disc", "discnumber"]),
            "year": tag(&["date", "year", "tyer", "tdrc"]),
            "genre": tag(&["genre"]),
            "composer": tag(&["composer"]),
            "comment": tag(&["comment", "description"]),
            "duration": duration,
            "bitrate": bitrate,
            "sampleRate": sample_rate,
            "channels": channels,
            "channelLayout": channel_layout,
            "codec": codec,
            "format": format_name,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn meta_val_to_string(v: &Value) -> Option<String> {
    match v {
        Value::Null => None,
        Value::Bool(b) => Some(if *b { "Yes".to_string() } else { "No".to_string() }),
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) => {
            let t = s.trim();
            if t.is_empty() || t.starts_with("(Binary data") {
                None
            } else {
                Some(t.to_string())
            }
        }
        Value::Array(arr) => {
            let joined: Vec<String> = arr.iter().filter_map(meta_val_to_string).collect();
            if joined.is_empty() { None } else { Some(joined.join(", ")) }
        }
        Value::Object(_) => serde_json::to_string(v).ok(),
    }
}

fn meta_group_rank(name: &str) -> usize {
    match name {
        "EXIF" | "ExifIFD" | "IFD0" | "IFD1" => 0,
        "GPS" => 1,
        "Composite" => 2,
        "XMP" | "XMP-dc" | "XMP-exif" | "XMP-tiff" | "XMP-xmp" => 3,
        "IPTC" => 4,
        "ICC_Profile" => 5,
        "PNG" | "JFIF" | "GIF" | "WebP" | "BMP" => 6,
        "PDF" => 7,
        "QuickTime" | "Track1" | "Track2" | "Matroska" | "MPEG" | "ID3" | "ID3v2" | "FLAC" | "Vorbis" | "RIFF" | "Format" | "Audio" | "Video" => 8,
        "ZIP" | "EXE" | "APK" => 9,
        "File" => 20,
        _ => 12,
    }
}

pub async fn file_metadata(path: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let local = if is_mtp_path(&path) {
            fetch_mtp_file(&path, None, |_, _| {})?
        } else if is_adb_path(&path) {
            fetch_adb_file(&path, None, |_, _| {})?
        } else if is_net_path(&path) {
            fetch_net_file(&path, None, |_, _| {})?
        } else {
            PathBuf::from(&path)
        };
        if !local.is_file() {
            return Ok(json!({ "source": null, "groups": [] }));
        }

        let skip_keys = [
            "SourceFile",
            "ExifToolVersion",
            "Directory",
            "FileName",
            "FilePermissions",
            "FileModifyDate",
            "FileAccessDate",
            "FileInodeChangeDate",
            "FileSize",
        ];

        let mut source: Option<&'static str> = None;
        let mut grouped: std::collections::BTreeMap<String, Vec<(String, String)>> =
            std::collections::BTreeMap::new();

        if let Ok(out) = Command::new("exiftool")
            .args(["-json", "-G1", "-a", "-u", "-s"])
            .arg(&local)
            .output()
        {
            if out.status.success() {
                if let Ok(Value::Array(arr)) = serde_json::from_slice::<Value>(&out.stdout) {
                    if let Some(Value::Object(obj)) = arr.first() {
                        for (full_key, val) in obj {
                            let (group, key) = match full_key.split_once(':') {
                                Some((g, k)) => (g.trim(), k.trim()),
                                None => ("File", full_key.trim()),
                            };
                            if skip_keys.contains(&key) || group == "ExifTool" || group == "System" {
                                continue;
                            }
                            if let Some(s) = meta_val_to_string(val) {
                                grouped
                                    .entry(group.to_string())
                                    .or_default()
                                    .push((key.to_string(), s));
                            }
                        }
                        if !grouped.is_empty() {
                            source = Some("exiftool");
                        }
                    }
                }
            }
        }

        if grouped.is_empty() {
            if let Ok(out) = Command::new("ffprobe")
                .args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"])
                .arg(&local)
                .output()
            {
                if out.status.success() {
                    if let Ok(parsed) = serde_json::from_slice::<Value>(&out.stdout) {
                        if let Some(fmt) = parsed.get("format").and_then(|v| v.as_object()) {
                            let bucket = grouped.entry("Format".to_string()).or_default();
                            for (k, v) in fmt {
                                if matches!(k.as_str(), "filename" | "tags") {
                                    continue;
                                }
                                if let Some(s) = meta_val_to_string(v) {
                                    bucket.push((k.clone(), s));
                                }
                            }
                            if let Some(tags) = fmt.get("tags").and_then(|v| v.as_object()) {
                                let tbucket = grouped.entry("Tags".to_string()).or_default();
                                for (k, v) in tags {
                                    if let Some(s) = meta_val_to_string(v) {
                                        tbucket.push((k.clone(), s));
                                    }
                                }
                            }
                        }
                        if let Some(streams) = parsed.get("streams").and_then(|v| v.as_array()) {
                            for (idx, st) in streams.iter().enumerate() {
                                let st_type = st.get("codec_type").and_then(|v| v.as_str()).unwrap_or("stream");
                                let gname = format!("Stream {} ({st_type})", idx + 1);
                                let bucket = grouped.entry(gname).or_default();
                                if let Some(obj) = st.as_object() {
                                    for (k, v) in obj {
                                        if matches!(k.as_str(), "disposition" | "tags" | "side_data_list") {
                                            continue;
                                        }
                                        if let Some(s) = meta_val_to_string(v) {
                                            bucket.push((k.clone(), s));
                                        }
                                    }
                                }
                            }
                        }
                        grouped.retain(|_, items| !items.is_empty());
                        if !grouped.is_empty() {
                            source = Some("ffprobe");
                        }
                    }
                }
            }
        }

        let ext = local.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        if grouped.is_empty() && ext == "pdf" {
            if let Ok(out) = Command::new("pdfinfo").arg(&local).output() {
                if out.status.success() {
                    let bucket = grouped.entry("PDF".to_string()).or_default();
                    for line in String::from_utf8_lossy(&out.stdout).lines() {
                        if let Some((k, v)) = line.split_once(':') {
                            let val = v.trim();
                            if !val.is_empty() {
                                bucket.push((k.trim().to_string(), val.to_string()));
                            }
                        }
                    }
                    if !bucket.is_empty() {
                        source = Some("pdfinfo");
                    } else {
                        grouped.remove("PDF");
                    }
                }
            }
        }

        if grouped.is_empty() {
            if let Ok(out) = Command::new("file").args(["-b", "--"]).arg(&local).output() {
                if out.status.success() {
                    let desc = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !desc.is_empty() {
                        grouped.entry("File".to_string()).or_default().push(("Description".to_string(), desc));
                        source = Some("file");
                    }
                }
            }
        }

        let mut groups_vec: Vec<(String, Vec<(String, String)>)> = grouped.into_iter().collect();
        groups_vec.sort_by(|a, b| meta_group_rank(&a.0).cmp(&meta_group_rank(&b.0)).then_with(|| a.0.cmp(&b.0)));

        let groups_json: Vec<Value> = groups_vec
            .into_iter()
            .filter(|(_, items)| !items.is_empty())
            .map(|(name, items)| {
                let rows: Vec<Value> = items
                    .into_iter()
                    .map(|(k, v)| json!({ "key": k, "value": v }))
                    .collect();
                json!({ "name": name, "items": rows })
            })
            .collect();

        Ok(json!({
            "source": source,
            "groups": groups_json,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}
pub fn files_watch_stop(state: State<'_, AppState>, id: String) {
    if let Ok(mut map) = state.watchers.lock() {
        if let Some((_, stop)) = map.remove(&id) {
            stop.store(true, Ordering::SeqCst);
        }
    }
}
fn file_content_hash(path: &Path, len: u64) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::{Read, Seek, SeekFrom};
    const FULL_LIMIT: u64 = 2 * 1024 * 1024;
    const CHUNK: usize = 256 * 1024;
    let mut f = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    hasher.update(len.to_le_bytes());
    if len <= FULL_LIMIT {
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = f.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
    } else {
        let mut buf = vec![0u8; CHUNK];
        let n1 = f.read(&mut buf).map_err(|e| e.to_string())?;
        hasher.update(&buf[..n1]);
        let mid = (len / 2).saturating_sub((CHUNK / 2) as u64);
        if f.seek(SeekFrom::Start(mid)).is_ok() {
            let n2 = f.read(&mut buf).map_err(|e| e.to_string())?;
            hasher.update(&buf[..n2]);
        }
        let end = len.saturating_sub(CHUNK as u64);
        if f.seek(SeekFrom::Start(end)).is_ok() {
            let n3 = f.read(&mut buf).map_err(|e| e.to_string())?;
            hasher.update(&buf[..n3]);
        }
    }
    Ok(crate::state::hex_encode(&hasher.finalize()))
}

pub async fn video_preview_frames(
    state: State<'_, AppState>,
    path: String,
    positions: Vec<f64>,
) -> Result<Vec<String>, String> {
    if is_mtp_path(&path) || is_adb_path(&path) || parse_archive_path(&path).is_some() {
        return Ok(Vec::new());
    }
    let thumbs_dir = state.cache_subdir("thumbnails");
    tokio::task::spawn_blocking(move || {
        let src = PathBuf::from(&path);
        let meta = fs::metadata(&src).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Ok(Vec::new());
        }
        let dur_out = Command::new("ffprobe")
            .args([
                "-v", "error",
                "-show_entries", "format=duration",
                "-of", "default=noprint_wrappers=1:nokey=1",
            ])
            .arg(&src)
            .output()
            .map_err(|e| e.to_string())?;
        if !dur_out.status.success() {
            return Ok(Vec::new());
        }
        let duration: f64 = String::from_utf8_lossy(&dur_out.stdout)
            .trim()
            .parse()
            .unwrap_or(0.0);
        if !duration.is_finite() || duration <= 0.0 {
            return Ok(Vec::new());
        }
        let _ = fs::create_dir_all(&thumbs_dir);
        let content_hash = cached_content_hash(&src, &meta)
            .unwrap_or_else(|_| sha256_hex(&format!("{}:{}", path, meta.len())));
        use base64::Engine;
        let is_huge = meta.len() > 250 * 1024 * 1024;
        let max_frames = if is_huge { positions.len().min(3) } else { positions.len() };
        let mut frames = Vec::with_capacity(max_frames);
        for (idx, pos) in positions.iter().take(max_frames).enumerate() {
            let clamped = pos.clamp(0.0, 0.98);
            let key = sha256_hex(&format!("preview:v3:{content_hash}:{idx}"));
            let out = thumbs_dir.join(format!("{key}.tmp"));
            let bytes = match fs::read(&out) {
                Ok(b) if !b.is_empty() => b,
                _ => {
                    let ts = format!("{:.3}", duration * clamped);
                    let part = out.with_extension(format!("{}.{}.part", std::process::id(), now_ms()));
                    let ok = with_thumb_slot(|| {
                        let run = |skip_nokey: bool| {
                            let mut cmd = Command::new("ffmpeg");
                            cmd.args(["-v", "error", "-y", "-threads", "1", "-noaccurate_seek"]);
                            if skip_nokey {
                                cmd.args(["-skip_frame", "nokey"]);
                            }
                            cmd.args(["-ss", &ts, "-i"])
                                .arg(&src)
                                .args(["-an", "-sn", "-dn", "-vf", "scale=240:-2", "-q:v", "6", "-frames:v", "1", "-f", "image2"])
                                .arg(&part)
                                .stdin(std::process::Stdio::null())
                                .stdout(std::process::Stdio::null())
                                .stderr(std::process::Stdio::null());
                            cmd.status().map(|s| s.success()).unwrap_or(false)
                                && fs::metadata(&part).map(|m| m.len() > 0).unwrap_or(false)
                        };
                        if is_huge { run(true) } else { run(true) || run(false) }
                    });
                    if !ok {
                        let _ = fs::remove_file(&part);
                        continue;
                    }
                    let Ok(b) = fs::read(&part) else {
                        let _ = fs::remove_file(&part);
                        continue;
                    };
                    if b.is_empty() {
                        let _ = fs::remove_file(&part);
                        continue;
                    }
                    let _ = fs::rename(&part, &out);
                    b
                }
            };
            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            frames.push(format!("data:image/jpeg;base64,{b64}"));
        }
        Ok(frames)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn sniff_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47]) {
        "image/png"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

fn read_u16(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]))
}

fn read_u32(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*b.get(i)?, *b.get(i + 1)?, *b.get(i + 2)?, *b.get(i + 3)?]))
}

fn parse_res_string_pool(b: &[u8], off: usize) -> Vec<String> {
    let (Some(hdr), Some(count), Some(flags), Some(str_start)) = (
        read_u16(b, off + 2),
        read_u32(b, off + 8),
        read_u32(b, off + 16),
        read_u32(b, off + 20),
    ) else {
        return Vec::new();
    };
    let is_utf8 = (flags & (1 << 8)) != 0;
    let base = off.saturating_add(str_start as usize);
    let offsets_base = off.saturating_add(hdr as usize);
    let mut out = Vec::with_capacity((count as usize).min(65536));
    for i in 0..count as usize {
        let Some(rel) = read_u32(b, offsets_base + i * 4) else {
            break;
        };
        let mut p = base.saturating_add(rel as usize);
        if p >= b.len() {
            out.push(String::new());
            continue;
        }
        if is_utf8 {
            let Some(&a) = b.get(p) else { out.push(String::new()); continue };
            p += if (a & 0x80) != 0 { 2 } else { 1 };
            let Some(&c) = b.get(p) else { out.push(String::new()); continue };
            let len = if (c & 0x80) != 0 {
                let d = *b.get(p + 1).unwrap_or(&0) as usize;
                p += 2;
                (((c & 0x7f) as usize) << 8) | d
            } else {
                p += 1;
                c as usize
            };
            let end = p.saturating_add(len).min(b.len());
            out.push(String::from_utf8_lossy(&b[p..end]).into_owned());
        } else {
            let Some(u1) = read_u16(b, p) else { out.push(String::new()); continue };
            let len = if (u1 & 0x8000) != 0 {
                let u2 = read_u16(b, p + 2).unwrap_or(0) as usize;
                p += 4;
                (((u1 & 0x7fff) as usize) << 16) | u2
            } else {
                p += 2;
                u1 as usize
            };
            let end = p.saturating_add(len * 2).min(b.len());
            let units: Vec<u16> = b[p..end]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            out.push(String::from_utf16_lossy(&units));
        }
    }
    out
}

fn is_raster_res(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    low.ends_with(".png") || low.ends_with(".webp") || low.ends_with(".jpg") || low.ends_with(".jpeg")
}

fn density_rank(d: u16) -> i32 {
    match d {
        640 => 100,
        480 => 90,
        320 => 80,
        240 => 70,
        160 => 60,
        65535 => 50,
        0 => 40,
        120 => 30,
        65534 => 10,
        v => (v as i32 / 10).clamp(15, 95),
    }
}

#[derive(Clone)]
enum ResRef {
    Id(u32),
    Str(String),
}

fn parse_axml_icon_refs(b: &[u8], want_tag: &str, want_attrs: &[(u32, &str)]) -> Vec<ResRef> {
    let mut out = Vec::new();
    let Some(hdr_type) = read_u16(b, 0) else { return out };
    if hdr_type != 0x0003 {
        return out;
    }
    let Some(mut off) = read_u16(b, 2).map(|v| v as usize) else { return out };
    let file_size = read_u32(b, 4).unwrap_or(b.len() as u32) as usize;
    let limit = file_size.min(b.len());
    let mut strings: Vec<String> = Vec::new();
    let mut res_ids: Vec<u32> = Vec::new();
    while off + 8 <= limit {
        let (Some(ctype), Some(chdr), Some(csize)) = (read_u16(b, off), read_u16(b, off + 2), read_u32(b, off + 4)) else {
            break;
        };
        let csize = csize as usize;
        if csize < 8 || off + csize > limit {
            break;
        }
        match ctype {
            0x0001 => {
                strings = parse_res_string_pool(b, off);
            }
            0x0180 => {
                let mut p = off + chdr as usize;
                while p + 4 <= off + csize {
                    if let Some(id) = read_u32(b, p) {
                        res_ids.push(id);
                    }
                    p += 4;
                }
            }
            0x0102 => {
                if let (Some(name_idx), Some(attr_start), Some(attr_size), Some(attr_count)) = (
                    read_u32(b, off + 20),
                    read_u16(b, off + 24),
                    read_u16(b, off + 26),
                    read_u16(b, off + 28),
                ) {
                    let tag = strings.get(name_idx as usize).map(|s| s.as_str()).unwrap_or("");
                    if tag == want_tag && attr_size >= 20 {
                        let base = off + 16 + attr_start as usize;
                        let mut matches: Vec<(usize, ResRef)> = Vec::new();
                        for i in 0..attr_count as usize {
                            let a = base + i * attr_size as usize;
                            if a + 20 > off + csize {
                                break;
                            }
                            let aname_idx = read_u32(b, a + 4).unwrap_or(u32::MAX) as usize;
                            let aname = strings.get(aname_idx).map(|s| s.as_str()).unwrap_or("");
                            let ares = res_ids.get(aname_idx).copied().unwrap_or(0);
                            if let Some((pri, _)) = want_attrs.iter().enumerate().find(|(_, (rid, nm))| (*rid != 0 && ares == *rid) || aname == *nm) {
                                let vtype = *b.get(a + 15).unwrap_or(&0);
                                let vdata = read_u32(b, a + 16).unwrap_or(0);
                                if vtype == 0x01 && vdata != 0 {
                                    matches.push((pri, ResRef::Id(vdata)));
                                } else if vtype == 0x03 {
                                    if let Some(s) = strings.get(vdata as usize) {
                                        if !s.is_empty() {
                                            matches.push((pri, ResRef::Str(s.clone())));
                                        }
                                    }
                                }
                            }
                        }
                        matches.sort_by_key(|(pri, _)| *pri);
                        out.extend(matches.into_iter().map(|(_, r)| r));
                        if !out.is_empty() {
                            return out;
                        }
                    }
                }
            }
            _ => {}
        }
        off += csize;
    }
    out
}

fn lookup_arsc_values(arsc: &[u8], target_id: u32) -> Vec<(i32, ResRef)> {
    let mut results = Vec::new();
    let Some(ttype) = read_u16(arsc, 0) else { return results };
    if ttype != 0x0002 {
        return results;
    }
    let Some(mut off) = read_u16(arsc, 2).map(|v| v as usize) else { return results };
    let total = read_u32(arsc, 4).unwrap_or(arsc.len() as u32) as usize;
    let limit = total.min(arsc.len());
    let want_pkg = (target_id >> 24) & 0xff;
    let want_type = (target_id >> 16) & 0xff;
    let want_entry = (target_id & 0xffff) as usize;
    let mut global_strings: Vec<String> = Vec::new();

    while off + 8 <= limit {
        let (Some(ctype), Some(chdr), Some(csize)) = (read_u16(arsc, off), read_u16(arsc, off + 2), read_u32(arsc, off + 4)) else {
            break;
        };
        let csize = csize as usize;
        if csize < 8 || off + csize > limit {
            break;
        }
        match ctype {
            0x0001 if global_strings.is_empty() => {
                global_strings = parse_res_string_pool(arsc, off);
            }
            0x0200 => {
                let pkg_id = read_u32(arsc, off + 8).unwrap_or(0);
                if pkg_id == want_pkg {
                    let mut p = off + chdr as usize;
                    let pkg_end = off + csize;
                    while p + 8 <= pkg_end {
                        let (Some(st), Some(sh), Some(ss)) = (read_u16(arsc, p), read_u16(arsc, p + 2), read_u32(arsc, p + 4)) else {
                            break;
                        };
                        let ss = ss as usize;
                        if ss < 8 || p + ss > pkg_end {
                            break;
                        }
                        if st == 0x0201 {
                            let tid = *arsc.get(p + 8).unwrap_or(&0) as u32;
                            let entry_count = read_u32(arsc, p + 12).unwrap_or(0) as usize;
                            let entries_start = read_u32(arsc, p + 16).unwrap_or(0) as usize;
                            if tid == want_type && want_entry < entry_count {
                                let cfg_size = read_u32(arsc, p + 20).unwrap_or(0) as usize;
                                let density = if cfg_size >= 18 { read_u16(arsc, p + 20 + 16).unwrap_or(0) } else { 0 };
                                let rel_off = read_u32(arsc, p + sh as usize + want_entry * 4).unwrap_or(u32::MAX);
                                if rel_off != u32::MAX {
                                    let e = p + entries_start + rel_off as usize;
                                    if e + 16 <= p + ss {
                                        let esize = read_u16(arsc, e).unwrap_or(0) as usize;
                                        let eflags = read_u16(arsc, e + 2).unwrap_or(0);
                                        if (eflags & 1) == 0 && e + esize + 8 <= p + ss {
                                            let vtype = *arsc.get(e + esize + 3).unwrap_or(&0);
                                            let vdata = read_u32(arsc, e + esize + 4).unwrap_or(0);
                                            let rank = density_rank(density);
                                            if vtype == 0x03 {
                                                if let Some(s) = global_strings.get(vdata as usize) {
                                                    if !s.is_empty() {
                                                        results.push((rank, ResRef::Str(s.clone())));
                                                    }
                                                }
                                            } else if vtype == 0x01 && vdata != 0 {
                                                results.push((rank, ResRef::Id(vdata)));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        p += ss;
                    }
                }
            }
            _ => {}
        }
        off += csize;
    }
    results.sort_by(|a, b| b.0.cmp(&a.0));
    results
}

fn read_zip_bytes(arc: &mut zip::ZipArchive<File>, name: &str, max: u64) -> Option<Vec<u8>> {
    let mut entry = arc.by_name(name).ok()?;
    if entry.size() == 0 || entry.size() > max {
        return None;
    }
    let mut buf = Vec::with_capacity(entry.size() as usize);
    entry.read_to_end(&mut buf).ok()?;
    Some(buf)
}

fn resolve_res_to_raster(
    arc: &mut zip::ZipArchive<File>,
    arsc: &[u8],
    rref: ResRef,
    depth: u8,
) -> Option<String> {
    if depth > 4 {
        return None;
    }
    match rref {
        ResRef::Str(path) => {
            if is_raster_res(&path) && arc.by_name(&path).is_ok() {
                return Some(path);
            }
            if path.to_ascii_lowercase().ends_with(".xml") {
                let xml = read_zip_bytes(arc, &path, 512 * 1024)?;
                for next in parse_axml_icon_refs(&xml, "foreground", &[(0x01010199, "drawable")]) {
                    if let Some(found) = resolve_res_to_raster(arc, arsc, next, depth + 1) {
                        return Some(found);
                    }
                }
                for next in parse_axml_icon_refs(&xml, "item", &[(0x01010199, "drawable")]) {
                    if let Some(found) = resolve_res_to_raster(arc, arsc, next, depth + 1) {
                        return Some(found);
                    }
                }
            }
            None
        }
        ResRef::Id(id) => {
            let candidates = lookup_arsc_values(arsc, id);
            for (_, val) in &candidates {
                if let ResRef::Str(p) = val {
                    if is_raster_res(p) && arc.by_name(p).is_ok() {
                        return Some(p.clone());
                    }
                }
            }
            for (_, val) in candidates {
                if let Some(found) = resolve_res_to_raster(arc, arsc, val, depth + 1) {
                    return Some(found);
                }
            }
            None
        }
    }
}

fn score_apk_entry(name: &str) -> i32 {
    let low = name.to_ascii_lowercase();
    if !is_raster_res(&low) {
        return -1000;
    }
    for bad in [
        "background", "bg_", "monochrome", "notification", "notif", "ic_stat",
        "badge", "splash", "banner", "shortcut", "widget", "abc_", "design_",
        "mtrl_", "ic_arrow", "ic_close", "ic_menu", "ic_search", "ic_call",
        "shadow", "mask", "small",
    ] {
        if low.contains(bad) {
            return -200;
        }
    }
    let stem = low.rsplit('/').next().unwrap_or(&low).split('.').next().unwrap_or("");
    let mut score = 0_i32;
    if low.starts_with("res/mipmap") {
        score += 50;
    } else if low.starts_with("res/drawable") {
        score += 15;
    } else if !low.starts_with("res/") {
        score -= 10;
    }
    if stem == "ic_launcher_round" {
        score += 80;
    } else if stem == "ic_launcher" {
        score += 75;
    } else if stem == "app_icon" || stem == "icon" {
        score += 65;
    } else if low.contains("ic_launcher_round") {
        score += 55;
    } else if low.contains("ic_launcher_foreground") {
        score += 25;
    } else if low.contains("ic_launcher") {
        score += 45;
    } else if low.contains("launcher") || low.contains("app_icon") {
        score += 35;
    } else if low.contains("icon") || low.contains("logo") {
        score += 15;
    }
    if low.contains("xxxhdpi") {
        score += 12;
    } else if low.contains("xxhdpi") {
        score += 10;
    } else if low.contains("xhdpi") {
        score += 8;
    } else if low.contains("hdpi") {
        score += 6;
    } else if low.contains("mdpi") {
        score += 4;
    }
    if low.ends_with(".png") {
        score += 4;
    } else if low.ends_with(".webp") {
        score += 2;
    }
    score
}

fn extract_apk_icon(src: &Path, out: &Path) -> bool {
    let Ok(f) = File::open(src) else {
        return false;
    };
    let Ok(mut arc) = zip::ZipArchive::new(f) else {
        return false;
    };
    let mut chosen_name: Option<String> = None;
    for tool in ["aapt2", "aapt"] {
        if let Ok(o) = Command::new(tool).args(["dump", "badging"]).arg(src).output() {
            if o.status.success() {
                let text = String::from_utf8_lossy(&o.stdout);
                let mut best_dpi = -1_i32;
                let mut pick: Option<String> = None;
                for line in text.lines() {
                    if let Some(rest) = line.strip_prefix("application-icon-") {
                        if let Some((dpi_s, val)) = rest.split_once(':') {
                            let dpi = dpi_s.parse::<i32>().unwrap_or(0);
                            let p = val.trim().trim_matches('\'');
                            if is_raster_res(p) && dpi > best_dpi && arc.by_name(p).is_ok() {
                                best_dpi = dpi;
                                pick = Some(p.to_string());
                            }
                        }
                    } else if pick.is_none() && line.starts_with("application:") {
                        if let Some(pos) = line.find("icon='") {
                            if let Some(end) = line[pos + 6..].find('\'') {
                                let p = &line[pos + 6..pos + 6 + end];
                                if is_raster_res(p) && arc.by_name(p).is_ok() {
                                    pick = Some(p.to_string());
                                }
                            }
                        }
                    }
                }
                if pick.is_some() {
                    chosen_name = pick;
                    break;
                }
            }
        }
    }

    if chosen_name.is_none() {
        if let (Some(manifest), Some(arsc)) = (
            read_zip_bytes(&mut arc, "AndroidManifest.xml", 4 * 1024 * 1024),
            read_zip_bytes(&mut arc, "resources.arsc", 32 * 1024 * 1024),
        ) {
            let refs = parse_axml_icon_refs(
                &manifest,
                "application",
                &[(0x01010002, "icon"), (0x0101052c, "roundIcon")],
            );
            for r in refs {
                if let Some(found) = resolve_res_to_raster(&mut arc, &arsc, r, 0) {
                    chosen_name = Some(found);
                    break;
                }
            }
        }
    }

    let chosen_name = chosen_name.or_else(|| {
        let mut best: Option<(i32, u64, String)> = None;
        for i in 0..arc.len() {
            let Ok(entry) = arc.by_index(i) else { continue };
            let sz = entry.size();
            if sz == 0 || sz > 4 * 1024 * 1024 {
                continue;
            }
            let sc = score_apk_entry(entry.name());
            if sc <= 0 {
                continue;
            }
            let replace = match &best {
                Some((bsc, bsz, _)) => sc > *bsc || (sc == *bsc && sz > *bsz),
                None => true,
            };
            if replace {
                best = Some((sc, sz, entry.name().to_string()));
            }
        }
        best.map(|(_, _, n)| n)
    });

    let Some(name) = chosen_name else {
        return false;
    };
    let Ok(mut entry) = arc.by_name(&name) else {
        return false;
    };
    let mut buf = Vec::new();
    if entry.read_to_end(&mut buf).is_err() || buf.is_empty() {
        return false;
    }
    let part = out.with_extension(format!("{}.{}.part", std::process::id(), now_ms()));
    if fs::write(&part, &buf).is_ok() && fs::rename(&part, out).is_ok() {
        return true;
    }
    let _ = fs::remove_file(&part);
    false
}

fn cached_content_hash(path: &Path, meta: &fs::Metadata) -> Result<String, String> {
    use std::sync::{Mutex, OnceLock};
    use std::time::UNIX_EPOCH;
    static HASH_CACHE: OnceLock<Mutex<HashMap<(String, u64, u128), String>>> = OnceLock::new();
    let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let len = meta.len();
    let key = (path.to_string_lossy().into_owned(), len, mtime_ns);
    let cache = HASH_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(&key) {
            return Ok(hit.clone());
        }
    }
    let hash = file_content_hash(path, len)?;
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 4096 {
            guard.clear();
        }
        guard.insert(key, hash.clone());
    }
    Ok(hash)
}

fn with_thumb_slot<R>(f: impl FnOnce() -> R) -> R {
    use std::sync::{Condvar, Mutex, OnceLock};
    const MAX_SLOTS: usize = 2;
    static SEM: OnceLock<(Mutex<usize>, Condvar)> = OnceLock::new();
    let (lock, cvar) = SEM.get_or_init(|| (Mutex::new(0), Condvar::new()));
    let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
    while *active >= MAX_SLOTS {
        active = cvar.wait(active).unwrap_or_else(|e| e.into_inner());
    }
    *active += 1;
    drop(active);
    let res = f();
    let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
    *active = active.saturating_sub(1);
    cvar.notify_one();
    res
}

fn with_image_slot<R>(f: impl FnOnce() -> R) -> R {
    use std::sync::{Condvar, Mutex, OnceLock};
    const MAX_SLOTS: usize = 8;
    static SEM: OnceLock<(Mutex<usize>, Condvar)> = OnceLock::new();
    let (lock, cvar) = SEM.get_or_init(|| (Mutex::new(0), Condvar::new()));
    let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
    while *active >= MAX_SLOTS {
        active = cvar.wait(active).unwrap_or_else(|e| e.into_inner());
    }
    *active += 1;
    drop(active);
    let res = f();
    let mut active = lock.lock().unwrap_or_else(|e| e.into_inner());
    *active = active.saturating_sub(1);
    cvar.notify_one();
    res
}

fn image_async_sem() -> &'static Arc<tokio::sync::Semaphore> {
    use std::sync::OnceLock;
    static SEM: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
    SEM.get_or_init(|| {
        let n = std::thread::available_parallelism()
            .map(|p| p.get())
            .unwrap_or(4)
            .clamp(4, 8);
        Arc::new(tokio::sync::Semaphore::new(n))
    })
}

fn video_async_sem() -> &'static Arc<tokio::sync::Semaphore> {
    use std::sync::OnceLock;
    static SEM: OnceLock<Arc<tokio::sync::Semaphore>> = OnceLock::new();
    SEM.get_or_init(|| Arc::new(tokio::sync::Semaphore::new(2)))
}

fn is_direct_thumb_ext(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "jfif" | "webp" | "gif" | "avif" | "apng" | "bmp" | "ico")
}

fn is_image_thumb_query(raw_query: &str) -> bool {
    for (k, v) in url::form_urlencoded::parse(raw_query.as_bytes()) {
        if k == "path" {
            let ext = Path::new(v.as_ref())
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            return !ext.is_empty() && !is_video_ext(&ext) && !is_audio_ext(&ext) && ext != "apk" && is_image_ext(&ext);
        }
    }
    false
}

fn has_vipsthumbnail() -> bool {
    use std::sync::OnceLock;
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| {
        Command::new("vipsthumbnail")
            .arg("--version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

fn build_thumb(src: &Path, out: &Path, is_video: bool, is_audio: bool) -> bool {
    let part = out.with_extension(format!("{}.{}.part", std::process::id(), now_ms()));
    if !is_video && !is_audio && has_vipsthumbnail() {
        let jpg_part = out.with_extension(format!("{}.{}.jpg", std::process::id(), now_ms()));
        let spec = format!("{}[Q=82,strip]", jpg_part.to_string_lossy());
        let ok = Command::new("vipsthumbnail")
            .arg(src)
            .args(["-s", "320", "-o", &spec])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok && fs::metadata(&jpg_part).map(|m| m.len() > 0).unwrap_or(false) {
            if fs::rename(&jpg_part, out).is_ok() {
                return true;
            }
        }
        let _ = fs::remove_file(&jpg_part);
    }
    let run = |extra: &[&str]| -> bool {
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-v", "error", "-y", "-threads", "1"]);
        cmd.args(extra);
        cmd.arg("-i").arg(src);
        if is_video || is_audio {
            cmd.args(["-an", "-sn", "-dn"]);
        }
        cmd.args(["-vf", "scale=320:-2", "-q:v", "5", "-frames:v", "1", "-f", "image2"])
            .arg(&part)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let ok = cmd.status().map(|s| s.success()).unwrap_or(false);
        ok && fs::metadata(&part).map(|m| m.len() > 0).unwrap_or(false)
    };
    let ok = if is_video {
        run(&["-noaccurate_seek", "-skip_frame", "nokey", "-ss", "1"]) || run(&[])
    } else {
        run(&[])
    };
    if ok {
        if fs::rename(&part, out).is_ok() {
            return true;
        }
    }
    let _ = fs::remove_file(&part);
    false
}

fn extract_audio_cover(file: &Path) -> Option<(&'static str, Vec<u8>)> {
    let mut f = File::open(file).ok()?;
    let mut hdr = [0_u8; 10];
    f.read_exact(&mut hdr).ok()?;
    if &hdr[0..3] != b"ID3" {
        return None;
    }
    let size = (((hdr[6] & 0x7f) as usize) << 21)
        | (((hdr[7] & 0x7f) as usize) << 14)
        | (((hdr[8] & 0x7f) as usize) << 7)
        | ((hdr[9] & 0x7f) as usize);
    let mut buf = vec![0_u8; size.min(5 * 1024 * 1024)];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    let idx = buf.windows(4).position(|w| w == b"APIC")?;
    if idx + 10 > buf.len() {
        return None;
    }
    let len = if hdr[3] == 4 {
        (((buf[idx + 4] & 0x7f) as usize) << 21)
            | (((buf[idx + 5] & 0x7f) as usize) << 14)
            | (((buf[idx + 6] & 0x7f) as usize) << 7)
            | ((buf[idx + 7] & 0x7f) as usize)
    } else {
        u32::from_be_bytes([buf[idx + 4], buf[idx + 5], buf[idx + 6], buf[idx + 7]]) as usize
    };
    let end = (idx + 10 + len).min(buf.len());
    let data = &buf[idx + 10..end];
    let jpg = data.windows(3).position(|w| w == [0xff, 0xd8, 0xff]);
    let png = data.windows(4).position(|w| w == [0x89, 0x50, 0x4e, 0x47]);
    match (jpg, png) {
        (Some(j), Some(p)) if j < p => Some(("image/jpeg", data[j..].to_vec())),
        (Some(j), None) => Some(("image/jpeg", data[j..].to_vec())),
        (_, Some(p)) => Some(("image/png", data[p..].to_vec())),
        _ => None,
    }
}

fn empty_resp(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("Access-Control-Allow-Origin", "*")
        .header("X-Content-Type-Options", "nosniff")
        .body(Vec::new())
        .unwrap()
}

fn is_thumb_query(req: &Request<Vec<u8>>) -> bool {
    req.uri().query().map(|q| {
        url::form_urlencoded::parse(q.as_bytes())
            .any(|(k, v)| k == "thumb" && (v == "1" || v == "true"))
    }).unwrap_or(false)
}

fn try_serve_cached_thumb(
    state: &AppState,
    raw_query: &str,
    if_none_match: Option<&str>,
) -> Option<Response<Vec<u8>>> {
    let query: HashMap<String, String> = url::form_urlencoded::parse(raw_query.as_bytes())
        .into_owned()
        .collect();
    let raw_file = query.get("path")?;
    if is_mtp_path(raw_file) || is_adb_path(raw_file) {
        return None;
    }
    let local = PathBuf::from(raw_file);
    let meta = fs::metadata(&local).ok()?;
    if !meta.is_file() {
        return None;
    }
    let ext = local.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext == "svg" || ext == "svgz" {
        return None;
    }
    let is_apk = ext == "apk";
    let is_ts = ext == "ts" && ts_mime(&local, meta.len()) == "video/mp2t";
    let is_video = is_ts || is_video_ext(&ext);
    let is_audio = is_audio_ext(&ext);
    let is_image = !is_apk && !is_video && !is_audio && is_image_ext(&ext);
    if !is_apk && !is_image && !is_video && !is_audio {
        return None;
    }
    if is_image && is_direct_thumb_ext(&ext) && meta.len() <= 256 * 1024 {
        let bytes = fs::read(&local).ok()?;
        return Some(
            Response::builder()
                .status(StatusCode::OK)
                .header("Access-Control-Allow-Origin", "*")
                .header("X-Content-Type-Options", "nosniff")
                .header("Content-Type", mime_from_ext(&ext))
                .header("Cache-Control", "public, max-age=31536000, immutable")
                .header("Content-Length", bytes.len())
                .body(bytes)
                .unwrap(),
        );
    }
    let content_hash = cached_content_hash(&local, &meta)
        .unwrap_or_else(|_| sha256_hex(&format!("{}:{}", local.to_string_lossy(), meta.len())));
    let key_src = if is_apk {
        format!("apk:v3:{content_hash}")
    } else {
        format!("thumb:v3:{content_hash}")
    };
    let key = sha256_hex(&key_src);
    let etag = format!("\"{key}\"");
    if if_none_match
        .map(|v| v.trim() == etag || v.trim() == key)
        .unwrap_or(false)
    {
        return Some(
            Response::builder()
                .status(StatusCode(304))
                .header("Access-Control-Allow-Origin", "*")
                .header("ETag", &etag)
                .header("Cache-Control", "public, max-age=31536000, immutable")
                .body(Vec::new())
                .unwrap(),
        );
    }
    let out = state.cache_subdir("thumbnails").join(format!("{key}.tmp"));
    let om = fs::metadata(&out).ok()?;
    if om.len() == 0 {
        return None;
    }
    let bytes = fs::read(&out).ok()?;
    let thumb_mime = if is_apk { sniff_image_mime(&bytes) } else { "image/jpeg" };
    Some(
        Response::builder()
            .status(StatusCode::OK)
            .header("Access-Control-Allow-Origin", "*")
            .header("X-Content-Type-Options", "nosniff")
            .header("Content-Type", thumb_mime)
            .header("ETag", &etag)
            .header("Cache-Control", "public, max-age=31536000, immutable")
            .header("Content-Length", bytes.len())
            .body(bytes)
            .unwrap(),
    )
}

pub async fn handle_protocol_async(state: AppState, req: Request<Vec<u8>>) -> Response<Vec<u8>> {
    if req.method() == "GET" && is_thumb_query(&req) {
        let st_fast = state.clone();
        let raw_query = req.uri().query().unwrap_or("").to_string();
        let if_none_match = req
            .headers()
            .get("if-none-match")
            .and_then(|v| v.to_str().ok())
            .map(String::from);
        let rq_fast = raw_query.clone();
        let cached = tokio::task::spawn_blocking(move || {
            try_serve_cached_thumb(&st_fast, &rq_fast, if_none_match.as_deref())
        })
        .await
        .ok()
        .flatten();
        if let Some(resp) = cached {
            return resp;
        }
        let sem = if is_image_thumb_query(&raw_query) {
            image_async_sem()
        } else {
            video_async_sem()
        };
        let _permit = sem.clone().acquire_owned().await.ok();
        return tokio::task::spawn_blocking(move || handle_protocol(&state, req))
            .await
            .unwrap_or_else(|_| empty_resp(StatusCode(500)));
    }
    tokio::task::spawn_blocking(move || handle_protocol(&state, req))
        .await
        .unwrap_or_else(|_| empty_resp(StatusCode(500)))
}

pub fn handle_protocol(state: &AppState, req: Request<Vec<u8>>) -> Response<Vec<u8>> {
    if req.method() == "OPTIONS" {
        return Response::builder()
            .status(StatusCode::NO_CONTENT)
            .header("Access-Control-Allow-Origin", "*")
            .header("Access-Control-Allow-Methods", "GET, HEAD, OPTIONS")
            .header("Access-Control-Allow-Headers", "Range")
            .body(Vec::new())
            .unwrap();
    }
    let is_head = req.method() == "HEAD";
    let uri = req.uri();
    let path_str = uri.path();
    let query: HashMap<String, String> = uri
        .query()
        .map(|q| {
            url::form_urlencoded::parse(q.as_bytes())
                .into_owned()
                .collect()
        })
        .unwrap_or_default();

    let Some(raw_file) = query.get("path") else {
        return empty_resp(StatusCode::BAD_REQUEST);
    };

    if path_str == "/audio/cover" {
        let local = if is_mtp_path(raw_file) {
            match fetch_mtp_file(raw_file, None, |_, _| {}) {
                Ok(p) => p,
                Err(_) => return empty_resp(StatusCode::NOT_FOUND),
            }
        } else if is_adb_path(raw_file) {
            match fetch_adb_file(raw_file, None, |_, _| {}) {
                Ok(p) => p,
                Err(_) => return empty_resp(StatusCode::NOT_FOUND),
            }
        } else {
            PathBuf::from(raw_file)
        };
        return match extract_audio_cover(&local) {
            Some((mime, bytes)) => Response::builder()
                .status(StatusCode::OK)
                .header("Access-Control-Allow-Origin", "*")
                .header("X-Content-Type-Options", "nosniff")
                .header("Content-Type", mime)
                .header("Content-Length", bytes.len())
                .body(bytes)
                .unwrap(),
            None => empty_resp(StatusCode::NOT_FOUND),
        };
    }

    let local = if is_mtp_path(raw_file) {
        match fetch_mtp_file(raw_file, None, |_, _| {}) {
            Ok(p) => p,
            Err(_) => return empty_resp(StatusCode::NOT_FOUND),
        }
    } else if is_adb_path(raw_file) {
        match fetch_adb_file(raw_file, None, |_, _| {}) {
            Ok(p) => p,
            Err(_) => return empty_resp(StatusCode::NOT_FOUND),
        }
    } else {
        PathBuf::from(raw_file)
    };
    let Ok(meta) = fs::metadata(&local) else {
        return empty_resp(StatusCode::NOT_FOUND);
    };
    if !meta.is_file() {
        return empty_resp(StatusCode::NOT_FOUND);
    }
    let ext = local.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();

    if query.get("thumb").map(|v| v == "1" || v == "true").unwrap_or(false) {
        if ext == "svg" || ext == "svgz" {
            let Ok(bytes) = fs::read(&local) else {
                return empty_resp(StatusCode::NOT_FOUND);
            };
            return Response::builder()
                .status(StatusCode::OK)
                .header("Access-Control-Allow-Origin", "*")
                .header("X-Content-Type-Options", "nosniff")
                .header("Content-Security-Policy", "default-src 'none'; sandbox")
                .header("Content-Type", "image/svg+xml")
                .header("Cache-Control", "public, max-age=86400")
                .header("Content-Length", bytes.len())
                .body(bytes)
                .unwrap();
        }
        let is_apk = ext == "apk";
        let is_ts = ext == "ts" && ts_mime(&local, meta.len()) == "video/mp2t";
        let is_video = is_ts || is_video_ext(&ext);
        let is_audio = is_audio_ext(&ext);
        let is_image = !is_apk && !is_video && !is_audio && is_image_ext(&ext);
        if !is_apk && !is_image && !is_video && !is_audio {
            return empty_resp(StatusCode::NOT_FOUND);
        }
        if is_image && is_direct_thumb_ext(&ext) && meta.len() <= 256 * 1024 {
            let Ok(bytes) = fs::read(&local) else {
                return empty_resp(StatusCode::NOT_FOUND);
            };
            return Response::builder()
                .status(StatusCode::OK)
                .header("Access-Control-Allow-Origin", "*")
                .header("X-Content-Type-Options", "nosniff")
                .header("Content-Type", mime_from_ext(&ext))
                .header("Cache-Control", "public, max-age=31536000, immutable")
                .header("Content-Length", bytes.len())
                .body(bytes)
                .unwrap();
        }
        let content_hash = cached_content_hash(&local, &meta)
            .unwrap_or_else(|_| sha256_hex(&format!("{}:{}", local.to_string_lossy(), meta.len())));
        let key_src = if is_apk {
            format!("apk:v3:{content_hash}")
        } else {
            format!("thumb:v3:{content_hash}")
        };
        let key = sha256_hex(&key_src);
        let etag = format!("\"{key}\"");
        if req
            .headers()
            .get("if-none-match")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.trim() == etag || v.trim() == key)
            .unwrap_or(false)
        {
            return Response::builder()
                .status(StatusCode(304))
                .header("Access-Control-Allow-Origin", "*")
                .header("ETag", &etag)
                .header("Cache-Control", "public, max-age=31536000, immutable")
                .body(Vec::new())
                .unwrap();
        }
        let thumbs_dir = state.cache_subdir("thumbnails");
        let _ = fs::create_dir_all(&thumbs_dir);
        let out = thumbs_dir.join(format!("{key}.tmp"));
        let stale = match fs::metadata(&out) {
            Ok(om) => om.len() == 0,
            Err(_) => true,
        };
        if stale {
            let _notify = {
                let mut map = state.thumbs_inflight.lock().unwrap();
                Arc::clone(map.entry(key.clone()).or_insert_with(|| Arc::new(Notify::new())))
            };
            let ok = if is_image {
                with_image_slot(|| build_thumb(&local, &out, false, false))
            } else {
                with_thumb_slot(|| {
                    if is_apk {
                        extract_apk_icon(&local, &out)
                    } else {
                        build_thumb(&local, &out, is_video, is_audio)
                    }
                })
            };
            if let Ok(mut map) = state.thumbs_inflight.lock() {
                map.remove(&key);
            }
            if !ok {
                return empty_resp(StatusCode::NOT_FOUND);
            }
        }
        let Ok(bytes) = fs::read(&out) else {
            return empty_resp(StatusCode::NOT_FOUND);
        };
        let thumb_mime = if is_apk { sniff_image_mime(&bytes) } else { "image/jpeg" };
        return Response::builder()
            .status(StatusCode::OK)
            .header("Access-Control-Allow-Origin", "*")
            .header("X-Content-Type-Options", "nosniff")
            .header("Content-Type", thumb_mime)
            .header("ETag", &etag)
            .header("Cache-Control", "public, max-age=31536000, immutable")
            .header("Content-Length", bytes.len())
            .body(bytes)
            .unwrap();
    }

    const MAX_RANGE: u64 = 2 * 1024 * 1024;
    const MAX_EXPLICIT_RANGE: u64 = 8 * 1024 * 1024;
    const MAX_MEDIA_FULL: u64 = 4 * 1024 * 1024;
    let size = meta.len();
    let mime = if ext == "ts" {
        ts_mime(&local, size)
    } else {
        mime_from_ext(&ext)
    };
    let sandbox = matches!(ext.as_str(), "svg" | "svgz" | "html" | "htm" | "xhtml" | "xml") || mime == "image/svg+xml";
    let is_media = is_video_ext(&ext) || is_audio_ext(&ext) || mime.starts_with("video/") || mime.starts_with("audio/");
    let range_hdr = req
        .headers()
        .get("range")
        .and_then(|v| v.to_str().ok())
        .map(String::from);

    if is_head {
        let mut builder = Response::builder()
            .status(StatusCode::OK)
            .header("Access-Control-Allow-Origin", "*")
            .header("X-Content-Type-Options", "nosniff")
            .header("Accept-Ranges", "bytes")
            .header("Content-Type", mime)
            .header("Content-Length", size);
        if sandbox {
            builder = builder.header("Content-Security-Policy", "default-src 'none'; sandbox");
        }
        return builder.body(Vec::new()).unwrap();
    }

    let (status, start, end) = if let Some(rh) = range_hdr {
        let Some(spec) = rh.strip_prefix("bytes=") else {
            return empty_resp(StatusCode::RANGE_NOT_SATISFIABLE);
        };
        let mut parts = spec.split('-');
        let s_str = parts.next().unwrap_or("");
        let e_str = parts.next().unwrap_or("");
        if size == 0 || (s_str.is_empty() && e_str.is_empty()) {
            return empty_resp(StatusCode::RANGE_NOT_SATISFIABLE);
        }
        let start = if !s_str.is_empty() {
            match s_str.parse::<u64>() {
                Ok(v) => v,
                Err(_) => return empty_resp(StatusCode::RANGE_NOT_SATISFIABLE),
            }
        } else {
            let suffix = match e_str.parse::<u64>() {
                Ok(v) => v,
                Err(_) => return empty_resp(StatusCode::RANGE_NOT_SATISFIABLE),
            };
            size.saturating_sub(suffix)
        };
        let raw_end = if !s_str.is_empty() && !e_str.is_empty() {
            e_str.parse::<u64>().unwrap_or(size - 1).min(size - 1)
        } else {
            size - 1
        };
        if start >= size || start > raw_end {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header("Access-Control-Allow-Origin", "*")
                .header("Content-Range", format!("bytes */{size}"))
                .body(Vec::new())
                .unwrap();
        }
        let cap = if !s_str.is_empty() && !e_str.is_empty() { MAX_EXPLICIT_RANGE } else { MAX_RANGE };
        let end = raw_end.min(start.saturating_add(cap - 1)).min(size - 1);
        (StatusCode::PARTIAL_CONTENT, start, end)
    } else if is_media && size > MAX_MEDIA_FULL {
        (StatusCode::PARTIAL_CONTENT, 0, MAX_RANGE - 1)
    } else {
        (StatusCode::OK, 0, size.saturating_sub(1))
    };

    let len = if size == 0 { 0 } else { end - start + 1 };
    let mut buf = Vec::with_capacity(len as usize);
    if len > 0 {
        let Ok(mut f) = File::open(&local) else {
            return empty_resp(StatusCode::NOT_FOUND);
        };
        if f.seek(SeekFrom::Start(start)).is_err() || f.take(len).read_to_end(&mut buf).is_err() {
            return empty_resp(StatusCode::INTERNAL_SERVER_ERROR);
        }
    }
    let mut builder = Response::builder()
        .status(status)
        .header("Access-Control-Allow-Origin", "*")
        .header("X-Content-Type-Options", "nosniff")
        .header("Accept-Ranges", "bytes")
        .header("Content-Type", mime)
        .header("Content-Length", len);
    if sandbox {
        builder = builder.header("Content-Security-Policy", "default-src 'none'; sandbox");
    }
    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header("Content-Range", format!("bytes {start}-{end}/{size}"));
    }
    builder.body(buf).unwrap()
}

pub fn quick_look_text(path: String, max_bytes: Option<usize>) -> Result<Value, String> {
    let local = PathBuf::from(&path);
    let meta = fs::metadata(&local).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("Not a regular file".to_string());
    }
    let size = meta.len();
    let cap = max_bytes.unwrap_or(256 * 1024).clamp(1024, 1024 * 1024);
    let f = File::open(&local).map_err(|e| e.to_string())?;
    let mut buf = Vec::with_capacity(cap.min(size as usize));
    f.take(cap as u64).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let check_len = buf.len().min(8192);
    if buf[..check_len].contains(&0) {
        return Ok(json!({ "binary": true, "text": "", "size": size, "truncated": false, "lines": 0 }));
    }
    let text = String::from_utf8_lossy(&buf).into_owned();
    let lines = text.lines().count();
    Ok(json!({
        "binary": false,
        "text": text,
        "size": size,
        "truncated": size > buf.len() as u64,
        "lines": lines,
    }))
}
