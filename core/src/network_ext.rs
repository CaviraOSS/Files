use crate::network::{NetworkHost, net_uri};
use crate::state::hex_encode;
use chrono::Utc;
use hmac::{Hmac, Mac};
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

type HmacSha256 = Hmac<Sha256>;

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC key");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn sha256_bytes_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex_encode(&h.finalize())
}

fn encode_path_segments(path: &str) -> String {
    path.split('/')
        .map(|seg| {
            percent_encoding::utf8_percent_encode(seg, percent_encoding::NON_ALPHANUMERIC)
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn xml_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
}

fn make_ext(name: &str, is_dir: bool) -> String {
    if is_dir {
        return String::new();
    }
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| format!(".{}", s.to_ascii_lowercase()))
        .unwrap_or_default()
}

// ============================================================================
// SMB (via smbclient)
// ============================================================================

pub struct SmbAuthGuard {
    pub path: PathBuf,
}

impl Drop for SmbAuthGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn create_smb_auth(host: &NetworkHost, password: Option<&str>) -> Result<SmbAuthGuard, String> {
    let fname = format!("cavira-smb-{}", uuid::Uuid::new_v4().simple());
    let path = std::env::temp_dir().join(fname);
    let mut f = File::create(&path).map_err(|e| e.to_string())?;
    let user = if host.username.is_empty() { "guest" } else { &host.username };
    writeln!(f, "username={user}").map_err(|e| e.to_string())?;
    writeln!(f, "password={}", password.unwrap_or("")).map_err(|e| e.to_string())?;
    if !host.domain.is_empty() {
        writeln!(f, "domain={}", host.domain).map_err(|e| e.to_string())?;
    }
    drop(f);
    #[cfg(unix)]
    {
        let mut perms = fs::metadata(&path).map_err(|e| e.to_string())?.permissions();
        perms.set_mode(0o600);
        fs::set_permissions(&path, perms).map_err(|e| e.to_string())?;
    }
    Ok(SmbAuthGuard { path })
}

fn smb_split_share(host: &NetworkHost, remote: &str) -> (String, String) {
    if !host.share.trim().is_empty() {
        let clean = remote.trim_matches('/').replace('/', "\\");
        return (host.share.trim().to_string(), clean);
    }
    let trimmed = remote.trim_matches('/');
    if trimmed.is_empty() {
        return (String::new(), String::new());
    }
    match trimmed.find('/') {
        Some(i) => (trimmed[..i].to_string(), trimmed[i + 1..].replace('/', "\\")),
        None => (trimmed.to_string(), String::new()),
    }
}

fn smb_err(stderr: &str, stdout: &str) -> String {
    let all = format!("{stderr}\n{stdout}");
    let lower = all.to_ascii_lowercase();
    if lower.contains("logon_failure") || lower.contains("access_denied") || lower.contains("wrong_password") {
        return "AUTH_REQUIRED".to_string();
    }
    let msg = stderr.trim();
    if !msg.is_empty() {
        msg.to_string()
    } else {
        let out = stdout.trim();
        if out.is_empty() { "SMB command failed".to_string() } else { out.lines().last().unwrap_or(out).to_string() }
    }
}

fn smb_ls_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s{2}(.+?)\s+([DAHSRCN]*)\s+(\d+)\s+([A-Z][a-z]{2}\s+[A-Z][a-z]{2}\s+\d+\s+[\d:]+\s+\d{4})\s*$").unwrap()
    })
}

