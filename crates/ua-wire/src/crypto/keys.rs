use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::error::{Error, Result};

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

pub(super) fn padding(len_without: usize, block: usize, extra: bool) -> Vec<u8> {
    let min = len_without + 1 + usize::from(extra);
    let size = (block - min % block) % block;
    let low = (size & 0xff) as u8;
    let mut out = vec![low; size + 1];
    if extra {
        out.push((size >> 8) as u8);
    }
    out
}

pub(super) fn padding_len(plain: &[u8], extra: bool) -> Result<usize> {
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
