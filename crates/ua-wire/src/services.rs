use crate::codec::{Decode, Decoder, Encode, Encoder};
use crate::error::Result;
use crate::node_id::{ExpandedNodeId, NodeId};
use crate::types::{
    skip_diagnostic_info, DataValue, DateTime, ExtensionBody, ExtensionObject, LocalizedText,
    QualifiedName, StatusCode,
};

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

structure! {
    pub struct RequestHeader {
        pub authentication_token: NodeId,
        pub timestamp: DateTime,
        pub request_handle: u32,
        pub return_diagnostics: u32,
        pub audit_entry_id: String,
        pub timeout_hint: u32,
        pub additional_header: ExtensionObject,
    }

    pub struct ResponseHeader {
        pub timestamp: DateTime,
        pub request_handle: u32,
        pub service_result: StatusCode,
        pub service_diagnostics: DiagnosticInfo,
        pub string_table: Vec<String>,
        pub additional_header: ExtensionObject,
    }

    pub struct ServiceFault {
        pub response_header: ResponseHeader,
    }

    pub struct ChannelSecurityToken {
        pub channel_id: u32,
        pub token_id: u32,
        pub created_at: DateTime,
        pub revised_lifetime: u32,
    }

    pub struct ApplicationDescription {
        pub application_uri: String,
        pub product_uri: String,
        pub application_name: LocalizedText,
        pub application_type: u32,
        pub gateway_server_uri: String,
        pub discovery_profile_uri: String,
        pub discovery_urls: Vec<String>,
    }

    pub struct UserTokenPolicy {
        pub policy_id: String,
        pub token_type: u32,
        pub issued_token_type: String,
        pub issuer_endpoint_url: String,
        pub security_policy_uri: String,
    }

    pub struct EndpointDescription {
        pub endpoint_url: String,
        pub server: ApplicationDescription,
        pub server_certificate: Option<Vec<u8>>,
        pub security_mode: i32,
        pub security_policy_uri: String,
        pub user_identity_tokens: Vec<UserTokenPolicy>,
        pub transport_profile_uri: String,
        pub security_level: u8,
    }

    pub struct SignatureData {
        pub algorithm: String,
        pub signature: Option<Vec<u8>>,
    }

    pub struct SignedSoftwareCertificate {
        pub certificate_data: Option<Vec<u8>>,
        pub signature: Option<Vec<u8>>,
    }

    pub struct WriteValue {
        pub node_id: NodeId,
        pub attribute_id: u32,
        pub index_range: String,
        pub value: DataValue,
    }

    pub struct ViewDescription {
        pub view_id: NodeId,
        pub timestamp: DateTime,
        pub view_version: u32,
    }

    pub struct BrowseDescription {
        pub node_id: NodeId,
        pub browse_direction: i32,
        pub reference_type_id: NodeId,
        pub include_subtypes: bool,
        pub node_class_mask: u32,
        pub result_mask: u32,
    }

    pub struct ReferenceDescription {
        pub reference_type_id: NodeId,
        pub is_forward: bool,
        pub node_id: ExpandedNodeId,
        pub browse_name: QualifiedName,
        pub display_name: LocalizedText,
        pub node_class: i32,
        pub type_definition: ExpandedNodeId,
    }

    pub struct BrowseResult {
        pub status_code: StatusCode,
        pub continuation_point: Option<Vec<u8>>,
        pub references: Vec<ReferenceDescription>,
    }

    pub struct RelativePathElement {
        pub reference_type_id: NodeId,
        pub is_inverse: bool,
        pub include_subtypes: bool,
        pub target_name: QualifiedName,
    }

    pub struct RelativePath {
        pub elements: Vec<RelativePathElement>,
    }

    pub struct BrowsePath {
        pub starting_node: NodeId,
        pub relative_path: RelativePath,
    }

    pub struct BrowsePathTarget {
        pub target_id: ExpandedNodeId,
        pub remaining_path_index: u32,
    }

    pub struct BrowsePathResult {
        pub status_code: StatusCode,
        pub targets: Vec<BrowsePathTarget>,
    }

    pub struct MonitoringParameters {
        pub client_handle: u32,
        pub sampling_interval: f64,
        pub filter: ExtensionObject,
        pub queue_size: u32,
        pub discard_oldest: bool,
    }

    pub struct MonitoredItemCreateRequest {
        pub item_to_monitor: ReadValueId,
        pub monitoring_mode: i32,
        pub requested_parameters: MonitoringParameters,
    }

    pub struct MonitoredItemCreateResult {
        pub status_code: StatusCode,
        pub monitored_item_id: u32,
        pub revised_sampling_interval: f64,
        pub revised_queue_size: u32,
        pub filter_result: ExtensionObject,
    }

    pub struct MonitoredItemModifyRequest {
        pub monitored_item_id: u32,
        pub requested_parameters: MonitoringParameters,
    }

    pub struct MonitoredItemModifyResult {
        pub status_code: StatusCode,
        pub revised_sampling_interval: f64,
        pub revised_queue_size: u32,
        pub filter_result: ExtensionObject,
    }

    pub struct SubscriptionAcknowledgement {
        pub subscription_id: u32,
        pub sequence_number: u32,
    }

    pub struct NotificationMessage {
        pub sequence_number: u32,
        pub publish_time: DateTime,
        pub notification_data: Vec<ExtensionObject>,
    }

    pub struct MonitoredItemNotification {
        pub client_handle: u32,
        pub value: DataValue,
    }

    pub struct DataChangeNotification {
        pub monitored_items: Vec<MonitoredItemNotification>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }

    pub struct UserNameIdentityToken {
        pub policy_id: String,
        pub user_name: String,
        pub password: Option<Vec<u8>>,
        pub encryption_algorithm: String,
    }

    pub struct FindServersRequest {
        pub request_header: RequestHeader,
        pub endpoint_url: String,
        pub locale_ids: Vec<String>,
        pub server_uris: Vec<String>,
    }

    pub struct FindServersResponse {
        pub response_header: ResponseHeader,
        pub servers: Vec<ApplicationDescription>,
    }

    pub struct OpenSecureChannelRequest {
        pub request_header: RequestHeader,
        pub client_protocol_version: u32,
        pub request_type: i32,
        pub security_mode: i32,
        pub client_nonce: Option<Vec<u8>>,
        pub requested_lifetime: u32,
    }

    pub struct OpenSecureChannelResponse {
        pub response_header: ResponseHeader,
        pub server_protocol_version: u32,
        pub security_token: ChannelSecurityToken,
        pub server_nonce: Option<Vec<u8>>,
    }

    pub struct CloseSecureChannelRequest {
        pub request_header: RequestHeader,
    }

    pub struct GetEndpointsRequest {
        pub request_header: RequestHeader,
        pub endpoint_url: String,
        pub locale_ids: Vec<String>,
        pub profile_uris: Vec<String>,
    }

    pub struct GetEndpointsResponse {
        pub response_header: ResponseHeader,
        pub endpoints: Vec<EndpointDescription>,
    }

    pub struct CreateSessionRequest {
        pub request_header: RequestHeader,
        pub client_description: ApplicationDescription,
        pub server_uri: String,
        pub endpoint_url: String,
        pub session_name: String,
        pub client_nonce: Option<Vec<u8>>,
        pub client_certificate: Option<Vec<u8>>,
        pub requested_session_timeout: f64,
        pub max_response_message_size: u32,
    }

    pub struct CreateSessionResponse {
        pub response_header: ResponseHeader,
        pub session_id: NodeId,
        pub authentication_token: NodeId,
        pub revised_session_timeout: f64,
        pub server_nonce: Option<Vec<u8>>,
        pub server_certificate: Option<Vec<u8>>,
        pub server_endpoints: Vec<EndpointDescription>,
        pub server_software_certificates: Vec<SignedSoftwareCertificate>,
        pub server_signature: SignatureData,
        pub max_request_message_size: u32,
    }

    pub struct ActivateSessionRequest {
        pub request_header: RequestHeader,
        pub client_signature: SignatureData,
        pub client_software_certificates: Vec<SignedSoftwareCertificate>,
        pub locale_ids: Vec<String>,
        pub user_identity_token: ExtensionObject,
        pub user_token_signature: SignatureData,
    }

    pub struct ActivateSessionResponse {
        pub response_header: ResponseHeader,
        pub server_nonce: Option<Vec<u8>>,
        pub results: Vec<StatusCode>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }

    pub struct CloseSessionRequest {
        pub request_header: RequestHeader,
        pub delete_subscriptions: bool,
    }

    pub struct CloseSessionResponse {
        pub response_header: ResponseHeader,
    }

    pub struct ReadRequest {
        pub request_header: RequestHeader,
        pub max_age: f64,
        pub timestamps_to_return: i32,
        pub nodes_to_read: Vec<ReadValueId>,
    }

    pub struct ReadResponse {
        pub response_header: ResponseHeader,
        pub results: Vec<DataValue>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }

    pub struct WriteRequest {
        pub request_header: RequestHeader,
        pub nodes_to_write: Vec<WriteValue>,
    }

    pub struct WriteResponse {
        pub response_header: ResponseHeader,
        pub results: Vec<StatusCode>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }

    pub struct BrowseRequest {
        pub request_header: RequestHeader,
        pub view: ViewDescription,
        pub requested_max_references_per_node: u32,
        pub nodes_to_browse: Vec<BrowseDescription>,
    }

    pub struct BrowseResponse {
        pub response_header: ResponseHeader,
        pub results: Vec<BrowseResult>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }

    pub struct BrowseNextRequest {
        pub request_header: RequestHeader,
        pub release_continuation_points: bool,
        pub continuation_points: Vec<Option<Vec<u8>>>,
    }

    pub struct TranslateBrowsePathsToNodeIdsRequest {
        pub request_header: RequestHeader,
        pub browse_paths: Vec<BrowsePath>,
    }

    pub struct TranslateBrowsePathsToNodeIdsResponse {
        pub response_header: ResponseHeader,
        pub results: Vec<BrowsePathResult>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }

    pub struct CreateSubscriptionRequest {
        pub request_header: RequestHeader,
        pub requested_publishing_interval: f64,
        pub requested_lifetime_count: u32,
        pub requested_max_keep_alive_count: u32,
        pub max_notifications_per_publish: u32,
        pub publishing_enabled: bool,
        pub priority: u8,
    }

    pub struct CreateSubscriptionResponse {
        pub response_header: ResponseHeader,
        pub subscription_id: u32,
        pub revised_publishing_interval: f64,
        pub revised_lifetime_count: u32,
        pub revised_max_keep_alive_count: u32,
    }

    pub struct ModifySubscriptionRequest {
        pub request_header: RequestHeader,
        pub subscription_id: u32,
        pub requested_publishing_interval: f64,
        pub requested_lifetime_count: u32,
        pub requested_max_keep_alive_count: u32,
        pub max_notifications_per_publish: u32,
        pub priority: u8,
    }

    pub struct ModifySubscriptionResponse {
        pub response_header: ResponseHeader,
        pub revised_publishing_interval: f64,
        pub revised_lifetime_count: u32,
        pub revised_max_keep_alive_count: u32,
    }

    pub struct DeleteSubscriptionsRequest {
        pub request_header: RequestHeader,
        pub subscription_ids: Vec<u32>,
    }

    pub struct SetPublishingModeRequest {
        pub request_header: RequestHeader,
        pub publishing_enabled: bool,
        pub subscription_ids: Vec<u32>,
    }

    pub struct StatusCodesResponse {
        pub response_header: ResponseHeader,
        pub results: Vec<StatusCode>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }

    pub struct CreateMonitoredItemsRequest {
        pub request_header: RequestHeader,
        pub subscription_id: u32,
        pub timestamps_to_return: i32,
        pub items_to_create: Vec<MonitoredItemCreateRequest>,
    }

    pub struct CreateMonitoredItemsResponse {
        pub response_header: ResponseHeader,
        pub results: Vec<MonitoredItemCreateResult>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }

    pub struct ModifyMonitoredItemsRequest {
        pub request_header: RequestHeader,
        pub subscription_id: u32,
        pub timestamps_to_return: i32,
        pub items_to_modify: Vec<MonitoredItemModifyRequest>,
    }

    pub struct ModifyMonitoredItemsResponse {
        pub response_header: ResponseHeader,
        pub results: Vec<MonitoredItemModifyResult>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }

    pub struct DeleteMonitoredItemsRequest {
        pub request_header: RequestHeader,
        pub subscription_id: u32,
        pub monitored_item_ids: Vec<u32>,
    }

    pub struct PublishRequest {
        pub request_header: RequestHeader,
        pub subscription_acknowledgements: Vec<SubscriptionAcknowledgement>,
    }

    pub struct PublishResponse {
        pub response_header: ResponseHeader,
        pub subscription_id: u32,
        pub available_sequence_numbers: Vec<u32>,
        pub more_notifications: bool,
        pub notification_message: NotificationMessage,
        pub results: Vec<StatusCode>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }

    pub struct RepublishRequest {
        pub request_header: RequestHeader,
        pub subscription_id: u32,
        pub retransmit_sequence_number: u32,
    }

    pub struct RepublishResponse {
        pub response_header: ResponseHeader,
        pub notification_message: NotificationMessage,
    }
}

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
