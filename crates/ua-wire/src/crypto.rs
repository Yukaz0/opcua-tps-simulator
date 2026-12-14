use aes::Aes256;
use cbc::cipher::block_padding::NoPadding;
use cbc::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use hmac::{Hmac, Mac};
use pkcs8::DecodePrivateKey;
use rand::RngCore;
use rsa::signature::{RandomizedSigner, SignatureEncoding, Verifier};
use rsa::traits::PublicKeyParts;
pub use rsa::RsaPublicKey;
use rsa::{pkcs1v15, Oaep, RsaPrivateKey};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use x509_cert::der::Decode;
use x509_cert::Certificate;

use crate::error::{Error, Result};
use crate::uasc::{self, CHUNK_HEADER_SIZE, SEQUENCE_HEADER_SIZE};

pub const POLICY_BASIC256SHA256: &str = "http://opcfoundation.org/UA/SecurityPolicy#Basic256Sha256";
pub const SIGNATURE_ALGORITHM: &str = "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256";
pub const ENCRYPTION_ALGORITHM_RSA_OAEP: &str = "http://www.w3.org/2001/04/xmlenc#rsa-oaep";
pub const ENCRYPTION_ALGORITHM_RSA_OAEP_SHA256: &str =
    "http://opcfoundation.org/UA/security/rsa-oaep-sha2-256";
pub const NONCE_LEN: usize = 32;

const SIZE_FIELD: std::ops::Range<usize> = 4..8;
const OAEP_OVERHEAD: usize = 42;
const SIG_LEN: usize = 32;
const AES_BLOCK: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Sign,
    SignAndEncrypt,
}

impl Mode {
    #[must_use]
    pub fn wire(self) -> i32 {
        match self {
            Self::Sign => 2,
            Self::SignAndEncrypt => 3,
        }
    }

