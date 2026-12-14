use crate::codec::{Decode, Decoder, Encode, Encoder};
use crate::error::{Error, Result};
use tokio::io::{AsyncRead, AsyncReadExt};

pub const HEADER_SIZE: usize = 8;
pub const MIN_BUFFER_SIZE: u32 = 8192;
pub const MAX_HANDSHAKE_FRAME: usize = 65_535;

pub const HELLO: [u8; 3] = *b"HEL";
pub const ACKNOWLEDGE: [u8; 3] = *b"ACK";
pub const ERROR: [u8; 3] = *b"ERR";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    pub receive_buffer_size: u32,
    pub send_buffer_size: u32,
    pub max_message_size: u32,
    pub max_chunk_count: u32,
    pub endpoint_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Acknowledge {
    pub receive_buffer_size: u32,
    pub send_buffer_size: u32,
    pub max_message_size: u32,
    pub max_chunk_count: u32,
}

pub fn kind(raw: &[u8]) -> Result<[u8; 3]> {
    raw.first_chunk::<3>().copied().ok_or(Error::Truncated)
}

pub fn frame(kind: [u8; 3], body: &[u8]) -> Result<Vec<u8>> {
    let size = HEADER_SIZE + body.len();
    let size32 = u32::try_from(size).map_err(|_| Error::FrameTooLarge {
        size,
        limit: u32::MAX as usize,
    })?;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&kind);
    out.push(b'F');
    out.extend_from_slice(&size32.to_le_bytes());
    out.extend_from_slice(body);
    Ok(out)
}

pub fn decode_hello(body: &[u8]) -> Result<Hello> {
    let mut r = Decoder::new(body);
    let version: u32 = r.read()?;
    if version != 0 {
        return Err(Error::ProtocolVersion(version));
    }
    let h = Hello {
        receive_buffer_size: r.read()?,
        send_buffer_size: r.read()?,
        max_message_size: r.read()?,
        max_chunk_count: r.read()?,
        endpoint_url: r.read()?,
    };
    r.finish()?;
    Ok(h)
}

pub fn encode_acknowledge(a: &Acknowledge) -> Result<Vec<u8>> {
    let mut w = Encoder::new();
    w.write(&0u32);
    w.write(&a.receive_buffer_size);
    w.write(&a.send_buffer_size);
    w.write(&a.max_message_size);
    w.write(&a.max_chunk_count);
    frame(ACKNOWLEDGE, &w.finish()?)
}

pub fn encode_hello(h: &Hello) -> Result<Vec<u8>> {
    let mut w = Encoder::new();
    w.write(&0u32);
    w.write(&h.receive_buffer_size);
    w.write(&h.send_buffer_size);
    w.write(&h.max_message_size);
    w.write(&h.max_chunk_count);
    w.write(h.endpoint_url.as_str());
    frame(HELLO, &w.finish()?)
}

pub fn decode_acknowledge(body: &[u8]) -> Result<Acknowledge> {
    let mut r = Decoder::new(body);
    let version: u32 = r.read()?;
    if version != 0 {
        return Err(Error::ProtocolVersion(version));
    }
    let a = Acknowledge {
        receive_buffer_size: r.read()?,
        send_buffer_size: r.read()?,
        max_message_size: r.read()?,
        max_chunk_count: r.read()?,
    };
    r.finish()?;
    Ok(a)
}

pub fn encode_error(code: u32, reason: &str) -> Result<Vec<u8>> {
    let mut w = Encoder::new();
    w.write(&code);
    w.write(reason);
    frame(ERROR, &w.finish()?)
}

pub async fn read_frame<S: AsyncRead + Unpin>(stream: &mut S, limit: usize) -> Result<Vec<u8>> {
    let mut head = [0u8; HEADER_SIZE];
    stream.read_exact(&mut head).await?;
    let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    if size < HEADER_SIZE {
        return Err(Error::FrameSize(size as u32));
    }
    if size > limit {
        return Err(Error::FrameTooLarge { size, limit });
    }
    let mut raw = vec![0u8; size];
    raw[..HEADER_SIZE].copy_from_slice(&head);
    stream.read_exact(&mut raw[HEADER_SIZE..]).await?;
    Ok(raw)
}

pub fn decode_body<T: Decode>(bytes: &[u8]) -> Result<T> {
    let mut r = Decoder::new(bytes);
    let v = r.read()?;
    r.finish()?;
    Ok(v)
}

pub fn encode_body<T: Encode>(v: &T) -> Result<Vec<u8>> {
    let mut w = Encoder::new();
    w.write(v);
    w.finish()
}
