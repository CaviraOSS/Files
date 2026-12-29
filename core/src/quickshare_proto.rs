#[derive(Default, Clone)]
pub struct ProtoWriter {
    pub buf: Vec<u8>,
}

impl ProtoWriter {
    pub fn new() -> Self {
        Self { buf: Vec::new() }
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    fn write_varint(&mut self, mut val: u64) {
        loop {
            let mut byte = (val & 0x7f) as u8;
            val >>= 7;
            if val != 0 {
                byte |= 0x80;
            }
            self.buf.push(byte);
            if val == 0 {
                break;
            }
        }
    }

    fn write_tag(&mut self, field: u32, wire: u8) {
        self.write_varint(((field as u64) << 3) | (wire as u64));
    }

    pub fn varint(&mut self, field: u32, val: u64) {
        self.write_tag(field, 0);
        self.write_varint(val);
    }

    pub fn bool_field(&mut self, field: u32, val: bool) {
        self.varint(field, if val { 1 } else { 0 });
    }

    pub fn int64(&mut self, field: u32, val: i64) {
        self.varint(field, val as u64);
    }

    pub fn bytes(&mut self, field: u32, data: &[u8]) {
        self.write_tag(field, 2);
        self.write_varint(data.len() as u64);
        self.buf.extend_from_slice(data);
    }

    pub fn str_field(&mut self, field: u32, s: &str) {
        self.bytes(field, s.as_bytes());
    }

    pub fn msg(&mut self, field: u32, inner: ProtoWriter) {
        self.bytes(field, &inner.buf);
    }
}

#[derive(Clone, Copy)]
pub enum WireVal<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
}

#[derive(Clone)]
pub struct ProtoField<'a> {
    pub num: u32,
    pub val: WireVal<'a>,
}

pub fn decode_fields(data: &[u8]) -> Result<Vec<ProtoField<'_>>, String> {
    let mut pos = 0_usize;
    let mut out = Vec::new();
    while pos < data.len() {
        let tag = read_varint(data, &mut pos)?;
        let num = (tag >> 3) as u32;
        let wire = (tag & 7) as u8;
        if num == 0 {
            return Err("Invalid protobuf field number 0".to_string());
        }
        let val = match wire {
            0 => WireVal::Varint(read_varint(data, &mut pos)?),
            1 => {
                if pos + 8 > data.len() {
                    return Err("Truncated 64-bit protobuf field".to_string());
                }
                pos += 8;
                WireVal::Bytes(&data[pos - 8..pos])
            }
            2 => {
                let len = read_varint(data, &mut pos)? as usize;
                let end = pos.checked_add(len).ok_or("Protobuf length overflow")?;
                if end > data.len() {
                    return Err("Truncated length-delimited protobuf field".to_string());
                }
                let slice = &data[pos..end];
                pos = end;
                WireVal::Bytes(slice)
            }
            5 => {
                if pos + 4 > data.len() {
                    return Err("Truncated 32-bit protobuf field".to_string());
                }
                pos += 4;
                WireVal::Bytes(&data[pos - 4..pos])
            }
            _ => return Err(format!("Unsupported protobuf wire type: {wire}")),
        };
        out.push(ProtoField { num, val });
    }
    Ok(out)
}

fn read_varint(data: &[u8], pos: &mut usize) -> Result<u64, String> {
    let mut res = 0_u64;
    let mut shift = 0_u32;
    loop {
        if *pos >= data.len() {
            return Err("Truncated varint".to_string());
        }
        let b = data[*pos];
        *pos += 1;
        res |= ((b & 0x7f) as u64) << shift;
        if (b & 0x80) == 0 {
            return Ok(res);
        }
        shift += 7;
        if shift >= 64 {
            return Err("Varint too large".to_string());
        }
    }
}

pub fn get_varint(fields: &[ProtoField<'_>], num: u32) -> Option<u64> {
    fields.iter().rev().find_map(|f| match (f.num == num, f.val) {
        (true, WireVal::Varint(v)) => Some(v),
        _ => None,
    })
}

pub fn get_bytes<'a>(fields: &[ProtoField<'a>], num: u32) -> Option<&'a [u8]> {
    fields.iter().rev().find_map(|f| match (f.num == num, f.val) {
        (true, WireVal::Bytes(b)) => Some(b),
        _ => None,
    })
}

