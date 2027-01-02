use regex::Regex;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

const ARCHIVE_SUFFIXES: [&str; 26] = [
    ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tar", ".gz", ".gzip", ".iso",
    ".zip", ".apk", ".jar", ".7z", ".rar", ".vhd", ".vhdx", ".vmdk", ".vdi", ".qcow2", ".qcow",
    ".ova", ".ovf", ".img", ".raw", ".box",
];

#[derive(Debug, Clone)]
pub struct ArchiveRef {
    pub archive_path: String,
    pub entry_path: String,
}

fn archive_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let escaped: Vec<String> = ARCHIVE_SUFFIXES
            .iter()
            .map(|s| regex::escape(s))
            .collect();
        let pat = format!(r"(?i)^(.*?(?:{}))!(?:/(.*))?$", escaped.join("|"));
        Regex::new(&pat).unwrap()
    })
}

pub fn is_archive_path(file: &str) -> bool {
    let lower = file.to_ascii_lowercase();
    ARCHIVE_SUFFIXES.iter().any(|s| lower.ends_with(s))
}

pub fn parse_archive_path(val: &str) -> Option<ArchiveRef> {
    let caps = archive_re().captures(val)?;
    let archive_path = caps.get(1)?.as_str().to_string();
    let entry_path = caps
        .get(2)
        .map(|m| m.as_str().replace('\\', "/").trim_matches('/').to_string())
        .unwrap_or_default();
    Some(ArchiveRef {
        archive_path,
        entry_path,
    })
}

pub fn normalize_entry(entry: &str) -> String {
    entry
        .replace('\\', "/")
        .trim_matches('/')
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect::<Vec<_>>()
        .join("/")
}

pub fn validate_archive_entries(entries: &[String]) -> Result<(), String> {
    for e in entries {
        let norm = e.replace('\\', "/");
        if norm.is_empty()
            || e.contains('\0')
            || norm.starts_with('/')
            || is_windows_drive_path(&norm)
            || norm.split('/').any(|p| p == "..")
        {
            return Err(format!("Unsafe path in archive: {e}"));
        }
    }
    Ok(())
}

fn is_windows_drive_path(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

fn archive_kind(file: &str) -> Result<&'static str, String> {
    let lower = file.to_ascii_lowercase();
    if lower.ends_with(".zip") {
        Ok("zip")
    } else if lower.ends_with(".apk") {
        Ok("apk")
    } else if lower.ends_with(".jar") {
        Ok("jar")
    } else if lower.ends_with(".gz") || lower.ends_with(".gzip") {
        if lower.ends_with(".tar.gz") {
            Ok("tar")
        } else {
            Ok("gzip")
        }
    } else if lower.ends_with(".tgz")
        || lower.ends_with(".tar.xz")
        || lower.ends_with(".txz")
        || lower.ends_with(".tar.bz2")
        || lower.ends_with(".tbz2")
        || lower.ends_with(".tar")
        || lower.ends_with(".iso")
        || lower.ends_with(".7z")
        || lower.ends_with(".rar")
    {
        Ok("bsdtar")
    } else {
        let name = Path::new(file)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(file);
        Err(format!("Unsupported archive format: {name}"))
    }
}

fn gzip_entry_name(file: &str) -> String {
    let name = Path::new(file)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".gzip") {
        name[..name.len() - 5].to_string()
    } else if lower.ends_with(".gz") {
        name[..name.len() - 3].to_string()
    } else {
        name.to_string()
    }
}

