use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::AtomicBool,
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::Notify;

pub const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];

#[derive(Clone)]
pub struct AppState {
    pub cache_dir: PathBuf,
    pub db: Arc<JsonDb>,
    pub ops: Arc<Mutex<HashMap<String, Arc<OpGate>>>>,
    pub thumbs_inflight: Arc<Mutex<HashMap<String, Arc<Notify>>>>,
    pub watchers: Arc<Mutex<HashMap<String, (String, Arc<AtomicBool>)>>>,
    pub dirsize_jobs: Arc<Mutex<HashMap<String, Arc<OpGate>>>>,
    pub stats_cache: Arc<Mutex<Option<Value>>>,
    pub archive_passwords: Arc<Mutex<HashMap<String, String>>>,
    pub quickshare: crate::quickshare::SharedQuickShare,
}

impl AppState {
    pub fn new(data_dir: PathBuf, cache_dir: PathBuf) -> io::Result<Self> {
        let db_dir = data_dir.join("database");
        fs::create_dir_all(&db_dir)?;
        fs::create_dir_all(&cache_dir)?;
        fs::create_dir_all(cache_dir.join("thumbnails"))?;
        fs::create_dir_all(cache_dir.join("smart"))?;
        fs::create_dir_all(cache_dir.join("dirsize"))?;
        fs::create_dir_all(cache_dir.join("meta"))?;
        let db = JsonDb::load(db_dir)?;
        crate::network::init(&db.dir);
        Ok(Self {
            cache_dir,
            db: Arc::new(db),
            ops: Arc::new(Mutex::new(HashMap::new())),
            thumbs_inflight: Arc::new(Mutex::new(HashMap::new())),
            watchers: Arc::new(Mutex::new(HashMap::new())),
            dirsize_jobs: Arc::new(Mutex::new(HashMap::new())),
            stats_cache: Arc::new(Mutex::new(None)),
            archive_passwords: Arc::new(Mutex::new(HashMap::new())),
            quickshare: Arc::new(Mutex::new(crate::quickshare::QuickShareState::default())),
        })
    }

    pub fn cache_subdir(&self, name: &str) -> PathBuf {
        self.cache_dir.join(name)
    }

    pub fn db_dir(&self) -> &Path {
        &self.db.dir
    }
}

pub struct JsonDb {
    pub dir: PathBuf,
    tables: Mutex<HashMap<String, Map<String, Value>>>,
}

impl JsonDb {
    pub fn load(dir: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let mut tables = HashMap::new();
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !valid_table(stem) {
                    continue;
                }
                if let Ok(raw) = fs::read_to_string(&path) {
                    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) {
                        tables.insert(stem.to_string(), map);
                    }
                }
            }
        }
        Ok(Self {
            dir,
            tables: Mutex::new(tables),
        })
    }

    pub fn get(&self, table: &str, key: &str) -> Option<Value> {
        self.tables
            .lock()
            .ok()?
            .get(table)
            .and_then(|t| t.get(key).cloned())
    }

    pub fn get_table(&self, table: &str) -> Map<String, Value> {
        self.tables
            .lock()
            .ok()
            .and_then(|t| t.get(table).cloned())
            .unwrap_or_default()
    }

    pub fn remove(&self, table: &str, key: &str) {
        if let Ok(mut tables) = self.tables.lock() {
            if let Some(t) = tables.get_mut(table) {
                t.remove(key);
            }
        }
    }

    pub fn set(&self, table: &str, key: &str, value: Value) {
        if !valid_table(table) {
            return;
        }
        if let Ok(mut tables) = self.tables.lock() {
            tables
                .entry(table.to_string())
                .or_default()
                .insert(key.to_string(), value);
        }
    }

    pub fn flush_table(&self, table: &str) -> io::Result<()> {
        if !valid_table(table) {
            return Ok(());
        }
        let snapshot = {
            let tables = self
                .tables
                .lock()
                .map_err(|_| io::Error::other("Database lock poisoned"))?;
            match tables.get(table) {
                Some(t) => serde_json::to_string_pretty(t)
                    .map_err(|e| io::Error::other(e.to_string()))?,
                None => return Ok(()),
            }
        };
        let target = self.dir.join(format!("{table}.json"));
        let tmp = self.dir.join(format!(
            "{table}.json.{}.{}.tmp",
            std::process::id(),
            now_ms()
        ));
        fs::write(&tmp, snapshot)?;
        fs::rename(&tmp, &target)?;
        Ok(())
    }
}

