use crate::quickshare_crypto::random_bytes;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    collections::{HashMap, HashSet},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub const SERVICE_TYPE: &str = "_FC9F5ED42C8A._tcp.local";
const MDNS_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const MDNS_PORT: u16 = 5353;
const DNS_A: u16 = 1;
const DNS_PTR: u16 = 12;
const DNS_TXT: u16 = 16;
const DNS_SRV: u16 = 33;

pub fn local_ipv4s() -> Vec<Ipv4Addr> {
    let Ok(ifaces) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    let mut list: Vec<(u8, Ipv4Addr)> = ifaces
        .into_iter()
        .filter_map(|iface| {
            let if_addrs::IfAddr::V4(v4) = iface.addr else {
                return None;
            };
            if v4.ip.is_loopback() || v4.ip.is_unspecified() {
                return None;
            }
            let n = iface.name.to_ascii_lowercase();
            let prio = if n.starts_with("wl") || n.starts_with("wi") || n.starts_with("en") || n.starts_with("eth") {
                0
            } else {
                1
            };
            Some((prio, v4.ip))
        })
        .collect();
    list.sort_by_key(|(p, _)| *p);
    list.into_iter().map(|(_, ip)| ip).collect()
}

pub fn random_endpoint_id() -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    random_bytes::<4>()
        .iter()
        .map(|b| CHARS[(*b as usize) % CHARS.len()] as char)
        .collect()
}

pub fn build_endpoint_info(device_name: &str, device_type: u8) -> Vec<u8> {
    let name = device_name.as_bytes();
    let len = name.len().min(255);
    let mut out = Vec::with_capacity(18 + len);
    out.push((device_type & 0x07) << 1);
    out.extend_from_slice(&random_bytes::<16>());
    out.push(len as u8);
    out.extend_from_slice(&name[..len]);
    out
}

pub fn build_advert_records(device_name: &str, device_type: u8) -> (String, String, String) {
    let endpoint_id = random_endpoint_id();
    let mut inst = Vec::with_capacity(10);
    inst.push(0x23);
    inst.extend_from_slice(endpoint_id.as_bytes());
    inst.extend_from_slice(&[0xfc, 0x9f, 0x5e, 0x00, 0x00]);
    let instance_name = URL_SAFE_NO_PAD.encode(&inst);
    let txt_n = URL_SAFE_NO_PAD.encode(build_endpoint_info(device_name, device_type));
    (endpoint_id, instance_name, txt_n)
}

pub fn parse_txt_n(val: &str) -> (u8, String) {
    let padded = match val.len() % 4 {
        2 => format!("{val}=="),
        3 => format!("{val}="),
        _ => val.to_string(),
    };
    let normalized = padded.replace('-', "+").replace('_', "/");
    let Ok(buf) = base64::engine::general_purpose::STANDARD.decode(&normalized) else {
        return (0, String::new());
    };
    if buf.len() < 18 {
        return (0, String::new());
    }
    let dtype = (buf[0] >> 1) & 0x07;
    let nlen = buf[17] as usize;
    let name = if nlen > 0 && buf.len() >= 18 + nlen {
        String::from_utf8_lossy(&buf[18..18 + nlen]).into_owned()
    } else {
        String::new()
    };
    (dtype, name)
}

fn encode_dns_name(buf: &mut Vec<u8>, name: &str) {
    for label in name.trim_end_matches('.').split('.').filter(|s| !s.is_empty()) {
        let b = label.as_bytes();
        let len = b.len().min(63);
        buf.push(len as u8);
        buf.extend_from_slice(&b[..len]);
    }
    buf.push(0);
}

fn encode_dns_query(questions: &[(&str, u16)], id: u16) -> Vec<u8> {
    let mut buf = Vec::with_capacity(64);
    buf.extend_from_slice(&id.to_be_bytes());
    buf.extend_from_slice(&0_u16.to_be_bytes());
    buf.extend_from_slice(&(questions.len() as u16).to_be_bytes());
    buf.extend_from_slice(&[0; 6]);
    for (name, qtype) in questions {
        encode_dns_name(&mut buf, name);
        buf.extend_from_slice(&qtype.to_be_bytes());
        buf.extend_from_slice(&1_u16.to_be_bytes());
    }
    buf
}

fn encode_rr_header(buf: &mut Vec<u8>, name: &str, rtype: u16, ttl: u32, rdata: &[u8]) {
    encode_dns_name(buf, name);
    buf.extend_from_slice(&rtype.to_be_bytes());
    buf.extend_from_slice(&1_u16.to_be_bytes());
    buf.extend_from_slice(&ttl.to_be_bytes());
    buf.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
    buf.extend_from_slice(rdata);
}

