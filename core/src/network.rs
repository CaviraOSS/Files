use crate::state::{AppState, OpGate, now_ms, sha256_hex};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, OnceLock},
};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

const DB_FILE: &str = "network_hosts.json";

static HOSTS_PATH: OnceLock<PathBuf> = OnceLock::new();
static SESSION_PASSWORDS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();

pub fn init(db_dir: &Path) {
    let _ = HOSTS_PATH.set(db_dir.join(DB_FILE));
    let _ = SESSION_PASSWORDS.set(Mutex::new(HashMap::new()));
}

fn hosts_file() -> Option<PathBuf> {
    HOSTS_PATH.get().cloned()
}

fn session_passwords() -> &'static Mutex<HashMap<String, String>> {
    SESSION_PASSWORDS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn set_session_password(id: &str, password: String) {
    if let Ok(mut map) = session_passwords().lock() {
        if password.is_empty() {
            map.remove(id);
        } else {
            map.insert(id.to_string(), password);
        }
    }
}

pub fn get_session_password(id: &str) -> Option<String> {
    session_passwords().lock().ok().and_then(|m| m.get(id).cloned())
}

pub fn is_net_path(val: &str) -> bool {
    let lower = val.to_ascii_lowercase();
    lower.starts_with("sftp://")
        || lower.starts_with("ftp://")
        || lower.starts_with("ftps://")
        || lower.starts_with("scp://")
        || lower.starts_with("smb://")
        || lower.starts_with("s3://")
        || lower.starts_with("webdav://")
        || lower.starts_with("webdavs://")
        || val == "/net"
        || val.starts_with("/net/")
}

pub fn is_smb_net_path(val: &str) -> bool {
    let Some((host_id, _)) = parse_net_path(val) else {
        return false;
    };
    get_host(&host_id).map(|h| h.protocol == "smb").unwrap_or(false)
}

pub fn smb_shell_spec(val: &str) -> Result<(Vec<String>, crate::network_ext::SmbAuthGuard, String), String> {
    let (host_id, remote) = parse_net_path(val).ok_or_else(|| format!("Invalid SMB path: {val}"))?;
    let host = get_host(&host_id)?;
    let pw = resolve_password(&host, None);
    crate::network_ext::smb_shell_args(&host, &remote, pw.as_deref())
}

pub fn host_summary_for_terminal(val: &str) -> Option<(String, String, String)> {
    let (host_id, remote) = parse_net_path(val)?;
    let host = get_host(&host_id).ok()?;
    let label = if host.label.is_empty() { host.host.clone() } else { host.label.clone() };
    let display = format!("{}://{}{}", host.protocol, host.host, remote);
    Some((host.protocol, label, display))
}

pub fn is_ssh_net_path(val: &str) -> bool {
    let Some((host_id, _)) = parse_net_path(val) else {
        return false;
    };
    get_host(&host_id)
        .map(|h| h.protocol == "sftp" || h.protocol == "scp")
        .unwrap_or(false)
}

pub fn net_uri(proto: &str, host_id: &str, remote: &str) -> String {
    let clean = if remote.is_empty() || remote == "/" {
        "/"
    } else {
        remote
    };
    if clean.starts_with('/') {
        format!("{proto}://{host_id}{clean}")
    } else {
        format!("{proto}://{host_id}/{clean}")
    }
}

pub fn parse_net_path(val: &str) -> Option<(String, String)> {
    let trimmed = val.trim();
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(s) = [
        "sftp://",
        "ftps://",
        "ftp://",
        "scp://",
        "smb://",
        "s3://",
        "webdavs://",
        "webdav://",
    ]
        .iter()
        .find_map(|p| lower.starts_with(p).then(|| &trimmed[p.len()..]))
    {
        s
    } else if trimmed == "/net" || trimmed.starts_with("/net/") {
        trimmed.strip_prefix("/net").unwrap_or("").trim_start_matches('/')
    } else {
        return None;
    };

    if rest.is_empty() {
        return None;
    }
    let (host_id, sub) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if host_id.is_empty() {
        return None;
    }
    let remote = if sub.is_empty() {
        "/".to_string()
    } else if sub.starts_with('/') {
        sub.to_string()
    } else {
        format!("/{sub}")
    };
    Some((host_id.to_string(), remote))
}

pub fn parent_net(val: &str) -> Option<String> {
    let (host_id, remote) = parse_net_path(val)?;
    let host = get_host(&host_id).ok()?;
    let trimmed = remote.trim_end_matches('/');
    let par = match trimmed.rfind('/') {
        Some(0) | None => "/",
        Some(i) => &trimmed[..i],
    };
    Some(net_uri(&host.protocol, &host.id, par))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkHost {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub group: String,
    pub protocol: String,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default = "default_auth")]
    pub auth_type: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub key_path: Option<String>,
    #[serde(default = "default_initial_path")]
    pub initial_path: String,
    #[serde(default)]
    pub insecure_tls: bool,
    #[serde(default)]
    pub share: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub bucket: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub path_style: bool,
    #[serde(default = "default_tls")]
    pub use_tls: bool,
    #[serde(default)]
    pub endpoint_path: String,
    #[serde(default)]
    pub last_connected_at: Option<u64>,
}

fn default_tls() -> bool {
    true
}

fn default_auth() -> String {
    "password".to_string()
}

fn default_initial_path() -> String {
    "/".to_string()
}

