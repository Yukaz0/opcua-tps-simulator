use super::{DiagnosticInfo, ReadValueId, RequestHeader, ResponseHeader};
use crate::codec::{Decode, Decoder, Encode, Encoder};
use crate::error::Result;
use crate::types::{DataValue, DateTime, ExtensionObject, StatusCode};

structure! {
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