fn build_advert_packet(
    full_service: &str,
    hostname: &str,
    txt_n: &str,
    ip: Ipv4Addr,
    port: u16,
    ttl: u32,
) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(256);
    pkt.extend_from_slice(&0_u16.to_be_bytes());
    pkt.extend_from_slice(&0x8400_u16.to_be_bytes());
    pkt.extend_from_slice(&0_u16.to_be_bytes());
    let an_count: u16 = if ttl == 0 { 1 } else { 4 };
    pkt.extend_from_slice(&an_count.to_be_bytes());
    pkt.extend_from_slice(&[0; 4]);

    let mut ptr_data = Vec::new();
    encode_dns_name(&mut ptr_data, full_service);
    encode_rr_header(&mut pkt, SERVICE_TYPE, DNS_PTR, ttl, &ptr_data);

    if ttl > 0 {
        let mut srv_data = Vec::new();
        srv_data.extend_from_slice(&0_u16.to_be_bytes());
        srv_data.extend_from_slice(&0_u16.to_be_bytes());
        srv_data.extend_from_slice(&port.to_be_bytes());
        encode_dns_name(&mut srv_data, hostname);
        encode_rr_header(&mut pkt, full_service, DNS_SRV, ttl, &srv_data);

        let entry = format!("n={txt_n}");
        let mut txt_data = Vec::with_capacity(1 + entry.len());
        txt_data.push(entry.len() as u8);
        txt_data.extend_from_slice(entry.as_bytes());
        encode_rr_header(&mut pkt, full_service, DNS_TXT, ttl, &txt_data);

        encode_rr_header(&mut pkt, hostname, DNS_A, ttl, &ip.octets());
    }
    pkt
}

fn read_dns_name(buf: &[u8], start: usize) -> (String, usize) {
    let mut labels = Vec::new();
    let mut pos = start;
    let mut next_offset = start;
    let mut jumped = false;
    let mut jumps = 0;

    while pos < buf.len() {
        let len = buf[pos] as usize;
        if len == 0 {
            if !jumped {
                next_offset = pos + 1;
            }
            break;
        }
        if (len & 0xc0) == 0xc0 {
            if pos + 1 >= buf.len() {
                break;
            }
            let ptr = ((len & 0x3f) << 8) | (buf[pos + 1] as usize);
            if !jumped {
                next_offset = pos + 2;
                jumped = true;
            }
            jumps += 1;
            if jumps > 20 || ptr >= buf.len() {
                break;
            }
            pos = ptr;
            continue;
        }
        if pos + 1 + len > buf.len() {
            break;
        }
        labels.push(String::from_utf8_lossy(&buf[pos + 1..pos + 1 + len]).into_owned());
        pos += 1 + len;
    }
    (labels.join("."), next_offset)
}

enum DnsData {
    A(String),
    Ptr(String),
    Txt(Vec<String>),
    Srv { port: u16, target: String },
}

struct DnsRecord {
    name: String,
    ttl: u32,
    data: DnsData,
}

fn decode_dns_packet(buf: &[u8]) -> Option<(bool, Vec<String>, Vec<DnsRecord>)> {
    if buf.len() < 12 {
        return None;
    }
    let flags = u16::from_be_bytes([buf[2], buf[3]]);
    let qd = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let an = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    let ns = u16::from_be_bytes([buf[8], buf[9]]) as usize;
    let ar = u16::from_be_bytes([buf[10], buf[11]]) as usize;

    let mut offset = 12;
    let mut questions = Vec::with_capacity(qd);
    for _ in 0..qd {
        let (name, next) = read_dns_name(buf, offset);
        if next <= offset || next + 4 > buf.len() {
            return None;
        }
        questions.push(name);
        offset = next + 4;
    }

    let mut records = Vec::new();
    for _ in 0..(an + ns + ar) {
        let (name, next) = read_dns_name(buf, offset);
        if next <= offset || next + 10 > buf.len() {
            break;
        }
        offset = next;
        let rtype = u16::from_be_bytes([buf[offset], buf[offset + 1]]);
        let ttl = u32::from_be_bytes([buf[offset + 4], buf[offset + 5], buf[offset + 6], buf[offset + 7]]);
        let rdlen = u16::from_be_bytes([buf[offset + 8], buf[offset + 9]]) as usize;
        let rstart = offset + 10;
        let rend = rstart + rdlen;
        if rend > buf.len() {
            break;
        }
        let data = match rtype {
            DNS_A if rdlen == 4 => Some(DnsData::A(format!(
                "{}.{}.{}.{}",
                buf[rstart], buf[rstart + 1], buf[rstart + 2], buf[rstart + 3]
            ))),
            DNS_PTR => Some(DnsData::Ptr(read_dns_name(buf, rstart).0)),
            DNS_TXT => {
                let mut entries = Vec::new();
                let mut p = rstart;
                while p < rend {
                    let l = buf[p] as usize;
                    p += 1;
                    if p + l > rend {
                        break;
                    }
                    entries.push(String::from_utf8_lossy(&buf[p..p + l]).into_owned());
                    p += l;
                }
                Some(DnsData::Txt(entries))
            }
            DNS_SRV if rdlen >= 6 => {
                let port = u16::from_be_bytes([buf[rstart + 4], buf[rstart + 5]]);
                let target = read_dns_name(buf, rstart + 6).0;
                Some(DnsData::Srv { port, target })
            }
            _ => None,
        };
        if let Some(d) = data {
            records.push(DnsRecord { name, ttl, data: d });
        }
        offset = rend;
    }
    Some(((flags & 0x8000) != 0, questions, records))
}