impl NetworkHost {
    pub fn to_public_json(&self) -> Value {
        let has_saved = self.password.as_deref().map(|s| !s.is_empty()).unwrap_or(false);
        let has_session = get_session_password(&self.id).map(|s| !s.is_empty()).unwrap_or(false);
        json!({
            "id": self.id,
            "label": self.label,
            "group": self.group,
            "protocol": self.protocol,
            "host": self.host,
            "port": self.port,
            "username": self.username,
            "authType": self.auth_type,
            "hasPassword": has_saved || has_session,
            "savedPassword": has_saved,
            "keyPath": self.key_path.clone().unwrap_or_default(),
            "initialPath": if self.initial_path.is_empty() { "/" } else { &self.initial_path },
            "insecureTls": self.insecure_tls,
            "share": self.share,
            "domain": self.domain,
            "bucket": self.bucket,
            "region": if self.region.is_empty() { "us-east-1" } else { &self.region },
            "pathStyle": self.path_style,
            "useTls": self.use_tls,
            "endpointPath": self.endpoint_path,
            "lastConnectedAt": self.last_connected_at,
        })
    }
}

fn default_port(proto: &str) -> u16 {
    match proto {
        "ftp" | "ftps" => 21,
        "smb" => 445,
        "s3" | "webdav" => 443,
        _ => 22,
    }
}

fn valid_proto(p: &str) -> Result<String, String> {
    let lower = p.trim().to_ascii_lowercase();
    match lower.as_str() {
        "sftp" | "ftp" | "ftps" | "scp" | "smb" | "s3" | "webdav" => Ok(lower),
        "webdavs" => Ok("webdav".to_string()),
        _ => Err(format!("Unsupported protocol: {p}")),
    }
}

fn load_hosts_raw() -> Vec<NetworkHost> {
    let Some(path) = hosts_file() else {
        return Vec::new();
    };
    let Ok(raw) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_hosts_raw(hosts: &[NetworkHost]) -> Result<(), String> {
    let path = hosts_file().ok_or_else(|| "Network store not initialized".to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let data = serde_json::to_string_pretty(hosts).map_err(|e| e.to_string())?;
    fs::write(&path, data).map_err(|e| e.to_string())
}

fn get_host(id: &str) -> Result<NetworkHost, String> {
    load_hosts_raw()
        .into_iter()
        .find(|h| h.id == id)
        .ok_or_else(|| format!("Host not found: {id}"))
}

fn resolve_password(host: &NetworkHost, override_pw: Option<&str>) -> Option<String> {
    if let Some(p) = override_pw {
        if !p.is_empty() {
            return Some(p.to_string());
        }
    }
    if let Some(p) = get_session_password(&host.id) {
        if !p.is_empty() {
            return Some(p);
        }
    }
    host.password.clone().filter(|s| !s.is_empty())
}

pub fn hosts_list(_state: &AppState) -> Value {
    let hosts: Vec<Value> = load_hosts_raw().iter().map(|h| h.to_public_json()).collect();
    json!({ "hosts": hosts })
}

pub fn host_save(_state: &AppState, input: Value) -> Result<Value, String> {
    let proto = valid_proto(
        input
            .get("protocol")
            .and_then(|v| v.as_str())
            .unwrap_or("sftp"),
    )?;
    let hostname = input
        .get("host")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if hostname.is_empty() {
        return Err("Hostname or IP address is required".to_string());
    }
    let port = input
        .get("port")
        .and_then(|v| v.as_u64())
        .map(|p| p.clamp(1, 65535) as u16)
        .unwrap_or_else(|| default_port(&proto));
    let username = input
        .get("username")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let label = input
        .get("label")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if username.is_empty() {
                hostname.clone()
            } else {
                format!("{username}@{hostname}")
            }
        });
    let group = input
        .get("group")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let auth_type = input
        .get("authType")
        .and_then(|v| v.as_str())
        .unwrap_or("password")
        .to_ascii_lowercase();
    let save_pw = input
        .get("savePassword")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let raw_pw = input
        .get("password")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let key_path = input
        .get("keyPath")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let initial_path = input
        .get("initialPath")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/".to_string());
    let insecure_tls = input
        .get("insecureTls")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let share = input
        .get("share")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .trim_matches('/')
        .to_string();
    let domain = input
        .get("domain")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let bucket = input
        .get("bucket")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let region = input
        .get("region")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "us-east-1".to_string());
    let path_style = input
        .get("pathStyle")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let use_tls = input
        .get("useTls")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let endpoint_path = input
        .get("endpointPath")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    let mut hosts = load_hosts_raw();
    let existing_id = input
        .get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let id = existing_id.unwrap_or_else(|| {
        let slug: String = label
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>()
            .trim_matches('-')
            .chars()
            .take(20)
            .collect();
        let short = &uuid::Uuid::new_v4().simple().to_string()[..6];
        if slug.is_empty() {
            format!("host-{short}")
        } else {
            format!("{slug}-{short}")
        }
    });

    let prev = hosts.iter().find(|h| h.id == id).cloned();
    let final_pw = match (save_pw, raw_pw.as_deref()) {
        (true, Some(p)) if !p.is_empty() => Some(p.to_string()),
        (true, _) => prev.as_ref().and_then(|h| h.password.clone()),
        (false, _) => None,
    };
    if let Some(p) = raw_pw.as_deref() {
        if !p.is_empty() {
            set_session_password(&id, p.to_string());
        }
    }

    let entry = NetworkHost {
        id: id.clone(),
        label,
        group,
        protocol: proto,
        host: hostname,
        port,
        username,
        auth_type,
        password: final_pw,
        key_path,
        initial_path: if initial_path.starts_with('/') {
            initial_path
        } else {
            format!("/{initial_path}")
        },
        insecure_tls,
        share,
        domain,
        bucket,
        region,
        path_style,
        use_tls,
        endpoint_path,
        last_connected_at: prev.and_then(|h| h.last_connected_at),
    };

    if let Some(slot) = hosts.iter_mut().find(|h| h.id == id) {
        *slot = entry.clone();
    } else {
        hosts.push(entry.clone());
    }
    save_hosts_raw(&hosts)?;
    Ok(entry.to_public_json())
}

