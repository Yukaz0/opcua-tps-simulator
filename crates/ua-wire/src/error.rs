use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("buffer too short")]
    BufferTooShort,
    #[error("trailing bytes: {0}")]
    TrailingBytes(usize),
    #[error("invalid length: {0}")]
    InvalidLength(i32),
    #[error("length too large: {0}")]
    TooLong(usize),
    #[error("invalid utf-8 string")]
    InvalidUtf8,
    #[error("nesting depth exceeded {0}")]
    TooDeep(u8),
    #[error("invalid node id encoding: 0x{0:02x}")]
    InvalidNodeIdEncoding(u8),
    #[error("invalid extension encoding: {0}")]
    InvalidExtensionEncoding(u8),
    #[error("unsupported variant type: {0}")]
    UnsupportedVariantType(u8),
    #[error("variant array type mismatch: {0}")]
    VariantArrayMismatch(u8),
    #[error("truncated frame")]
    Truncated,
    #[error("invalid frame size: {0}")]
    FrameSize(u32),
    #[error("frame too large: {size} > {limit}")]
    FrameTooLarge { size: usize, limit: usize },
    #[error("buffer too small ({what}: {size})")]
    BufferTooSmall { what: &'static str, size: u32 },
    #[error("unsupported protocol version: {0}")]
    ProtocolVersion(u32),
    #[error("unexpected message: {0:?}")]
    UnexpectedMessage([u8; 3]),
    #[error("unsupported security policy: {0}")]
    SecurityPolicy(String),
    #[error("crypto error: {0}")]
    Crypto(&'static str),
    #[error("server error 0x{code:08x}: {reason}")]
    Server { code: u32, reason: String },
}
