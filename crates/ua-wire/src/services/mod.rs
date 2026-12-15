use crate::codec::{Decode, Decoder, Encode, Encoder};
use crate::error::Result;
use crate::node_id::NodeId;
use crate::types::{skip_diagnostic_info, ExtensionBody, ExtensionObject, QualifiedName};

pub mod ids {
    pub const ANONYMOUS_IDENTITY_TOKEN: u32 = 321;
    pub const USERNAME_IDENTITY_TOKEN: u32 = 324;
    pub const SERVICE_FAULT: u32 = 397;
    pub const FIND_SERVERS_REQUEST: u32 = 422;
    pub const FIND_SERVERS_RESPONSE: u32 = 425;
    pub const GET_ENDPOINTS_REQUEST: u32 = 428;
    pub const GET_ENDPOINTS_RESPONSE: u32 = 431;
    pub const OPEN_SECURE_CHANNEL_REQUEST: u32 = 446;
    pub const OPEN_SECURE_CHANNEL_RESPONSE: u32 = 449;
    pub const CLOSE_SECURE_CHANNEL_REQUEST: u32 = 452;
    pub const CREATE_SESSION_REQUEST: u32 = 461;
    pub const CREATE_SESSION_RESPONSE: u32 = 464;
    pub const ACTIVATE_SESSION_REQUEST: u32 = 467;
    pub const ACTIVATE_SESSION_RESPONSE: u32 = 470;
    pub const CLOSE_SESSION_REQUEST: u32 = 473;
    pub const CLOSE_SESSION_RESPONSE: u32 = 476;
    pub const BROWSE_REQUEST: u32 = 527;
    pub const BROWSE_RESPONSE: u32 = 530;
    pub const BROWSE_NEXT_REQUEST: u32 = 533;
    pub const BROWSE_NEXT_RESPONSE: u32 = 536;
    pub const TRANSLATE_BROWSE_PATHS_REQUEST: u32 = 554;
    pub const TRANSLATE_BROWSE_PATHS_RESPONSE: u32 = 557;
    pub const READ_REQUEST: u32 = 631;
    pub const READ_RESPONSE: u32 = 634;
    pub const WRITE_REQUEST: u32 = 673;
    pub const WRITE_RESPONSE: u32 = 676;
    pub const CREATE_MONITORED_ITEMS_REQUEST: u32 = 751;
    pub const CREATE_MONITORED_ITEMS_RESPONSE: u32 = 754;
    pub const MODIFY_MONITORED_ITEMS_REQUEST: u32 = 763;
    pub const MODIFY_MONITORED_ITEMS_RESPONSE: u32 = 766;
    pub const DELETE_MONITORED_ITEMS_REQUEST: u32 = 781;
    pub const DELETE_MONITORED_ITEMS_RESPONSE: u32 = 784;
    pub const CREATE_SUBSCRIPTION_REQUEST: u32 = 787;
    pub const CREATE_SUBSCRIPTION_RESPONSE: u32 = 790;
    pub const MODIFY_SUBSCRIPTION_REQUEST: u32 = 793;
    pub const MODIFY_SUBSCRIPTION_RESPONSE: u32 = 796;
    pub const SET_PUBLISHING_MODE_REQUEST: u32 = 799;
    pub const SET_PUBLISHING_MODE_RESPONSE: u32 = 802;
    pub const DATA_CHANGE_NOTIFICATION: u32 = 811;
    pub const PUBLISH_REQUEST: u32 = 826;
    pub const PUBLISH_RESPONSE: u32 = 829;
    pub const REPUBLISH_REQUEST: u32 = 832;
    pub const REPUBLISH_RESPONSE: u32 = 835;
    pub const DELETE_SUBSCRIPTIONS_REQUEST: u32 = 847;
    pub const DELETE_SUBSCRIPTIONS_RESPONSE: u32 = 850;
}