pub fn get_str(fields: &[ProtoField<'_>], num: u32) -> Option<String> {
    get_bytes(fields, num).map(|b| String::from_utf8_lossy(b).into_owned())
}

pub fn get_all_bytes<'a>(fields: &[ProtoField<'a>], num: u32) -> Vec<&'a [u8]> {
    fields
        .iter()
        .filter_map(|f| match (f.num == num, f.val) {
            (true, WireVal::Bytes(b)) => Some(b),
            _ => None,
        })
        .collect()
}

pub fn length_prefix(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

pub fn encode_offline_frame(v1: ProtoWriter) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.varint(1, 1);
    w.msg(2, v1);
    w.into_bytes()
}

pub fn encode_connection_request(endpoint_id: &str, device_name: &str, nonce: i64, endpoint_info: &[u8]) -> Vec<u8> {
    let mut cr = ProtoWriter::new();
    cr.str_field(1, endpoint_id);
    cr.str_field(2, device_name);
    cr.int64(4, nonce);
    cr.varint(5, 5);
    cr.bytes(6, endpoint_info);
    cr.int64(8, 5000);
    cr.int64(9, 30000);

    let mut v1 = ProtoWriter::new();
    v1.varint(1, 1);
    v1.msg(2, cr);
    encode_offline_frame(v1)
}

pub fn encode_connection_response(os_type: u64) -> Vec<u8> {
    let mut os = ProtoWriter::new();
    os.varint(1, os_type);

    let mut cr = ProtoWriter::new();
    cr.varint(1, 0);
    cr.varint(3, 1);
    cr.msg(4, os);
    cr.varint(5, 0);
    cr.varint(6, 1);
    cr.varint(7, 1);
    cr.varint(9, 5000);

    let mut v1 = ProtoWriter::new();
    v1.varint(1, 2);
    v1.msg(3, cr);
    encode_offline_frame(v1)
}

pub fn encode_keep_alive_ack() -> Vec<u8> {
    let mut ka = ProtoWriter::new();
    ka.bool_field(1, true);
    let mut v1 = ProtoWriter::new();
    v1.varint(1, 5);
    v1.msg(6, ka);
    encode_offline_frame(v1)
}

pub fn encode_disconnection(req_safe: bool, ack_safe: bool) -> Vec<u8> {
    let mut dc = ProtoWriter::new();
    dc.bool_field(1, req_safe);
    dc.bool_field(2, ack_safe);
    let mut v1 = ProtoWriter::new();
    v1.varint(1, 6);
    v1.msg(7, dc);
    encode_offline_frame(v1)
}

pub fn encode_payload_data(
    payload_id: i64,
    payload_type: u64,
    total_size: u64,
    file_name: Option<&str>,
    offset: u64,
    flags: u64,
    body: &[u8],
) -> Vec<u8> {
    let mut hdr = ProtoWriter::new();
    hdr.int64(1, payload_id);
    hdr.varint(2, payload_type);
    hdr.int64(3, total_size as i64);
    hdr.bool_field(4, false);
    if let Some(name) = file_name {
        hdr.str_field(5, name);
    }
    let mut chunk = ProtoWriter::new();
    chunk.varint(1, flags);
    chunk.int64(2, offset as i64);
    chunk.bytes(3, body);

    let mut pt = ProtoWriter::new();
    pt.varint(1, 1);
    pt.msg(2, hdr);
    pt.msg(3, chunk);

    let mut v1 = ProtoWriter::new();
    v1.varint(1, 3);
    v1.msg(4, pt);
    encode_offline_frame(v1)
}

pub fn encode_payload_ack(payload_id: i64, payload_type: u64, offset: u64) -> Vec<u8> {
    let mut hdr = ProtoWriter::new();
    hdr.int64(1, payload_id);
    hdr.varint(2, payload_type);

    let mut ctrl = ProtoWriter::new();
    ctrl.varint(1, 3);
    ctrl.int64(2, offset as i64);

    let mut pt = ProtoWriter::new();
    pt.varint(1, 2);
    pt.msg(2, hdr);
    pt.msg(4, ctrl);

    let mut v1 = ProtoWriter::new();
    v1.varint(1, 3);
    v1.msg(4, pt);
    encode_offline_frame(v1)
}

