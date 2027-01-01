use crate::{
    quickshare_crypto::{
        EcdhPair, SessionKeys, aes_cbc_decrypt, aes_cbc_encrypt, ct_eq, derive_session_keys,
        hmac_sha256, random_bytes, random_positive_i64, sha512,
    },
    quickshare_mdns::{MdnsAdvertiser, build_endpoint_info, discover_receivers, local_ipv4s, random_endpoint_id},
    quickshare_proto::{
        decode_fields, encode_connection_request, encode_connection_response,
        encode_d2d_msg, encode_disconnection, encode_generic_p256_key, encode_header_and_body,
        encode_keep_alive_ack, encode_payload_ack, encode_payload_data, encode_secure_message,
        encode_sharing_introduction_file, encode_sharing_paired_key_encryption,
        encode_sharing_paired_key_result, encode_sharing_response, encode_ukey2_client_finish,
        encode_ukey2_client_init, encode_ukey2_server_init, get_all_bytes, get_bytes, get_str,
        get_varint, length_prefix,
    },
    state::{AppState, expand_tilde, home_dir, now_ms},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use crate::compat::{AppHandle, Emitter, State};
use uuid::Uuid;

const DEVICE_TYPE: u8 = 3;
const OS_TYPE: u64 = 3;
const DEFAULT_PORT: u16 = 45678;
const FILE_CHUNK_SIZE: usize = 512 * 1024;
const MAX_FRAME_LEN: usize = 10 * 1024 * 1024;
const AVAILABILITY: [&str; 4] = ["everyone", "ten-minutes", "while-active", "nobody"];

struct ReceiverHandle {
    stop: Arc<AtomicBool>,
    address: Value,
    download_dir: String,
    decisions: Arc<Mutex<HashMap<String, mpsc::Sender<bool>>>>,
    advertiser: Option<MdnsAdvertiser>,
}

impl ReceiverHandle {
    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(mut adv) = self.advertiser.take() {
            adv.stop();
        }
        if let Ok(mut map) = self.decisions.lock() {
            for (_, tx) in map.drain() {
                let _ = tx.send(false);
            }
        }
    }
}

#[derive(Default)]
pub struct QuickShareState {
    receiver: Option<ReceiverHandle>,
    error: Option<String>,
    active: bool,
    pending: HashMap<String, Value>,
    transfers: Vec<Value>,
    outbound: HashMap<String, Value>,
}

pub type SharedQuickShare = Arc<Mutex<QuickShareState>>;

fn is_active_mode(mode: &str) -> bool {
    mode == "everyone" || mode == "ten-minutes"
}

fn default_download_dir() -> PathBuf {
    home_dir().join("Downloads").join("Quickshare")
}

fn hostname() -> String {
    fs::read_to_string("/etc/hostname")
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Desktop".to_string())
}

fn load_config(state: &AppState) -> Value {
    let stored = state.db.get("config", "quickshare").unwrap_or_else(|| json!({}));
    let raw_mode = stored.get("availability").and_then(|v| v.as_str()).unwrap_or("nobody");
    let mut mode = if AVAILABILITY.contains(&raw_mode) { raw_mode } else { "nobody" };
    let mut until = if mode == "ten-minutes" {
        stored.get("listenUntil").and_then(|v| v.as_u64())
    } else {
        None
    };
    if mode == "ten-minutes" && until.map(|u| u <= now_ms()).unwrap_or(true) {
        mode = "nobody";
        until = None;
    }
    let name = stored
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(hostname);
    let port = stored
        .get("port")
        .and_then(|v| v.as_u64())
        .filter(|p| (1..=65535).contains(p))
        .unwrap_or(DEFAULT_PORT as u64);
    let dl = stored
        .get("path")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_download_dir().to_string_lossy().into_owned());
    json!({
        "name": name,
        "port": port,
        "host": "0.0.0.0",
        "path": dl,
        "availability": mode,
        "enabled": is_active_mode(mode),
        "listenUntil": until,
    })
}

fn patch_config(cur: &Value, input: &Value) -> Result<Value, String> {
    let name = input
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| cur["name"].as_str().unwrap_or("Desktop").to_string());
    if name.is_empty() || name.len() > 64 || name.bytes().any(|b| b < 0x20) {
        return Err("Device name must be 1–64 printable characters".to_string());
    }
    let port = input
        .get("port")
        .and_then(|v| v.as_u64())
        .or_else(|| cur.get("port").and_then(|v| v.as_u64()))
        .unwrap_or(DEFAULT_PORT as u64);
    if !(1..=65535).contains(&port) {
        return Err("Listen port must be between 1 and 65535".to_string());
    }
    let raw_path = input
        .get("path")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| cur["path"].as_str().unwrap_or("").to_string());
    if raw_path.is_empty() || raw_path.bytes().any(|b| b < 0x20) {
        return Err("Download folder path is required".to_string());
    }
    let expanded = expand_tilde(&raw_path);
    let mode = input
        .get("availability")
        .and_then(|v| v.as_str())
        .or_else(|| cur.get("availability").and_then(|v| v.as_str()))
        .unwrap_or("nobody");
    if !AVAILABILITY.contains(&mode) {
        return Err("Choose a valid Quickshare visibility option".to_string());
    }
    let until = if mode == "ten-minutes" {
        Some(now_ms() + 600_000)
    } else {
        None
    };
    Ok(json!({
        "name": name,
        "port": port,
        "host": "0.0.0.0",
        "path": expanded,
        "availability": mode,
        "enabled": is_active_mode(mode),
        "listenUntil": until,
    }))
}

fn snapshot(qs: &QuickShareState) -> Value {
    let mut txs = qs.transfers.clone();
    txs.reverse();
    txs.truncate(12);
    let mut out_jobs: Vec<Value> = qs.outbound.values().cloned().collect();
    out_jobs.sort_by_key(|j| std::cmp::Reverse(j["startedAt"].as_u64().unwrap_or(0)));
    out_jobs.truncate(12);
    json!({
        "running": qs.receiver.is_some(),
        "address": qs.receiver.as_ref().map(|r| r.address.clone()),
        "downloadPath": qs.receiver.as_ref().map(|r| r.download_dir.clone()),
        "error": qs.error,
        "pending": qs.pending.values().cloned().collect::<Vec<_>>(),
        "transfers": txs,
        "outbound": out_jobs,
    })
}

