use crate::adb::is_adb_path;
use crate::files::ts_mime;
use crate::mtp::is_mtp_path;
use crate::state::mime_from_ext;
use crate::virtual_fs::{is_docker_path, is_vhd_path};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use uuid::Uuid;

struct MediaServer {
    port: u16,
    token: String,
}

fn server() -> &'static MediaServer {
    static SRV: OnceLock<MediaServer> = OnceLock::new();
    SRV.get_or_init(|| {
        let token = Uuid::new_v4().simple().to_string();
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback media server");
        let port = listener.local_addr().expect("media server addr").port();
        let tok = token.clone();
        std::thread::Builder::new()
            .name("media-stream".to_string())
            .spawn(move || {
                for incoming in listener.incoming() {
                    let Ok(stream) = incoming else { continue };
                    let t = tok.clone();
                    std::thread::spawn(move || handle_conn(stream, &t));
                }
            })
            .expect("spawn media stream thread");
        MediaServer { port, token }
    })
}

pub fn media_stream_info() -> Value {
    let srv = server();
    json!({
        "port": srv.port,
        "token": srv.token,
    })
}

pub fn boot() {
    let _ = server();
}

fn ct_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn write_empty(stream: &mut TcpStream, status: &str, extra: &[(&str, String)]) {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nAccess-Control-Allow-Origin: *\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n"
    );
    for (k, v) in extra {
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    head.push_str("Content-Length: 0\r\n\r\n");
    let _ = stream.write_all(head.as_bytes());
}

