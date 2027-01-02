use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

struct EntryInfo {
    path: String,
    is_dir: bool,
    size: u64,
    mtime_ms: u64,
}

fn read_dir_map(dir: &Path, include_hidden: bool) -> Result<HashMap<String, EntryInfo>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("Cannot read {}: {e}", dir.display()))?;
    let mut map = HashMap::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !include_hidden && name.starts_with('.') {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let is_dir = meta.is_dir();
        map.insert(
            name,
            EntryInfo {
                path: entry.path().to_string_lossy().into_owned(),
                is_dir,
                size: if is_dir { 0 } else { meta.len() },
                mtime_ms,
            },
        );
    }
    Ok(map)
}

pub fn compare_dirs(left: String, right: String, include_hidden: bool) -> Result<Value, String> {
    let l_path = Path::new(&left);
    let r_path = Path::new(&right);
    if !l_path.is_dir() {
        return Err(format!("Left path is not a directory: {left}"));
    }
    if !r_path.is_dir() {
        return Err(format!("Right path is not a directory: {right}"));
    }
    let l_map = read_dir_map(l_path, include_hidden)?;
    let r_map = read_dir_map(r_path, include_hidden)?;
    let mut all_names: BTreeSet<&String> = BTreeSet::new();
    all_names.extend(l_map.keys());
    all_names.extend(r_map.keys());

    let mut same = 0u64;
    let mut different = 0u64;
    let mut left_only = 0u64;
    let mut right_only = 0u64;
    let mut rows = Vec::with_capacity(all_names.len());

    for name in all_names {
        let l = l_map.get(name);
        let r = r_map.get(name);
        let status = match (l, r) {
            (Some(_), None) => {
                left_only += 1;
                "left_only"
            }
            (None, Some(_)) => {
                right_only += 1;
                "right_only"
            }
            (Some(a), Some(b)) => {
                if a.is_dir && b.is_dir {
                    same += 1;
                    "dir_both"
                } else if a.is_dir != b.is_dir || a.size != b.size || (a.mtime_ms / 1000) != (b.mtime_ms / 1000) {
                    different += 1;
                    "different"
                } else {
                    same += 1;
                    "same"
                }
            }
            (None, None) => continue,
        };
        let to_json = |e: Option<&EntryInfo>| match e {
            Some(v) => json!({
                "path": v.path,
                "isDirectory": v.is_dir,
                "size": v.size,
                "modifiedAt": v.mtime_ms,
            }),
            None => Value::Null,
        };
        let newer = match (l, r) {
            (Some(a), Some(b)) if status == "different" && !a.is_dir && !b.is_dir => {
                if a.mtime_ms > b.mtime_ms {
                    "left"
                } else if b.mtime_ms > a.mtime_ms {
                    "right"
                } else {
                    "none"
                }
            }
            _ => "none",
        };
        rows.push(json!({
            "name": name,
            "status": status,
            "newer": newer,
            "isDirectory": l.map(|x| x.is_dir).unwrap_or(false) || r.map(|x| x.is_dir).unwrap_or(false),
            "left": to_json(l),
            "right": to_json(r),
        }));
    }

    Ok(json!({
        "left": left,
        "right": right,
        "summary": {
            "same": same,
            "different": different,
            "leftOnly": left_only,
            "rightOnly": right_only,
        },
        "rows": rows,
    }))
}
