use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::codec::{Decode, Decoder, Encode, Encoder};
use crate::error::{Error, Result};
use crate::node_id::NodeId;
use crate::variant::Variant;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct StatusCode(pub u32);

impl StatusCode {
    pub const GOOD: Self = Self(0);
    pub const GOOD_LOCAL_OVERRIDE: Self = Self(0x0096_0000);
    pub const UNCERTAIN: Self = Self(0x4000_0000);
    pub const UNCERTAIN_LAST_USABLE_VALUE: Self = Self(0x4090_0000);
    pub const BAD: Self = Self(0x8000_0000);
    pub const BAD_UNEXPECTED_ERROR: Self = Self(0x8001_0000);
    pub const BAD_INTERNAL_ERROR: Self = Self(0x8002_0000);
    pub const BAD_SERVICE_UNSUPPORTED: Self = Self(0x800B_0000);
    pub const BAD_SECURITY_CHECKS_FAILED: Self = Self(0x8013_0000);
    pub const BAD_USER_ACCESS_DENIED: Self = Self(0x801F_0000);
    pub const BAD_IDENTITY_TOKEN_INVALID: Self = Self(0x8020_0000);
    pub const BAD_IDENTITY_TOKEN_REJECTED: Self = Self(0x8021_0000);
    pub const BAD_SECURE_CHANNEL_ID_INVALID: Self = Self(0x8022_0000);
    pub const BAD_NONCE_INVALID: Self = Self(0x8024_0000);
    pub const BAD_SESSION_ID_INVALID: Self = Self(0x8025_0000);
    pub const BAD_SESSION_CLOSED: Self = Self(0x8026_0000);
    pub const BAD_SUBSCRIPTION_ID_INVALID: Self = Self(0x8028_0000);
    pub const BAD_NODE_ID_UNKNOWN: Self = Self(0x8034_0000);
    pub const BAD_ATTRIBUTE_ID_INVALID: Self = Self(0x8035_0000);
    pub const BAD_NOT_WRITABLE: Self = Self(0x803B_0000);
    pub const BAD_OUT_OF_RANGE: Self = Self(0x803C_0000);
    pub const BAD_MONITORED_ITEM_ID_INVALID: Self = Self(0x8042_0000);
    pub const BAD_APPLICATION_SIGNATURE_INVALID: Self = Self(0x8058_0000);
    pub const BAD_TYPE_MISMATCH: Self = Self(0x8074_0000);
    pub const BAD_OUT_OF_SERVICE: Self = Self(0x808D_0000);
    pub const BAD_SENSOR_FAILURE: Self = Self(0x80B0_0000);
    pub const BAD_NO_COMMUNICATION: Self = Self(0x8031_0000);

    #[must_use]
    pub const fn is_good(self) -> bool {
        self.0 & 0xC000_0000 == 0
    }

    #[must_use]
    pub const fn is_bad(self) -> bool {
        self.0 & 0x8000_0000 != 0
    }
}

impl fmt::Display for StatusCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "0x{:08X}", self.0)
    }
}

impl std::error::Error for StatusCode {}

impl Encode for StatusCode {
    fn encode(&self, w: &mut Encoder) {
        w.write(&self.0);
    }
}

impl Decode for StatusCode {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        r.read().map(Self)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateTime(pub i64);

const TICKS_PER_SECOND: i64 = 10_000_000;
const UNIX_EPOCH_TICKS: i64 = 11_644_473_600 * TICKS_PER_SECOND;

impl DateTime {
    #[must_use]
    pub fn from_unix(secs: i64, nanos: u32) -> Self {
        Self(
            secs.saturating_mul(TICKS_PER_SECOND)
                .saturating_add(i64::from(nanos / 100))
                .saturating_add(UNIX_EPOCH_TICKS),
        )
    }

    #[must_use]
    pub fn now() -> Self {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(d) => Self::from_unix(
                i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
                d.subsec_nanos(),
            ),
            Err(_) => Self(UNIX_EPOCH_TICKS),
        }
    }

    #[must_use]
    pub fn unix_millis(self) -> i64 {
        self.0.saturating_sub(UNIX_EPOCH_TICKS).div_euclid(10_000)
    }
}

impl Encode for DateTime {
    fn encode(&self, w: &mut Encoder) {
        w.write(&self.0);
    }
}