fn emit_event(app: &AppHandle, qs: &SharedQuickShare, mut ev: Value) {
    let ev_type = ev.get("type").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let id = ev.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    {
        let mut st = qs.lock().unwrap();
        match ev_type.as_str() {
            "request" => {
                if let Some(mut req) = ev.get("request").cloned() {
                    if let Some(m) = req.as_object_mut() {
                        m.insert("receivedAt".into(), json!(now_ms()));
                    }
                    if let Some(rid) = req.get("id").and_then(|v| v.as_str()) {
                        st.pending.insert(rid.to_string(), req);
                    }
                }
            }
            "accepted" => {
                let req = st.pending.remove(&id);
                let sender = req.as_ref().and_then(|r| r.get("sender")).and_then(|v| v.as_str()).unwrap_or("Nearby device").to_string();
                let total_bytes = req.as_ref().and_then(|r| r.get("totalBytes")).and_then(|v| v.as_u64()).unwrap_or(0);
                let total_items = ev.get("totalItems").and_then(|v| v.as_u64()).unwrap_or(0);
                st.transfers.push(json!({
                    "id": id, "sender": sender, "status": "receiving",
                    "totalBytes": total_bytes, "receivedBytes": 0, "totalItems": total_items,
                    "savedFiles": [], "fileProgress": {}, "startedAt": now_ms(),
                }));
                if let (Some(em), Some(r)) = (ev.as_object_mut(), req) {
                    em.insert("request".into(), r);
                }
            }
            "progress" => {
                if let Some(tx) = st.transfers.iter_mut().find(|t| t["id"].as_str() == Some(&id)) {
                    let name = ev.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let rb = ev.get("receivedBytes").and_then(|v| v.as_u64()).unwrap_or(0);
                    let tb = ev.get("totalBytes").and_then(|v| v.as_u64()).unwrap_or(0);
                    if let Some(fp) = tx.get_mut("fileProgress").and_then(|v| v.as_object_mut()) {
                        fp.insert(name, json!({ "receivedBytes": rb, "totalBytes": tb }));
                        let sum: u64 = fp.values().filter_map(|v| v["receivedBytes"].as_u64()).sum();
                        let tsum: u64 = fp.values().filter_map(|v| v["totalBytes"].as_u64()).sum();
                        tx["receivedBytes"] = json!(sum);
                        if tx["totalBytes"].as_u64().unwrap_or(0) < tsum {
                            tx["totalBytes"] = json!(tsum);
                        }
                    }
                }
            }
            "file" => {
                if let (Some(tx), Some(f)) = (st.transfers.iter_mut().find(|t| t["id"].as_str() == Some(&id)), ev.get("file")) {
                    if let Some(arr) = tx.get_mut("savedFiles").and_then(|v| v.as_array_mut()) {
                        arr.push(f.clone());
                    }
                }
            }
            "complete" => {
                if let Some(tx) = st.transfers.iter_mut().find(|t| t["id"].as_str() == Some(&id)) {
                    tx["status"] = json!("completed");
                    if let Some(f) = ev.get("files") {
                        tx["savedFiles"] = f.clone();
                    }
                    tx["completedAt"] = json!(now_ms());
                }
            }
            "declined" | "disconnected" => {
                let req = st.pending.remove(&id);
                if let Some(tx) = st.transfers.iter_mut().find(|t| t["id"].as_str() == Some(&id)) {
                    let cur = tx["status"].as_str().unwrap_or("");
                    if cur == "receiving" {
                        let tb = tx["totalBytes"].as_u64().unwrap_or(0);
                        let rb = tx["receivedBytes"].as_u64().unwrap_or(0);
                        if ev_type == "disconnected" && tb > 0 && rb >= tb {
                            tx["status"] = json!("completed");
                            tx["completedAt"] = json!(now_ms());
                        } else {
                            tx["status"] = json!(ev_type);
                        }
                    }
                } else if let Some(r) = req {
                    st.transfers.push(json!({
                        "id": id,
                        "sender": r["sender"],
                        "status": ev_type,
                        "totalBytes": r["totalBytes"],
                        "receivedBytes": 0,
                        "savedFiles": [],
                        "startedAt": r["receivedAt"],
                        "completedAt": now_ms(),
                    }));
                }
            }
            "error" => {
                if id.is_empty() {
                    st.error = ev.get("message").and_then(|v| v.as_str()).map(String::from);
                } else if let Some(tx) = st.transfers.iter_mut().find(|t| t["id"].as_str() == Some(&id)) {
                    tx["status"] = json!("failed");
                    tx["error"] = ev.get("message").cloned().unwrap_or(Value::Null);
                    tx["completedAt"] = json!(now_ms());
                }
            }
            "service" => {
                if ev.get("running").and_then(|v| v.as_bool()) == Some(true) {
                    st.error = None;
                }
            }
            _ => {}
        }
    }
    if let Some(em) = ev.as_object_mut() {
        em.insert("timestamp".into(), json!(now_ms()));
    }
    let _ = app.emit("quickshare-event", ev);
}

fn send_raw_frame(stream: &mut TcpStream, data: &[u8]) -> Result<(), String> {
    stream.write_all(&length_prefix(data)).map_err(|e| e.to_string())
}

fn read_frame(stream: &mut TcpStream) -> Result<Option<Vec<u8>>, String> {
    let mut len_buf = [0_u8; 4];
    match stream.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof || e.kind() == std::io::ErrorKind::ConnectionReset => {
            return Ok(None);
        }
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
            return Ok(Some(Vec::new()));
        }
        Err(e) => return Err(e.to_string()),
    }
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_FRAME_LEN {
        return Err(format!("Invalid frame length: {len}"));
    }
    let mut buf = vec![0_u8; len];
    stream.read_exact(&mut buf).map_err(|e| e.to_string())?;
    Ok(Some(buf))
}

struct EncryptedChannel {
    keys: SessionKeys,
    send_seq: i64,
    recv_seq: i64,
}

impl EncryptedChannel {
    fn new(keys: SessionKeys) -> Self {
        Self { keys, send_seq: 0, recv_seq: 0 }
    }