fn list_zip(file: &str) -> Result<(Vec<String>, HashMap<String, u64>), String> {
    let f = File::open(file).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    let mut entries = Vec::with_capacity(archive.len());
    let mut sizes = HashMap::with_capacity(archive.len());
    for i in 0..archive.len() {
        let entry = match archive.by_index(i) {
            Ok(e) => e,
            Err(zip::result::ZipError::UnsupportedArchive(msg)) if msg.to_ascii_lowercase().contains("password") => {
                return Err("PASSWORD_REQUIRED".to_string());
            }
            Err(e) => return Err(e.to_string()),
        };
        if entry.encrypted() {
            return Err("PASSWORD_REQUIRED".to_string());
        }
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                return Err("Archives containing symbolic links cannot be extracted".to_string());
            }
        }
        let raw = entry.name().replace('\\', "/");
        let norm = normalize_entry(&raw);
        if norm.is_empty() {
            continue;
        }
        validate_archive_entries(std::slice::from_ref(&norm))?;
        let is_dir = entry.is_dir() || raw.ends_with('/');
        entries.push(if is_dir { format!("{norm}/") } else { norm.clone() });
        sizes.insert(norm, if is_dir { 0 } else { entry.size() });
    }
    Ok((entries, sizes))
}

fn extract_zip(file: &str, selected: Option<&[String]>, dest: &Path) -> Result<Vec<String>, String> {
    let f = File::open(file).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(f).map_err(|e| e.to_string())?;
    let wanted: Option<Vec<String>> = selected.map(|s| s.iter().map(|e| normalize_entry(e)).collect());
    let mut extracted = Vec::new();
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let root = fs::canonicalize(dest).unwrap_or_else(|_| dest.to_path_buf());

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                return Err("Archives containing symbolic links cannot be extracted".to_string());
            }
        }
        let raw = entry.name().replace('\\', "/");
        let norm = normalize_entry(&raw);
        if norm.is_empty() {
            continue;
        }
        validate_archive_entries(std::slice::from_ref(&norm))?;
        if let Some(ref req) = wanted {
            let hit = req.iter().any(|r| norm == *r || norm.starts_with(&format!("{r}/")));
            if !hit {
                continue;
            }
        }
        let target = safe_join(&root, &norm)?;
        if entry.is_dir() || raw.ends_with('/') {
            fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            extracted.push(format!("{norm}/"));
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut out = File::create(&target).map_err(|e| e.to_string())?;
            io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            extracted.push(norm);
        }
    }
    if wanted.is_some() && extracted.is_empty() {
        return Err("No matching archive entries were found".to_string());
    }
    Ok(extracted)
}

