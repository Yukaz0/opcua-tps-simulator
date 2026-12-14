use crate::codec::{Decode, Decoder, Encode, Encoder};
use crate::error::{Error, Result};
use crate::node_id::{ExpandedNodeId, NodeId};
use crate::types::{
    skip_diagnostic_info, DataValue, DateTime, ExtensionObject, LocalizedText, QualifiedName,
    StatusCode,
};

pub mod type_id {
    pub const BOOLEAN: u8 = 1;
    pub const SBYTE: u8 = 2;
    pub const BYTE: u8 = 3;
    pub const INT16: u8 = 4;
    pub const UINT16: u8 = 5;
    pub const INT32: u8 = 6;
    pub const UINT32: u8 = 7;
    pub const INT64: u8 = 8;
    pub const UINT64: u8 = 9;
    pub const FLOAT: u8 = 10;
    pub const DOUBLE: u8 = 11;
    pub const STRING: u8 = 12;
    pub const DATE_TIME: u8 = 13;
    pub const GUID: u8 = 14;
    pub const BYTE_STRING: u8 = 15;
    pub const XML_ELEMENT: u8 = 16;
    pub const NODE_ID: u8 = 17;
    pub const EXPANDED_NODE_ID: u8 = 18;
    pub const STATUS_CODE: u8 = 19;
    pub const QUALIFIED_NAME: u8 = 20;
    pub const LOCALIZED_TEXT: u8 = 21;
    pub const EXTENSION_OBJECT: u8 = 22;
    pub const DATA_VALUE: u8 = 23;
    pub const VARIANT: u8 = 24;
    pub const DIAGNOSTIC_INFO: u8 = 25;
}

const TYPE_MASK: u8 = 0x3F;
const DIMENSIONS_BIT: u8 = 0x40;
const ARRAY_BIT: u8 = 0x80;

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Variant {
    #[default]
    Empty,
    Boolean(bool),
    SByte(i8),
    Byte(u8),
    Int16(i16),
    UInt16(u16),
    Int32(i32),
    UInt32(u32),
    Int64(i64),
    UInt64(u64),
    Float(f32),
    Double(f64),
    String(String),
    DateTime(DateTime),
    Guid([u8; 16]),
    ByteString(Vec<u8>),
    XmlElement(Vec<u8>),
    NodeId(Box<NodeId>),
    ExpandedNodeId(Box<ExpandedNodeId>),
    StatusCode(StatusCode),
    QualifiedName(Box<QualifiedName>),
    LocalizedText(Box<LocalizedText>),
    ExtensionObject(Box<ExtensionObject>),
    DataValue(Box<DataValue>),
    Variant(Box<Variant>),
    DiagnosticInfo,
    Array {
        type_id: u8,
        values: Vec<Variant>,
    },
}

impl Variant {
    #[must_use]
    pub fn type_id(&self) -> u8 {
        use type_id as t;
        match self {
            Self::Empty => 0,
            Self::Boolean(_) => t::BOOLEAN,
            Self::SByte(_) => t::SBYTE,
            Self::Byte(_) => t::BYTE,
            Self::Int16(_) => t::INT16,
            Self::UInt16(_) => t::UINT16,
            Self::Int32(_) => t::INT32,
            Self::UInt32(_) => t::UINT32,
            Self::Int64(_) => t::INT64,
            Self::UInt64(_) => t::UINT64,
            Self::Float(_) => t::FLOAT,
            Self::Double(_) => t::DOUBLE,
            Self::String(_) => t::STRING,
            Self::DateTime(_) => t::DATE_TIME,
            Self::Guid(_) => t::GUID,
            Self::ByteString(_) => t::BYTE_STRING,
            Self::XmlElement(_) => t::XML_ELEMENT,
            Self::NodeId(_) => t::NODE_ID,
            Self::ExpandedNodeId(_) => t::EXPANDED_NODE_ID,
            Self::StatusCode(_) => t::STATUS_CODE,
            Self::QualifiedName(_) => t::QUALIFIED_NAME,
            Self::LocalizedText(_) => t::LOCALIZED_TEXT,
            Self::ExtensionObject(_) => t::EXTENSION_OBJECT,
            Self::DataValue(_) => t::DATA_VALUE,
            Self::Variant(_) => t::VARIANT,
            Self::DiagnosticInfo => t::DIAGNOSTIC_INFO,
            Self::Array { type_id, .. } => *type_id,
        }
    }