    fn send_offline(&mut self, stream: &mut TcpStream, plain_offline: &[u8]) -> Result<(), String> {
        self.send_seq += 1;
        let d2d = encode_d2d_msg(plain_offline, self.send_seq);
        let iv = random_bytes::<16>();
        let ct = aes_cbc_encrypt(&self.keys.encrypt_key, &iv, &d2d);
        let hab = encode_header_and_body(&iv, &ct);
        let sig = hmac_sha256(&self.keys.send_hmac_key, &hab);
        let sec = encode_secure_message(&hab, &sig);
        send_raw_frame(stream, &sec)
    }

    fn send_bytes_payload(&mut self, stream: &mut TcpStream, sharing_bytes: &[u8]) -> Result<(), String> {
        let pid = random_positive_i64();
        let f1 = encode_payload_data(pid, 1, sharing_bytes.len() as u64, None, 0, 0, sharing_bytes);
        self.send_offline(stream, &f1)?;
        let f2 = encode_payload_data(pid, 1, sharing_bytes.len() as u64, None, sharing_bytes.len() as u64, 1, &[]);
        self.send_offline(stream, &f2)
    }

    fn send_ack(&mut self, stream: &mut TcpStream, pid: i64, ptype: u64, offset: u64) -> Result<(), String> {
        self.send_offline(stream, &encode_payload_ack(pid, ptype, offset))
    }

    fn send_disconnect(&mut self, stream: &mut TcpStream, req_safe: bool, ack_safe: bool) -> Result<(), String> {
        self.send_offline(stream, &encode_disconnection(req_safe, ack_safe))
    }

    fn decrypt_offline(&mut self, frame: &[u8]) -> Result<Vec<u8>, String> {
        let sec_fields = decode_fields(frame)?;
        let hab_bytes = get_bytes(&sec_fields, 1).ok_or("Missing header_and_body")?;
        let sig = get_bytes(&sec_fields, 2).ok_or("Missing signature")?;
        let expected = hmac_sha256(&self.keys.recv_hmac_key, hab_bytes);
        if !ct_eq(sig, &expected) {
            return Err("SecureMessage HMAC verification failed".to_string());
        }
        let hab_fields = decode_fields(hab_bytes)?;
        let hdr_bytes = get_bytes(&hab_fields, 1).ok_or("Missing header")?;
        let body = get_bytes(&hab_fields, 2).ok_or("Missing body")?;
        let hdr_fields = decode_fields(hdr_bytes)?;
        let iv = get_bytes(&hdr_fields, 5).ok_or("Missing IV")?;
        let d2d_bytes = aes_cbc_decrypt(&self.keys.decrypt_key, iv, body)?;
        let d2d_fields = decode_fields(&d2d_bytes)?;
        let msg = get_bytes(&d2d_fields, 1).ok_or("Missing D2D message")?.to_vec();
        let seq = get_varint(&d2d_fields, 2).unwrap_or(0) as i64;
        self.recv_seq += 1;
        if seq != self.recv_seq {
            return Err(format!("Sequence mismatch: expected {}, got {seq}", self.recv_seq));
        }
        Ok(msg)
    }
}

fn parse_peer_name(cr_fields: &[crate::quickshare_proto::ProtoField<'_>]) -> String {
    let info = get_bytes(cr_fields, 6)
        .filter(|b| b.len() > 18)
        .or_else(|| get_bytes(cr_fields, 3).filter(|b| b.len() > 18));
    if let Some(b) = info {
        let nlen = b[17] as usize;
        if nlen > 0 && 18 + nlen <= b.len() {
            return String::from_utf8_lossy(&b[18..18 + nlen]).into_owned();
        }
    }
    get_str(cr_fields, 2)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Nearby device".to_string())
}

fn unique_output_path(dir: &Path, raw_name: &str, reserved: &mut HashSet<String>) -> Result<PathBuf, String> {
    let base = raw_name
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or("shared_file")
        .chars()
        .map(|c| if c < ' ' || "<>:\"|?*".contains(c) { '_' } else { c })
        .collect::<String>()
        .trim()
        .to_string();
    let safe = if base.is_empty() || base == "." || base == ".." {
        "shared_file".to_string()
    } else {
        base
    };
    let (stem, ext) = match safe.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (safe.clone(), String::new()),
    };
    for i in 0..10000 {
        let cand = if i == 0 { safe.clone() } else { format!("{stem} ({i}){ext}") };
        let key = cand.to_ascii_lowercase();
        let path = dir.join(&cand);
        if !reserved.contains(&key) && !path.exists() {
            reserved.insert(key);
            return Ok(path);
        }
    }
    Err("Unable to choose a unique file name".to_string())
}

struct IncomingFile {
    name: String,
    size: u64,
    out_path: PathBuf,
    writer: File,
    received: u64,
}