    #[must_use]
    pub fn from_wire(v: i32) -> Option<Self> {
        match v {
            2 => Some(Self::Sign),
            3 => Some(Self::SignAndEncrypt),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct Identity {
    pub cert_der: Vec<u8>,
    pub thumbprint: [u8; 20],
    pub key: RsaPrivateKey,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity")
            .field("cert_len", &self.cert_der.len())
            .finish_non_exhaustive()
    }
}

impl Identity {
    pub fn from_pem(cert_pem: &str, key_pem: &str) -> Result<Self> {
        let cert_der = pem_to_der(cert_pem)?;
        let key =
            RsaPrivateKey::from_pkcs8_pem(key_pem).map_err(|_| Error::Crypto("private key"))?;
        Ok(Self {
            thumbprint: thumbprint(&cert_der),
            cert_der,
            key,
        })
    }
}

fn pem_to_der(pem: &str) -> Result<Vec<u8>> {
    let mut b64 = String::new();
    let mut inside = false;
    for line in pem.lines().map(str::trim) {
        if line.starts_with("-----BEGIN CERTIFICATE-----") {
            inside = true;
        } else if line.starts_with("-----END CERTIFICATE-----") {
            break;
        } else if inside {
            b64.push_str(line);
        }
    }
    if b64.is_empty() {
        return Err(Error::Crypto("empty certificate pem"));
    }
    base64_decode(&b64)
}

fn base64_decode(s: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for &b in s.as_bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return Err(Error::Crypto("invalid base64")),
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Ok(out)
}

#[must_use]
pub fn thumbprint(cert_der: &[u8]) -> [u8; 20] {
    Sha1::digest(cert_der).into()
}

pub fn public_key(cert_der: &[u8]) -> Result<RsaPublicKey> {
    use pkcs8::DecodePublicKey;
    use x509_cert::der::Encode;
    let cert = Certificate::from_der(cert_der).map_err(|_| Error::Crypto("x509 parse"))?;
    let spki = &cert.tbs_certificate.subject_public_key_info;
    let spki_der = spki.to_der().map_err(|_| Error::Crypto("spki der"))?;
    RsaPublicKey::from_public_key_der(&spki_der).map_err(|_| Error::Crypto("rsa public key"))
}

#[must_use]
pub fn nonce() -> Vec<u8> {
    let mut n = vec![0u8; NONCE_LEN];
    rand::thread_rng().fill_bytes(&mut n);
    n
}

pub fn sign_rsa_sha256(own: &Identity, data: &[u8]) -> Result<Vec<u8>> {
    let key = pkcs1v15::SigningKey::<Sha256>::new(own.key.clone());
    Ok(key.sign_with_rng(&mut rand::thread_rng(), data).to_vec())
}

pub fn verify_rsa_sha256(peer: &RsaPublicKey, data: &[u8], sig: &[u8]) -> Result<()> {
    let sig = pkcs1v15::Signature::try_from(sig).map_err(|_| Error::Crypto("bad signature"))?;
    pkcs1v15::VerifyingKey::<Sha256>::new(peer.clone())
        .verify(data, &sig)
        .map_err(|_| Error::Crypto("bad signature"))
}

pub fn decrypt_password(
    own: &Identity,
    encrypted: &[u8],
    algo: &str,
    server_nonce: Option<&[u8]>,
) -> Result<String> {
    let mut rng = rand::thread_rng();
    let plain = match algo {
        ENCRYPTION_ALGORITHM_RSA_OAEP => own
            .key
            .decrypt_blinded(&mut rng, Oaep::new::<Sha1>(), encrypted)
            .map_err(|_| Error::Crypto("password decrypt"))?,
        ENCRYPTION_ALGORITHM_RSA_OAEP_SHA256 => own
            .key
            .decrypt_blinded(&mut rng, Oaep::new::<Sha256>(), encrypted)
            .map_err(|_| Error::Crypto("password decrypt"))?,
        _ => return Err(Error::Crypto("unsupported password encryption")),
    };
    if plain.len() < 4 {
        return Err(Error::Crypto("short password payload"));
    }
    let total_len = u32::from_le_bytes([plain[0], plain[1], plain[2], plain[3]]) as usize;
    let body = plain.get(4..).unwrap_or_default();
    if total_len > body.len() {
        return Err(Error::Crypto("invalid password length"));
    }
    let slice = &body[..total_len];
    let pw_bytes = match server_nonce {
        Some(n) if !n.is_empty() => {
            if !slice.ends_with(n) {
                return Err(Error::Crypto("password nonce mismatch"));
            }
            &slice[..slice.len() - n.len()]
        }
        _ => slice,
    };
    String::from_utf8(pw_bytes.to_vec()).map_err(|_| Error::Crypto("password utf8"))
}

#[derive(Clone)]
pub struct Keys {
    pub signing: Vec<u8>,
    pub encrypting: Vec<u8>,
    pub iv: [u8; 16],
}

fn p_sha256(secret: &[u8], seed: &[u8], len: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(len + 32);
    let mut a = seed.to_vec();
    while out.len() < len {
        let mut m = Hmac::<Sha256>::new_from_slice(secret).map_err(|_| Error::Crypto("hmac"))?;
        m.update(&a);
        a = m.finalize().into_bytes().to_vec();
        let mut m = Hmac::<Sha256>::new_from_slice(secret).map_err(|_| Error::Crypto("hmac"))?;
        m.update(&a);
        m.update(seed);
        out.extend_from_slice(&m.finalize().into_bytes());
    }
    out.truncate(len);
    Ok(out)
}

pub fn derive_keys(secret: &[u8], seed: &[u8]) -> Result<Keys> {
    let raw = p_sha256(secret, seed, 32 + 32 + 16)?;
    let (signing, rest) = raw.split_at(32);
    let (encrypting, iv) = rest.split_at(32);
    Ok(Keys {
        signing: signing.to_vec(),
        encrypting: encrypting.to_vec(),
        iv: <[u8; 16]>::try_from(iv).map_err(|_| Error::Crypto("iv"))?,
    })
}

fn padding(len_without: usize, block: usize, extra: bool) -> Vec<u8> {
    let min = len_without + 1 + usize::from(extra);
    let size = (block - min % block) % block;
    let low = (size & 0xff) as u8;
    let mut out = vec![low; size + 1];
    if extra {
        out.push((size >> 8) as u8);
    }
    out
}

fn padding_len(plain: &[u8], extra: bool) -> Result<usize> {
    let (&last, rest) = plain.split_last().ok_or(Error::Crypto("empty chunk"))?;
    let size = if extra {
        let low = *rest.last().ok_or(Error::Crypto("short chunk"))?;
        usize::from(last) * 256 + usize::from(low)
    } else {
        usize::from(last)
    };
    let total = size + 1 + usize::from(extra);
    if total > plain.len() {
        return Err(Error::Crypto("bad padding"));
    }
    Ok(total)
}

pub fn asym_open(
    own: &Identity,
    sender: &RsaPublicKey,
    raw: &[u8],
    clear_len: usize,
) -> Result<Vec<u8>> {
    let cipher = own.key.size();
    let (clear, body) = raw.split_at_checked(clear_len).ok_or(Error::Truncated)?;
    if body.is_empty() || body.len() % cipher != 0 {
        return Err(Error::Crypto("encrypted block alignment"));
    }
    let mut rng = rand::thread_rng();
    let mut plain = Vec::with_capacity(body.len());
    for block in body.chunks(cipher) {
        let pt = own
            .key
            .decrypt_blinded(&mut rng, Oaep::new::<Sha1>(), block)
            .map_err(|_| Error::Crypto("asym decrypt"))?;
        plain.extend_from_slice(&pt);
    }
    let cut = plain
        .len()
        .checked_sub(sender.size())
        .ok_or(Error::Truncated)?;
    let (signed, sig) = plain.split_at(cut);
    let mut msg = clear.to_vec();
    msg.extend_from_slice(signed);
    verify_rsa_sha256(sender, &msg, sig)?;
    let pad = padding_len(signed, cipher > 256)?;
    Ok(signed[..signed.len() - pad].to_vec())
}

pub fn asym_seal(
    own: &Identity,
    peer: &RsaPublicKey,
    mut clear: Vec<u8>,
    inner: &[u8],
) -> Result<Vec<u8>> {
    let (cipher, sig_len) = (peer.size(), own.key.size());
    let plain_block = cipher - OAEP_OVERHEAD;
    let mut plain = inner.to_vec();
    plain.extend(padding(inner.len() + sig_len, plain_block, cipher > 256));
    let blocks = (plain.len() + sig_len) / plain_block;
    let total =
        u32::try_from(clear.len() + blocks * cipher).map_err(|_| Error::Crypto("chunk size"))?;
    clear
        .get_mut(SIZE_FIELD)
        .ok_or(Error::Crypto("short header"))?
        .copy_from_slice(&total.to_le_bytes());
    let mut signed = clear.clone();
    signed.extend_from_slice(&plain);
    plain.extend(sign_rsa_sha256(own, &signed)?);
    let mut rng = rand::thread_rng();
    for block in plain.chunks(plain_block) {
        let ct = peer
            .encrypt(&mut rng, Oaep::new::<Sha1>(), block)
            .map_err(|_| Error::Crypto("asym encrypt"))?;
        clear.extend_from_slice(&ct);
    }
    Ok(clear)
}

#[derive(Clone)]
pub struct Sym {
    keys: Keys,
    mode: Mode,
}

impl Sym {
    #[must_use]
    pub fn new(keys: Keys, mode: Mode) -> Self {
        Self { keys, mode }
    }

    fn mac(&self) -> Result<Hmac<Sha256>> {
        Hmac::<Sha256>::new_from_slice(&self.keys.signing).map_err(|_| Error::Crypto("hmac key"))
    }

    pub fn max_body(&self, max_chunk: usize, clear_len: usize) -> Result<usize> {
        let room = max_chunk.saturating_sub(clear_len);
        let region = match self.mode {
            Mode::Sign => room,
            Mode::SignAndEncrypt => room / AES_BLOCK * AES_BLOCK,
        };
        let overhead = 8 + SIG_LEN + usize::from(self.mode == Mode::SignAndEncrypt);
        region
            .checked_sub(overhead)
            .filter(|n| *n > 0)
            .ok_or(Error::FrameTooLarge {
                size: clear_len + overhead,
                limit: max_chunk,
            })
    }

    pub fn seal(&self, mut clear: Vec<u8>, inner: &[u8]) -> Result<Vec<u8>> {
        let mut plain = inner.to_vec();
        if self.mode == Mode::SignAndEncrypt {
            plain.extend(padding(inner.len() + SIG_LEN, AES_BLOCK, false));
        }
        let total = u32::try_from(clear.len() + plain.len() + SIG_LEN)
            .map_err(|_| Error::Crypto("chunk size"))?;
        clear
            .get_mut(SIZE_FIELD)
            .ok_or(Error::Crypto("short header"))?
            .copy_from_slice(&total.to_le_bytes());
        let mut m = self.mac()?;
        m.update(&clear);
        m.update(&plain);
        plain.extend_from_slice(&m.finalize().into_bytes());
        if self.mode == Mode::SignAndEncrypt {
            let len = plain.len();
            let enc =
                cbc::Encryptor::<Aes256>::new_from_slices(&self.keys.encrypting, &self.keys.iv)
                    .map_err(|_| Error::Crypto("aes key"))?;
            enc.encrypt_padded_mut::<NoPadding>(&mut plain, len)
                .map_err(|_| Error::Crypto("aes encrypt"))?;
        }
        clear.extend_from_slice(&plain);
        Ok(clear)
    }

    pub fn open(&self, raw: &[u8], clear_len: usize) -> Result<Vec<u8>> {
        let (clear, body) = raw.split_at_checked(clear_len).ok_or(Error::Truncated)?;
        let mut plain = body.to_vec();
        if self.mode == Mode::SignAndEncrypt {
            if plain.len() % AES_BLOCK != 0 {
                return Err(Error::Crypto("aes block alignment"));
            }
            let dec =
                cbc::Decryptor::<Aes256>::new_from_slices(&self.keys.encrypting, &self.keys.iv)
                    .map_err(|_| Error::Crypto("aes key"))?;
            dec.decrypt_padded_mut::<NoPadding>(&mut plain)
                .map_err(|_| Error::Crypto("aes decrypt"))?;
        }
        let cut = plain.len().checked_sub(SIG_LEN).ok_or(Error::Truncated)?;
        let (signed, sig) = plain.split_at(cut);
        let mut m = self.mac()?;
        m.update(clear);
        m.update(signed);
        m.verify_slice(sig).map_err(|_| Error::Crypto("bad hmac"))?;
        let mut inner = signed.to_vec();
        if self.mode == Mode::SignAndEncrypt {
            let pad = padding_len(&inner, false)?;
            inner.truncate(inner.len() - pad);
        }
        Ok(inner)
    }
}

pub enum Protect<'a> {
    Asym(&'a Identity, &'a RsaPublicKey),
    Sym(&'a Sym),
}

#[allow(clippy::too_many_arguments)]
pub fn split_protected(
    protect: &Protect<'_>,
    kind: [u8; 3],
    channel_id: u32,
    security: &[u8],
    first_seq: u32,
    req: u32,
    body: &[u8],
    max_chunk: usize,
) -> Result<(Vec<Vec<u8>>, u32)> {
    let clear_len = CHUNK_HEADER_SIZE + security.len();
    let per_chunk = match protect {
        Protect::Asym(own, peer) => {
            let (cipher, extra) = (peer.size(), usize::from(peer.size() > 256));
            let plain = max_chunk.saturating_sub(clear_len) / cipher * (cipher - OAEP_OVERHEAD);
            let overhead = SEQUENCE_HEADER_SIZE + own.key.size() + 1 + extra;
            plain
                .checked_sub(overhead)
                .filter(|n| *n > 0)
                .ok_or(Error::FrameTooLarge {
                    size: clear_len + cipher,
                    limit: max_chunk,
                })?
        }
        Protect::Sym(sym) => sym.max_body(max_chunk, clear_len)?,
    };
    uasc::split_sealed(first_seq, body, per_chunk, |chunk, seq, piece| {
        let mut clear = uasc::encode_header(kind, chunk, channel_id, 0).to_vec();
        clear.extend_from_slice(security);
        let mut inner = Vec::with_capacity(SEQUENCE_HEADER_SIZE + piece.len());
        inner.extend_from_slice(&seq.to_le_bytes());
        inner.extend_from_slice(&req.to_le_bytes());
        inner.extend_from_slice(piece);
        match protect {
            Protect::Asym(own, peer) => asym_seal(own, peer, clear, &inner),
            Protect::Sym(sym) => sym.seal(clear, &inner),
        }
    })
}