pub fn smb_list_dir(host: &NetworkHost, remote: &str, password: Option<&str>) -> Result<Vec<Value>, String> {
    let guard = create_smb_auth(host, password)?;
    let (share, subpath) = smb_split_share(host, remote);

    if share.is_empty() {
        let out = Command::new("smbclient")
            .args(["-L", &format!("//{}", host.host), "-p", &host.port.to_string(), "-A"])
            .arg(&guard.path)
            .arg("-g")
            .output()
            .map_err(|e| format!("smbclient not found or failed: {e}"))?;
        if !out.status.success() {
            return Err(smb_err(&String::from_utf8_lossy(&out.stderr), &String::from_utf8_lossy(&out.stdout)));
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut items = Vec::new();
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("Disk|") {
                let name = rest.split('|').next().unwrap_or("").trim();
                if name.is_empty() || name.ends_with('$') {
                    continue;
                }
                items.push(json!({
                    "name": name,
                    "path": net_uri("smb", &host.id, &format!("/{name}")),
                    "isDirectory": true,
                    "isFile": false,
                    "isSymlink": false,
                    "isHidden": false,
                    "size": 0,
                    "extension": "",
                }));
            }
        }
        return Ok(items);
    }

    let c_cmd = if subpath.is_empty() {
        "ls".to_string()
    } else {
        format!("cd \"{}\"; ls", subpath.replace('"', "\\\""))
    };
    let out = Command::new("smbclient")
        .arg(format!("//{}/{}", host.host, share))
        .args(["-p", &host.port.to_string(), "-A"])
        .arg(&guard.path)
        .args(["-c", &c_cmd])
        .output()
        .map_err(|e| format!("smbclient failed: {e}"))?;
    if !out.status.success() {
        return Err(smb_err(&String::from_utf8_lossy(&out.stderr), &String::from_utf8_lossy(&out.stdout)));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let re = smb_ls_re();
    let dir_clean = remote.trim_end_matches('/');
    let mut items = Vec::new();
    for line in text.lines() {
        let Some(caps) = re.captures(line) else { continue };
        let name = caps[1].trim().to_string();
        if name == "." || name == ".." || name.is_empty() {
            continue;
        }
        let attrs = &caps[2];
        let is_dir = attrs.contains('D');
        let is_hidden = attrs.contains('H') || name.starts_with('.');
        let size = caps[3].parse::<u64>().unwrap_or(0);
        let modified = caps[4].trim();
        let full_remote = if dir_clean.is_empty() {
            format!("/{name}")
        } else {
            format!("{dir_clean}/{name}")
        };
        items.push(json!({
            "name": name,
            "path": net_uri("smb", &host.id, &full_remote),
            "isDirectory": is_dir,
            "isFile": !is_dir,
            "isSymlink": false,
            "isHidden": is_hidden,
            "size": if is_dir { 0 } else { size },
            "extension": make_ext(&name, is_dir),
            "modifiedAt": modified,
        }));
    }
    Ok(items)
}

pub fn smb_fetch(host: &NetworkHost, remote: &str, dst: &Path, password: Option<&str>) -> Result<(), String> {
    let guard = create_smb_auth(host, password)?;
    let (share, subpath) = smb_split_share(host, remote);
    if share.is_empty() || subpath.is_empty() {
        return Err("Invalid SMB file path".to_string());
    }
    let cmd_str = format!("get \"{}\" \"{}\"", subpath.replace('"', "\\\""), dst.to_string_lossy().replace('"', "\\\""));
    let out = Command::new("smbclient")
        .arg(format!("//{}/{}", host.host, share))
        .args(["-p", &host.port.to_string(), "-A"])
        .arg(&guard.path)
        .args(["-c", &cmd_str])
        .output()
        .map_err(|e| format!("smbclient failed: {e}"))?;
    if !out.status.success() {
        return Err(smb_err(&String::from_utf8_lossy(&out.stderr), &String::from_utf8_lossy(&out.stdout)));
    }
    Ok(())
}

pub fn smb_send(host: &NetworkHost, local: &Path, remote: &str, password: Option<&str>) -> Result<(), String> {
    let guard = create_smb_auth(host, password)?;
    let (share, subpath) = smb_split_share(host, remote);
    if share.is_empty() || subpath.is_empty() {
        return Err("Invalid SMB target path".to_string());
    }
    let cmd_str = format!("put \"{}\" \"{}\"", local.to_string_lossy().replace('"', "\\\""), subpath.replace('"', "\\\""));
    let out = Command::new("smbclient")
        .arg(format!("//{}/{}", host.host, share))
        .args(["-p", &host.port.to_string(), "-A"])
        .arg(&guard.path)
        .args(["-c", &cmd_str])
        .output()
        .map_err(|e| format!("smbclient failed: {e}"))?;
    if !out.status.success() {
        return Err(smb_err(&String::from_utf8_lossy(&out.stderr), &String::from_utf8_lossy(&out.stdout)));
    }
    Ok(())
}

pub fn smb_mkdir(host: &NetworkHost, remote: &str, password: Option<&str>) -> Result<(), String> {
    let guard = create_smb_auth(host, password)?;
    let (share, subpath) = smb_split_share(host, remote);
    let out = Command::new("smbclient")
        .arg(format!("//{}/{}", host.host, share))
        .args(["-p", &host.port.to_string(), "-A"])
        .arg(&guard.path)
        .args(["-c", &format!("mkdir \"{}\"", subpath.replace('"', "\\\""))])
        .output()
        .map_err(|e| format!("smbclient failed: {e}"))?;
    if !out.status.success() {
        return Err(smb_err(&String::from_utf8_lossy(&out.stderr), &String::from_utf8_lossy(&out.stdout)));
    }
    Ok(())
}

pub fn smb_rename(host: &NetworkHost, src: &str, dst: &str, password: Option<&str>) -> Result<(), String> {
    let guard = create_smb_auth(host, password)?;
    let (s_share, s_sub) = smb_split_share(host, src);
    let (d_share, d_sub) = smb_split_share(host, dst);
    if s_share != d_share {
        return Err("Cross-share SMB move is not supported".to_string());
    }
    let out = Command::new("smbclient")
        .arg(format!("//{}/{}", host.host, s_share))
        .args(["-p", &host.port.to_string(), "-A"])
        .arg(&guard.path)
        .args(["-c", &format!("rename \"{}\" \"{}\"", s_sub.replace('"', "\\\""), d_sub.replace('"', "\\\""))])
        .output()
        .map_err(|e| format!("smbclient failed: {e}"))?;
    if !out.status.success() {
        return Err(smb_err(&String::from_utf8_lossy(&out.stderr), &String::from_utf8_lossy(&out.stdout)));
    }
    Ok(())
}

pub fn smb_delete(host: &NetworkHost, remote: &str, password: Option<&str>) -> Result<(), String> {
    let guard = create_smb_auth(host, password)?;
    let (share, subpath) = smb_split_share(host, remote);
    let del = Command::new("smbclient")
        .arg(format!("//{}/{}", host.host, share))
        .args(["-p", &host.port.to_string(), "-A"])
        .arg(&guard.path)
        .args(["-c", &format!("del \"{}\"", subpath.replace('"', "\\\""))])
        .output()
        .map_err(|e| format!("smbclient failed: {e}"))?;
    if del.status.success() {
        return Ok(());
    }
    let rmdir = Command::new("smbclient")
        .arg(format!("//{}/{}", host.host, share))
        .args(["-p", &host.port.to_string(), "-A"])
        .arg(&guard.path)
        .args(["-c", &format!("rmdir \"{}\"", subpath.replace('"', "\\\""))])
        .output()
        .map_err(|e| format!("smbclient failed: {e}"))?;
    if !rmdir.status.success() {
        return Err(smb_err(&String::from_utf8_lossy(&rmdir.stderr), &String::from_utf8_lossy(&rmdir.stdout)));
    }
    Ok(())
}

pub fn smb_shell_args(host: &NetworkHost, remote: &str, password: Option<&str>) -> Result<(Vec<String>, SmbAuthGuard, String), String> {
    let guard = create_smb_auth(host, password)?;
    let (share, subpath) = smb_split_share(host, remote);
    let target_share = if share.is_empty() { "IPC$" } else { &share };
    let mut args = vec![
        format!("//{}/{}", host.host, target_share),
        "-p".to_string(),
        host.port.to_string(),
        "-A".to_string(),
        guard.path.to_string_lossy().into_owned(),
    ];
    if !subpath.is_empty() {
        args.push("-D".to_string());
        args.push(subpath);
    }
    let title = if host.label.is_empty() { host.host.clone() } else { host.label.clone() };
    Ok((args, guard, title))
}

// ============================================================================
// WebDAV (via curl HTTP/HTTPS)
// ============================================================================

fn webdav_url(host: &NetworkHost, remote: &str) -> String {
    let scheme = if host.use_tls || host.port == 443 { "https" } else { "http" };
    let base_path = host.endpoint_path.trim().trim_end_matches('/');
    let rel = remote.trim_start_matches('/');
    let combined = if base_path.is_empty() {
        format!("/{rel}")
    } else if rel.is_empty() {
        format!("{base_path}/")
    } else {
        format!("{base_path}/{rel}")
    };
    let enc = encode_path_segments(&combined);
    let port_part = if (scheme == "https" && host.port == 443) || (scheme == "http" && host.port == 80) {
        String::new()
    } else {
        format!(":{}", host.port)
    };
    format!("{scheme}://{}{port_part}{enc}", host.host.trim_end_matches('/'))
}

fn run_curl_dav(host: &NetworkHost, password: Option<&str>, args: &[String], body: Option<&str>) -> Result<std::process::Output, String> {
    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "--show-error", "--connect-timeout", "10", "--max-time", "180"]);
    if host.insecure_tls {
        cmd.arg("-k");
    }
    cmd.args(["--config", "-"]);
    cmd.args(args);
    cmd.arg("-w").arg("\n__HTTP_CODE__:%{http_code}");
    if let Some(b) = body {
        cmd.args(["--data-raw", b]);
    }
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| format!("curl failed: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        if !host.username.is_empty() {
            let pw = password.unwrap_or("");
            let escaped = format!("{}:{}", host.username, pw)
                .replace('\\', "\\\\")
                .replace('"', "\\\"");
            let _ = writeln!(stdin, "user = \"{escaped}\"");
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() { "WebDAV request failed".to_string() } else { err });
    }
    let full = String::from_utf8_lossy(&out.stdout);
    if let Some((_, code_str)) = full.rsplit_once("\n__HTTP_CODE__:") {
        let code = code_str.trim().parse::<u16>().unwrap_or(0);
        if code == 401 || code == 403 {
            return Err("AUTH_REQUIRED".to_string());
        }
        if code >= 400 {
            return Err(format!("WebDAV HTTP error {code}"));
        }
    }
    Ok(out)
}

