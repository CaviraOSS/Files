use crate::{
    adb::{fetch_adb_file, is_adb_path, list_adb_dir, summarize_adb},
    archive::{extract_archive_entries, is_archive_path, list_archive, parse_archive_path},
    mtp::{fetch_mtp_file, is_mtp_path, list_mtp_dir, summarize_mtp},
    state::{
        AppState, hex_encode, is_audio_ext, is_image_ext, is_video_ext, mime_from_ext, now_ms,
        sha256_hex, system_time_iso, expand_tilde,
    },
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
use tauri::{AppHandle, Emitter, State, http::{Request, Response, StatusCode}};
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

#[tauri::command]
pub async fn files_list(dir: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        if is_mtp_path(&dir) {
            return Ok(Value::Array(list_mtp_dir(&dir)?));
        }
        if is_adb_path(&dir) {
            return Ok(Value::Array(list_adb_dir(&dir)?));
        }
        if let Some(arch) = parse_archive_path(&dir) {
            let src = &arch.archive_path;
            let st = fs::metadata(src).map_err(|e| e.to_string())?;
            if !is_archive_path(src) || !st.is_file() {
                return Err("Provided path is not a supported archive file".to_string());
            }
            let (entries, sizes) = list_archive(src)?;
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
                let target = format!("{src}!/{key}");
                let sz = if is_dir { 0 } else { *sizes.get(&key).unwrap_or(&0) };
                map.insert(name.to_string(), meta_json(name, &target, None, is_dir, false, Some(sz), None));
            }
            return Ok(Value::Array(map.into_values().collect()));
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
            let meta = fs::metadata(&full).ok().or(lmeta);
            let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
            let ext = full.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            let mime = if ext == "ts" && meta.as_ref().map(|m| m.is_file()).unwrap_or(false) {
                Some(ts_mime(&full, meta.as_ref().unwrap().len()))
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

#[tauri::command]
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

#[tauri::command]
pub async fn files_export(
    archive_path: String,
    entries: Option<Vec<String>>,
    dest_path: String,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        if !is_archive_path(&archive_path) || dest_path.trim().is_empty() {
            return Err("Invalid archive export request".to_string());
        }
        let target = expand_tilde(dest_path.trim());
        let from = fs::metadata(&archive_path).map_err(|e| e.to_string())?;
        let to = fs::metadata(&target).map_err(|e| e.to_string())?;
        if !from.is_file() {
            return Err("Archive path is not a file".to_string());
        }
        if !to.is_dir() {
            return Err("Export destination is not a directory".to_string());
        }
        let list = extract_archive_entries(&archive_path, entries.as_deref(), Path::new(&target))?;
        Ok(json!({ "exported": list.len() }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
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

#[tauri::command]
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

#[tauri::command]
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

#[tauri::command]
pub fn files_watch_start(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    dir: String,
) -> Result<(), String> {
    if is_mtp_path(&dir) || is_adb_path(&dir) || parse_archive_path(&dir).is_some() {
        return Ok(());
    }
    let st = fs::metadata(&dir).map_err(|e| e.to_string())?;
    if !st.is_dir() {
        return Err("Provided path is not a directory".to_string());
    }
    let stop = Arc::new(AtomicBool::new(false));
    if let Ok(mut map) = state.watchers.lock() {
        if let Some(prev) = map.insert(id.clone(), Arc::clone(&stop)) {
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

#[tauri::command]
pub fn files_watch_stop(state: State<'_, AppState>, id: String) {
    if let Ok(mut map) = state.watchers.lock() {
        if let Some(stop) = map.remove(&id) {
            stop.store(true, Ordering::SeqCst);
        }
    }
}

fn build_thumb(src: &Path, out: &Path, is_video: bool, is_audio: bool) -> bool {
    let part = out.with_extension(format!("{}.{}.part", std::process::id(), now_ms()));
    let run = |extra: &[&str]| -> bool {
        let mut args = vec!["-v", "error", "-y"];
        args.extend_from_slice(extra);
        args.push("-i");
        let src_s = src.to_string_lossy().into_owned();
        args.push(&src_s);
        if is_audio {
            args.push("-an");
        }
        args.extend_from_slice(&["-vf", "scale=320:-2", "-q:v", "5", "-frames:v", "1", "-f", "image2"]);
        let part_s = part.to_string_lossy().into_owned();
        args.push(&part_s);
        let ok = Command::new("ffmpeg")
            .args(&args)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        ok && fs::metadata(&part).map(|m| m.len() > 0).unwrap_or(false)
    };
    let ok = if is_video {
        run(&["-ss", "1"]) || run(&[])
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
        let is_ts = ext == "ts" && ts_mime(&local, meta.len()) == "video/mp2t";
        let is_video = is_ts || is_video_ext(&ext);
        let is_audio = is_audio_ext(&ext);
        let is_image = !is_video && !is_audio && is_image_ext(&ext);
        if !is_image && !is_video && !is_audio {
            return empty_resp(StatusCode::NOT_FOUND);
        }
        let key = sha256_hex(&local.to_string_lossy());
        let thumbs_dir = state.cache_subdir("thumbnails");
        let _ = fs::create_dir_all(&thumbs_dir);
        let out = thumbs_dir.join(format!("{key}.tmp"));
        let stale = match fs::metadata(&out) {
            Ok(om) => {
                om.len() == 0
                    || om.modified().ok() < meta.modified().ok()
            }
            Err(_) => true,
        };
        if stale {
            let _notify = {
                let mut map = state.thumbs_inflight.lock().unwrap();
                Arc::clone(map.entry(key.clone()).or_insert_with(|| Arc::new(Notify::new())))
            };
            let ok = build_thumb(&local, &out, is_video, is_audio);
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
        return Response::builder()
            .status(StatusCode::OK)
            .header("Access-Control-Allow-Origin", "*")
            .header("X-Content-Type-Options", "nosniff")
            .header("Content-Type", "image/jpeg")
            .header("Cache-Control", "public, max-age=86400")
            .header("Content-Length", bytes.len())
            .body(bytes)
            .unwrap();
    }

    const MAX_RANGE: u64 = 2 * 1024 * 1024;
    const MAX_MEDIA_FULL: u64 = 32 * 1024 * 1024;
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
        let end = raw_end.min(start.saturating_add(MAX_RANGE - 1)).min(size - 1);
        (StatusCode::PARTIAL_CONTENT, start, end)
    } else if is_media && size > MAX_MEDIA_FULL {
        (StatusCode::PARTIAL_CONTENT, 0, MAX_RANGE - 1)
    } else {
        (StatusCode::OK, 0, size.saturating_sub(1))
    };

    let len = if size == 0 { 0 } else { end - start + 1 };
    let mut buf = vec![0_u8; len as usize];
    if len > 0 {
        let Ok(mut f) = File::open(&local) else {
            return empty_resp(StatusCode::NOT_FOUND);
        };
        if f.seek(SeekFrom::Start(start)).is_err() || f.read_exact(&mut buf).is_err() {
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