pub fn host_delete(_state: &AppState, id: String) -> Result<Value, String> {
    let mut hosts = load_hosts_raw();
    let before = hosts.len();
    hosts.retain(|h| h.id != id);
    if hosts.len() == before {
        return Err("Host not found".to_string());
    }
    save_hosts_raw(&hosts)?;
    if let Ok(mut map) = session_passwords().lock() {
        map.remove(&id);
    }
    Ok(json!({ "ok": true }))
}

fn touch_last_connected(id: &str) {
    let mut hosts = load_hosts_raw();
    if let Some(h) = hosts.iter_mut().find(|h| h.id == id) {
        h.last_connected_at = Some(now_ms());
        let _ = save_hosts_raw(&hosts);
    }
}

pub fn host_test(_state: &AppState, id: String, password: Option<String>) -> Result<Value, String> {
    let host = get_host(&id)?;
    let pw = resolve_password(&host, password.as_deref());
    let start = if host.initial_path.is_empty() {
        "/"
    } else {
        &host.initial_path
    };
    list_host_dir(&host, start, pw.as_deref())?;
    if let Some(p) = password.filter(|s| !s.is_empty()) {
        set_session_password(&id, p);
    }
    touch_last_connected(&id);
    Ok(json!({ "ok": true }))
}

pub fn host_unlock(_state: &AppState, id: String, password: String) -> Result<Value, String> {
    let host = get_host(&id)?;
    let start = if host.initial_path.is_empty() {
        "/"
    } else {
        &host.initial_path
    };
    list_host_dir(&host, start, Some(&password))?;
    set_session_password(&id, password);
    touch_last_connected(&id);
    Ok(json!({ "ok": true }))
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

fn encode_url_path(path: &str) -> String {
    path.split('/')
        .map(|seg| {
            percent_encoding::utf8_percent_encode(seg, percent_encoding::NON_ALPHANUMERIC)
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn ls_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([ldrwxstSTcbps-]{10})\+?\s+\d+\s+(\S+)\s+(\S+)\s+(\d+)\s+([A-Za-z]{3}\s+\d+\s+[\d:]+|\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2}(?::\d{2})?(?:\.\d+)?(?:\s+[+-]\d{4}|\s*Z)?)\s+(.+)$").unwrap()
    })
}

fn parse_ls_listing(text: &str, host: &NetworkHost, remote_dir: &str) -> Vec<Value> {
    let re = ls_re();
    let dir_clean = remote_dir.trim_end_matches('/');
    let mut items = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim_end_matches('\r');
        if trimmed.is_empty() || trimmed.starts_with("total ") {
            continue;
        }
        let Some(caps) = re.captures(trimmed) else {
            continue;
        };
        let perms = &caps[1];
        let size = caps[4].parse::<u64>().unwrap_or(0);
        let modified = caps[5].trim();
        let mut raw_name = caps[6].to_string();
        let is_sym = perms.starts_with('l');
        if is_sym {
            if let Some((left, _)) = raw_name.split_once(" -> ") {
                raw_name = left.to_string();
            }
        }
        if raw_name == "." || raw_name == ".." || raw_name.is_empty() {
            continue;
        }
        let is_dir = perms.starts_with('d');
        let full_remote = if dir_clean.is_empty() {
            format!("/{raw_name}")
        } else {
            format!("{dir_clean}/{raw_name}")
        };
        let ext = if is_dir {
            String::new()
        } else {
            Path::new(&raw_name)
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| format!(".{}", s.to_ascii_lowercase()))
                .unwrap_or_default()
        };
        items.push(json!({
            "name": raw_name,
            "path": net_uri(&host.protocol, &host.id, &full_remote),
            "isDirectory": is_dir,
            "isFile": !is_dir,
            "isSymlink": is_sym,
            "isHidden": raw_name.starts_with('.'),
            "size": if is_dir { 0 } else { size },
            "extension": ext,
            "modifiedAt": modified,
            "permissions": perms,
        }));
    }
    items
}

pub struct AskPassGuard {
    path: PathBuf,
}

impl Drop for AskPassGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub struct SshShellSpec {
    pub args: Vec<String>,
    pub envs: Vec<(String, String)>,
    pub title: String,
    pub _askpass: Option<AskPassGuard>,
}

pub fn ssh_shell_spec(val: &str) -> Result<SshShellSpec, String> {
    let (host_id, remote) = parse_net_path(val).ok_or_else(|| format!("Invalid SSH path: {val}"))?;
    let host = get_host(&host_id)?;
    let pw = resolve_password(&host, None);
    let target = ssh_target(&host);
    let is_dir = stat_net(val).ok().flatten().map(|(d, _, _)| d).unwrap_or(true);
    let remote_dir = if is_dir {
        if remote.is_empty() { "/".to_string() } else { remote }
    } else {
        Path::new(&remote)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/".to_string())
    };

    let mut args = vec![
        "-t".to_string(),
        "-p".to_string(),
        host.port.to_string(),
        "-o".to_string(),
        "StrictHostKeyChecking=accept-new".to_string(),
        "-o".to_string(),
        "ConnectTimeout=10".to_string(),
    ];
    let mut envs = Vec::new();
    let mut askpass = None;

    if host.auth_type == "key" {
        if let Some(ref kp) = host.key_path {
            if !kp.is_empty() {
                args.push("-i".to_string());
                args.push(kp.clone());
            }
        }
    } else if host.auth_type == "password" {
        if let Some(p) = pw.filter(|s| !s.is_empty()) {
            let guard = create_askpass()?;
            envs.push(("SSH_ASKPASS".to_string(), guard.path.to_string_lossy().into_owned()));
            envs.push(("SSH_ASKPASS_REQUIRE".to_string(), "force".to_string()));
            envs.push(("DISPLAY".to_string(), ":0".to_string()));
            envs.push(("FILES_NET_PW".to_string(), p));
            askpass = Some(guard);
        }
    }

    args.push(target.clone());
    args.push(format!("cd {} && exec ${{SHELL:-/bin/sh}} -l", sh_quote(&remote_dir)));

    Ok(SshShellSpec {
        args,
        envs,
        title: if host.label.is_empty() { target } else { host.label },
        _askpass: askpass,
    })
}

