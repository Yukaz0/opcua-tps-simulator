use crate::codec::{Decoder, Encoder};
use crate::error::{Error, Result};

pub const OPN: [u8; 3] = *b"OPN";
pub const MSG: [u8; 3] = *b"MSG";
pub const CLO: [u8; 3] = *b"CLO";

pub const CHUNK_FINAL: u8 = b'F';
pub const CHUNK_CONTINUE: u8 = b'C';
pub const CHUNK_ABORT: u8 = b'A';

pub const CHUNK_HEADER_SIZE: usize = 12;
pub const SEQUENCE_HEADER_SIZE: usize = 8;

pub const SECURITY_POLICY_NONE: &str = "http://opcfoundation.org/UA/SecurityPolicy#None";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsymmetricHeader {
    pub policy_uri: String,
    pub sender_certificate: Option<Vec<u8>>,
    pub receiver_thumbprint: Option<Vec<u8>>,
}

impl AsymmetricHeader {
    #[must_use]
    pub fn none() -> Self {
        Self {
            policy_uri: SECURITY_POLICY_NONE.to_owned(),
            sender_certificate: None,
            receiver_thumbprint: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkHeader {
    pub kind: [u8; 3],
    pub chunk: u8,
    pub size: u32,
    pub channel_id: u32,
}

#[must_use]
pub fn encode_header(
    kind: [u8; 3],
    chunk: u8,
    channel_id: u32,
    size: u32,
) -> [u8; CHUNK_HEADER_SIZE] {
    let mut out = [0u8; CHUNK_HEADER_SIZE];
    out[..3].copy_from_slice(&kind);
    out[3] = chunk;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    out[8..12].copy_from_slice(&channel_id.to_le_bytes());
    out
}

pub fn decode_header(raw: &[u8]) -> Result<ChunkHeader> {
    let kind = crate::uacp::kind(raw)?;
    let head = raw
        .first_chunk::<CHUNK_HEADER_SIZE>()
        .ok_or(Error::Truncated)?;
    let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
    if size as usize != raw.len() {
        return Err(Error::FrameSize(size));
    }
    Ok(ChunkHeader {
        kind,
        chunk: head[3],
        size,
        channel_id: u32::from_le_bytes([head[8], head[9], head[10], head[11]]),
    })
}

pub fn encode_asymmetric(h: &AsymmetricHeader) -> Result<Vec<u8>> {
    let mut w = Encoder::new();
    w.write(h.policy_uri.as_str());
    w.write_byte_string(h.sender_certificate.as_deref());
    w.write_byte_string(h.receiver_thumbprint.as_deref());
    w.finish()
}

pub fn decode_asymmetric(payload: &[u8]) -> Result<(AsymmetricHeader, usize)> {
    let mut r = Decoder::new(payload);
    let policy_uri: String = r.read()?;
    let sender_certificate = r.read_byte_string()?;
    let receiver_thumbprint = r.read_byte_string()?;
    Ok((
        AsymmetricHeader {
            policy_uri,
            sender_certificate,
            receiver_thumbprint,
        },
        r.position(),
    ))
}

#[must_use]
pub fn next_sequence(seq: u32) -> u32 {
    seq.checked_add(1).unwrap_or(1)
}

pub fn parse_sequence(payload: &[u8]) -> Result<(u32, u32, &[u8])> {
    let mut r = Decoder::new(payload);
    let seq: u32 = r.read()?;
    let req: u32 = r.read()?;
    let body = payload.get(r.position()..).unwrap_or_default();
    Ok((seq, req, body))
}

pub fn parse_token(payload: &[u8]) -> Result<(u32, &[u8])> {
    let mut r = Decoder::new(payload);
    let token: u32 = r.read()?;
    let rest = payload.get(r.position()..).unwrap_or_default();
    Ok((token, rest))
}

pub fn frame_chunk(
    kind: [u8; 3],
    chunk: u8,
    channel_id: u32,
    security: &[u8],
    seq: u32,
    req: u32,
    body: &[u8],
) -> Result<Vec<u8>> {
    let size = CHUNK_HEADER_SIZE + security.len() + SEQUENCE_HEADER_SIZE + body.len();
    let size32 = u32::try_from(size).map_err(|_| Error::FrameTooLarge {
        size,
        limit: u32::MAX as usize,
    })?;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&encode_header(kind, chunk, channel_id, size32));
    out.extend_from_slice(security);
    out.extend_from_slice(&seq.to_le_bytes());
    out.extend_from_slice(&req.to_le_bytes());
    out.extend_from_slice(body);
    Ok(out)
}

pub fn split_message(
    kind: [u8; 3],
    channel_id: u32,
    security: &[u8],
    first_seq: u32,
    req: u32,
    body: &[u8],
    max_chunk: usize,
) -> Result<(Vec<Vec<u8>>, u32)> {
    let overhead = CHUNK_HEADER_SIZE + security.len() + SEQUENCE_HEADER_SIZE;
    let per_chunk =
        max_chunk
            .checked_sub(overhead)
            .filter(|n| *n > 0)
            .ok_or(Error::FrameTooLarge {
                size: overhead,
                limit: max_chunk,
            })?;
    split_sealed(first_seq, body, per_chunk, |chunk, seq, piece| {
        frame_chunk(kind, chunk, channel_id, security, seq, req, piece)
    })
}

pub fn split_sealed(
    first_seq: u32,
    body: &[u8],
    per_chunk: usize,
    mut seal: impl FnMut(u8, u32, &[u8]) -> Result<Vec<u8>>,
) -> Result<(Vec<Vec<u8>>, u32)> {
    let pieces: Vec<&[u8]> = if body.is_empty() {
        vec![body]
    } else {
        body.chunks(per_chunk).collect()
    };
    let last = pieces.len().saturating_sub(1);
    let mut seq = first_seq;
    let mut out = Vec::with_capacity(pieces.len());
    for (i, piece) in pieces.iter().enumerate() {
        let chunk = if i == last {
            CHUNK_FINAL
        } else {
            CHUNK_CONTINUE
        };
        out.push(seal(chunk, seq, piece)?);
        seq = next_sequence(seq);
    }
    Ok((out, seq))
}
