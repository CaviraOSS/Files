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
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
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
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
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
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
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