fn create_askpass() -> Result<AskPassGuard, String> {
    let fname = format!("cavira-askpass-{}", uuid::Uuid::new_v4().simple());
    let path = std::env::temp_dir().join(fname);
    let mut f = File::create(&path).map_err(|e| e.to_string())?;
    f.write_all(b"#!/bin/sh\nprintf '%s\\n' \"$FILES_NET_PW\"\n")
        .map_err(|e| e.to_string())?;
    drop(f);
    #[cfg(unix)]
    {
        let mut perms = fs::metadata(&path).map_err(|e| e.to_string())?.permissions();
        perms.set_mode(0o700);
        fs::set_permissions(&path, perms).map_err(|e| e.to_string())?;
    }
    Ok(AskPassGuard { path })
}

fn apply_ssh_auth(cmd: &mut Command, host: &NetworkHost, password: Option<&str>) -> Result<Option<AskPassGuard>, String> {
    cmd.arg("-o").arg("StrictHostKeyChecking=accept-new");
    cmd.arg("-o").arg("ConnectTimeout=10");
    if host.auth_type == "key" {
        if let Some(ref kp) = host.key_path {
            if !kp.is_empty() {
                cmd.arg("-i").arg(kp);
            }
        }
        cmd.arg("-o").arg("BatchMode=yes");
        return Ok(None);
    }
    if host.auth_type == "agent" {
        cmd.arg("-o").arg("BatchMode=yes");
        return Ok(None);
    }
    if let Some(pw) = password.filter(|s| !s.is_empty()) {
        let guard = create_askpass()?;
        cmd.env("SSH_ASKPASS", &guard.path);
        cmd.env("SSH_ASKPASS_REQUIRE", "force");
        cmd.env("DISPLAY", ":0");
        cmd.env("FILES_NET_PW", pw);
        cmd.arg("-o").arg("BatchMode=no");
        cmd.arg("-o").arg("PreferredAuthentications=password,keyboard-interactive,publickey");
        cmd.arg("-o").arg("NumberOfPasswordPrompts=1");
        return Ok(Some(guard));
    }
    cmd.arg("-o").arg("BatchMode=yes");
    Ok(None)
}

fn ssh_target(host: &NetworkHost) -> String {
    if host.username.is_empty() {
        host.host.clone()
    } else {
        format!("{}@{}", host.username, host.host)
    }
}

fn map_ssh_error(stderr: &str) -> String {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("permission denied") || lower.contains("authentication failed") {
        return "AUTH_REQUIRED".to_string();
    }
    let clean = stderr.trim();
    if clean.is_empty() {
        "SSH connection failed".to_string()
    } else {
        clean.to_string()
    }
}

fn curl_ftp_url(host: &NetworkHost, remote_path: &str, trailing_slash: bool) -> String {
    let mut enc = encode_url_path(remote_path);
    if !enc.starts_with('/') {
        enc = format!("/{enc}");
    }
    if trailing_slash && !enc.ends_with('/') {
        enc.push('/');
    }
    format!("ftp://{}:{}{enc}", host.host, host.port)
}

fn run_curl_ftp(host: &NetworkHost, password: Option<&str>, args: &[String]) -> Result<std::process::Output, String> {
    let mut cmd = Command::new("curl");
    cmd.arg("-sS")
        .arg("--show-error")
        .arg("--connect-timeout")
        .arg("10")
        .arg("--max-time")
        .arg("180");
    if host.protocol == "ftps" {
        cmd.arg("--ssl-reqd");
    }
    if host.insecure_tls {
        cmd.arg("-k");
    }
    cmd.arg("--config").arg("-");
    cmd.args(args);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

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
        let lower = err.to_ascii_lowercase();
        if lower.contains("access denied") || lower.contains("530") || lower.contains("login denied") {
            return Err("AUTH_REQUIRED".to_string());
        }
        return Err(if err.is_empty() {
            format!("FTP request failed ({})", out.status)
        } else {
            err
        });
    }
    Ok(out)
}

