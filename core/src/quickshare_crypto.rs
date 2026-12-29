use aes::Aes256;
use cbc::{
    cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit, block_padding::Pkcs7},
    Decryptor, Encryptor,
};
use hmac::{Hmac, Mac};
use p256::{EncodedPoint, PublicKey, ecdh::EphemeralSecret};
use rand::RngCore;
use sha2::{Digest, Sha256, Sha512};

type HmacSha256 = Hmac<Sha256>;
type Aes256CbcEnc = Encryptor<Aes256>;
type Aes256CbcDec = Decryptor<Aes256>;

const D2D_SALT: [u8; 32] = [
    0x82, 0xaa, 0x55, 0xa0, 0xd3, 0x97, 0xf8, 0x83, 0x46, 0xca, 0x1c, 0xee, 0x8d, 0x39, 0x09, 0xb9,
    0x5f, 0x13, 0xfa, 0x7d, 0xeb, 0x1d, 0x4a, 0xb3, 0x83, 0x76, 0xb8, 0x25, 0x6d, 0xa8, 0x55, 0x10,
];

pub struct EcdhPair {
    secret: EphemeralSecret,
    pub pub_x: Vec<u8>,
    pub pub_y: Vec<u8>,
}

impl EcdhPair {
    pub fn generate() -> Self {
        let secret = EphemeralSecret::random(&mut rand::rngs::OsRng);
        let public = PublicKey::from(&secret);
        let point = EncodedPoint::from(public);
        let bytes = point.as_bytes();
        let x = to_java_bigint_bytes(&bytes[1..33]);
        let y = to_java_bigint_bytes(&bytes[33..65]);
        Self {
            secret,
            pub_x: x,
            pub_y: y,
        }
    }

    pub fn compute_dhs(self, peer_x: &[u8], peer_y: &[u8]) -> Result<[u8; 32], String> {
        let px = from_twos_complement(peer_x);
        let py = from_twos_complement(peer_y);
        let mut uncompressed = Vec::with_capacity(65);
        uncompressed.push(0x04);
        uncompressed.extend_from_slice(&px);
        uncompressed.extend_from_slice(&py);
        let peer_pub = PublicKey::from_sec1_bytes(&uncompressed)
            .map_err(|e| format!("Invalid peer P-256 public key: {e}"))?;
        let shared = self.secret.diffie_hellman(&peer_pub);
        Ok(sha256(shared.raw_secret_bytes().as_slice()))
    }
}

pub struct SessionKeys {
    pub encrypt_key: [u8; 32],
    pub send_hmac_key: [u8; 32],
    pub decrypt_key: [u8; 32],
    pub recv_hmac_key: [u8; 32],
    pub pin: String,
}

pub fn derive_session_keys(
    dhs: &[u8; 32],
    client_init_raw: &[u8],
    server_init_raw: &[u8],
    is_server: bool,
) -> SessionKeys {
    let mut transcript = Vec::with_capacity(client_init_raw.len() + server_init_raw.len());
    transcript.extend_from_slice(client_init_raw);
    transcript.extend_from_slice(server_init_raw);

    let next_secret = hkdf_sha256(dhs, b"UKEY2 v1 next", &transcript);
    let auth_str = hkdf_sha256(dhs, b"UKEY2 v1 auth", &transcript);
    let pin = derive_pin(&auth_str);

    let client_d2d = hkdf_sha256(&next_secret, &D2D_SALT, b"client");
    let server_d2d = hkdf_sha256(&next_secret, &D2D_SALT, b"server");
    let kc_salt = sha256(b"SecureMessage");

    let client_enc = hkdf_sha256(&client_d2d, &kc_salt, b"ENC:2");
    let client_sig = hkdf_sha256(&client_d2d, &kc_salt, b"SIG:1");
    let server_enc = hkdf_sha256(&server_d2d, &kc_salt, b"ENC:2");
    let server_sig = hkdf_sha256(&server_d2d, &kc_salt, b"SIG:1");

    if is_server {
        SessionKeys {
            encrypt_key: server_enc,
            send_hmac_key: server_sig,
            decrypt_key: client_enc,
            recv_hmac_key: client_sig,
            pin,
        }
    } else {
        SessionKeys {
            encrypt_key: client_enc,
            send_hmac_key: client_sig,
            decrypt_key: server_enc,
            recv_hmac_key: server_sig,
            pin,
        }
    }
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().into()
}

pub fn sha512(data: &[u8]) -> [u8; 64] {
    let mut h = Sha512::new();
    h.update(data);
    h.finalize().into()
}

pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC key");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

pub fn hkdf_sha256(ikm: &[u8], salt: &[u8], info: &[u8]) -> [u8; 32] {
    let prk = hmac_sha256(salt, ikm);
    let mut msg = Vec::with_capacity(info.len() + 1);
    msg.extend_from_slice(info);
    msg.push(1);
    hmac_sha256(&prk, &msg)
}

pub fn aes_cbc_encrypt(key: &[u8; 32], iv: &[u8; 16], plain: &[u8]) -> Vec<u8> {
    let enc = Aes256CbcEnc::new(key.into(), iv.into());
    enc.encrypt_padded_vec_mut::<Pkcs7>(plain)
}

pub fn aes_cbc_decrypt(key: &[u8; 32], iv: &[u8], cipher: &[u8]) -> Result<Vec<u8>, String> {
    if iv.len() != 16 {
        return Err("Invalid AES-CBC IV length".to_string());
    }
    let dec = Aes256CbcDec::new(key.into(), iv.into());
    dec.decrypt_padded_vec_mut::<Pkcs7>(cipher)
        .map_err(|_| "AES-CBC decryption failed".to_string())
}

pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0_u8; N];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    buf
}

pub fn random_positive_i64() -> i64 {
    let mut b = random_bytes::<8>();
    b[0] &= 0x7f;
    let val = i64::from_be_bytes(b);
    if val == 0 { 1 } else { val }
}

pub fn to_java_bigint_bytes(buf: &[u8]) -> Vec<u8> {
    let mut idx = 0;
    while idx + 1 < buf.len() && buf[idx] == 0 {
        idx += 1;
    }
    let slice = &buf[idx..];
    if slice.first().copied().unwrap_or(0) & 0x80 != 0 {
        let mut out = Vec::with_capacity(1 + slice.len());
        out.push(0);
        out.extend_from_slice(slice);
        out
    } else {
        slice.to_vec()
    }
}

pub fn from_twos_complement(buf: &[u8]) -> [u8; 32] {
    let raw = if buf.first() == Some(&0) { &buf[1..] } else { buf };
    let mut out = [0_u8; 32];
    if raw.len() >= 32 {
        out.copy_from_slice(&raw[raw.len() - 32..]);
    } else {
        out[32 - raw.len()..].copy_from_slice(raw);
    }
    out
}

pub fn derive_pin(auth: &[u8]) -> String {
    let mut hash = 0_i32;
    let mut mult = 1_i32;
    for &b in auth {
        hash = (hash + (b as i8 as i32) * mult) % 9973;
        mult = (mult * 31) % 9973;
    }
    format!("{:04}", hash.abs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quickshare_mdns::{build_advert_records, parse_txt_n};
    use crate::quickshare_proto::{
        decode_fields, encode_d2d_msg, encode_generic_p256_key, encode_header_and_body,
        encode_secure_message, encode_sharing_introduction_file, encode_ukey2_client_finish,
        encode_ukey2_client_init, encode_ukey2_server_init, get_bytes, get_str, get_varint,
    };

    #[test]
    fn ukey2_handshake_and_framing_roundtrip() {
        let client_ecdh = EcdhPair::generate();
        let server_ecdh = EcdhPair::generate();
        let cx = client_ecdh.pub_x.clone();
        let cy = client_ecdh.pub_y.clone();
        let sx = server_ecdh.pub_x.clone();
        let sy = server_ecdh.pub_y.clone();

        let cf = encode_ukey2_client_finish(&encode_generic_p256_key(&cx, &cy));
        let commit = sha512(&cf);
        let ci = encode_ukey2_client_init(&random_bytes::<32>(), &commit);
        let si = encode_ukey2_server_init(&random_bytes::<32>(), &encode_generic_p256_key(&sx, &sy));

        let cdhs = client_ecdh.compute_dhs(&sx, &sy).unwrap();
        let sdhs = server_ecdh.compute_dhs(&cx, &cy).unwrap();
        assert_eq!(cdhs, sdhs);

        let ck = derive_session_keys(&cdhs, &ci, &si, false);
        let sk = derive_session_keys(&sdhs, &ci, &si, true);
        assert_eq!(ck.pin, sk.pin);
        assert_eq!(ck.pin.len(), 4);
        assert_eq!(ck.encrypt_key, sk.decrypt_key);
        assert_eq!(ck.send_hmac_key, sk.recv_hmac_key);
        assert_eq!(sk.encrypt_key, ck.decrypt_key);
        assert_eq!(sk.send_hmac_key, ck.recv_hmac_key);

        let intro = encode_sharing_introduction_file("photo.jpg", 1, 12345, 4096, "image/jpeg", 67890);
        let d2d = encode_d2d_msg(&intro, 1);
        let iv = random_bytes::<16>();
        let ct = aes_cbc_encrypt(&ck.encrypt_key, &iv, &d2d);
        let hab = encode_header_and_body(&iv, &ct);
        let sig = hmac_sha256(&ck.send_hmac_key, &hab);
        let sec = encode_secure_message(&hab, &sig);

        let sf = decode_fields(&sec).unwrap();
        let rhab = get_bytes(&sf, 1).unwrap();
        let rsig = get_bytes(&sf, 2).unwrap();
        assert!(ct_eq(rsig, &hmac_sha256(&sk.recv_hmac_key, rhab)));
        let hf = decode_fields(rhab).unwrap();
        let hdr = decode_fields(get_bytes(&hf, 1).unwrap()).unwrap();
        let body = get_bytes(&hf, 2).unwrap();
        let plain = aes_cbc_decrypt(&sk.decrypt_key, get_bytes(&hdr, 5).unwrap(), body).unwrap();
        let df = decode_fields(&plain).unwrap();
        assert_eq!(get_varint(&df, 2), Some(1));

        let sh = decode_fields(get_bytes(&df, 1).unwrap()).unwrap();
        let sv1 = decode_fields(get_bytes(&sh, 2).unwrap()).unwrap();
        let intro_f = decode_fields(get_bytes(&sv1, 2).unwrap()).unwrap();
        let fm = decode_fields(get_bytes(&intro_f, 1).unwrap()).unwrap();
        assert_eq!(get_str(&fm, 1).as_deref(), Some("photo.jpg"));
        assert_eq!(get_varint(&fm, 3), Some(12345));
        assert_eq!(get_varint(&fm, 4), Some(4096));
    }

    #[test]
    fn mdns_txt_roundtrip() {
        let (_ep, inst, txt_n) = build_advert_records("My Laptop", 3);
        assert!(!inst.is_empty());
        let (dtype, name) = parse_txt_n(&txt_n);
        assert_eq!(dtype, 3);
        assert_eq!(name, "My Laptop");
    }
}
