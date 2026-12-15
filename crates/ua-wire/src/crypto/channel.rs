use aes::Aes256;
use cbc::cipher::block_padding::NoPadding;
use cbc::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use hmac::{Hmac, Mac};
use rsa::traits::PublicKeyParts;
use rsa::{Oaep, RsaPublicKey};
use sha1::Sha1;
use sha2::Sha256;

use super::keys::{padding, padding_len, Keys};
use super::{
    sign_rsa_sha256, verify_rsa_sha256, Identity, Mode, AES_BLOCK, OAEP_OVERHEAD, SIG_LEN,
    SIZE_FIELD,
};
use crate::error::{Error, Result};
use crate::uasc::{self, CHUNK_HEADER_SIZE, SEQUENCE_HEADER_SIZE};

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