fn xml_tag_value(block: &str, tag: &str) -> Option<String> {
    let pat = format!(r"(?is)<(?:[a-z0-9_-]+:)?{tag}(?:\s[^>]*)?>(.*?)</(?:[a-z0-9_-]+:)?{tag}>");
    let re = Regex::new(&pat).ok()?;
    re.captures(block).map(|c| xml_unescape(c[1].trim()))
}

pub fn webdav_list_dir(host: &NetworkHost, remote: &str, password: Option<&str>) -> Result<Vec<Value>, String> {
    let clean = if remote.is_empty() { "/" } else { remote };
    let url = webdav_url(host, &format!("{}/", clean.trim_end_matches('/')));
    let prop_body = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:displayname/><d:getcontentlength/><d:getlastmodified/><d:resourcetype/></d:prop></d:propfind>"#;
    let out = run_curl_dav(
        host,
        password,
        &[
            "-X".to_string(), "PROPFIND".to_string(),
            "-H".to_string(), "Depth: 1".to_string(),
            "-H".to_string(), "Content-Type: application/xml".to_string(),
            url,
        ],
        Some(prop_body),
    )?;
    let raw = String::from_utf8_lossy(&out.stdout);
    let body = raw.rsplit_once("\n__HTTP_CODE__:").map(|(b, _)| b).unwrap_or(&raw);
    let resp_re = Regex::new(r"(?is)<(?:[a-z0-9_-]+:)?response(?:\s[^>]*)?>(.*?)</(?:[a-z0-9_-]+:)?response>").unwrap();
    let base_prefix = host.endpoint_path.trim().trim_end_matches('/').to_string();
    let self_clean = clean.trim_end_matches('/');

    let mut items = Vec::new();
    for caps in resp_re.captures_iter(body) {
        let block = &caps[1];
        let Some(href_raw) = xml_tag_value(block, "href") else { continue };
        let href_path = if let Ok(parsed) = url::Url::parse(&href_raw) {
            parsed.path().to_string()
        } else {
            href_raw
        };
        let decoded = percent_encoding::percent_decode_str(&href_path).decode_utf8_lossy().into_owned();
        let rel_full = if !base_prefix.is_empty() && decoded.starts_with(&base_prefix) {
            decoded[base_prefix.len()..].to_string()
        } else {
            decoded
        };
        let trimmed = rel_full.trim_end_matches('/');
        if trimmed == self_clean || trimmed.is_empty() {
            continue;
        }
        let name = trimmed.rsplit('/').next().unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        let rtype = xml_tag_value(block, "resourcetype").unwrap_or_default().to_ascii_lowercase();
        let is_dir = rtype.contains("collection") || href_path.ends_with('/');
        let size = xml_tag_value(block, "getcontentlength")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let modified = xml_tag_value(block, "getlastmodified").unwrap_or_default();
        let full_remote = if self_clean.is_empty() {
            format!("/{name}")
        } else {
            format!("{self_clean}/{name}")
        };
        items.push(json!({
            "name": name,
            "path": net_uri("webdav", &host.id, &full_remote),
            "isDirectory": is_dir,
            "isFile": !is_dir,
            "isSymlink": false,
            "isHidden": name.starts_with('.'),
            "size": if is_dir { 0 } else { size },
            "extension": make_ext(&name, is_dir),
            "modifiedAt": modified,
        }));
    }
    Ok(items)
}