pub fn encode_sharing_paired_key_encryption(secret_id_hash: &[u8], signed_data: &[u8]) -> Vec<u8> {
    let mut pke = ProtoWriter::new();
    pke.bytes(1, signed_data);
    pke.bytes(2, secret_id_hash);
    let mut v1 = ProtoWriter::new();
    v1.varint(1, 3);
    v1.msg(4, pke);
    encode_sharing_frame(v1)
}

pub fn encode_sharing_paired_key_result(status: u64, os_type: u64) -> Vec<u8> {
    let mut pkr = ProtoWriter::new();
    pkr.varint(1, status);
    pkr.varint(2, os_type);
    let mut v1 = ProtoWriter::new();
    v1.varint(1, 4);
    v1.msg(5, pkr);
    encode_sharing_frame(v1)
}

pub fn encode_sharing_response(status: u64) -> Vec<u8> {
    let mut cr = ProtoWriter::new();
    cr.varint(1, status);
    let mut v1 = ProtoWriter::new();
    v1.varint(1, 2);
    v1.msg(3, cr);
    encode_sharing_frame(v1)
}

pub fn encode_sharing_introduction_file(
    name: &str,
    file_type: u64,
    payload_id: i64,
    size: u64,
    mime_type: &str,
    attachment_id: i64,
) -> Vec<u8> {
    let mut fm = ProtoWriter::new();
    fm.str_field(1, name);
    fm.varint(2, file_type);
    fm.int64(3, payload_id);
    fm.int64(4, size as i64);
    fm.str_field(5, mime_type);
    fm.int64(6, attachment_id);

    let mut intro = ProtoWriter::new();
    intro.msg(1, fm);
    let mut v1 = ProtoWriter::new();
    v1.varint(1, 1);
    v1.msg(2, intro);
    encode_sharing_frame(v1)
}

fn encode_sharing_frame(v1: ProtoWriter) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.varint(1, 1);
    w.msg(2, v1);
    w.into_bytes()
}

pub fn encode_generic_p256_key(x: &[u8], y: &[u8]) -> Vec<u8> {
    let mut ec = ProtoWriter::new();
    ec.bytes(1, x);
    ec.bytes(2, y);
    let mut gpk = ProtoWriter::new();
    gpk.varint(1, 1);
    gpk.msg(2, ec);
    gpk.into_bytes()
}

pub fn encode_ukey2_msg(msg_type: u64, data: &[u8]) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.varint(1, msg_type);
    w.bytes(2, data);
    w.into_bytes()
}

pub fn encode_ukey2_client_init(random: &[u8], commitment: &[u8]) -> Vec<u8> {
    let mut cc = ProtoWriter::new();
    cc.varint(1, 100);
    cc.bytes(2, commitment);
    let mut ci = ProtoWriter::new();
    ci.varint(1, 1);
    ci.bytes(2, random);
    ci.msg(3, cc);
    ci.str_field(4, "AES_256_CBC-HMAC_SHA256");
    encode_ukey2_msg(2, &ci.into_bytes())
}

pub fn encode_ukey2_server_init(random: &[u8], pub_key_proto: &[u8]) -> Vec<u8> {
    let mut si = ProtoWriter::new();
    si.varint(1, 1);
    si.bytes(2, random);
    si.varint(3, 100);
    si.bytes(4, pub_key_proto);
    encode_ukey2_msg(3, &si.into_bytes())
}

pub fn encode_ukey2_client_finish(pub_key_proto: &[u8]) -> Vec<u8> {
    let mut cf = ProtoWriter::new();
    cf.bytes(1, pub_key_proto);
    encode_ukey2_msg(4, &cf.into_bytes())
}

pub fn encode_d2d_msg(message: &[u8], seq: i64) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.bytes(1, message);
    w.int64(2, seq);
    w.into_bytes()
}

pub fn encode_header_and_body(iv: &[u8], body: &[u8]) -> Vec<u8> {
    let mut hdr = ProtoWriter::new();
    hdr.varint(1, 1);
    hdr.varint(2, 2);
    hdr.bytes(5, iv);
    hdr.bytes(6, &[0x08, 0x0d, 0x10, 0x01]);
    let mut hab = ProtoWriter::new();
    hab.msg(1, hdr);
    hab.bytes(2, body);
    hab.into_bytes()
}

pub fn encode_secure_message(hab: &[u8], sig: &[u8]) -> Vec<u8> {
    let mut w = ProtoWriter::new();
    w.bytes(1, hab);
    w.bytes(2, sig);
    w.into_bytes()
}
