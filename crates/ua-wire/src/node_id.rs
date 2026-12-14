use std::fmt;

use crate::codec::{Decode, Decoder, Encode, Encoder};
use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Identifier {
    Numeric(u32),
    String(String),
    Guid([u8; 16]),
    ByteString(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NodeId {
    pub namespace: u16,
    pub identifier: Identifier,
}

impl Default for NodeId {
    fn default() -> Self {
        Self::NULL
    }
}

impl NodeId {
    pub const NULL: Self = Self::numeric(0, 0);

    #[must_use]
    pub const fn numeric(namespace: u16, id: u32) -> Self {
        Self {
            namespace,
            identifier: Identifier::Numeric(id),
        }
    }

    pub fn string(namespace: u16, id: impl Into<String>) -> Self {
        Self {
            namespace,
            identifier: Identifier::String(id.into()),
        }
    }

    #[must_use]
    pub fn ns0_numeric(&self) -> Option<u32> {
        match self.identifier {
            Identifier::Numeric(id) if self.namespace == 0 => Some(id),
            _ => None,
        }
    }

    pub(crate) fn decode_body(r: &mut Decoder<'_>, encoding: u8) -> Result<Self> {
        Ok(match encoding {
            0x00 => Self::numeric(0, r.read::<u8>()?.into()),
            0x01 => {
                let ns: u8 = r.read()?;
                Self::numeric(ns.into(), r.read::<u16>()?.into())
            }
            0x02 => Self::numeric(r.read()?, r.read()?),
            0x03 => Self::string(r.read()?, r.read::<String>()?),
            0x04 => {
                let namespace = r.read()?;
                let guid = r.take(16)?.try_into().map_err(|_| Error::BufferTooShort)?;
                Self {
                    namespace,
                    identifier: Identifier::Guid(guid),
                }
            }
            0x05 => Self {
                namespace: r.read()?,
                identifier: Identifier::ByteString(r.read_byte_string()?.unwrap_or_default()),
            },
            other => return Err(Error::InvalidNodeIdEncoding(other)),
        })
    }
}

#[must_use]
pub fn parse_node_id(s: &str) -> Option<NodeId> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Some(rest) = s.strip_prefix("ns=") {
        let (ns_str, id_part) = rest.split_once(';')?;
        let ns: u16 = ns_str.parse().ok()?;
        parse_id_part(ns, id_part)
    } else {
        parse_id_part(0, s)
    }
}

fn parse_id_part(ns: u16, id_part: &str) -> Option<NodeId> {
    if let Some(n) = id_part.strip_prefix("i=") {
        Some(NodeId::numeric(ns, n.parse().ok()?))
    } else if let Some(text) = id_part.strip_prefix("s=") {
        if text.is_empty() {
            return None;
        }
        Some(NodeId::string(ns, text))
    } else {
        None
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ns = self.namespace;
        match &self.identifier {
            Identifier::Numeric(id) => write!(f, "ns={ns};i={id}"),
            Identifier::String(s) => write!(f, "ns={ns};s={s}"),
            Identifier::Guid(g) => write!(f, "ns={ns};g={}", hex(g)),
            Identifier::ByteString(b) => write!(f, "ns={ns};b={}", hex(b)),
        }
    }
}

fn hex(b: &[u8]) -> String {
    use fmt::Write;
    b.iter().fold(String::new(), |mut s, x| {
        let _ = write!(s, "{x:02x}");
        s
    })
}

impl Encode for NodeId {
    fn encode(&self, w: &mut Encoder) {
        let ns = self.namespace;
        match &self.identifier {
            Identifier::Numeric(id) => {
                if let (0, Ok(id)) = (ns, u8::try_from(*id)) {
                    w.write(&0x00u8);
                    w.write(&id);
                } else if let (Ok(ns), Ok(id)) = (u8::try_from(ns), u16::try_from(*id)) {
                    w.write(&0x01u8);
                    w.write(&ns);
                    w.write(&id);
                } else {
                    w.write(&0x02u8);
                    w.write(&ns);
                    w.write(id);
                }
            }
            Identifier::String(s) => {
                w.write(&0x03u8);
                w.write(&ns);
                w.write(s);
            }
            Identifier::Guid(g) => {
                w.write(&0x04u8);
                w.write(&ns);
                w.put(g);
            }
            Identifier::ByteString(b) => {
                w.write(&0x05u8);
                w.write(&ns);
                w.write_byte_string(Some(b));
            }
        }
    }
}

impl Decode for NodeId {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        let encoding = r.read()?;
        Self::decode_body(r, encoding)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ExpandedNodeId {
    pub node_id: NodeId,
    pub namespace_uri: Option<String>,
    pub server_index: u32,
}

const URI_FLAG: u8 = 0x80;
const SERVER_FLAG: u8 = 0x40;

impl Encode for ExpandedNodeId {
    fn encode(&self, w: &mut Encoder) {
        let mut inner = Encoder::new();
        inner.write(&self.node_id);
        let mut flags = 0;
        if self.namespace_uri.is_some() {
            flags |= URI_FLAG;
        }
        if self.server_index != 0 {
            flags |= SERVER_FLAG;
        }
        match inner.finish() {
            Ok(mut b) => {
                if let Some(first) = b.first_mut() {
                    *first |= flags;
                }
                w.put(&b);
            }
            Err(e) => w.fail(e),
        }
        if let Some(uri) = &self.namespace_uri {
            w.write(uri);
        }
        if self.server_index != 0 {
            w.write(&self.server_index);
        }
    }
}

impl Decode for ExpandedNodeId {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        let encoding: u8 = r.read()?;
        let node_id = NodeId::decode_body(r, encoding & !(URI_FLAG | SERVER_FLAG))?;
        let namespace_uri = if encoding & URI_FLAG != 0 {
            Some(r.read()?)
        } else {
            None
        };
        let server_index = if encoding & SERVER_FLAG != 0 {
            r.read()?
        } else {
            0
        };
        Ok(Self {
            node_id,
            namespace_uri,
            server_index,
        })
    }
}