pub fn webdav_fetch(host: &NetworkHost, remote: &str, dst: &Path, password: Option<&str>) -> Result<(), String> {
    let url = webdav_url(host, remote);
    run_curl_dav(host, password, &["-o".to_string(), dst.to_string_lossy().into_owned(), url], None)?;
    Ok(())
}

pub fn webdav_send(host: &NetworkHost, local: &Path, remote: &str, password: Option<&str>) -> Result<(), String> {
    let url = webdav_url(host, remote);
    run_curl_dav(host, password, &["-T".to_string(), local.to_string_lossy().into_owned(), url], None)?;
    Ok(())
}

pub fn webdav_mkdir(host: &NetworkHost, remote: &str, password: Option<&str>) -> Result<(), String> {
    let url = webdav_url(host, &format!("{}/", remote.trim_end_matches('/')));
    run_curl_dav(host, password, &["-X".to_string(), "MKCOL".to_string(), url], None)?;
    Ok(())
}

pub fn webdav_move(host: &NetworkHost, src: &str, dst: &str, password: Option<&str>) -> Result<(), String> {
    let src_url = webdav_url(host, src);
    let dst_url = webdav_url(host, dst);
    run_curl_dav(
        host,
        password,
        &[
            "-X".to_string(), "MOVE".to_string(),
            "-H".to_string(), format!("Destination: {dst_url}"),
            "-H".to_string(), "Overwrite: T".to_string(),
            src_url,
        ],
        None,
    )?;
    Ok(())
}