fn sniff_media_mime(path: &std::path::Path, fallback: &'static str) -> &'static str {
    let Ok(mut f) = File::open(path) else {
        return fallback;
    };
    let mut head = [0u8; 64];
    let Ok(n) = f.read(&mut head) else {
        return fallback;
    };
    let b = &head[..n];
    if b.len() >= 4 && b[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        if b.windows(4).any(|w| w == b"webm") {
            return "video/webm";
        }
        return "video/x-matroska";
    }
    if b.len() >= 12 && &b[4..8] == b"ftyp" {
        return "video/mp4";
    }
    if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"AVI " {
        return "video/x-msvideo";
    }
    if b.len() >= 3 && &b[..3] == b"FLV" {
        return "video/x-flv";
    }
    if b.len() >= 4 && &b[..4] == b"OggS" {
        return fallback;
    }
    if b.len() >= 4 && &b[..4] == b"fLaC" {
        return "audio/flac";
    }
    if b.len() >= 3 && &b[..3] == b"ID3" {
        return "audio/mpeg";
    }
    fallback
}

fn handle_conn(mut stream: TcpStream, expected_token: &str) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(300)));

    let mut reader = match stream.try_clone() {
        Ok(s) => BufReader::with_capacity(8192, s),
        Err(_) => return,
    };

    let mut req_line = String::new();
    if reader.read_line(&mut req_line).ok().unwrap_or(0) == 0 {
        return;
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    if method.is_empty() || target.is_empty() {
        return write_empty(&mut stream, "400 Bad Request", &[]);
    }

    let mut range_hdr: Option<String> = None;
    let mut total_hdr_bytes = req_line.len();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).ok().unwrap_or(0);
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        total_hdr_bytes += n;
        if total_hdr_bytes > 16 * 1024 {
            return write_empty(&mut stream, "431 Request Header Fields Too Large", &[]);
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                range_hdr = Some(v.trim().to_string());
            }
        }
    }

    if method == "OPTIONS" {
        return write_empty(
            &mut stream,
            "204 No Content",
            &[
                ("Access-Control-Allow-Methods", "GET, HEAD, OPTIONS".to_string()),
                ("Access-Control-Allow-Headers", "Range".to_string()),
            ],
        );
    }
    if method != "GET" && method != "HEAD" {
        return write_empty(&mut stream, "405 Method Not Allowed", &[]);
    }

    let (path_part, query_part) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };
    if path_part != "/media" {
        return write_empty(&mut stream, "404 Not Found", &[]);
    }

    let mut token = None;
    let mut raw_file = None;
    for (k, v) in url::form_urlencoded::parse(query_part.as_bytes()) {
        match k.as_ref() {
            "token" => token = Some(v.into_owned()),
            "path" => raw_file = Some(v.into_owned()),
            _ => {}
        }
    }
    let Some(tok) = token else {
        return write_empty(&mut stream, "403 Forbidden", &[]);
    };
    if !ct_eq(&tok, expected_token) {
        return write_empty(&mut stream, "403 Forbidden", &[]);
    }
    let Some(raw_path) = raw_file else {
        return write_empty(&mut stream, "400 Bad Request", &[]);
    };
    if raw_path.is_empty()
        || is_mtp_path(&raw_path)
        || is_adb_path(&raw_path)
        || is_docker_path(&raw_path)
        || is_vhd_path(&raw_path)
    {
        return write_empty(&mut stream, "404 Not Found", &[]);
    }

    let local = PathBuf::from(&raw_path);
    let Ok(meta) = fs::metadata(&local) else {
        return write_empty(&mut stream, "404 Not Found", &[]);
    };
    if !meta.is_file() {
        return write_empty(&mut stream, "404 Not Found", &[]);
    }

    let size = meta.len();
    let ext = local
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = if ext == "ts" {
        ts_mime(&local, size)
    } else if ext == "m3u8" || ext == "m3u" {
        mime_from_ext(&ext)
    } else {
        sniff_media_mime(&local, mime_from_ext(&ext))
    };

    if method == "HEAD" {
        return write_empty(
            &mut stream,
            "200 OK",
            &[
                ("Accept-Ranges", "bytes".to_string()),
                ("Content-Type", mime.to_string()),
                ("Content-Length", size.to_string()),
            ],
        );
    }

    if method == "GET" && (ext == "m3u8" || ext == "m3u") && size <= 4 * 1024 * 1024 {
        if let Ok(raw) = fs::read_to_string(&local) {
            let base_dir = local.parent().unwrap_or_else(|| std::path::Path::new("/"));
            let srv = server();
            let mut rewritten = String::with_capacity(raw.len() + 256);
            for line in raw.lines() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') || t.starts_with("http://") || t.starts_with("https://") {
                    rewritten.push_str(line);
                } else {
                    let target_path = if std::path::Path::new(t).is_absolute() {
                        PathBuf::from(t)
                    } else {
                        base_dir.join(t)
                    };
                    let enc: String = url::form_urlencoded::byte_serialize(
                        target_path.to_string_lossy().as_bytes(),
                    )
                    .collect();
                    rewritten.push_str(&format!(
                        "http://127.0.0.1:{}/media?token={}&path={enc}",
                        srv.port, srv.token
                    ));
                }
                rewritten.push('\n');
            }
            let body = rewritten.into_bytes();
            let head = format!(
                "HTTP/1.1 200 OK\r\n\
                 Access-Control-Allow-Origin: *\r\n\
                 X-Content-Type-Options: nosniff\r\n\
                 Content-Type: {mime}\r\n\
                 Content-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
            return;
        }
    }

    let (status_line, start, end) = if let Some(rh) = range_hdr {
        let Some(spec) = rh
            .get(..6)
            .filter(|p| p.eq_ignore_ascii_case("bytes="))
            .map(|_| &rh[6..])
        else {
            return write_empty(
                &mut stream,
                "416 Range Not Satisfiable",
                &[("Content-Range", format!("bytes */{size}"))],
            );
        };
        let first_range = spec.split(',').next().unwrap_or("").trim();
        let mut rparts = first_range.splitn(2, '-');
        let s_str = rparts.next().unwrap_or("").trim();
        let e_str = rparts.next().unwrap_or("").trim();
        if size == 0 || (s_str.is_empty() && e_str.is_empty()) {
            return write_empty(
                &mut stream,
                "416 Range Not Satisfiable",
                &[("Content-Range", format!("bytes */{size}"))],
            );
        }
        let start = if !s_str.is_empty() {
            match s_str.parse::<u64>() {
                Ok(v) => v,
                Err(_) => {
                    return write_empty(
                        &mut stream,
                        "416 Range Not Satisfiable",
                        &[("Content-Range", format!("bytes */{size}"))],
                    );
                }
            }
        } else {
            let suffix = match e_str.parse::<u64>() {
                Ok(v) => v,
                Err(_) => {
                    return write_empty(
                        &mut stream,
                        "416 Range Not Satisfiable",
                        &[("Content-Range", format!("bytes */{size}"))],
                    );
                }
            };
            size.saturating_sub(suffix)
        };
        let end = if !s_str.is_empty() && !e_str.is_empty() {
            match e_str.parse::<u64>() {
                Ok(v) => v.min(size - 1),
                Err(_) => size - 1,
            }
        } else {
            size - 1
        };
        if start >= size || start > end {
            return write_empty(
                &mut stream,
                "416 Range Not Satisfiable",
                &[("Content-Range", format!("bytes */{size}"))],
            );
        }
        ("206 Partial Content", start, end)
    } else {
        ("200 OK", 0, size.saturating_sub(1))
    };

    let len = if size == 0 { 0 } else { end - start + 1 };
    let mut head = format!(
        "HTTP/1.1 {status_line}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Cache-Control: no-store\r\n\
         Content-Disposition: inline\r\n\
         Accept-Ranges: bytes\r\n\
         Content-Type: {mime}\r\n\
         Content-Length: {len}\r\n\
         Connection: close\r\n"
    );
    if status_line == "206 Partial Content" {
        head.push_str(&format!("Content-Range: bytes {start}-{end}/{size}\r\n"));
    }
    head.push_str("\r\n");

    if stream.write_all(head.as_bytes()).is_err() || len == 0 {
        return;
    }

    let Ok(mut file) = File::open(&local) else {
        return;
    };
    if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
        return;
    }

    let mut remaining = len;
    let mut buf = vec![0u8; 256 * 1024];
    while remaining > 0 {
        let to_read = remaining.min(buf.len() as u64) as usize;
        match file.read(&mut buf[..to_read]) {
            Ok(0) => break,
            Ok(n) => {
                if stream.write_all(&buf[..n]).is_err() {
                    break;
                }
                remaining -= n as u64;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}
