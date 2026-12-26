use crate::state::{home_dir, system_time_iso};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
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

    let (files, info) = trash_dirs();
    fs::create_dir_all(&files).map_err(|e| e.to_string())?;
    fs::create_dir_all(&info).map_err(|e| e.to_string())?;
    let base_name = Path::new(target)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("item");
    let name = format!("{}_{}", crate::state::now_ms(), base_name);
    let abs = fs::canonicalize(target).unwrap_or_else(|_| PathBuf::from(target));
    let encoded = utf8_percent_encode(&abs.to_string_lossy(), TRASH_ENCODE).to_string();
    let date = system_time_iso(SystemTime::now())
        .chars()
        .take(19)
        .collect::<String>();
    let meta = format!("[Trash Info]\nPath={encoded}\nDeletionDate={date}\n");
    fs::write(info.join(format!("{name}.trashinfo")), meta).map_err(|e| e.to_string())?;
    fs::rename(target, files.join(&name)).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn restore_from_trash(target: &str) -> Result<String, String> {
    if !cfg!(target_os = "linux") {
        return Err("Restore from Trash is currently supported on Linux only".to_string());
    }
    let (files, info) = trash_dirs();
    let src = PathBuf::from(target);
    let rel = src
        .strip_prefix(&files)
        .map_err(|_| "Item is not inside Trash".to_string())?;
    if rel.as_os_str().is_empty() {
        return Err("Item is not inside Trash".to_string());
    }
    if rel.components().count() > 1 {
        return Err("Restore the parent folder from Trash instead".to_string());
    }
    let name = rel.to_string_lossy();
    let meta_path = info.join(format!("{name}.trashinfo"));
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
        files
            .parent()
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