fn valid_table(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub struct OpGate {
    pub paused: AtomicBool,
    pub cancelled: AtomicBool,
    pub completed: AtomicBool,
    pub started: AtomicBool,
    pub error: Mutex<Option<String>>,
    pub data: Mutex<Value>,
    pub notify: Notify,
}

impl OpGate {
    pub fn new() -> Self {
        Self {
            paused: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            completed: AtomicBool::new(false),
            started: AtomicBool::new(false),
            error: Mutex::new(None),
            data: Mutex::new(Value::Object(Map::new())),
            notify: Notify::new(),
        }
    }

    pub async fn wait(&self) -> Result<(), String> {
        loop {
            if self.cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                return Err("Operation cancelled".to_string());
            }
            if !self.paused.load(std::sync::atomic::Ordering::SeqCst) {
                return Ok(());
            }
            self.notify.notified().await;
        }
    }

    pub fn wake(&self) {
        self.notify.notify_waiters();
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn system_time_iso(t: SystemTime) -> String {
    let dt: chrono::DateTime<chrono::Utc> = t.into();
    dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub fn sha256_hex(val: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(val.as_bytes());
    hex_encode(&hasher.finalize())
}

pub fn fmt_bytes(bytes: u64, dec: usize) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    let f = bytes as f64;
    let idx = ((f.ln() / 1024_f64.ln()).floor() as usize).min(UNITS.len() - 1);
    let val = f / 1024_f64.powi(idx as i32);
    if idx >= 2 {
        format!("{val:.dec$} {}", UNITS[idx])
    } else {
        format!("{val:.0} {}", UNITS[idx])
    }
}

pub fn fmt_short(bytes: Option<u64>) -> Option<String> {
    let b = bytes?;
    if b == 0 {
        return Some("0B".to_string());
    }
    let f = b as f64;
    let idx = ((f.ln() / 1024_f64.ln()).floor() as usize).min(UNITS.len() - 1);
    let val = f / 1024_f64.powi(idx as i32);
    let unit = UNITS[idx].chars().next().unwrap_or('B');
    if idx > 1 {
        Some(format!("{val:.1}{unit}"))
    } else {
        Some(format!("{val:.0}{unit}"))
    }
}

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

pub fn mime_from_ext(ext: &str) -> &'static str {
    match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" | "pjpeg" | "pjp" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" | "svgz" => "image/svg+xml",
        "ico" | "cur" => "image/x-icon",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "apng" => "image/apng",
        "heic" => "image/heic",
        "heif" => "image/heif",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mov" | "qt" => "video/quicktime",
        "avi" | "divx" => "video/x-msvideo",
        "ogv" => "video/ogg",
        "3gp" => "video/3gpp",
        "3g2" => "video/3gpp2",
        "mpeg" | "mpg" | "mpv" | "vob" => "video/mpeg",
        "flv" | "f4v" => "video/x-flv",
        "wmv" => "video/x-ms-wmv",
        "asf" => "video/x-ms-asf",
        "m2ts" | "mts" => "video/mp2t",
        "rm" | "rmvb" => "application/vnd.rn-realmedia",
        "mxf" => "application/mxf",
        "dv" => "video/x-dv",
        "wtv" => "video/x-ms-wtv",
        "drc" => "video/x-dirac",
        "y4m" => "video/x-raw-yuv",
        "m3u8" => "application/vnd.apple.mpegurl",
        "m3u" => "audio/x-mpegurl",
        "vtt" => "text/vtt; charset=utf-8",
        "srt" | "ass" | "ssa" | "sub" | "sbv" => "text/plain; charset=utf-8",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "opus" => "audio/opus",
        "m4a" => "audio/mp4",
        "aac" => "audio/aac",
        "pdf" => "application/pdf",
        "json" => "application/json",
        "txt" | "md" | "log" | "csv" => "text/plain; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "xhtml" => "application/xhtml+xml",
        "xml" => "application/xml",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "ts" => "text/typescript",
        "zip" => "application/zip",
        "tar" => "application/x-tar",
        "gz" | "gzip" => "application/gzip",
        _ => "application/octet-stream",
    }
}

pub fn is_image_ext(ext: &str) -> bool {
    mime_from_ext(ext).starts_with("image/")
}

pub fn is_video_ext(ext: &str) -> bool {
    matches!(
        ext.trim_start_matches('.').to_ascii_lowercase().as_str(),
        "3g2"
            | "3gp"
            | "asf"
            | "avi"
            | "divx"
            | "drc"
            | "dv"
            | "f4v"
            | "flv"
            | "m2ts"
            | "m4v"
            | "mkv"
            | "mov"
            | "mp4"
            | "mpeg"
            | "mpg"
            | "mpv"
            | "mts"
            | "mxf"
            | "ogv"
            | "qt"
            | "rm"
            | "rmvb"
            | "vob"
            | "webm"
            | "wmv"
            | "wtv"
            | "y4m"
    )
}

pub fn is_audio_ext(ext: &str) -> bool {
    matches!(
        ext.trim_start_matches('.').to_ascii_lowercase().as_str(),
        "mp3" | "flac" | "wav" | "ogg" | "opus" | "m4a" | "aac"
    )
}

pub fn expand_tilde(raw: &str) -> String {
    let home = home_dir();
    if raw == "~" {
        home.to_string_lossy().into_owned()
    } else if let Some(rest) = raw.strip_prefix("~/") {
        home.join(rest).to_string_lossy().into_owned()
    } else {
        raw.to_string()
    }
}

pub fn run_cmd_timeout(
    mut cmd: std::process::Command,
    timeout: std::time::Duration,
) -> Result<std::process::Output, String> {
    use std::io::Read;
    use std::process::Stdio;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = stdout_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = stderr_pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(st) => break st,
            None => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(format!("Command timed out after {}s", timeout.as_secs()));
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
        }
    };
    let stdout = out_handle.join().unwrap_or_default();
    let stderr = err_handle.join().unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}