    fn encode_body(&self, w: &mut Encoder) {
        match self {
            Self::Empty | Self::Array { .. } => {}
            Self::Boolean(v) => w.write(v),
            Self::SByte(v) => w.write(v),
            Self::Byte(v) => w.write(v),
            Self::Int16(v) => w.write(v),
            Self::UInt16(v) => w.write(v),
            Self::Int32(v) => w.write(v),
            Self::UInt32(v) => w.write(v),
            Self::Int64(v) => w.write(v),
            Self::UInt64(v) => w.write(v),
            Self::Float(v) => w.write(v),
            Self::Double(v) => w.write(v),
            Self::String(v) => w.write(v),
            Self::DateTime(v) => w.write(v),
            Self::Guid(v) => w.put(v),
            Self::ByteString(v) | Self::XmlElement(v) => w.write_byte_string(Some(v)),
            Self::NodeId(v) => w.write(v.as_ref()),
            Self::ExpandedNodeId(v) => w.write(v.as_ref()),
            Self::StatusCode(v) => w.write(v),
            Self::QualifiedName(v) => w.write(v.as_ref()),
            Self::LocalizedText(v) => w.write(v.as_ref()),
            Self::ExtensionObject(v) => w.write(v.as_ref()),
            Self::DataValue(v) => w.write(v.as_ref()),
            Self::Variant(v) => w.write(v.as_ref()),
            Self::DiagnosticInfo => w.write(&0u8),
        }
    }

    fn decode_body(r: &mut Decoder<'_>, tid: u8) -> Result<Self> {
        use type_id as t;
        Ok(match tid {
            t::BOOLEAN => Self::Boolean(r.read()?),
            t::SBYTE => Self::SByte(r.read()?),
            t::BYTE => Self::Byte(r.read()?),
            t::INT16 => Self::Int16(r.read()?),
            t::UINT16 => Self::UInt16(r.read()?),
            t::INT32 => Self::Int32(r.read()?),
            t::UINT32 => Self::UInt32(r.read()?),
            t::INT64 => Self::Int64(r.read()?),
            t::UINT64 => Self::UInt64(r.read()?),
            t::FLOAT => Self::Float(r.read()?),
            t::DOUBLE => Self::Double(r.read()?),
            t::STRING => Self::String(r.read()?),
            t::DATE_TIME => Self::DateTime(r.read()?),
            t::GUID => Self::Guid(r.take(16)?.try_into().map_err(|_| Error::BufferTooShort)?),
            t::BYTE_STRING => Self::ByteString(r.read_byte_string()?.unwrap_or_default()),
            t::XML_ELEMENT => Self::XmlElement(r.read_byte_string()?.unwrap_or_default()),
            t::NODE_ID => Self::NodeId(Box::new(r.read()?)),
            t::EXPANDED_NODE_ID => Self::ExpandedNodeId(Box::new(r.read()?)),
            t::STATUS_CODE => Self::StatusCode(r.read()?),
            t::QUALIFIED_NAME => Self::QualifiedName(Box::new(r.read()?)),
            t::LOCALIZED_TEXT => Self::LocalizedText(Box::new(r.read()?)),
            t::EXTENSION_OBJECT => Self::ExtensionObject(Box::new(r.read()?)),
            t::DATA_VALUE => Self::DataValue(Box::new(r.nested(Decoder::read)?)),
            t::VARIANT => Self::Variant(Box::new(r.nested(Decoder::read)?)),
            t::DIAGNOSTIC_INFO => {
                skip_diagnostic_info(r)?;
                Self::DiagnosticInfo
            }
            other => return Err(Error::UnsupportedVariantType(other)),
        })
    }
}

impl Encode for Variant {
    fn encode(&self, w: &mut Encoder) {
        let Self::Array { type_id, values } = self else {
            w.write(&self.type_id());
            self.encode_body(w);
            return;
        };
        let t = *type_id;
        let valid = t != 0
            && t <= type_id::DIAGNOSTIC_INFO
            && values
                .iter()
                .all(|v| v.type_id() == t && !matches!(v, Self::Array { .. }));
        if !valid {
            w.fail(Error::VariantArrayMismatch(t));
            return;
        }
        w.write(&(t | ARRAY_BIT));
        w.write_len(values.len());
        for v in values {
            v.encode_body(w);
        }
    }
}

impl Decode for Variant {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        let encoding: u8 = r.read()?;
        let tid = encoding & TYPE_MASK;
        if tid == 0 {
            return Ok(Self::Empty);
        }
        if encoding & ARRAY_BIT == 0 {
            return Self::decode_body(r, tid);
        }
        if tid > type_id::DIAGNOSTIC_INFO {
            return Err(Error::UnsupportedVariantType(tid));
        }
        let values = r.read_array_with(|r| Self::decode_body(r, tid))?;
        if encoding & DIMENSIONS_BIT != 0 {
            let _: Vec<i32> = r.read_array()?;
        }
        Ok(Self::Array {
            type_id: tid,
            values,
        })
    }
}