fn handle_receiver_conn(
    mut stream: TcpStream,
    id: String,
    download_dir: PathBuf,
    stop: Arc<AtomicBool>,
    decisions: Arc<Mutex<HashMap<String, mpsc::Sender<bool>>>>,
    app: AppHandle,
    qs: SharedQuickShare,
) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(120)));

    let run = (|| -> Result<(), String> {
        let mut peer_name = "Nearby device".to_string();
        let ecdh = EcdhPair::generate();
        let client_init_raw: Vec<u8>;
        let client_commitment: Vec<u8>;

        loop {
            if stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            let Some(frame) = read_frame(&mut stream)? else { return Ok(()) };
            if frame.is_empty() {
                continue;
            }
            if frame.len() >= 2 && frame[0] == 0x08 && frame[1] == 0x01 {
                let of = decode_fields(&frame)?;
                if let Some(v1_b) = get_bytes(&of, 2) {
                    let v1 = decode_fields(v1_b)?;
                    if get_varint(&v1, 1) == Some(1) {
                        if let Some(cr_b) = get_bytes(&v1, 2) {
                            peer_name = parse_peer_name(&decode_fields(cr_b)?);
                        }
                        break;
                    }
                }
            }
        }

        loop {
            let Some(frame) = read_frame(&mut stream)? else { return Ok(()) };
            if frame.is_empty() {
                continue;
            }
            client_init_raw = frame;
            let ukey = decode_fields(&client_init_raw)?;
            if get_varint(&ukey, 1) != Some(2) {
                return Err("Expected UKEY2 CLIENT_INIT".to_string());
            }
            let ci_b = get_bytes(&ukey, 2).ok_or("Missing CLIENT_INIT data")?;
            let ci = decode_fields(ci_b)?;
            let mut found = None;
            for cc_b in get_all_bytes(&ci, 3) {
                let cc = decode_fields(cc_b)?;
                if get_varint(&cc, 1) == Some(100) {
                    found = get_bytes(&cc, 2).map(|b| b.to_vec());
                    break;
                }
            }
            client_commitment = found.ok_or("Client did not offer P256_SHA512")?;
            break;
        }

        let gpk = encode_generic_p256_key(&ecdh.pub_x, &ecdh.pub_y);
        let server_init_raw = encode_ukey2_server_init(&random_bytes::<32>(), &gpk);
        send_raw_frame(&mut stream, &server_init_raw)?;

        let finish_frame = loop {
            let Some(f) = read_frame(&mut stream)? else { return Ok(()) };
            if !f.is_empty() {
                break f;
            }
        };
        let ukey = decode_fields(&finish_frame)?;
        if get_varint(&ukey, 1) != Some(4) {
            return Err("Expected UKEY2 CLIENT_FINISH".to_string());
        }
        let hash = sha512(&finish_frame);
        if !ct_eq(&client_commitment, &hash) {
            return Err("UKEY2 CLIENT_FINISH commitment verification failed".to_string());
        }
        let cf_b = get_bytes(&ukey, 2).ok_or("Missing CLIENT_FINISH data")?;
        let cf = decode_fields(cf_b)?;
        let peer_gpk_b = get_bytes(&cf, 1).ok_or("Missing peer public key")?;
        let peer_gpk = decode_fields(peer_gpk_b)?;
        let peer_ec_b = get_bytes(&peer_gpk, 2).ok_or("Missing peer EC key")?;
        let peer_ec = decode_fields(peer_ec_b)?;
        let px = get_bytes(&peer_ec, 1).ok_or("Missing peer X")?;
        let py = get_bytes(&peer_ec, 2).ok_or("Missing peer Y")?;

        let dhs = ecdh.compute_dhs(px, py)?;
        let keys = derive_session_keys(&dhs, &client_init_raw, &server_init_raw, true);
        let pin = keys.pin.clone();
        let mut ch = EncryptedChannel::new(keys);

        send_raw_frame(&mut stream, &encode_connection_response(OS_TYPE))?;

        loop {
            let Some(f) = read_frame(&mut stream)? else { return Ok(()) };
            if f.is_empty() {
                continue;
            }
            if f.len() >= 2 && f[0] == 0x08 && f[1] == 0x01 {
                let of = decode_fields(&f)?;
                if let Some(v1_b) = get_bytes(&of, 2) {
                    if get_varint(&decode_fields(v1_b)?, 1) == Some(2) {
                        break;
                    }
                }
            }
        }

        let pke = encode_sharing_paired_key_encryption(&random_bytes::<6>(), &random_bytes::<72>());
        ch.send_bytes_payload(&mut stream, &pke)?;

        let mut incoming_bytes: HashMap<i64, Vec<u8>> = HashMap::new();
        let mut incoming_files: HashMap<i64, IncomingFile> = HashMap::new();
        let mut incoming_texts: HashMap<i64, (String, PathBuf)> = HashMap::new();
        let mut reserved = HashSet::new();
        let mut saved_files = Vec::new();
        let mut expected = 0_usize;
        let mut completed = 0_usize;
        let mut last_recv_emit = std::time::Instant::now()
            .checked_sub(std::time::Duration::from_secs(1))
            .unwrap_or_else(std::time::Instant::now);

        while !stop.load(Ordering::SeqCst) {
            let Some(frame) = read_frame(&mut stream)? else { break };
            if frame.is_empty() {
                continue;
            }
            let plain = ch.decrypt_offline(&frame)?;
            let of = decode_fields(&plain)?;
            let Some(v1_b) = get_bytes(&of, 2) else { continue };
            let v1 = decode_fields(v1_b)?;
            match get_varint(&v1, 1) {
                Some(5) => {
                    let _ = ch.send_offline(&mut stream, &encode_keep_alive_ack());
                }
                Some(6) => {
                    if let Some(dc_b) = get_bytes(&v1, 7) {
                        if get_varint(&decode_fields(dc_b)?, 1) == Some(1) {
                            let _ = ch.send_disconnect(&mut stream, false, true);
                        }
                    }
                    break;
                }
                Some(3) => {
                    let Some(pt_b) = get_bytes(&v1, 4) else { continue };
                    let pt = decode_fields(pt_b)?;
                    if get_varint(&pt, 1) != Some(1) {
                        continue;
                    }
                    let Some(hdr_b) = get_bytes(&pt, 2) else { continue };
                    let Some(chk_b) = get_bytes(&pt, 3) else { continue };
                    let hdr = decode_fields(hdr_b)?;
                    let chk = decode_fields(chk_b)?;
                    let pid = get_varint(&hdr, 1).unwrap_or(0) as i64;
                    let ptype = get_varint(&hdr, 2).unwrap_or(0);
                    let flags = get_varint(&chk, 1).unwrap_or(0);
                    let body = get_bytes(&chk, 3).unwrap_or(&[]);

                    if ptype == 1 {
                        let entry = incoming_bytes.entry(pid).or_default();
                        entry.extend_from_slice(body);
                        if (flags & 1) == 0 {
                            continue;
                        }
                        let full = incoming_bytes.remove(&pid).unwrap_or_default();
                        ch.send_ack(&mut stream, pid, 1, full.len() as u64)?;
                        if full.is_empty() {
                            continue;
                        }
                        if let Some((title, out_path)) = incoming_texts.remove(&pid) {
                            fs::write(&out_path, &full).map_err(|e| e.to_string())?;
                            let fname = out_path.file_name().and_then(|n| n.to_str()).unwrap_or(&title).to_string();
                            let sf = json!({ "name": fname, "path": out_path.to_string_lossy(), "size": full.len(), "kind": "text" });
                            saved_files.push(sf.clone());
                            emit_event(&app, &qs, json!({ "type": "file", "id": id, "file": sf }));
                            emit_event(&app, &qs, json!({ "type": "progress", "id": id, "name": fname, "receivedBytes": full.len(), "totalBytes": full.len() }));
                            completed += 1;
                            if expected > 0 && completed >= expected {
                                let _ = ch.send_disconnect(&mut stream, true, false);
                                emit_event(&app, &qs, json!({ "type": "complete", "id": id, "files": saved_files }));
                                break;
                            }
                            continue;
                        }
                        let sf = decode_fields(&full)?;
                        let Some(sv1_b) = get_bytes(&sf, 2) else { continue };
                        let sv1 = decode_fields(sv1_b)?;
                        match get_varint(&sv1, 1) {
                            Some(3) => {
                                ch.send_bytes_payload(&mut stream, &encode_sharing_paired_key_result(3, OS_TYPE))?;
                            }
                            Some(1) => {
                                let Some(intro_b) = get_bytes(&sv1, 2) else { continue };
                                let intro = decode_fields(intro_b)?;
                                let mut files_meta = Vec::new();
                                let mut texts_meta = Vec::new();
                                let mut total_bytes = 0_u64;
                                for fm_b in get_all_bytes(&intro, 1) {
                                    let fm = decode_fields(fm_b)?;
                                    let Some(fpid) = get_varint(&fm, 3).map(|v| v as i64) else { continue };
                                    let fname = get_str(&fm, 1).unwrap_or_else(|| format!("file_{fpid}"));
                                    let fsize = get_varint(&fm, 4).unwrap_or(0);
                                    let ftype = get_varint(&fm, 2).unwrap_or(0);
                                    let mime = get_str(&fm, 5).unwrap_or_default();
                                    total_bytes += fsize;
                                    files_meta.push(json!({ "payloadId": fpid.to_string(), "name": fname, "type": ftype, "mimeType": mime, "size": fsize }));
                                }
                                for tm_b in get_all_bytes(&intro, 2) {
                                    let tm = decode_fields(tm_b)?;
                                    let Some(tpid) = get_varint(&tm, 3).map(|v| v as i64) else { continue };
                                    let title = get_str(&tm, 1).unwrap_or_else(|| "Shared text".to_string());
                                    let tsize = get_varint(&tm, 4).unwrap_or(0);
                                    total_bytes += tsize;
                                    texts_meta.push(json!({ "payloadId": tpid.to_string(), "title": title, "size": tsize }));
                                }
                                if files_meta.is_empty() && texts_meta.is_empty() {
                                    let _ = ch.send_bytes_payload(&mut stream, &encode_sharing_response(4));
                                    break;
                                }
                                let (tx, rx) = mpsc::channel();
                                decisions.lock().unwrap().insert(id.clone(), tx);
                                emit_event(&app, &qs, json!({
                                    "type": "request",
                                    "request": {
                                        "id": id,
                                        "pin": pin,
                                        "sender": peer_name,
                                        "files": files_meta,
                                        "texts": texts_meta,
                                        "totalBytes": total_bytes,
                                    }
                                }));
                                let accepted = rx.recv_timeout(Duration::from_secs(60)).unwrap_or(false);
                                decisions.lock().unwrap().remove(&id);
                                if !accepted {
                                    let _ = ch.send_bytes_payload(&mut stream, &encode_sharing_response(2));
                                    emit_event(&app, &qs, json!({ "type": "declined", "id": id }));
                                    let _ = ch.send_disconnect(&mut stream, true, false);
                                    break;
                                }
                                fs::create_dir_all(&download_dir).map_err(|e| e.to_string())?;
                                for fm in &files_meta {
                                    let fpid = fm["payloadId"].as_str().unwrap().parse::<i64>().unwrap();
                                    let name = fm["name"].as_str().unwrap_or("file").to_string();
                                    let size = fm["size"].as_u64().unwrap_or(0);
                                    let out_path = unique_output_path(&download_dir, &name, &mut reserved)?;
                                    let writer = File::create_new(&out_path).map_err(|e| e.to_string())?;
                                    incoming_files.insert(fpid, IncomingFile { name, size, out_path, writer, received: 0 });
                                }
                                for tm in &texts_meta {
                                    let tpid = tm["payloadId"].as_str().unwrap().parse::<i64>().unwrap();
                                    let title = tm["title"].as_str().unwrap_or("Shared text").to_string();
                                    let out_path = unique_output_path(&download_dir, &format!("{title}.txt"), &mut reserved)?;
                                    incoming_texts.insert(tpid, (title, out_path));
                                }
                                expected = files_meta.len() + texts_meta.len();
                                emit_event(&app, &qs, json!({ "type": "accepted", "id": id, "totalItems": expected }));
                                ch.send_bytes_payload(&mut stream, &encode_sharing_response(1))?;
                            }
                            _ => {}
                        }
                    } else if ptype == 2 {
                        let Some(entry) = incoming_files.get_mut(&pid) else { continue };
                        if !body.is_empty() {
                            if entry.size > 0 && entry.received + body.len() as u64 > entry.size {
                                return Err(format!("Received more data than expected for {}", entry.name));
                            }
                            entry.writer.write_all(body).map_err(|e| e.to_string())?;
                            entry.received += body.len() as u64;
                            let now_i = std::time::Instant::now();
                            let done_file = entry.size > 0 && entry.received >= entry.size;
                            if done_file || now_i.duration_since(last_recv_emit).as_millis() >= 120 {
                                last_recv_emit = now_i;
                                emit_event(&app, &qs, json!({
                                    "type": "progress", "id": id, "name": entry.name,
                                    "receivedBytes": entry.received, "totalBytes": entry.size,
                                }));
                            }
                        }
                        if (flags & 1) == 1 {
                            let done = incoming_files.remove(&pid).unwrap();
                            drop(done.writer);
                            if done.size > 0 && done.received != done.size {
                                return Err(format!("Received incomplete file: {}", done.name));
                            }
                            let fname = done.out_path.file_name().and_then(|n| n.to_str()).unwrap_or(&done.name).to_string();
                            let sf = json!({ "name": fname, "path": done.out_path.to_string_lossy(), "size": done.received, "kind": "file" });
                            saved_files.push(sf.clone());
                            emit_event(&app, &qs, json!({ "type": "file", "id": id, "file": sf }));
                            ch.send_ack(&mut stream, pid, 2, done.received)?;
                            completed += 1;
                            if expected > 0 && completed >= expected {
                                let _ = ch.send_disconnect(&mut stream, true, false);
                                emit_event(&app, &qs, json!({ "type": "complete", "id": id, "files": saved_files }));
                                break;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    })();

    if let Err(err) = run {
        emit_event(&app, &qs, json!({ "type": "error", "id": id, "message": err }));
    }
    decisions.lock().unwrap().remove(&id);
    emit_event(&app, &qs, json!({ "type": "disconnected", "id": id }));
}

fn stop_receiver(app: &AppHandle, qs: &SharedQuickShare) {
    let prev = { qs.lock().unwrap().receiver.take() };
    if let Some(mut r) = prev {
        r.stop();
        emit_event(app, qs, json!({ "type": "service", "running": false }));
    }
}

fn start_receiver(app: &AppHandle, qs: &SharedQuickShare, cfg: &Value) -> Result<Value, String> {
    stop_receiver(app, qs);
    let device_name = cfg["name"].as_str().unwrap_or("Desktop").to_string();
    let port = cfg["port"].as_u64().unwrap_or(DEFAULT_PORT as u64) as u16;
    let dl_dir = PathBuf::from(cfg["path"].as_str().unwrap_or(""));
    fs::create_dir_all(&dl_dir).map_err(|e| e.to_string())?;

    let listener = TcpListener::bind(("0.0.0.0", port)).map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let bound_port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let local_ip = local_ipv4s()
        .into_iter()
        .next()
        .ok_or_else(|| "No non-loopback IPv4 network is available for Quick Share".to_string())?;

    let advertiser = MdnsAdvertiser::start(&device_name, DEVICE_TYPE, local_ip, bound_port)?;
    let stop = Arc::new(AtomicBool::new(false));
    let decisions = Arc::new(Mutex::new(HashMap::new()));
    let address = json!({ "ip": local_ip.to_string(), "port": bound_port });
    let dl_str = dl_dir.to_string_lossy().into_owned();

    let stop_bg = Arc::clone(&stop);
    let dec_bg = Arc::clone(&decisions);
    let app_bg = app.clone();
    let qs_bg = Arc::clone(qs);
    thread::spawn(move || {
        while !stop_bg.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let id = Uuid::new_v4().to_string();
                    let s_bg = Arc::clone(&stop_bg);
                    let d_bg = Arc::clone(&dec_bg);
                    let a_bg = app_bg.clone();
                    let q_bg = Arc::clone(&qs_bg);
                    let dl = dl_dir.clone();
                    thread::spawn(move || {
                        handle_receiver_conn(stream, id, dl, s_bg, d_bg, a_bg, q_bg);
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(80));
                }
                Err(_) => break,
            }
        }
    });

    {
        let mut st = qs.lock().unwrap();
        st.error = None;
        st.receiver = Some(ReceiverHandle {
            stop,
            address: address.clone(),
            download_dir: dl_str.clone(),
            decisions,
            advertiser: Some(advertiser),
        });
    }
    emit_event(app, qs, json!({
        "type": "service",
        "running": true,
        "ip": local_ip.to_string(),
        "port": bound_port,
        "downloadDir": dl_str,
    }));
    Ok(address)
}

fn apply_config(app: &AppHandle, qs: &SharedQuickShare, cfg: &Value) -> Result<(), String> {
    let mode = cfg["availability"].as_str().unwrap_or("nobody");
    let active = qs.lock().unwrap().active;
    if is_active_mode(mode) || (mode == "while-active" && active) {
        start_receiver(app, qs, cfg)?;
    } else {
        stop_receiver(app, qs);
    }
    Ok(())
}

fn infer_mime_type(name: &str) -> (&'static str, u64) {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => ("image/jpeg", 1),
        "png" => ("image/png", 1),
        "gif" => ("image/gif", 1),
        "webp" => ("image/webp", 1),
        "heic" => ("image/heic", 1),
        "mp4" => ("video/mp4", 2),
        "mkv" => ("video/x-matroska", 2),
        "mov" => ("video/quicktime", 2),
        "webm" => ("video/webm", 2),
        "apk" => ("application/vnd.android.package-archive", 3),
        "mp3" => ("audio/mpeg", 4),
        "wav" => ("audio/wav", 4),
        "m4a" => ("audio/mp4", 4),
        "ogg" => ("audio/ogg", 4),
        "flac" => ("audio/flac", 4),
        "pdf" => ("application/pdf", 5),
        "txt" => ("text/plain", 5),
        "csv" => ("text/csv", 5),
        "json" => ("application/json", 5),
        _ => ("application/octet-stream", 0),
    }
}

fn run_sender(
    app: AppHandle,
    qs: SharedQuickShare,
    job_id: String,
    file_path: PathBuf,
    host: String,
    port: u16,
    device_name: String,
    timeout_ms: u64,
) {
    let update_job = |patch: Value| {
        let out = {
            let mut st = qs.lock().unwrap();
            let job = st.outbound.entry(job_id.clone()).or_insert_with(|| json!({ "id": job_id }));
            if let (Some(jm), Some(pm)) = (job.as_object_mut(), patch.as_object()) {
                for (k, v) in pm {
                    jm.insert(k.clone(), v.clone());
                }
            }
            job.clone()
        };
        emit_event(&app, &qs, json!({ "type": "send-update", "job": out }));
    };

    let res = (|| -> Result<u64, String> {
        let meta = fs::metadata(&file_path).map_err(|e| e.to_string())?;
        let file_size = meta.len();
        let file_name = file_path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
        let (mime, file_type) = infer_mime_type(&file_name);

        let mut stream = TcpStream::connect((host.as_str(), port)).map_err(|e| e.to_string())?;
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_millis(timeout_ms.max(1000))));

        let ep_id = random_endpoint_id();
        let nonce = (random_positive_i64() & 0x7fff_ffff) as i64;
        let ep_info = build_endpoint_info(&device_name, DEVICE_TYPE);
        send_raw_frame(&mut stream, &encode_connection_request(&ep_id, &device_name, nonce, &ep_info))?;

        let ecdh = EcdhPair::generate();
        let gpk = encode_generic_p256_key(&ecdh.pub_x, &ecdh.pub_y);
        let client_finish_raw = encode_ukey2_client_finish(&gpk);
        let commitment = sha512(&client_finish_raw);
        let client_init_raw = encode_ukey2_client_init(&random_bytes::<32>(), &commitment);
        send_raw_frame(&mut stream, &client_init_raw)?;

        let server_init_raw = loop {
            let Some(f) = read_frame(&mut stream)? else { return Err("Peer closed connection".into()) };
            if !f.is_empty() {
                break f;
            }
        };
        let ukey = decode_fields(&server_init_raw)?;
        if get_varint(&ukey, 1) != Some(3) {
            return Err("Expected UKEY2 SERVER_INIT".to_string());
        }
        let si_b = get_bytes(&ukey, 2).ok_or("Missing SERVER_INIT data")?;
        let si = decode_fields(si_b)?;
        let peer_gpk_b = get_bytes(&si, 4).ok_or("Missing server public key")?;
        let peer_gpk = decode_fields(peer_gpk_b)?;
        let peer_ec_b = get_bytes(&peer_gpk, 2).ok_or("Missing server EC key")?;
        let peer_ec = decode_fields(peer_ec_b)?;
        let px = get_bytes(&peer_ec, 1).ok_or("Missing server X")?;
        let py = get_bytes(&peer_ec, 2).ok_or("Missing server Y")?;

        let dhs = ecdh.compute_dhs(px, py)?;
        let keys = derive_session_keys(&dhs, &client_init_raw, &server_init_raw, false);
        update_job(json!({ "status": "awaiting-accept", "pin": keys.pin }));
        let mut ch = EncryptedChannel::new(keys);

        send_raw_frame(&mut stream, &client_finish_raw)?;
        send_raw_frame(&mut stream, &encode_connection_response(OS_TYPE))?;

        let peer_resp = loop {
            let Some(f) = read_frame(&mut stream)? else { return Err("Peer closed connection".into()) };
            if !f.is_empty() {
                break f;
            }
        };
        let of = decode_fields(&peer_resp)?;
        let v1_b = get_bytes(&of, 2).ok_or("Missing V1 frame")?;
        let v1 = decode_fields(v1_b)?;
        if get_varint(&v1, 1) != Some(2) {
            return Err("Peer rejected connection".to_string());
        }

        let pke = encode_sharing_paired_key_encryption(&random_bytes::<6>(), &random_bytes::<72>());
        ch.send_bytes_payload(&mut stream, &pke)?;

        let mut incoming_bytes: HashMap<i64, Vec<u8>> = HashMap::new();
        let mut sent_pkr = false;
        let mut got_pkr = false;
        let mut sent_intro = false;
        let file_pid = random_positive_i64();
        let attach_id = random_positive_i64();

        loop {
            let Some(frame) = read_frame(&mut stream)? else { return Err("Peer disconnected".into()) };
            if frame.is_empty() {
                continue;
            }
            let plain = ch.decrypt_offline(&frame)?;
            let of = decode_fields(&plain)?;
            let Some(v1_b) = get_bytes(&of, 2) else { continue };
            let v1 = decode_fields(v1_b)?;
            match get_varint(&v1, 1) {
                Some(5) => {
                    let _ = ch.send_offline(&mut stream, &encode_keep_alive_ack());
                }
                Some(6) => {
                    if let Some(dc_b) = get_bytes(&v1, 7) {
                        if get_varint(&decode_fields(dc_b)?, 1) == Some(1) {
                            let _ = ch.send_disconnect(&mut stream, false, true);
                        }
                    }
                    return Err("Peer disconnected".to_string());
                }
                Some(3) => {
                    let Some(pt_b) = get_bytes(&v1, 4) else { continue };
                    let pt = decode_fields(pt_b)?;
                    let pkt_type = get_varint(&pt, 1).unwrap_or(0);
                    if pkt_type == 2 {
                        let pid = get_bytes(&pt, 2)
                            .and_then(|b| decode_fields(b).ok())
                            .and_then(|h| get_varint(&h, 1))
                            .unwrap_or(0) as i64;
                        let event = get_bytes(&pt, 4)
                            .and_then(|b| decode_fields(b).ok())
                            .and_then(|c| get_varint(&c, 1))
                            .unwrap_or(0);
                        if pid == file_pid {
                            if event == 3 {
                                let _ = ch.send_disconnect(&mut stream, true, false);
                                return Ok(file_size);
                            } else if event == 1 || event == 2 {
                                let _ = ch.send_disconnect(&mut stream, true, false);
                                return Err(format!("Receiver aborted transfer (event={event})"));
                            }
                        }
                        continue;
                    }
                    if pkt_type != 1 {
                        continue;
                    }
                    let Some(hdr_b) = get_bytes(&pt, 2) else { continue };
                    let Some(chk_b) = get_bytes(&pt, 3) else { continue };
                    let hdr = decode_fields(hdr_b)?;
                    let chk = decode_fields(chk_b)?;
                    if get_varint(&hdr, 2) != Some(1) {
                        continue;
                    }
                    let pid = get_varint(&hdr, 1).unwrap_or(0) as i64;
                    let flags = get_varint(&chk, 1).unwrap_or(0);
                    let body = get_bytes(&chk, 3).unwrap_or(&[]);
                    let entry = incoming_bytes.entry(pid).or_default();
                    entry.extend_from_slice(body);
                    if (flags & 1) == 0 {
                        continue;
                    }
                    let full = incoming_bytes.remove(&pid).unwrap_or_default();
                    ch.send_ack(&mut stream, pid, 1, full.len() as u64)?;
                    if full.is_empty() {
                        continue;
                    }
                    let sf = decode_fields(&full)?;
                    let Some(sv1_b) = get_bytes(&sf, 2) else { continue };
                    let sv1 = decode_fields(sv1_b)?;
                    match get_varint(&sv1, 1) {
                        Some(3) => {
                            ch.send_bytes_payload(&mut stream, &encode_sharing_paired_key_result(3, OS_TYPE))?;
                            sent_pkr = true;
                        }
                        Some(4) => {
                            got_pkr = true;
                        }
                        Some(2) => {
                            let status = get_bytes(&sv1, 3)
                                .and_then(|b| decode_fields(b).ok())
                                .and_then(|c| get_varint(&c, 1))
                                .unwrap_or(0);
                            if status != 1 {
                                let _ = ch.send_disconnect(&mut stream, true, false);
                                return Err("Receiver rejected transfer".to_string());
                            }
                            update_job(json!({ "status": "sending", "sentBytes": 0, "totalBytes": file_size }));
                            let mut f = File::open(&file_path).map_err(|e| e.to_string())?;
                            let mut buf = vec![0_u8; FILE_CHUNK_SIZE];
                            let mut offset = 0_u64;
                            let mut last_send_emit = std::time::Instant::now();
                            loop {
                                let n = f.read(&mut buf).map_err(|e| e.to_string())?;
                                if n == 0 {
                                    break;
                                }
                                let frame = encode_payload_data(file_pid, 2, file_size, Some(&file_name), offset, 0, &buf[..n]);
                                ch.send_offline(&mut stream, &frame)?;
                                offset += n as u64;
                                let now_i = std::time::Instant::now();
                                if offset >= file_size || now_i.duration_since(last_send_emit).as_millis() >= 120 {
                                    last_send_emit = now_i;
                                    update_job(json!({ "status": "sending", "sentBytes": offset, "totalBytes": file_size }));
                                }
                            }
                            let last = encode_payload_data(file_pid, 2, file_size, Some(&file_name), offset, 1, &[]);
                            ch.send_offline(&mut stream, &last)?;
                        }
                        _ => {}
                    }
                    if !sent_intro && sent_pkr && got_pkr {
                        sent_intro = true;
                        let intro = encode_sharing_introduction_file(&file_name, file_type, file_pid, file_size, mime, attach_id);
                        ch.send_bytes_payload(&mut stream, &intro)?;
                    }
                }
                _ => {}
            }
        }
    })();

    match res {
        Ok(sent) => update_job(json!({ "status": "completed", "sentBytes": sent, "completedAt": now_ms() })),
        Err(err) => update_job(json!({ "status": "failed", "error": err, "completedAt": now_ms() })),
    }
}