pub mod attr {
    pub const NODE_ID: u32 = 1;
    pub const NODE_CLASS: u32 = 2;
    pub const BROWSE_NAME: u32 = 3;
    pub const DISPLAY_NAME: u32 = 4;
    pub const DESCRIPTION: u32 = 5;
    pub const WRITE_MASK: u32 = 6;
    pub const USER_WRITE_MASK: u32 = 7;
    pub const VALUE: u32 = 13;
    pub const DATA_TYPE: u32 = 14;
    pub const VALUE_RANK: u32 = 15;
    pub const ACCESS_LEVEL: u32 = 17;
    pub const USER_ACCESS_LEVEL: u32 = 18;
    pub const MINIMUM_SAMPLING_INTERVAL: u32 = 19;
    pub const HISTORIZING: u32 = 20;
}

impl<T: Encode> Encode for Vec<T> {
    fn encode(&self, w: &mut Encoder) {
        w.write_array(self);
    }
}

impl<T: Decode> Decode for Vec<T> {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        r.read_array()
    }
}

impl Encode for Option<Vec<u8>> {
    fn encode(&self, w: &mut Encoder) {
        w.write_byte_string(self.as_deref());
    }
}

impl Decode for Option<Vec<u8>> {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        r.read_byte_string()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiagnosticInfo;

impl Encode for DiagnosticInfo {
    fn encode(&self, w: &mut Encoder) {
        w.write(&0u8);
    }
}

impl Decode for DiagnosticInfo {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        skip_diagnostic_info(r).map(|()| Self)
    }
}

macro_rules! structure {
    ($($pub_kw:vis struct $name:ident { $($f_vis:vis $f:ident: $t:ty,)* })*) => {$(
        #[derive(Debug, Clone, Default, PartialEq)]
        $pub_kw struct $name { $($f_vis $f: $t,)* }

        impl Encode for $name {
            #[allow(unused_variables)]
            fn encode(&self, w: &mut Encoder) {
                $(w.write(&self.$f);)*
            }
        }

        impl Decode for $name {
            #[allow(unused_variables)]
            fn decode(r: &mut Decoder<'_>) -> Result<Self> {
                Ok(Self { $($f: r.read()?,)* })
            }
        }
    )*};
}

mod data;
mod session;
mod subscription;

pub use data::*;
pub use session::*;
pub use subscription::*;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadValueId {
    pub node_id: NodeId,
    pub attribute_id: u32,
    pub index_range: String,
}

impl Encode for ReadValueId {
    fn encode(&self, w: &mut Encoder) {
        w.write(&self.node_id);
        w.write(&self.attribute_id);
        w.write(&self.index_range);
        w.write(&0u16);
        w.write_null();
    }
}

impl Decode for ReadValueId {
    fn decode(r: &mut Decoder<'_>) -> Result<Self> {
        let v = Self {
            node_id: r.read()?,
            attribute_id: r.read()?,
            index_range: r.read()?,
        };
        r.read::<QualifiedName>()?;
        Ok(v)
    }
}

impl ExtensionObject {
    #[must_use]
    pub fn data_change(items: Vec<MonitoredItemNotification>) -> Self {
        let mut w = Encoder::new();
        w.write(&DataChangeNotification {
            monitored_items: items,
            diagnostic_infos: Vec::new(),
        });
        Self {
            type_id: NodeId::numeric(0, ids::DATA_CHANGE_NOTIFICATION),
            body: ExtensionBody::Binary(w.finish().unwrap_or_default()),
        }
    }

    #[must_use]
    pub fn anonymous_identity(policy_id: &str) -> Self {
        let mut w = Encoder::new();
        w.write(policy_id);
        Self {
            type_id: NodeId::numeric(0, ids::ANONYMOUS_IDENTITY_TOKEN),
            body: ExtensionBody::Binary(w.finish().unwrap_or_default()),
        }
    }

    #[must_use]
    pub fn username_identity(token: &UserNameIdentityToken) -> Self {
        let mut w = Encoder::new();
        w.write(token);
        Self {
            type_id: NodeId::numeric(0, ids::USERNAME_IDENTITY_TOKEN),
            body: ExtensionBody::Binary(w.finish().unwrap_or_default()),
        }
    }
}
