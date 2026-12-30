use crate::state::{home_dir, system_time_iso};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

const TRASH_ENCODE: &AsciiSet = &CONTROLS.add(b' ').add(b'%').add(b'#').add(b'?').add(b'\n').add(b'\r');

pub fn trash_dirs() -> (PathBuf, PathBuf) {
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local/share"));
    let root = base.join("Trash");
    (root.join("files"), root.join("info"))
}

fn find_trash_root(target: &Path) -> Option<(PathBuf, PathBuf, PathBuf, String, String)> {
    let (host_files, host_info) = trash_dirs();
    if let Ok(rel) = target.strip_prefix(&host_files) {
        if !rel.as_os_str().is_empty() {
            let mut comps = rel.components();
            let top = comps.next()?.as_os_str().to_string_lossy().into_owned();
            let rest = comps.as_path().to_string_lossy().replace('\\', "/");
            return Some((host_files.parent()?.to_path_buf(), host_info, PathBuf::from(&top), rest, "host".to_string()));
        }
    }
    let s = target.to_string_lossy().replace('\\', "/");
    for marker in ["/.Trash-", "/.Trash/"] {
        if let Some(idx) = s.find(marker) {
            let after = &s[idx + 1..];
            if let Some(fpos) = after.find("/files/") {
                let trash_root = PathBuf::from(format!("{}/{}", &s[..idx], &after[..fpos]));
                let rel_all = &after[fpos + "/files/".len()..];
                let (top, rest) = match rel_all.split_once('/') {
                    Some((t, r)) => (t.to_string(), r.to_string()),
                    None => (rel_all.to_string(), String::new()),
                };
                if !top.is_empty() {
                    let info_dir = trash_root.join("info");
                    return Some((trash_root, info_dir, PathBuf::from(top), rest, "drive".to_string()));
                }
            }
        }
    }
    None
}

pub fn read_trash_info(target: &str) -> Option<Value> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let (root, info_dir, top_buf, nested, source) = find_trash_root(Path::new(target))?;
    let top = top_buf.to_string_lossy().into_owned();
    let meta_path = info_dir.join(format!("{top}.trashinfo"));
    let raw = fs::read_to_string(&meta_path).ok()?;
    let mut orig_raw = None;
    let mut del_date = None;
    for line in raw.lines() {
        if let Some(v) = line.strip_prefix("Path=") {
            orig_raw = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("DeletionDate=") {
            del_date = Some(v.trim().to_string());
        }
    }
    let decoded_top = orig_raw
        .as_deref()
        .and_then(|e| percent_decode_str(e).decode_utf8().ok())
        .map(|s| s.into_owned())?;
    let base_orig = if Path::new(&decoded_top).is_absolute()
        || decoded_top.starts_with("/mtp/")
        || decoded_top.starts_with("/adb/")
    {
        decoded_top
    } else {
        root.parent()
            .unwrap_or_else(|| Path::new("/"))
            .join(&decoded_top)
            .to_string_lossy()
            .into_owned()
    };
    let original_path = if nested.is_empty() {
        base_orig
    } else {
        format!("{}/{}", base_orig.trim_end_matches('/'), nested)
    };
    let original_dir = Path::new(&original_path)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    Some(json!({
        "source": source,
        "originalPath": original_path,
        "originalDir": original_dir,
        "deletionDate": del_date,
        "trashName": top,
        "trashRoot": root.to_string_lossy(),
        "infoPath": meta_path.to_string_lossy(),
    }))
}