fn list_host_dir(host: &NetworkHost, remote_path: &str, password: Option<&str>) -> Result<Vec<Value>, String> {
    let clean = if remote_path.is_empty() { "/" } else { remote_path };
    if host.protocol == "smb" {
        return crate::network_ext::smb_list_dir(host, clean, password);
    }
    if host.protocol == "s3" {
        return crate::network_ext::s3_list_dir(host, clean, password);
    }
    if host.protocol == "webdav" {
        return crate::network_ext::webdav_list_dir(host, clean, password);
    }
    if host.protocol == "ftp" || host.protocol == "ftps" {
        let url = curl_ftp_url(host, clean, true);
        let out = run_curl_ftp(host, password, &[url])?;
        let text = String::from_utf8_lossy(&out.stdout);
        return Ok(parse_ls_listing(&text, host, clean));
    }

    let mut cmd = Command::new("ssh");
    cmd.arg("-p").arg(host.port.to_string());
    let _guard = apply_ssh_auth(&mut cmd, host, password)?;
    let remote_cmd = format!(
        "LC_ALL=C ls -la --time-style=long-iso {p} 2>/dev/null || LC_ALL=C ls -la {p}",
        p = sh_quote(clean)
    );
    cmd.arg(ssh_target(host)).arg(remote_cmd);
    let out = cmd.output().map_err(|e| format!("ssh failed: {e}"))?;
    if out.status.success() {
        let text = String::from_utf8_lossy(&out.stdout);
        return Ok(parse_ls_listing(&text, host, clean));
    }

    if host.protocol == "sftp" {
        let mut sftp = Command::new("sftp");
        sftp.arg("-P").arg(host.port.to_string()).arg("-b").arg("-");
        let _sftp_guard = apply_ssh_auth(&mut sftp, host, password)?;
        sftp.arg(ssh_target(host))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = sftp.spawn().map_err(|e| format!("sftp failed: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = writeln!(stdin, "ls -la {}", sh_quote(clean));
        }
        let s_out = child.wait_with_output().map_err(|e| e.to_string())?;
        if s_out.status.success() {
            let text = String::from_utf8_lossy(&s_out.stdout);
            return Ok(parse_ls_listing(&text, host, clean));
        }
        return Err(map_ssh_error(&String::from_utf8_lossy(&s_out.stderr)));
    }

    Err(map_ssh_error(&String::from_utf8_lossy(&out.stderr)))
}

pub fn list_net_dir(val: &str) -> Result<Vec<Value>, String> {
    let Some((host_id, remote)) = parse_net_path(val) else {
        return Ok(hosts_list_as_entries());
    };
    let host = get_host(&host_id)?;
    let pw = resolve_password(&host, None);
    let items = list_host_dir(&host, &remote, pw.as_deref())?;
    touch_last_connected(&host_id);
    Ok(items)
}

fn hosts_list_as_entries() -> Vec<Value> {
    load_hosts_raw()
        .into_iter()
        .map(|h| {
            let init = if h.initial_path.is_empty() { "/" } else { &h.initial_path };
            json!({
                "name": h.label,
                "path": net_uri(&h.protocol, &h.id, init),
                "isDirectory": true,
                "isFile": false,
                "isSymlink": false,
                "isHidden": false,
                "size": 0,
                "extension": "",
            })
        })
        .collect()
}

pub fn stat_net(val: &str) -> Result<Option<(bool, bool, u64)>, String> {
    let Some((host_id, remote)) = parse_net_path(val) else {
        return Ok(Some((true, false, 0)));
    };
    if remote == "/" || remote.is_empty() {
        return Ok(Some((true, false, 0)));
    }
    let host = get_host(&host_id)?;
    let pw = resolve_password(&host, None);

    if host.protocol == "sftp" || host.protocol == "scp" {
        let mut cmd = Command::new("ssh");
        cmd.arg("-p").arg(host.port.to_string());
        let _guard = apply_ssh_auth(&mut cmd, &host, pw.as_deref())?;
        let script = format!(
            "if [ ! -e {p} ]; then echo MISSING; elif [ -d {p} ]; then echo DIR:0; else sz=$(stat -c '%s' {p} 2>/dev/null || wc -c < {p} 2>/dev/null || echo 0); echo FILE:$sz; fi",
            p = sh_quote(&remote)
        );
        cmd.arg(ssh_target(&host)).arg(script);
        let out = cmd.output().map_err(|e| format!("ssh failed: {e}"))?;
        if out.status.success() {
            let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if line == "MISSING" {
                return Ok(None);
            }
            if line.starts_with("DIR:") {
                return Ok(Some((true, false, 0)));
            }
            if let Some(sz) = line.strip_prefix("FILE:") {
                return Ok(Some((false, true, sz.trim().parse::<u64>().unwrap_or(0))));
            }
        }
    }

    // Fallback via parent directory listing (works for FTP/FTPS and chrooted SFTP)
    let trimmed = remote.trim_end_matches('/');
    let (parent, name) = match trimmed.rfind('/') {
        Some(0) => ("/", &trimmed[1..]),
        Some(i) => (&trimmed[..i], &trimmed[i + 1..]),
        None => ("/", trimmed),
    };
    let entries = list_host_dir(&host, parent, pw.as_deref())?;
    for v in entries {
        if v.get("name").and_then(|n| n.as_str()) == Some(name) {
            let is_dir = v.get("isDirectory").and_then(|b| b.as_bool()).unwrap_or(false);
            let sz = v.get("size").and_then(|n| n.as_u64()).unwrap_or(0);
            return Ok(Some((is_dir, !is_dir, sz)));
        }
    }
    Ok(None)
}

pub fn measure_net(val: &str, total_bytes: &mut u64, total_items: &mut u64) -> Result<(), String> {
    let Some((is_dir, _is_file, size)) = stat_net(val)? else {
        return Ok(());
    };
    if !is_dir {
        *total_bytes += size;
        *total_items += 1;
        return Ok(());
    }
    *total_items += 1;
    let Ok(entries) = list_net_dir(val) else {
        return Ok(());
    };
    for v in entries {
        let Some(child) = v.get("path").and_then(|p| p.as_str()) else {
            continue;
        };
        if v.get("isDirectory").and_then(|b| b.as_bool()).unwrap_or(false) {
            *total_items += 1;
        } else {
            *total_items += 1;
            *total_bytes += v.get("size").and_then(|n| n.as_u64()).unwrap_or(0);
        }
        let _ = child;
    }
    Ok(())
}

pub fn unique_net_name(dir: &str, name: &str, is_dir: bool) -> Result<String, String> {
    let existing: std::collections::HashSet<String> = list_net_dir(dir)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.get("name").and_then(|n| n.as_str()).map(String::from))
        .collect();
    if !existing.contains(name) {
        return Ok(name.to_string());
    }
    let (stem, ext) = if is_dir {
        (name, "")
    } else {
        match name.rfind('.') {
            Some(i) if i > 0 => (&name[..i], &name[i..]),
            _ => (name, ""),
        }
    };
    for i in 1..10000 {
        let cand = format!("{stem} ({i}){ext}");
        if !existing.contains(&cand) {
            return Ok(cand);
        }
    }
    Ok(format!("{stem}-copy{ext}"))
}