pub fn webdav_copy(host: &NetworkHost, src: &str, dst: &str, password: Option<&str>) -> Result<(), String> {
    let src_url = webdav_url(host, src);
    let dst_url = webdav_url(host, dst);
    run_curl_dav(
        host,
        password,
        &[
            "-X".to_string(), "COPY".to_string(),
            "-H".to_string(), format!("Destination: {dst_url}"),
            "-H".to_string(), "Overwrite: T".to_string(),
            src_url,
        ],
        None,
    )?;
    Ok(())
}

pub fn webdav_delete(host: &NetworkHost, remote: &str, password: Option<&str>) -> Result<(), String> {
    let url = webdav_url(host, remote);
    run_curl_dav(host, password, &["-X".to_string(), "DELETE".to_string(), url], None)?;
    Ok(())
}

// ============================================================================
// S3 / S3-compatible (pure Rust SigV4 + curl)
// ============================================================================

fn s3_host_and_url(host: &NetworkHost, key: &str, query: &str) -> (String, String, String) {
    let scheme = if host.use_tls || host.port == 443 { "https" } else { "http" };
    let bucket = host.bucket.trim();
    let endpoint = host
        .host
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/');
    let port_part = if (scheme == "https" && host.port == 443) || (scheme == "http" && host.port == 80) {
        String::new()
    } else {
        format!(":{}", host.port)
    };
    let clean_key = key.trim_start_matches('/');
    let enc_key = if clean_key.is_empty() {
        String::new()
    } else {
        encode_path_segments(clean_key)
    };

    let (host_hdr, canon_uri) = if host.path_style || bucket.is_empty() {
        let h = format!("{endpoint}{port_part}");
        let u = if bucket.is_empty() {
            "/".to_string()
        } else if enc_key.is_empty() {
            format!("/{bucket}/")
        } else {
            format!("/{bucket}/{enc_key}")
        };
        (h, u)
    } else {
        let h = format!("{bucket}.{endpoint}{port_part}");
        let u = if enc_key.is_empty() { "/".to_string() } else { format!("/{enc_key}") };
        (h, u)
    };

    let url = if query.is_empty() {
        format!("{scheme}://{host_hdr}{canon_uri}")
    } else {
        format!("{scheme}://{host_hdr}{canon_uri}?{query}")
    };
    (host_hdr, canon_uri, url)
}