fn make_mcast_socket(local_ips: &[Ipv4Addr]) -> Result<UdpSocket, String> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).map_err(|e| e.to_string())?;
    let _ = sock.set_reuse_address(true);
    #[cfg(unix)]
    let _ = sock.set_reuse_port(true);
    sock.bind(&SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, MDNS_PORT).into())
        .map_err(|e| e.to_string())?;
    for ip in local_ips {
        let _ = sock.join_multicast_v4(&MDNS_ADDR, ip);
    }
    let _ = sock.set_multicast_ttl_v4(255);
    let _ = sock.set_multicast_loop_v4(true);
    let udp: UdpSocket = sock.into();
    let _ = udp.set_read_timeout(Some(Duration::from_millis(200)));
    Ok(udp)
}

pub fn discover_receivers(timeout_ms: u64) -> Vec<Value> {
    let local_ips = local_ipv4s();
    let service_suffix = SERVICE_TYPE.to_ascii_lowercase();
    let mut instances = HashSet::<String>::new();
    let mut srv_map = HashMap::<String, (u16, String)>::new();
    let mut txt_map = HashMap::<String, (u8, String)>::new();
    let mut txt_ip = HashMap::<String, String>::new();
    let mut rinfo_ip = HashMap::<String, String>::new();
    let mut a_map = HashMap::<String, String>::new();

    let primary = local_ips.first().copied().unwrap_or(Ipv4Addr::UNSPECIFIED);
    let uni = UdpSocket::bind(SocketAddrV4::new(primary, 0)).ok();
    if let Some(ref u) = uni {
        let _ = u.set_multicast_ttl_v4(255);
        let _ = u.set_read_timeout(Some(Duration::from_millis(120)));
    }
    let mcast = make_mcast_socket(&local_ips).ok();
    let dest = SocketAddr::V4(SocketAddrV4::new(MDNS_ADDR, MDNS_PORT));

    let send_q = |qs: &[(&str, u16)], direct: Option<SocketAddr>| {
        if let Some(ref u) = uni {
            let pkt = encode_dns_query(qs, 1);
            let _ = u.send_to(&pkt, dest);
            if let Some(d) = direct {
                let _ = u.send_to(&pkt, SocketAddr::new(d.ip(), MDNS_PORT));
            }
        }
        if let Some(ref m) = mcast {
            let pkt = encode_dns_query(qs, 0);
            let _ = m.send_to(&pkt, dest);
        }
    };

    let mut handle = |buf: &[u8], from: SocketAddr| {
        let Some((is_resp, _, records)) = decode_dns_packet(buf) else {
            return;
        };
        if !is_resp {
            return;
        }
        let mut follow: Vec<(String, u16)> = Vec::new();
        for rec in records {
            if rec.ttl == 0 {
                continue;
            }
            let rname = rec.name.to_ascii_lowercase();
            match rec.data {
                DnsData::Ptr(inst_raw) if rname == service_suffix => {
                    let key = inst_raw.to_ascii_lowercase();
                    if instances.insert(key.clone()) {
                        rinfo_ip.insert(key, from.ip().to_string());
                        follow.push((inst_raw.clone(), DNS_SRV));
                        follow.push((inst_raw, DNS_TXT));
                    }
                }
                DnsData::Srv { port, target } if rname.ends_with(&service_suffix) => {
                    instances.insert(rname.clone());
                    let tkey = target.to_ascii_lowercase();
                    srv_map.insert(rname.clone(), (port, target.clone()));
                    rinfo_ip.entry(rname).or_insert_with(|| from.ip().to_string());
                    if !a_map.contains_key(&tkey) {
                        follow.push((target, DNS_A));
                    }
                }
                DnsData::Txt(entries) if rname.ends_with(&service_suffix) => {
                    for e in entries {
                        if let Some(v) = e.strip_prefix("n=") {
                            txt_map.insert(rname.clone(), parse_txt_n(v));
                        } else if let Some(v) = e.strip_prefix("IPv4=") {
                            txt_ip.insert(rname.clone(), v.to_string());
                        }
                    }
                }
                DnsData::A(ip) => {
                    a_map.insert(rname, ip);
                }
                _ => {}
            }
        }
        if !follow.is_empty() {
            let refs: Vec<(&str, u16)> = follow.iter().map(|(n, t)| (n.as_str(), *t)).collect();
            send_q(&refs, Some(from));
        }
    };

    send_q(&[(SERVICE_TYPE, DNS_PTR)], None);
    let start = Instant::now();
    let deadline = start + Duration::from_millis(timeout_ms.clamp(500, 10000));
    let mut last_query = start;
    let mut buf = [0_u8; 4096];

    while Instant::now() < deadline {
        if last_query.elapsed() >= Duration::from_millis(1200) {
            send_q(&[(SERVICE_TYPE, DNS_PTR)], None);
            last_query = Instant::now();
        }
        if let Some(ref u) = uni {
            if let Ok((n, from)) = u.recv_from(&mut buf) {
                handle(&buf[..n], from);
            }
        }
        if let Some(ref m) = mcast {
            if let Ok((n, from)) = m.recv_from(&mut buf) {
                handle(&buf[..n], from);
            }
        }
    }

    let mut peers = HashMap::<String, Value>::new();
    for inst in instances {
        let Some((port, target)) = srv_map.get(&inst) else { continue };
        if *port == 0 {
            continue;
        }
        let host = a_map
            .get(&target.to_ascii_lowercase())
            .or_else(|| txt_ip.get(&inst))
            .or_else(|| rinfo_ip.get(&inst));
        let Some(host) = host else { continue };
        let (dtype, name) = txt_map
            .get(&inst)
            .cloned()
            .unwrap_or_else(|| (0, inst.split('.').next().unwrap_or("Device").to_string()));
        let key = format!("{host}:{port}");
        peers.insert(
            key.clone(),
            json!({
                "id": key,
                "host": host,
                "port": port,
                "name": name,
                "deviceType": dtype,
                "instance": inst,
            }),
        );
    }
    peers.into_values().collect()
}