fn read_bsdtar(file: &str) -> Result<(Vec<String>, Vec<(String, String, bool)>, HashMap<String, u64>), String> {
    let out = Command::new("bsdtar")
        .args(["-tvf", file])
        .output()
        .map_err(|e| format!("bsdtar failed: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let lower = err.to_ascii_lowercase();
        if lower.contains("passphrase") || lower.contains("password") || lower.contains("encrypted") {
            return Err("PASSWORD_REQUIRED".to_string());
        }
        return Err(err);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line_re = Regex::new(r"^\S+\s+\d+\s+\S+\s+\S+\s+(\d+)\s+\S+\s+\S+\s+\S+\s+(.+)$").unwrap();
    let mut entries = Vec::new();
    let mut raw_list = Vec::new();
    let mut sizes = HashMap::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(first) = line.chars().next() {
            if matches!(first, 'l' | 'h' | 'b' | 'c' | 's' | 'p') {
                return Err("Archives containing links or special files cannot be opened".to_string());
            }
        }
        let Some(caps) = line_re.captures(line) else {
            continue;
        };
        let size = caps[1].parse::<u64>().unwrap_or(0);
        let raw_name = caps[2].to_string();
        let is_dir = line.starts_with('d') || raw_name.ends_with('/');
        let norm = normalize_entry(&raw_name);
        if norm.is_empty() {
            continue;
        }
        validate_archive_entries(std::slice::from_ref(&norm))?;
        entries.push(if is_dir { format!("{norm}/") } else { norm.clone() });
        raw_list.push((raw_name, norm.clone(), is_dir));
        sizes.insert(norm, if is_dir { 0 } else { size });
    }
    Ok((entries, raw_list, sizes))
}

fn extract_bsdtar(file: &str, selected: Option<&[String]>, dest: &Path) -> Result<Vec<String>, String> {
    let (_, raw_list, _) = read_bsdtar(file)?;
    let req: Option<Vec<String>> = selected.map(|s| s.iter().map(|e| normalize_entry(e)).filter(|s| !s.is_empty()).collect());
    let picked: Vec<_> = match &req {
        None => raw_list,
        Some(r) => raw_list
            .into_iter()
            .filter(|(_, norm, _)| r.iter().any(|q| norm == q || norm.starts_with(&format!("{q}/"))))
            .collect(),
    };
    if req.is_some() && picked.is_empty() {
        return Err("No matching archive entries were found".to_string());
    }
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut cmd = Command::new("bsdtar");
    cmd.arg("-xf")
        .arg(file)
        .arg("-C")
        .arg(dest)
        .arg("--no-same-owner")
        .arg("--no-same-permissions");
    if req.is_some() {
        cmd.arg("--");
        for (raw_name, _, _) in &picked {
            cmd.arg(raw_name);
        }
    }
    let out = cmd.output().map_err(|e| format!("bsdtar failed: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let lower = err.to_ascii_lowercase();
        if lower.contains("passphrase") || lower.contains("password") || lower.contains("encrypted") {
            return Err("PASSWORD_REQUIRED".to_string());
        }
        return Err(err);
    }
    Ok(picked
        .into_iter()
        .map(|(_, norm, is_dir)| if is_dir { format!("{norm}/") } else { norm })
        .collect())
}

pub fn safe_join(root: &Path, entry: &str) -> Result<PathBuf, String> {
    let norm = normalize_entry(entry);
    validate_archive_entries(std::slice::from_ref(&norm))?;
    let mut out = root.to_path_buf();
    for part in norm.split('/') {
        if !part.is_empty() {
            out.push(part);
        }
    }
    if out.strip_prefix(root).is_err() {
        return Err(format!("Unsafe path in archive: {entry}"));
    }
    Ok(out)
}

pub fn list_archive(file: &str) -> Result<(Vec<String>, HashMap<String, u64>), String> {
    match archive_kind(file)? {
        "zip" | "apk" | "jar" => list_zip(file),
        "gzip" => {
            let name = gzip_entry_name(file);
            let mut size = 0_u64;
            if let Ok(out) = Command::new("gzip").args(["-dc", file]).stdout(std::process::Stdio::piped()).spawn() {
                if let Some(mut stdout) = out.stdout {
                    let mut buf = [0_u8; 65536];
                    loop {
                        match stdout.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                size = size.saturating_add(n as u64);
                                if size > 10 * 1024 * 1024 * 1024 {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                }
            }
            let mut map = HashMap::new();
            map.insert(name.clone(), size);
            Ok((vec![name], map))
        }
        _ => {
            let (entries, _, sizes) = read_bsdtar(file)?;
            Ok((entries, sizes))
        }
    }
}

pub fn extract_archive_entries(
    file: &str,
    entries: Option<&[String]>,
    dest: &Path,
) -> Result<Vec<String>, String> {
    match archive_kind(file)? {
        "zip" | "apk" | "jar" => extract_zip(file, entries, dest),
        "gzip" => {
            let name = gzip_entry_name(file);
            if let Some(req) = entries {
                if !req.iter().any(|e| normalize_entry(e) == name) {
                    return Err("No matching archive entries were found".to_string());
                }
            }
            fs::create_dir_all(dest).map_err(|e| e.to_string())?;
            let target = safe_join(dest, &name)?;
            let mut out = File::create(&target).map_err(|e| e.to_string())?;
            let mut child = Command::new("gzip")
                .args(["-dc", file])
                .stdout(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| e.to_string())?;
            if let Some(mut stdout) = child.stdout.take() {
                io::copy(&mut stdout, &mut out).map_err(|e| e.to_string())?;
            }
            let status = child.wait().map_err(|e| e.to_string())?;
            if !status.success() {
                return Err("gzip extraction failed".to_string());
            }
            Ok(vec![name])
        }
        _ => extract_bsdtar(file, entries, dest),
    }
}

pub fn archive_create(
    paths: Vec<String>,
    dest: String,
    format: String,
    level: Option<u8>,
    split_mb: Option<u64>,
    password: Option<String>,
) -> Result<serde_json::Value, String> {
    if paths.is_empty() {
        return Err("No files selected to compress".to_string());
    }
    let out_path = PathBuf::from(&dest);
    let parent = out_path.parent().ok_or_else(|| "Invalid destination path".to_string())?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;

    let src_parent = Path::new(&paths[0])
        .parent()
        .ok_or_else(|| "Invalid source path".to_string())?;
    let mut rel_names: Vec<String> = Vec::with_capacity(paths.len());
    for p in &paths {
        let pp = Path::new(p);
        if !pp.exists() {
            return Err(format!("Source not found: {p}"));
        }
        let rel = pp
            .strip_prefix(src_parent)
            .ok()
            .map(|r| r.to_string_lossy().into_owned())
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| pp.file_name().unwrap_or_default().to_string_lossy().into_owned());
        rel_names.push(rel);
    }

    let lvl = level.unwrap_or(6).min(9);
    let split = split_mb.unwrap_or(0);
    let pw = password.filter(|s| !s.is_empty());
    let fmt = format.trim().to_ascii_lowercase();

    match fmt.as_str() {
        "7z" => {
            let mut cmd = Command::new("7z");
            cmd.current_dir(src_parent).arg("a").arg(format!("-mx={lvl}"));
            if let Some(ref p) = pw {
                cmd.arg(format!("-p{p}")).arg("-mhe=on");
            }
            if split > 0 {
                cmd.arg(format!("-v{split}m"));
            }
            cmd.arg(&out_path).args(&rel_names);
            let out = cmd.output().map_err(|e| format!("Failed to run 7z: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
        }
        "zip" => {
            let mut cmd = Command::new("zip");
            cmd.current_dir(src_parent).arg("-r").arg(format!("-{lvl}"));
            if let Some(ref p) = pw {
                cmd.arg("-P").arg(p);
            }
            if split > 0 {
                cmd.arg("-s").arg(format!("{split}m"));
            }
            cmd.arg(&out_path).args(&rel_names);
            let out = cmd.output().map_err(|e| format!("Failed to run zip: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
        }
        "tar.zst" | "tar.gz" | "tar.xz" => {
            if pw.is_some() {
                return Err(format!("Password protection is only supported for zip and 7z archives (not {fmt})"));
            }
            let zstd_lvl = match lvl {
                0 => 1,
                1..=9 => ((lvl as u32) * 19 / 9).max(1),
                _ => 3,
            };
            let mut tar_cmd = Command::new("tar");
            tar_cmd.current_dir(src_parent).arg("-cf").arg("-").args(&rel_names).stdout(std::process::Stdio::piped());
            let mut tar_child = tar_cmd.spawn().map_err(|e| format!("Failed to run tar: {e}"))?;
            let tar_stdout = tar_child.stdout.take().ok_or_else(|| "Failed to pipe tar output".to_string())?;

            let (comp_bin, comp_args): (&str, Vec<String>) = match fmt.as_str() {
                "tar.zst" => ("zstd", vec![format!("-{zstd_lvl}"), "-T0".to_string(), "-c".to_string()]),
                "tar.gz" => ("gzip", vec![format!("-{}", lvl.max(1)), "-c".to_string()]),
                "tar.xz" => ("xz", vec![format!("-{lvl}"), "-T0".to_string(), "-c".to_string()]),
                _ => unreachable!(),
            };

            if split > 0 {
                let mut comp_child = Command::new(comp_bin)
                    .args(&comp_args)
                    .stdin(tar_stdout)
                    .stdout(std::process::Stdio::piped())
                    .spawn()
                    .map_err(|e| format!("Failed to run {comp_bin}: {e}"))?;
                let comp_stdout = comp_child.stdout.take().ok_or_else(|| format!("Failed to pipe {comp_bin} output"))?;
                let prefix = format!("{}.part", out_path.to_string_lossy());
                let split_status = Command::new("split")
                    .args(["-b", &format!("{split}M"), "-d", "-a", "3", "-", &prefix])
                    .stdin(comp_stdout)
                    .status()
                    .map_err(|e| format!("Failed to run split: {e}"))?;
                let comp_ok = comp_child.wait().map(|s| s.success()).unwrap_or(false);
                let tar_ok = tar_child.wait().map(|s| s.success()).unwrap_or(false);
                if !split_status.success() || !comp_ok || !tar_ok {
                    return Err(format!("Failed to create split {fmt} archive"));
                }
            } else {
                let out_file = File::create(&out_path).map_err(|e| e.to_string())?;
                let comp_status = Command::new(comp_bin)
                    .args(&comp_args)
                    .stdin(tar_stdout)
                    .stdout(out_file)
                    .status()
                    .map_err(|e| format!("Failed to run {comp_bin}: {e}"))?;
                let tar_ok = tar_child.wait().map(|s| s.success()).unwrap_or(false);
                if !comp_status.success() || !tar_ok {
                    let _ = fs::remove_file(&out_path);
                    return Err(format!("Failed to create {fmt} archive"));
                }
            }
        }
        other => return Err(format!("Unsupported archive format: {other}")),
    }

    Ok(serde_json::json!({
        "success": true,
        "path": dest,
        "format": fmt,
        "split": split > 0,
    }))
}

pub fn archive_extract_password(
    file: String,
    dest: String,
    password: Option<String>,
) -> Result<serde_json::Value, String> {
    let src = Path::new(&file);
    if !src.is_file() {
        return Err(format!("Archive not found: {file}"));
    }
    let out_dir = PathBuf::from(&dest);
    fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
    let pw = password.unwrap_or_default();

    let mut cmd = Command::new("7z");
    cmd.arg("x").arg("-y").arg(format!("-o{}", out_dir.to_string_lossy()));
    if !pw.is_empty() {
        cmd.arg(format!("-p{pw}"));
    } else {
        cmd.arg("-p");
    }
    cmd.arg(&file);

    let out = cmd.output().map_err(|e| format!("Failed to run 7z: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let msg = format!("{stderr}\n{stdout}");
        let lower = msg.to_ascii_lowercase();
        if lower.contains("wrong password") || lower.contains("can not open encrypted") || lower.contains("password") {
            return Err(if pw.is_empty() {
                "PASSWORD_REQUIRED".to_string()
            } else {
                "WRONG_PASSWORD".to_string()
            });
        }
        return Err(stderr.trim().if_empty_or(|| stdout.trim().to_string()));
    }
    Ok(serde_json::json!({ "ok": true, "dest": dest }))
}

pub fn archive_is_encrypted(file: String) -> Result<bool, String> {
    let src = Path::new(&file);
    if !src.is_file() {
        return Ok(false);
    }
    let out = Command::new("7z")
        .args(["l", "-slt", "-p", &file])
        .output()
        .map_err(|e| format!("Failed to run 7z: {e}"))?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let lower = text.to_ascii_lowercase();
    Ok(text.contains("Encrypted = +")
        || lower.contains("can not open encrypted")
        || lower.contains("wrong password"))
}

pub fn list_archive_with_password(
    file: &str,
    password: Option<&str>,
) -> Result<(Vec<String>, HashMap<String, u64>), String> {
    let pw = password.unwrap_or("");
    if pw.is_empty() {
        return list_archive(file);
    }
    let mut cmd = Command::new("7z");
    cmd.arg("l").arg("-slt").arg(format!("-p{pw}")).arg(file);
    let out = cmd.output().map_err(|e| format!("Failed to run 7z: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let combined_lower = format!("{stdout}\n{stderr}").to_ascii_lowercase();
    if !out.status.success()
        || combined_lower.contains("wrong password")
        || combined_lower.contains("can not open encrypted")
    {
        if combined_lower.contains("wrong password") || combined_lower.contains("can not open encrypted") {
            return Err("WRONG_PASSWORD".to_string());
        }
        return Err(stderr.trim().if_empty_or(|| stdout.trim().to_string()));
    }

    let mut entries = Vec::new();
    let mut sizes = HashMap::new();
    let mut cur_path: Option<String> = None;
    let mut cur_size: u64 = 0;
    let mut cur_is_dir = false;
    let mut cur_encrypted = false;
    let mut first_encrypted_file: Option<String> = None;
    let mut in_list = false;

    let flush = |entries: &mut Vec<String>,
                 sizes: &mut HashMap<String, u64>,
                 first_enc: &mut Option<String>,
                 path_opt: &mut Option<String>,
                 size: u64,
                 is_dir: bool,
                 encrypted: bool| {
        if let Some(raw) = path_opt.take() {
            let norm = normalize_entry(&raw);
            if !norm.is_empty() && validate_archive_entries(std::slice::from_ref(&norm)).is_ok() {
                entries.push(if is_dir { format!("{norm}/") } else { norm.clone() });
                sizes.insert(norm.clone(), if is_dir { 0 } else { size });
                if !is_dir && encrypted && first_enc.is_none() {
                    *first_enc = Some(raw);
                }
            }
        }
    };

    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed == "----------" {
            in_list = true;
            continue;
        }
        if !in_list {
            continue;
        }
        if trimmed.is_empty() {
            flush(
                &mut entries,
                &mut sizes,
                &mut first_encrypted_file,
                &mut cur_path,
                cur_size,
                cur_is_dir,
                cur_encrypted,
            );
            cur_size = 0;
            cur_is_dir = false;
            cur_encrypted = false;
            continue;
        }
        if let Some(v) = trimmed.strip_prefix("Path = ") {
            cur_path = Some(v.to_string());
        } else if let Some(v) = trimmed.strip_prefix("Size = ") {
            cur_size = v.parse::<u64>().unwrap_or(0);
        } else if let Some(v) = trimmed.strip_prefix("Folder = ") {
            cur_is_dir = v == "+";
        } else if let Some(v) = trimmed.strip_prefix("Attributes = ") {
            if v.starts_with('D') {
                cur_is_dir = true;
            }
        } else if let Some(v) = trimmed.strip_prefix("Encrypted = ") {
            cur_encrypted = v == "+";
        }
    }
    flush(
        &mut entries,
        &mut sizes,
        &mut first_encrypted_file,
        &mut cur_path,
        cur_size,
        cur_is_dir,
        cur_encrypted,
    );

    // For ZIP archives where headers aren't encrypted, verify the password on one encrypted file entry.
    if let Some(sample_entry) = first_encrypted_file {
        let mut child = Command::new("7z")
            .args(["e", "-so", &format!("-p{pw}"), file, &sample_entry])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(|e| format!("Failed to verify password: {e}"))?;
        let mut buf = [0_u8; 16];
        if let Some(mut stdout_pipe) = child.stdout.take() {
            let _ = stdout_pipe.read(&mut buf);
        }
        let _ = child.kill();
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        let err_lower = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
        if err_lower.contains("wrong password") || err_lower.contains("data error in encrypted file") {
            return Err("WRONG_PASSWORD".to_string());
        }
    }

    Ok((entries, sizes))
}

pub fn extract_archive_entries_with_password(
    file: &str,
    entries: Option<&[String]>,
    dest: &Path,
    password: &str,
) -> Result<Vec<String>, String> {
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let mut cmd = Command::new("7z");
    cmd.arg("x")
        .arg("-y")
        .arg(format!("-p{password}"))
        .arg(format!("-o{}", dest.to_string_lossy()))
        .arg(file);
    if let Some(req) = entries {
        validate_archive_entries(req)?;
        for e in req {
            cmd.arg(normalize_entry(e));
        }
    }
    let out = cmd.output().map_err(|e| format!("Failed to run 7z: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let lower = format!("{stderr}\n{stdout}").to_ascii_lowercase();
        if lower.contains("wrong password") || lower.contains("can not open encrypted") {
            return Err("WRONG_PASSWORD".to_string());
        }
        return Err(stderr.trim().if_empty_or(|| stdout.trim().to_string()));
    }
    Ok(entries.map(|s| s.to_vec()).unwrap_or_default())
}

trait StrEmptyExt {
    fn if_empty_or(self, f: impl FnOnce() -> String) -> String;
}

impl StrEmptyExt for &str {
    fn if_empty_or(self, f: impl FnOnce() -> String) -> String {
        if self.is_empty() { f() } else { self.to_string() }
    }
}
