mod channel;
mod keys;

pub use channel::{asym_open, asym_seal, split_protected, Protect, Sym};
pub use keys::{derive_keys, Keys};
pub use rsa::RsaPublicKey;

use pkcs8::DecodePrivateKey;
use rand::RngCore;
use rsa::signature::{RandomizedSigner, SignatureEncoding, Verifier};
use rsa::{pkcs1v15, Oaep, RsaPrivateKey};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use x509_cert::der::Decode;
use x509_cert::Certificate;

use crate::error::{Error, Result};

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