pub fn copy_net_same_host(src: &str, dst: &str) -> Result<bool, String> {
    let (Some((sh, sr)), Some((dh, dr))) = (parse_net_path(src), parse_net_path(dst)) else {
        return Ok(false);
    };
    if sh != dh {
        return Ok(false);
    }
    let host = get_host(&sh)?;
    let pw = resolve_password(&host, None);
    if host.protocol == "s3" {
        crate::network_ext::s3_copy(&host, &sr, &dr, pw.as_deref())?;
        return Ok(true);
    }
    if host.protocol == "webdav" {
        crate::network_ext::webdav_copy(&host, &sr, &dr, pw.as_deref())?;
        return Ok(true);
    }
    if host.protocol != "sftp" && host.protocol != "scp" {
        return Ok(false);
    }
    let mut cmd = Command::new("ssh");
    cmd.arg("-p").arg(host.port.to_string());
    let _guard = apply_ssh_auth(&mut cmd, &host, pw.as_deref())?;
    cmd.arg(ssh_target(&host))
        .arg(format!("cp -r -- {} {}", sh_quote(&sr), sh_quote(&dr)));
    let out = cmd.output().map_err(|e| format!("ssh failed: {e}"))?;
    if !out.status.success() {
        return Err(map_ssh_error(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(true)
}

pub fn move_net_same_host(src: &str, dst: &str) -> Result<bool, String> {
    let (Some((sh, sr)), Some((dh, dr))) = (parse_net_path(src), parse_net_path(dst)) else {
        return Ok(false);
    };
    if sh != dh {
        return Ok(false);
    }
    let host = get_host(&sh)?;
    let pw = resolve_password(&host, None);
    if host.protocol == "smb" {
        crate::network_ext::smb_rename(&host, &sr, &dr, pw.as_deref())?;
        return Ok(true);
    }
    if host.protocol == "webdav" {
        crate::network_ext::webdav_move(&host, &sr, &dr, pw.as_deref())?;
        return Ok(true);
    }
    if host.protocol == "s3" {
        crate::network_ext::s3_copy(&host, &sr, &dr, pw.as_deref())?;
        crate::network_ext::s3_delete(&host, &sr, pw.as_deref())?;
        return Ok(true);
    }
    if host.protocol == "ftp" || host.protocol == "ftps" {
        let url = curl_ftp_url(&host, "/", true);
        run_curl_ftp(
            &host,
            pw.as_deref(),
            &[
                "--quote".to_string(),
                format!("RNFR {sr}"),
                "--quote".to_string(),
                format!("RNTO {dr}"),
                url,
            ],
        )?;
        return Ok(true);
    }
    let mut cmd = Command::new("ssh");
    cmd.arg("-p").arg(host.port.to_string());
    let _guard = apply_ssh_auth(&mut cmd, &host, pw.as_deref())?;
    cmd.arg(ssh_target(&host))
        .arg(format!("mv -- {} {}", sh_quote(&sr), sh_quote(&dr)));
    let out = cmd.output().map_err(|e| format!("ssh failed: {e}"))?;
    if !out.status.success() {
        return Err(map_ssh_error(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(true)
}

pub fn fetch_net_file<F>(val: &str, _gate: Option<&OpGate>, _on_progress: F) -> Result<PathBuf, String>
where
    F: FnMut(u64, u64),
{
    let (host_id, remote) = parse_net_path(val).ok_or_else(|| format!("Invalid network path: {val}"))?;
    let host = get_host(&host_id)?;
    let pw = resolve_password(&host, None);
    let fname = Path::new(&remote)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let key = &sha256_hex(val)[..16];
    let cache_dir = std::env::temp_dir().join("files-net_cache").join(key);
    fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
    let dst = cache_dir.join(fname);

    if host.protocol == "smb" {
        crate::network_ext::smb_fetch(&host, &remote, &dst, pw.as_deref())?;
        return Ok(dst);
    }
    if host.protocol == "s3" {
        crate::network_ext::s3_fetch(&host, &remote, &dst, pw.as_deref())?;
        return Ok(dst);
    }
    if host.protocol == "webdav" {
        crate::network_ext::webdav_fetch(&host, &remote, &dst, pw.as_deref())?;
        return Ok(dst);
    }
    if host.protocol == "ftp" || host.protocol == "ftps" {
        let url = curl_ftp_url(&host, &remote, false);
        run_curl_ftp(&host, pw.as_deref(), &["-o".to_string(), dst.to_string_lossy().into_owned(), url])?;
        return Ok(dst);
    }

    let mut cmd = Command::new("scp");
    cmd.arg("-P").arg(host.port.to_string());
    let _guard = apply_ssh_auth(&mut cmd, &host, pw.as_deref())?;
    cmd.arg(format!("{}:{}", ssh_target(&host), remote)).arg(&dst);
    let out = cmd.output().map_err(|e| format!("scp failed: {e}"))?;
    if !out.status.success() {
        return Err(map_ssh_error(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(dst)
}

pub fn send_net_file<F>(local: &Path, dst: &str, _gate: Option<&OpGate>, _on_progress: F) -> Result<(), String>
where
    F: FnMut(u64, u64),
{
    let (host_id, remote) = parse_net_path(dst).ok_or_else(|| format!("Invalid network path: {dst}"))?;
    let host = get_host(&host_id)?;
    let pw = resolve_password(&host, None);

    if host.protocol == "smb" {
        crate::network_ext::smb_send(&host, local, &remote, pw.as_deref())?;
        return Ok(());
    }
    if host.protocol == "s3" {
        crate::network_ext::s3_send(&host, local, &remote, pw.as_deref())?;
        return Ok(());
    }
    if host.protocol == "webdav" {
        crate::network_ext::webdav_send(&host, local, &remote, pw.as_deref())?;
        return Ok(());
    }
    if host.protocol == "ftp" || host.protocol == "ftps" {
        let url = curl_ftp_url(&host, &remote, false);
        run_curl_ftp(&host, pw.as_deref(), &["-T".to_string(), local.to_string_lossy().into_owned(), url])?;
        return Ok(());
    }

    let mut cmd = Command::new("scp");
    cmd.arg("-P").arg(host.port.to_string());
    let _guard = apply_ssh_auth(&mut cmd, &host, pw.as_deref())?;
    cmd.arg(local).arg(format!("{}:{}", ssh_target(&host), remote));
    let out = cmd.output().map_err(|e| format!("scp failed: {e}"))?;
    if !out.status.success() {
        return Err(map_ssh_error(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(())
}

fn join_remote(parent: &str, name: &str) -> String {
    let base = parent.trim_end_matches('/');
    if base.is_empty() {
        format!("/{name}")
    } else {
        format!("{base}/{name}")
    }
}

pub fn mkdir_net(parent: &str, name: &str) -> Result<(), String> {
    let (host_id, remote_parent) = parse_net_path(parent).ok_or_else(|| format!("Invalid network path: {parent}"))?;
    let host = get_host(&host_id)?;
    let pw = resolve_password(&host, None);
    let target = join_remote(&remote_parent, name);

    if host.protocol == "smb" {
        crate::network_ext::smb_mkdir(&host, &target, pw.as_deref())?;
        return Ok(());
    }
    if host.protocol == "s3" {
        crate::network_ext::s3_mkdir(&host, &target, pw.as_deref())?;
        return Ok(());
    }
    if host.protocol == "webdav" {
        crate::network_ext::webdav_mkdir(&host, &target, pw.as_deref())?;
        return Ok(());
    }
    if host.protocol == "ftp" || host.protocol == "ftps" {
        let url = curl_ftp_url(&host, "/", true);
        run_curl_ftp(&host, pw.as_deref(), &["--quote".to_string(), format!("MKD {target}"), url])?;
        return Ok(());
    }

    let mut cmd = Command::new("ssh");
    cmd.arg("-p").arg(host.port.to_string());
    let _guard = apply_ssh_auth(&mut cmd, &host, pw.as_deref())?;
    cmd.arg(ssh_target(&host)).arg(format!("mkdir -p -- {}", sh_quote(&target)));
    let out = cmd.output().map_err(|e| format!("ssh failed: {e}"))?;
    if !out.status.success() {
        return Err(map_ssh_error(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(())
}

pub fn new_file_net(parent: &str, name: &str) -> Result<(), String> {
    let (host_id, remote_parent) = parse_net_path(parent).ok_or_else(|| format!("Invalid network path: {parent}"))?;
    let host = get_host(&host_id)?;
    let pw = resolve_password(&host, None);
    let target = join_remote(&remote_parent, name);

    if host.protocol == "smb" || host.protocol == "s3" || host.protocol == "webdav" || host.protocol == "ftp" || host.protocol == "ftps" {
        let tmp = std::env::temp_dir().join(format!("cavira-empty-{}", uuid::Uuid::new_v4().simple()));
        fs::write(&tmp, []).map_err(|e| e.to_string())?;
        let res = match host.protocol.as_str() {
            "smb" => crate::network_ext::smb_send(&host, &tmp, &target, pw.as_deref()),
            "s3" => crate::network_ext::s3_send(&host, &tmp, &target, pw.as_deref()),
            "webdav" => crate::network_ext::webdav_send(&host, &tmp, &target, pw.as_deref()),
            _ => {
                let url = curl_ftp_url(&host, &target, false);
                run_curl_ftp(&host, pw.as_deref(), &["-T".to_string(), tmp.to_string_lossy().into_owned(), url]).map(|_| ())
            }
        };
        let _ = fs::remove_file(&tmp);
        res?;
        return Ok(());
    }

    let mut cmd = Command::new("ssh");
    cmd.arg("-p").arg(host.port.to_string());
    let _guard = apply_ssh_auth(&mut cmd, &host, pw.as_deref())?;
    cmd.arg(ssh_target(&host)).arg(format!("touch -- {}", sh_quote(&target)));
    let out = cmd.output().map_err(|e| format!("ssh failed: {e}"))?;
    if !out.status.success() {
        return Err(map_ssh_error(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(())
}

pub fn rename_net(target: &str, new_name: &str) -> Result<(), String> {
    let (host_id, remote) = parse_net_path(target).ok_or_else(|| format!("Invalid network path: {target}"))?;
    let host = get_host(&host_id)?;
    let pw = resolve_password(&host, None);
    let parent = Path::new(&remote)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "/".to_string());
    let dest = join_remote(&parent, new_name);

    if host.protocol == "smb" {
        crate::network_ext::smb_rename(&host, &remote, &dest, pw.as_deref())?;
        return Ok(());
    }
    if host.protocol == "webdav" {
        crate::network_ext::webdav_move(&host, &remote, &dest, pw.as_deref())?;
        return Ok(());
    }
    if host.protocol == "s3" {
        crate::network_ext::s3_copy(&host, &remote, &dest, pw.as_deref())?;
        crate::network_ext::s3_delete(&host, &remote, pw.as_deref())?;
        return Ok(());
    }
    if host.protocol == "ftp" || host.protocol == "ftps" {
        let url = curl_ftp_url(&host, "/", true);
        run_curl_ftp(
            &host,
            pw.as_deref(),
            &[
                "--quote".to_string(),
                format!("RNFR {remote}"),
                "--quote".to_string(),
                format!("RNTO {dest}"),
                url,
            ],
        )?;
        return Ok(());
    }

    let mut cmd = Command::new("ssh");
    cmd.arg("-p").arg(host.port.to_string());
    let _guard = apply_ssh_auth(&mut cmd, &host, pw.as_deref())?;
    cmd.arg(ssh_target(&host)).arg(format!("mv -- {} {}", sh_quote(&remote), sh_quote(&dest)));
    let out = cmd.output().map_err(|e| format!("ssh failed: {e}"))?;
    if !out.status.success() {
        return Err(map_ssh_error(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(())
}

pub fn delete_net(target: &str) -> Result<(), String> {
    let (host_id, remote) = parse_net_path(target).ok_or_else(|| format!("Invalid network path: {target}"))?;
    let host = get_host(&host_id)?;
    let pw = resolve_password(&host, None);

    if host.protocol == "smb" {
        crate::network_ext::smb_delete(&host, &remote, pw.as_deref())?;
        return Ok(());
    }
    if host.protocol == "s3" {
        crate::network_ext::s3_delete(&host, &remote, pw.as_deref())?;
        return Ok(());
    }
    if host.protocol == "webdav" {
        crate::network_ext::webdav_delete(&host, &remote, pw.as_deref())?;
        return Ok(());
    }
    if host.protocol == "ftp" || host.protocol == "ftps" {
        let url = curl_ftp_url(&host, "/", true);
        let res = run_curl_ftp(&host, pw.as_deref(), &["--quote".to_string(), format!("DELE {remote}"), url.clone()]);
        if res.is_err() {
            run_curl_ftp(&host, pw.as_deref(), &["--quote".to_string(), format!("RMD {remote}"), url])?;
        }
        return Ok(());
    }

    let mut cmd = Command::new("ssh");
    cmd.arg("-p").arg(host.port.to_string());
    let _guard = apply_ssh_auth(&mut cmd, &host, pw.as_deref())?;
    cmd.arg(ssh_target(&host)).arg(format!("rm -rf -- {}", sh_quote(&remote)));
    let out = cmd.output().map_err(|e| format!("ssh failed: {e}"))?;
    if !out.status.success() {
        return Err(map_ssh_error(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(())
}

fn bin_exists(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn ssh_remote_open_apps(val: &str) -> Vec<Value> {
    if !is_ssh_net_path(val) {
        return Vec::new();
    }
    let mut apps = Vec::new();
    let candidates = [
        ("ssh-remote:code", "VS Code (SSH Remote)", "code"),
        ("ssh-remote:codium", "VSCodium (SSH Remote)", "codium"),
        ("ssh-remote:cursor", "Cursor (SSH Remote)", "cursor"),
        ("ssh-remote:windsurf", "Windsurf (SSH Remote)", "windsurf"),
        ("ssh-remote:zed", "Zed (SSH Remote)", "zed"),
        ("ssh-remote:antigravity", "Antigravity (SSH Remote)", "antigravity"),
    ];
    for (id, name, bin) in candidates {
        if bin_exists(bin) {
            apps.push(json!({ "id": id, "name": name, "command": bin, "sshRemote": true }));
        }
    }
    apps.push(json!({
        "id": "ssh-remote:terminal",
        "name": "SSH in Terminal",
        "command": "ssh",
        "sshRemote": true,
    }));
    apps
}

pub fn open_ssh_remote_app(val: &str, app_id: &str, term: Option<&str>) -> Result<bool, String> {
    if !app_id.starts_with("ssh-remote:") {
        return Ok(false);
    }
    let (host_id, remote) = parse_net_path(val).ok_or_else(|| format!("Invalid network path: {val}"))?;
    let host = get_host(&host_id)?;
    let target = ssh_target(&host);
    let authority = if host.port == 22 {
        target.clone()
    } else {
        format!("{target}:{}", host.port)
    };
    let is_dir = stat_net(val).ok().flatten().map(|(d, _, _)| d).unwrap_or(false);
    let clean_remote = if remote.starts_with('/') { remote } else { format!("/{remote}") };

    let kind = app_id.trim_start_matches("ssh-remote:");
    match kind {
        "code" | "codium" | "cursor" | "windsurf" | "antigravity" => {
            let flag = if is_dir { "--folder-uri" } else { "--file-uri" };
            let uri = format!("vscode-remote://ssh-remote+{authority}{clean_remote}");
            Command::new(kind)
                .args([flag, &uri])
                .spawn()
                .map_err(|e| format!("Failed to launch {kind}: {e}"))?;
            Ok(true)
        }
        "zed" => {
            let uri = format!("ssh://{authority}{clean_remote}");
            Command::new("zed")
                .arg(uri)
                .spawn()
                .map_err(|e| format!("Failed to launch Zed: {e}"))?;
            Ok(true)
        }
        "terminal" => {
            let t = term.ok_or_else(|| "No terminal emulator found".to_string())?;
            let remote_dir = if is_dir {
                clean_remote
            } else {
                Path::new(&clean_remote)
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "/".to_string())
            };
            let mut ssh_parts = vec!["ssh".to_string(), "-p".to_string(), host.port.to_string()];
            if host.auth_type == "key" {
                if let Some(ref kp) = host.key_path {
                    if !kp.is_empty() {
                        ssh_parts.push("-i".to_string());
                        ssh_parts.push(kp.clone());
                    }
                }
            }
            ssh_parts.push("-t".to_string());
            ssh_parts.push(target);
            ssh_parts.push(format!("cd {} && exec ${{SHELL:-/bin/sh}} -l", sh_quote(&remote_dir)));

            let mut c = Command::new(t);
            match t {
                "gnome-terminal" | "ptyxis" => { c.arg("--").args(&ssh_parts); }
                "konsole" | "xterm" | "xfce4-terminal" | "mate-terminal" | "lxterminal" | "alacritty" | "wezterm" => {
                    c.arg("-e").args(&ssh_parts);
                }
                _ => { c.args(&ssh_parts); }
            }
            c.spawn().map_err(|e| format!("Failed to open terminal {t}: {e}"))?;
            Ok(true)
        }
        _ => Ok(false),
    }
}
