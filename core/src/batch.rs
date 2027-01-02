use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct RenamePair {
    pub from: String,
    pub to: String,
}

pub fn batch_rename(items: Vec<RenamePair>) -> Result<Value, String> {
    if items.is_empty() {
        return Ok(json!({ "renamed": [], "skipped": 0 }));
    }

    let mut active: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut skipped = 0usize;
    let mut targets: HashSet<String> = HashSet::new();

    for item in items {
        let from = PathBuf::from(&item.from);
        let to = PathBuf::from(&item.to);
        if from == to {
            skipped += 1;
            continue;
        }
        let Some(new_name) = to.file_name().and_then(|n| n.to_str()) else {
            return Err(format!("Invalid target name: {}", item.to));
        };
        if new_name.is_empty() || new_name == "." || new_name == ".." || new_name.contains('/') || new_name.contains('\0') {
            return Err(format!("Invalid target name: {new_name}"));
        }
        if !from.exists() {
            return Err(format!("Source does not exist: {}", item.from));
        }
        let target_key = to.to_string_lossy().into_owned();
        if !targets.insert(target_key) {
            return Err(format!("Duplicate target name: {new_name}"));
        }
        active.push((from, to));
    }

    if active.is_empty() {
        return Ok(json!({ "renamed": [], "skipped": skipped }));
    }

    let source_set: HashSet<PathBuf> = active.iter().map(|(f, _)| f.clone()).collect();
    for (_, to) in &active {
        if to.exists() && !source_set.contains(to) {
            let name = to.file_name().and_then(|n| n.to_str()).unwrap_or("");
            return Err(format!("Target already exists: {name}"));
        }
    }

    let tag = Uuid::new_v4().simple().to_string();
    let mut staged: Vec<(PathBuf, PathBuf, PathBuf)> = Vec::with_capacity(active.len());

    for (idx, (from, to)) in active.into_iter().enumerate() {
        let parent = from.parent().unwrap_or_else(|| Path::new("/"));
        let tmp = parent.join(format!(".cavira-rename-{tag}-{idx}"));
        if let Err(e) = fs::rename(&from, &tmp) {
            for (orig, prev_tmp, _) in staged.into_iter().rev() {
                let _ = fs::rename(&prev_tmp, &orig);
            }
            return Err(format!("Failed to rename {}: {e}", from.display()));
        }
        staged.push((from, tmp, to));
    }

    let mut renamed = Vec::with_capacity(staged.len());
    let mut done: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(staged.len());
    for (i, (orig, tmp, to)) in staged.iter().enumerate() {
        if let Err(e) = fs::rename(tmp, to) {
            for (d_orig, d_to) in done.into_iter().rev() {
                let _ = fs::rename(&d_to, &d_orig);
            }
            for (r_orig, r_tmp, _) in staged[i..].iter().rev() {
                let _ = fs::rename(r_tmp, r_orig);
            }
            return Err(format!("Failed to finalize rename to {}: {e}", to.display()));
        }
        done.push((orig.clone(), to.clone()));
        renamed.push(json!({
            "from": orig.to_string_lossy(),
            "to": to.to_string_lossy(),
        }));
    }

    Ok(json!({
        "renamed": renamed,
        "skipped": skipped,
    }))
}