pub struct MdnsAdvertiser {
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl MdnsAdvertiser {
    pub fn start(device_name: &str, device_type: u8, ip: Ipv4Addr, port: u16) -> Result<Self, String> {
        let (_, instance_name, txt_n) = build_advert_records(device_name, device_type);
        let full_service = format!("{instance_name}.{SERVICE_TYPE}");
        let raw_host = std::fs::read_to_string("/etc/hostname")
            .unwrap_or_else(|_| "files".to_string());
        let hostname = format!("{}.local", raw_host.trim().trim_end_matches(".local"));
        let sock = make_mcast_socket(&[ip])?;
        let dest = SocketAddr::V4(SocketAddrV4::new(MDNS_ADDR, MDNS_PORT));
        let pkt = build_advert_packet(&full_service, &hostname, &txt_n, ip, port, 120);
        let bye = build_advert_packet(&full_service, &hostname, &txt_n, ip, port, 0);
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            let _ = sock.send_to(&pkt, dest);
            let mut last_adv = Instant::now();
            let mut buf = [0_u8; 2048];
            while !stop_bg.load(Ordering::SeqCst) {
                if last_adv.elapsed() >= Duration::from_secs(2) {
                    let _ = sock.send_to(&pkt, dest);
                    last_adv = Instant::now();
                }
                if let Ok((n, _)) = sock.recv_from(&mut buf) {
                    if let Some((is_resp, questions, _)) = decode_dns_packet(&buf[..n]) {
                        if !is_resp
                            && questions
                                .iter()
                                .any(|q| q.to_ascii_lowercase().contains("fc9f5ed42c8a"))
                        {
                            let _ = sock.send_to(&pkt, dest);
                        }
                    }
                }
            }
            let _ = sock.send_to(&bye, dest);
        });

        Ok(Self {
            stop,
            handle: Some(handle),
        })
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for MdnsAdvertiser {
    fn drop(&mut self) {
        self.stop();
    }
}