impl Decode for DateTime {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        r.read().map(Self)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct QualifiedName {
    pub namespace: u16,
    pub name: String,
}

impl Encode for QualifiedName {
    fn encode(&self, w: &mut Encoder) {
        w.write(&self.namespace);
        w.write(&self.name);
    }
}

impl Decode for QualifiedName {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        Ok(Self {
            namespace: r.read()?,
            name: r.read()?,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct LocalizedText {
    pub locale: String,
    pub text: String,
}

impl LocalizedText {
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            locale: String::new(),
            text: text.into(),
        }
    }
}

impl Encode for LocalizedText {
    fn encode(&self, w: &mut Encoder) {
        let mask = u8::from(!self.locale.is_empty()) | u8::from(!self.text.is_empty()) << 1;
        w.write(&mask);
        if !self.locale.is_empty() {
            w.write(&self.locale);
        }
        if !self.text.is_empty() {
            w.write(&self.text);
        }
    }
}

impl Decode for LocalizedText {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        let mask: u8 = r.read()?;
        let mut lt = Self::default();
        if mask & 0x01 != 0 {
            lt.locale = r.read()?;
        }
        if mask & 0x02 != 0 {
            lt.text = r.read()?;
        }
        Ok(lt)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DataValue {
    pub value: Option<Variant>,
    pub status: Option<StatusCode>,
    pub source_timestamp: Option<DateTime>,
    pub server_timestamp: Option<DateTime>,
}

impl DataValue {
    #[must_use]
    pub fn new(value: Variant) -> Self {
        Self {
            value: Some(value),
            ..Self::default()
        }
    }
}

impl Encode for DataValue {
    fn encode(&self, w: &mut Encoder) {
        let mask = u8::from(self.value.is_some())
            | u8::from(self.status.is_some()) << 1
            | u8::from(self.source_timestamp.is_some()) << 2
            | u8::from(self.server_timestamp.is_some()) << 3;
        w.write(&mask);
        if let Some(v) = &self.value {
            w.write(v);
        }
        if let Some(s) = &self.status {
            w.write(s);
        }
        if let Some(t) = &self.source_timestamp {
            w.write(t);
        }
        if let Some(t) = &self.server_timestamp {
            w.write(t);
        }
    }
}

impl Decode for DataValue {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        let mask: u8 = r.read()?;
        let mut dv = Self::default();
        if mask & 0x01 != 0 {
            dv.value = Some(r.read()?);
        }
        if mask & 0x02 != 0 {
            dv.status = Some(r.read()?);
        }
        if mask & 0x04 != 0 {
            dv.source_timestamp = Some(r.read()?);
        }
        if mask & 0x10 != 0 {
            r.read::<u16>()?;
        }
        if mask & 0x08 != 0 {
            dv.server_timestamp = Some(r.read()?);
        }
        if mask & 0x20 != 0 {
            r.read::<u16>()?;
        }
        Ok(dv)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ExtensionObject {
    pub type_id: NodeId,
    pub body: ExtensionBody,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum ExtensionBody {
    #[default]
    None,
    Binary(Vec<u8>),
    Xml(Vec<u8>),
}

impl ExtensionObject {
    #[must_use]
    pub fn binary(type_id: NodeId, body: Vec<u8>) -> Self {
        Self {
            type_id,
            body: ExtensionBody::Binary(body),
        }
    }
}

impl Encode for ExtensionObject {
    fn encode(&self, w: &mut Encoder) {
        w.write(&self.type_id);
        match &self.body {
            ExtensionBody::None => w.write(&0u8),
            ExtensionBody::Binary(b) => {
                w.write(&1u8);
                w.write_byte_string((!b.is_empty()).then_some(b.as_slice()));
            }
            ExtensionBody::Xml(b) => {
                w.write(&2u8);
                w.write_byte_string(Some(b));
            }
        }
    }
}

impl Decode for ExtensionObject {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        let type_id = r.read()?;
        let encoding: u8 = r.read()?;
        let body = match encoding {
            0 => ExtensionBody::None,
            1 => ExtensionBody::Binary(r.read_byte_string()?.unwrap_or_default()),
            2 => ExtensionBody::Xml(r.read_byte_string()?.unwrap_or_default()),
            other => return Err(Error::InvalidExtensionEncoding(other)),
        };
        Ok(Self { type_id, body })
    }
}

pub(crate) fn skip_diagnostic_info(r: &mut Decoder<'_>) -> Result<()> {
    r.nested(|r| {
        let mask: u8 = r.read()?;
        for bit in [0x01, 0x02, 0x04, 0x08] {
            if mask & bit != 0 {
                r.read::<i32>()?;
            }
        }
        if mask & 0x10 != 0 {
            r.read::<String>()?;
        }
        if mask & 0x20 != 0 {
            skip_diagnostic_info(r)?;
        }
        Ok(())
    })
}
