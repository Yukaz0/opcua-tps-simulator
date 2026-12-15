use super::DiagnosticInfo;
use crate::codec::{Decode, Decoder, Encode, Encoder};
use crate::error::Result;
use crate::node_id::NodeId;
use crate::types::{DateTime, ExtensionObject, LocalizedText, StatusCode};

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
}
