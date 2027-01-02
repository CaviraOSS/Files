use crate::state::AppState;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

const PARTIAL_CHUNK: usize = 64 * 1024;
const FULL_CHUNK: usize = 64 * 1024;

fn should_skip_dir(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    matches!(name, ".git" | "node_modules" | ".cache" | "target" | ".Trash")
        || path.starts_with("/proc")
        || path.starts_with("/sys")
        || path.starts_with("/dev")
        || {
            let s = path.to_string_lossy();
            s.contains("/.local/share/Trash") || s.contains("/.Trash-")
        }
}

fn partial_hash(path: &Path, size: u64) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    hasher.update(size.to_le_bytes());
    let mut buf = [0u8; PARTIAL_CHUNK];
    let n1 = f.read(&mut buf).ok()?;
    hasher.update(&buf[..n1]);
    if size > PARTIAL_CHUNK as u64 {
        let tail = size.saturating_sub(PARTIAL_CHUNK as u64);
        f.seek(SeekFrom::Start(tail)).ok()?;
        let n2 = f.read(&mut buf).ok()?;
        hasher.update(&buf[..n2]);
    }
    Some(format!("{:x}", hasher.finalize()))
}

fn full_hash(path: &Path) -> Option<String> {
    let mut f = File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; FULL_CHUNK];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    Some(format!("{:x}", hasher.finalize()))
}

fn finalize_groups(
    by_partial: HashMap<(u64, String), Vec<PathBuf>>,
    start_dir: &Path,
    scanned_files: u64,
    mut skipped: u64,
    group_cap: usize,
    source: &'static str,
) -> Value {
    let mut by_full: HashMap<(u64, String), Vec<PathBuf>> = HashMap::new();
    for ((size, _), paths) in by_partial {
        if paths.len() < 2 {
            continue;
        }
        let existing: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
        if existing.len() < 2 {
            continue;
        }
        if size <= PARTIAL_CHUNK as u64 {
            if let Some(h) = full_hash(&existing[0]) {
                by_full.entry((size, h)).or_default().extend(existing);
            }
            continue;
        }
        for p in existing {
            if let Some(h) = full_hash(&p) {
                by_full.entry((size, h)).or_default().push(p);
            } else {
                skipped += 1;
            }
        }
    }

    let mut groups: Vec<(u64, String, Vec<Value>)> = Vec::new();
    for ((size, hash), mut paths) in by_full {
        if paths.len() < 2 {
            continue;
        }
        paths.sort();
        let wasted = size.saturating_mul((paths.len() - 1) as u64);
        let files: Vec<Value> = paths
            .into_iter()
            .map(|p| {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                let parent_dir = p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_else(|| "/".to_string());
                let modified_at = fs::metadata(&p)
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                json!({
                    "name": name,
                    "path": p.to_string_lossy(),
                    "parentDir": parent_dir,
                    "modifiedAt": modified_at,
                    "size": size,
                })
            })
            .collect();
        groups.push((wasted, hash, files));
    }

    groups.sort_by(|a, b| b.0.cmp(&a.0));
    let total_wasted: u64 = groups.iter().map(|g| g.0).sum();
    let total_groups = groups.len();

    let out_groups: Vec<Value> = groups
        .into_iter()
        .take(group_cap)
        .map(|(wasted, hash, files)| {
            let size = files.first().and_then(|f| f.get("size")).and_then(|v| v.as_u64()).unwrap_or(0);
            json!({
                "hash": hash,
                "size": size,
                "wastedBytes": wasted,
                "files": files,
            })
        })
        .collect();

    json!({
        "source": source,
        "root": start_dir.to_string_lossy(),
        "scannedFiles": scanned_files,
        "skipped": skipped,
        "totalGroups": total_groups,
        "totalWastedBytes": total_wasted,
        "groups": out_groups,
    })
}

fn find_from_index(
    raw_cache_path: &Path,
    start_dir: &Path,
    min_bytes: u64,
    group_cap: usize,
) -> Option<Value> {
    let f = File::open(raw_cache_path).ok()?;
    let reader = BufReader::with_capacity(256 * 1024, f);
    let root_norm = start_dir.to_string_lossy().replace('\\', "/");
    let root_prefix = format!("{}/", root_norm.trim_end_matches('/'));
    let mut by_partial: HashMap<(u64, String), Vec<PathBuf>> = HashMap::new();
    let mut scanned_files = 0u64;
    let mut saw_any_hash = false;

    for line in reader.lines().map_while(Result::ok) {
        let Some((kjson, vjson)) = line.split_once('\t') else {
            continue;
        };
        let Ok(dir_str) = serde_json::from_str::<String>(kjson) else {
            continue;
        };
        let dir_norm = dir_str.replace('\\', "/");
        if dir_norm != root_norm && !dir_norm.starts_with(&root_prefix) {
            continue;
        }
        let dir_path = Path::new(&dir_str);
        if should_skip_dir(dir_path) {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(vjson) else {
            continue;
        };
        let Some(files) = val.get("files").and_then(|v| v.as_object()) else {
            continue;
        };
        for (name, meta) in files {
            scanned_files += 1;
            let size = meta.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
            if size < min_bytes {
                continue;
            }
            if let Some(h) = meta.get("h").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                saw_any_hash = true;
                by_partial
                    .entry((size, h.to_string()))
                    .or_default()
                    .push(dir_path.join(name));
            }
        }
    }

    if !saw_any_hash {
        return None;
    }

    Some(finalize_groups(by_partial, start_dir, scanned_files, 0, group_cap, "index"))
}

pub fn find_duplicates(
    state: &AppState,
    root: Option<String>,
    min_size: Option<u64>,
    max_groups: Option<usize>,
) -> Result<Value, String> {
    let start_dir = match root.filter(|s| !s.trim().is_empty()) {
        Some(r) => PathBuf::from(r),
        None => dirs::home_dir().ok_or_else(|| "Unable to resolve home directory".to_string())?,
    };
    if !start_dir.is_dir() {
        return Err(format!("Not a directory: {}", start_dir.display()));
    }
    let min_bytes = min_size.unwrap_or(1024).max(1);
    let group_cap = max_groups.unwrap_or(200).clamp(1, 1000);

    let raw_cache_path = state.cache_subdir("meta").join("home_entries.ndjson");
    if let Some(res) = find_from_index(&raw_cache_path, &start_dir, min_bytes, group_cap) {
        return Ok(res);
    }

    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut scanned_files = 0u64;
    let mut skipped = 0u64;

    let walker = WalkDir::new(&start_dir)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() > 0 && e.file_type().is_dir() && should_skip_dir(e.path()) {
                return false;
            }
            true
        });

    for entry in walker {
        let Ok(ent) = entry else {
            skipped += 1;
            continue;
        };
        if !ent.file_type().is_file() {
            continue;
        }
        let Ok(meta) = ent.metadata() else {
            skipped += 1;
            continue;
        };
        let len = meta.len();
        scanned_files += 1;
        if len < min_bytes {
            continue;
        }
        by_size.entry(len).or_default().push(ent.into_path());
    }

    let mut by_partial: HashMap<(u64, String), Vec<PathBuf>> = HashMap::new();
    for (size, paths) in by_size {
        if paths.len() < 2 {
            continue;
        }
        for p in paths {
            if let Some(h) = partial_hash(&p, size) {
                by_partial.entry((size, h)).or_default().push(p);
            } else {
                skipped += 1;
            }
        }
    }

    Ok(finalize_groups(by_partial, &start_dir, scanned_files, skipped, group_cap, "scan"))
}