fn run_s3_request(
    host: &NetworkHost,
    secret_key: Option<&str>,
    method: &str,
    key: &str,
    query: &str,
    extra_headers: &[(&str, String)],
    curl_args: &[String],
) -> Result<std::process::Output, String> {
    let access_key = host.username.trim();
    let secret = secret_key.unwrap_or("");
    let region = if host.region.trim().is_empty() { "us-east-1" } else { host.region.trim() };
    let (host_hdr, canon_uri, url) = s3_host_and_url(host, key, query);

    let now = Utc::now();
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = now.format("%Y%m%d").to_string();
    let payload_hash = "UNSIGNED-PAYLOAD".to_string();

    let mut hdrs: Vec<(String, String)> = vec![
        ("host".to_string(), host_hdr),
        ("x-amz-content-sha256".to_string(), payload_hash.clone()),
        ("x-amz-date".to_string(), amz_date.clone()),
    ];
    for (k, v) in extra_headers {
        hdrs.push((k.to_ascii_lowercase(), v.trim().to_string()));
    }
    hdrs.sort_by(|a, b| a.0.cmp(&b.0));

    let canon_headers = hdrs.iter().map(|(k, v)| format!("{k}:{v}\n")).collect::<String>();
    let signed_headers = hdrs.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");
    let canon_req = format!("{method}\n{canon_uri}\n{query}\n{canon_headers}\n{signed_headers}\n{payload_hash}");

    let scope = format!("{date_stamp}/{region}/s3/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_bytes_hex(canon_req.as_bytes())
    );

    let k_date = hmac_sha256(format!("AWS4{secret}").as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex_encode(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    let auth = format!("AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}");

    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "--show-error", "--connect-timeout", "10", "--max-time", "180"]);
    if host.insecure_tls {
        cmd.arg("-k");
    }
    cmd.args(["-X", method]);
    cmd.arg("-H").arg(format!("x-amz-date: {amz_date}"));
    cmd.arg("-H").arg(format!("x-amz-content-sha256: {payload_hash}"));
    if !access_key.is_empty() && !secret.is_empty() {
        cmd.arg("-H").arg(format!("Authorization: {auth}"));
    }
    for (k, v) in extra_headers {
        cmd.arg("-H").arg(format!("{k}: {v}"));
    }
    cmd.args(curl_args);
    cmd.arg(&url).arg("-w").arg("\n__HTTP_CODE__:%{http_code}");

    let out = cmd.output().map_err(|e| format!("curl failed: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() { "S3 request failed".to_string() } else { err });
    }
    let full = String::from_utf8_lossy(&out.stdout);
    if let Some((_, code_str)) = full.rsplit_once("\n__HTTP_CODE__:") {
        let code = code_str.trim().parse::<u16>().unwrap_or(0);
        if code == 401 || code == 403 {
            return Err("AUTH_REQUIRED".to_string());
        }
        if code >= 400 {
            return Err(format!("S3 HTTP error {code}"));
        }
    }
    Ok(out)
}

pub fn s3_list_dir(host: &NetworkHost, remote: &str, secret_key: Option<&str>) -> Result<Vec<Value>, String> {
    let prefix = remote.trim_matches('/');
    let prefix_slash = if prefix.is_empty() {
        String::new()
    } else {
        format!("{prefix}/")
    };
    let enc_prefix = percent_encoding::utf8_percent_encode(&prefix_slash, percent_encoding::NON_ALPHANUMERIC).to_string();
    let query = format!("delimiter=%2F&list-type=2&prefix={enc_prefix}");
    let out = run_s3_request(host, secret_key, "GET", "", &query, &[], &[])?;
    let raw = String::from_utf8_lossy(&out.stdout);
    let body = raw.rsplit_once("\n__HTTP_CODE__:").map(|(b, _)| b).unwrap_or(&raw);

    let mut items = Vec::new();
    let cp_re = Regex::new(r"(?is)<CommonPrefixes>(.*?)</CommonPrefixes>").unwrap();
    for caps in cp_re.captures_iter(body) {
        let Some(p) = xml_tag_value(&caps[1], "Prefix") else { continue };
        let rel = p.strip_prefix(&prefix_slash).unwrap_or(&p).trim_end_matches('/');
        if rel.is_empty() {
            continue;
        }
        items.push(json!({
            "name": rel,
            "path": net_uri("s3", &host.id, &format!("/{prefix_slash}{rel}")),
            "isDirectory": true,
            "isFile": false,
            "isSymlink": false,
            "isHidden": rel.starts_with('.'),
            "size": 0,
            "extension": "",
        }));
    }

    let c_re = Regex::new(r"(?is)<Contents>(.*?)</Contents>").unwrap();
    for caps in c_re.captures_iter(body) {
        let block = &caps[1];
        let Some(k) = xml_tag_value(block, "Key") else { continue };
        if k == prefix_slash || k.ends_with('/') {
            continue;
        }
        let rel = k.strip_prefix(&prefix_slash).unwrap_or(&k);
        if rel.is_empty() {
            continue;
        }
        let size = xml_tag_value(block, "Size").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        let modified = xml_tag_value(block, "LastModified").unwrap_or_default();
        items.push(json!({
            "name": rel,
            "path": net_uri("s3", &host.id, &format!("/{k}")),
            "isDirectory": false,
            "isFile": true,
            "isSymlink": false,
            "isHidden": rel.starts_with('.'),
            "size": size,
            "extension": make_ext(rel, false),
            "modifiedAt": modified,
        }));
    }
    Ok(items)
}

pub fn s3_fetch(host: &NetworkHost, remote: &str, dst: &Path, secret_key: Option<&str>) -> Result<(), String> {
    let key = remote.trim_start_matches('/');
    run_s3_request(host, secret_key, "GET", key, "", &[], &["-o".to_string(), dst.to_string_lossy().into_owned()])?;
    Ok(())
}

pub fn s3_send(host: &NetworkHost, local: &Path, remote: &str, secret_key: Option<&str>) -> Result<(), String> {
    let key = remote.trim_start_matches('/');
    run_s3_request(host, secret_key, "PUT", key, "", &[], &["-T".to_string(), local.to_string_lossy().into_owned()])?;
    Ok(())
}

pub fn s3_mkdir(host: &NetworkHost, remote: &str, secret_key: Option<&str>) -> Result<(), String> {
    let key = format!("{}/", remote.trim_matches('/'));
    run_s3_request(host, secret_key, "PUT", &key, "", &[("Content-Length", "0".to_string())], &[])?;
    Ok(())
}

pub fn s3_copy(host: &NetworkHost, src: &str, dst: &str, secret_key: Option<&str>) -> Result<(), String> {
    let copy_src = format!("/{}/{}", host.bucket.trim(), encode_path_segments(src.trim_start_matches('/')));
    let dst_key = dst.trim_start_matches('/');
    run_s3_request(host, secret_key, "PUT", dst_key, "", &[("x-amz-copy-source", copy_src)], &[])?;
    Ok(())
}

pub fn s3_delete(host: &NetworkHost, remote: &str, secret_key: Option<&str>) -> Result<(), String> {
    let key = remote.trim_start_matches('/');
    run_s3_request(host, secret_key, "DELETE", key, "", &[], &[])?;
    Ok(())
}