pub fn boot(app: AppHandle, state: &AppState) {
    let cfg = load_config(state);
    if is_active_mode(cfg["availability"].as_str().unwrap_or("nobody")) {
        let qs = Arc::clone(&state.quickshare);
        let _ = start_receiver(&app, &qs, &cfg);
    }
}
pub fn quickshare_get(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(json!({ "success": true, "data": load_config(&state) }))
}
pub fn quickshare_post(app: AppHandle, state: State<'_, AppState>, body: Value) -> Result<Value, String> {
    let cur = load_config(&state);
    let updated = patch_config(&cur, &body)?;
    let dl = PathBuf::from(updated["path"].as_str().unwrap_or(""));
    fs::create_dir_all(&dl).map_err(|e| e.to_string())?;
    if !dl.is_dir() {
        return Err("Download path must be a folder".to_string());
    }
    state.db.set("config", "quickshare", updated.clone());
    let _ = state.db.flush_table("config");
    apply_config(&app, &state.quickshare, &updated)?;
    Ok(json!({ "success": true, "data": updated }))
}
pub fn quickshare_status(state: State<'_, AppState>) -> Result<Value, String> {
    Ok(snapshot(&state.quickshare.lock().unwrap()))
}
pub async fn quickshare_peers(timeout_ms: Option<u64>) -> Result<Value, String> {
    let ms = timeout_ms.unwrap_or(3500).clamp(500, 10000);
    let peers = tokio::task::spawn_blocking(move || discover_receivers(ms))
        .await
        .map_err(|e| e.to_string())?;
    Ok(json!({ "success": true, "peers": peers }))
}
pub fn quickshare_send(
    app: AppHandle,
    state: State<'_, AppState>,
    body: Value,
) -> Result<Value, String> {
    let file_path = body.get("filePath").and_then(|v| v.as_str()).unwrap_or("").trim();
    let host = body.get("host").and_then(|v| v.as_str()).unwrap_or("").trim();
    let port = body.get("port").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
    let timeout_ms = body.get("timeoutMs").and_then(|v| v.as_u64()).unwrap_or(60000);
    if file_path.is_empty() {
        return Err("A filePath is required".to_string());
    }
    if host.is_empty() || port == 0 {
        return Err("Choose a device from the scanned list first".to_string());
    }
    let pb = PathBuf::from(file_path);
    if !pb.is_file() {
        return Err("File not found".to_string());
    }
    let cfg = load_config(&state);
    let job_id = Uuid::new_v4().to_string();
    let file_name = pb.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
    let job = json!({
        "id": job_id,
        "filePath": file_path,
        "fileName": file_name,
        "target": { "host": host, "port": port },
        "status": "connecting",
        "pin": Value::Null,
        "sentBytes": 0,
        "totalBytes": 0,
        "error": Value::Null,
        "startedAt": now_ms(),
        "completedAt": Value::Null,
    });
    state.quickshare.lock().unwrap().outbound.insert(job_id.clone(), job.clone());
    emit_event(&app, &state.quickshare, json!({ "type": "send-update", "job": job }));

    let qs_bg = Arc::clone(&state.quickshare);
    let app_bg = app.clone();
    let host_s = host.to_string();
    let dev_name = cfg["name"].as_str().unwrap_or("Desktop").to_string();
    let jid = job_id.clone();
    thread::spawn(move || {
        run_sender(app_bg, qs_bg, jid, pb, host_s, port, dev_name, timeout_ms);
    });
    Ok(json!({ "success": true, "job": job }))
}
pub fn quickshare_active(app: AppHandle, state: State<'_, AppState>, active: bool) -> Result<Value, String> {
    let cfg = load_config(&state);
    let mode = cfg["availability"].as_str().unwrap_or("nobody");
    if active && mode != "while-active" {
        return Err("Quickshare visibility is not set to while active".to_string());
    }
    state.quickshare.lock().unwrap().active = active;
    if mode == "while-active" {
        apply_config(&app, &state.quickshare, &cfg)?;
    }
    let mut out = snapshot(&state.quickshare.lock().unwrap());
    if let Some(m) = out.as_object_mut() {
        m.insert("success".into(), json!(true));
    }
    Ok(out)
}
pub fn quickshare_decision(state: State<'_, AppState>, request_id: String, decision: String) -> Result<Value, String> {
    if request_id.is_empty() || request_id.len() > 64 || !matches!(decision.as_str(), "accept" | "decline") {
        return Err("Invalid share decision".to_string());
    }
    let tx = state
        .quickshare
        .lock()
        .unwrap()
        .receiver
        .as_ref()
        .and_then(|r| r.decisions.lock().unwrap().remove(&request_id))
        .ok_or_else(|| "This share request is no longer available".to_string())?;
    let _ = tx.send(decision == "accept");
    Ok(json!({ "success": true }))
}