pub fn move_to_host_trash_with_meta(src: &Path, orig_path: &str) -> Result<(), String> {
    if cfg!(target_os = "windows") || cfg!(target_os = "macos") {
        return move_to_trash(&src.to_string_lossy());
    }
    let (files, info) = trash_dirs();
    fs::create_dir_all(&files).map_err(|e| e.to_string())?;
    fs::create_dir_all(&info).map_err(|e| e.to_string())?;
    let base_name = Path::new(orig_path)
        .file_name()
        .or_else(|| src.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("item");
    let mut name = base_name.to_string();
    if files.join(&name).exists() || info.join(format!("{name}.trashinfo")).exists() {
        name = format!("{}_{}", crate::state::now_ms(), base_name);
    }
    let encoded = utf8_percent_encode(orig_path, TRASH_ENCODE).to_string();
    let date = system_time_iso(SystemTime::now())
        .chars()
        .take(19)
        .collect::<String>();
    let meta = format!("[Trash Info]\nPath={encoded}\nDeletionDate={date}\n");
    fs::write(info.join(format!("{name}.trashinfo")), meta).map_err(|e| e.to_string())?;
    let dest = files.join(&name);
    if let Err(err) = fs::rename(src, &dest) {
        if err.raw_os_error() == Some(18) {
            copy_dir_all(src, &dest).map_err(|e| e.to_string())?;
            if src.is_dir() {
                fs::remove_dir_all(src).map_err(|e| e.to_string())?;
            } else {
                fs::remove_file(src).map_err(|e| e.to_string())?;
            }
        } else {
            let _ = fs::remove_file(info.join(format!("{name}.trashinfo")));
            return Err(err.to_string());
        }
    }
    Ok(())
}

pub fn move_to_trash_with_mode(target: &str, mode: &str) -> Result<(), String> {
    if cfg!(target_os = "linux") && mode == "host" {
        let abs = fs::canonicalize(target).unwrap_or_else(|_| PathBuf::from(target));
        return move_to_host_trash_with_meta(Path::new(target), &abs.to_string_lossy());
    }
    move_to_trash(target)
}

pub fn move_to_trash(target: &str) -> Result<(), String> {
    if cfg!(target_os = "macos") {
        let res = Command::new("osascript")
            .args([
                "-e",
                "on run argv\ntell application \"Finder\" to delete POSIX file (item 1 of argv)\nend run",
                target,
            ])
            .output()
            .map_err(|e| e.to_string())?;
        if !res.status.success() {
            return Err(String::from_utf8_lossy(&res.stderr).trim().to_string());
        }
        return Ok(());
    }
    if cfg!(target_os = "windows") {
        let esc = target.replace('\'', "''");
        let cmd = format!(
            "Add-Type -AssemblyName Microsoft.VisualBasic; if (Test-Path -LiteralPath '{esc}' -PathType Container) {{ [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory('{esc}', 'OnlyErrorDialogs', 'SendToRecycleBin') }} else {{ [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile('{esc}', 'OnlyErrorDialogs', 'SendToRecycleBin') }}"
        );
        let res = Command::new("powershell")
            .args(["-NoProfile", "-Command", &cmd])
            .output()
            .map_err(|e| e.to_string())?;
        if !res.status.success() {
            return Err(String::from_utf8_lossy(&res.stderr).trim().to_string());
        }
        return Ok(());
    }

    if let Ok(out) = Command::new("gio").args(["trash", target]).output() {
        if out.status.success() {
            return Ok(());
        }
    }

    let abs = fs::canonicalize(target).unwrap_or_else(|_| PathBuf::from(target));
    move_to_host_trash_with_meta(Path::new(target), &abs.to_string_lossy())
}

fn find_trashed_by_origin(target: &str) -> Option<PathBuf> {
    let want = Path::new(target);
    let want_str = target.trim_end_matches('/');
    let mut best: Option<(String, PathBuf)> = None;
    let mut roots = vec![home_dir().join(".local/share/Trash")];
    if let Ok(mounts) = fs::read_to_string("/proc/mounts") {
        let uid = std::process::Command::new("id")
            .arg("-u")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        for line in mounts.lines() {
            if let Some(mp) = line.split_whitespace().nth(1) {
                let mp_path = PathBuf::from(mp);
                let cand = mp_path.join(format!(".Trash-{uid}"));
                if cand.is_dir() && !roots.contains(&cand) {
                    roots.push(cand);
                }
            }
        }
    }
    for root in roots {
        let info_dir = root.join("info");
        let files_dir = root.join("files");
        let Ok(entries) = fs::read_dir(&info_dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else { continue };
            let Some(stem) = fname.strip_suffix(".trashinfo") else { continue };
            let Ok(raw) = fs::read_to_string(&path) else { continue };
            let Some(enc) = raw.lines().find_map(|l| l.strip_prefix("Path=")).map(str::trim) else { continue };
            let Ok(dec) = percent_decode_str(enc).decode_utf8() else { continue };
            let full = if Path::new(dec.as_ref()).is_absolute() {
                dec.into_owned()
            } else {
                root.parent().unwrap_or_else(|| Path::new("/")).join(dec.as_ref()).to_string_lossy().into_owned()
            };
            if full.trim_end_matches('/') == want_str || Path::new(&full) == want {
                let del_date = raw
                    .lines()
                    .find_map(|l| l.strip_prefix("DeletionDate="))
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let cand_file = files_dir.join(stem);
                if fs::symlink_metadata(&cand_file).is_ok() {
                    if best.as_ref().map(|(d, _)| del_date >= *d).unwrap_or(true) {
                        best = Some((del_date, cand_file));
                    }
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

pub fn restore_from_trash(target: &str) -> Result<String, String> {
    if !cfg!(target_os = "linux") {
        return Err("Restore from Trash is currently supported on Linux only".to_string());
    }
    let resolved_buf = if find_trash_root(Path::new(target)).is_some() {
        PathBuf::from(target)
    } else if let Some(found) = find_trashed_by_origin(target) {
        found
    } else {
        return Err("Item is not inside Trash".to_string());
    };
    let Some((root, info_dir, top_buf, nested, _)) = find_trash_root(&resolved_buf) else {
        return Err("Item is not inside Trash".to_string());
    };
    if !nested.is_empty() {
        return Err("Restore the parent folder from Trash instead".to_string());
    }
    let name = top_buf.to_string_lossy().into_owned();
    let src = root.join("files").join(&name);
    let meta_path = info_dir.join(format!("{name}.trashinfo"));
    let raw = fs::read_to_string(&meta_path)
        .map_err(|_| format!("Missing trash metadata for \"{name}\""))?;
    let encoded = raw
        .lines()
        .find_map(|l| l.strip_prefix("Path="))
        .map(|s| s.trim())
        .ok_or_else(|| format!("Invalid trash metadata for \"{name}\""))?;
    let decoded = percent_decode_str(encoded)
        .decode_utf8()
        .map_err(|_| "Invalid encoded path in trash metadata".to_string())?
        .into_owned();
    if decoded.contains('\0') {
        return Err("Invalid path in trash metadata".to_string());
    }
    let dest = if Path::new(&decoded).is_absolute() {
        PathBuf::from(&decoded)
    } else {
        root.parent()
            .unwrap_or_else(|| Path::new("/"))
            .join(&decoded)
    };
    if fs::symlink_metadata(&dest).is_ok() {
        return Err(format!("Restore destination already exists: {}", dest.display()));
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if let Err(err) = fs::rename(&src, &dest) {
        if err.raw_os_error() == Some(18) {
            copy_dir_all(&src, &dest).map_err(|e| e.to_string())?;
            if src.is_dir() {
                fs::remove_dir_all(&src).map_err(|e| e.to_string())?;
            } else {
                fs::remove_file(&src).map_err(|e| e.to_string())?;
            }
        } else {
            return Err(err.to_string());
        }
    }
    let _ = fs::remove_file(&meta_path);
    Ok(dest.to_string_lossy().into_owned())
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(src)?;
    if meta.is_dir() {
        fs::create_dir_all(dst)?;
        for entry in fs::read_dir(src)? {
            let entry = entry?;
            copy_dir_all(&entry.path(), &dst.join(entry.file_name()))?;
        }
    } else if meta.is_file() {
        fs::copy(src, dst)?;
    }
    Ok(())
}
