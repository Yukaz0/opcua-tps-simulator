use std::sync::atomic::Ordering;

use tokio::sync::watch;
use ua_wire::services::{
    ids, ActivateSessionRequest, BrowseNextRequest, BrowseRequest, BrowseResponse,
    CloseSessionRequest, CloseSessionResponse, CreateMonitoredItemsRequest, CreateSessionRequest,
    CreateSubscriptionRequest, DeleteMonitoredItemsRequest, DeleteSubscriptionsRequest,
    FindServersRequest, GetEndpointsRequest, ModifyMonitoredItemsRequest,
    ModifySubscriptionRequest, PublishRequest, ReadRequest, ReadResponse, RepublishRequest,
    SetPublishingModeRequest, TranslateBrowsePathsToNodeIdsRequest,
    TranslateBrowsePathsToNodeIdsResponse, WriteRequest, WriteResponse,
};
use ua_wire::uacp;
use ua_wire::StatusCode;

use super::{encode_service, fault, ok_header, split_type, Conn};
use crate::control;
use crate::server::address_space;

impl Conn {
    pub(super) async fn dispatch_service(
        &mut self,
        _req_id: u32,
        body: &[u8],
        shutdown: &mut watch::Receiver<bool>,
    ) -> Result<Vec<u8>, String> {
        let (type_id, payload) = split_type(body)?;
        match type_id {
            ids::FIND_SERVERS_REQUEST => {
                let req: FindServersRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                encode_service(ids::FIND_SERVERS_RESPONSE, &self.find_servers(&req))
            }
            ids::GET_ENDPOINTS_REQUEST => {
                let req: GetEndpointsRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                encode_service(ids::GET_ENDPOINTS_RESPONSE, &self.get_endpoints(&req))
            }
            ids::CREATE_SESSION_REQUEST => {
                let req: CreateSessionRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                match self.create_session(&req) {
                    Ok(r) => encode_service(ids::CREATE_SESSION_RESPONSE, &r),
                    Err(status) => fault(req.request_header.request_handle, status),
                }
            }
            ids::ACTIVATE_SESSION_REQUEST => {
                let req: ActivateSessionRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                match self.activate_session(&req) {
                    Ok(r) => encode_service(ids::ACTIVATE_SESSION_RESPONSE, &r),
                    Err(status) => fault(req.request_header.request_handle, status),
                }
            }
            ids::CLOSE_SESSION_REQUEST => {
                let req: CloseSessionRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                self.cleanup();
                encode_service(
                    ids::CLOSE_SESSION_RESPONSE,
                    &CloseSessionResponse {
                        response_header: ok_header(req.request_header.request_handle),
                    },
                )
            }
            ids::BROWSE_REQUEST => {
                let req: BrowseRequest = uacp::decode_body(payload).map_err(|e| e.to_string())?;
                self.shared
                    .lock()
                    .counters
                    .browses
                    .fetch_add(1, Ordering::Relaxed);
                let results = req
                    .nodes_to_browse
                    .iter()
                    .map(|d| {
                        address_space::browse_node(
                            &self.shared,
                            d,
                            req.requested_max_references_per_node,
                        )
                    })
                    .collect();
                encode_service(
                    ids::BROWSE_RESPONSE,
                    &BrowseResponse {
                        response_header: ok_header(req.request_header.request_handle),
                        results,
                        diagnostic_infos: Vec::new(),
                    },
                )
            }
            ids::BROWSE_NEXT_REQUEST => {
                let req: BrowseNextRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                encode_service(
                    ids::BROWSE_RESPONSE,
                    &BrowseResponse {
                        response_header: ok_header(req.request_header.request_handle),
                        results: Vec::new(),
                        diagnostic_infos: Vec::new(),
                    },
                )
            }
            ids::TRANSLATE_BROWSE_PATHS_REQUEST => {
                let req: TranslateBrowsePathsToNodeIdsRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                let results = address_space::translate_paths(&self.shared, &req.browse_paths);
                encode_service(
                    ids::TRANSLATE_BROWSE_PATHS_RESPONSE,
                    &TranslateBrowsePathsToNodeIdsResponse {
                        response_header: ok_header(req.request_header.request_handle),
                        results,
                        diagnostic_infos: Vec::new(),
                    },
                )
            }
            ids::READ_REQUEST => {
                let req: ReadRequest = uacp::decode_body(payload).map_err(|e| e.to_string())?;
                self.shared
                    .lock()
                    .counters
                    .reads
                    .fetch_add(req.nodes_to_read.len() as u64, Ordering::Relaxed);
                let results = req
                    .nodes_to_read
                    .iter()
                    .map(|rv| address_space::read_attribute(&self.shared, rv))
                    .collect();
                encode_service(
                    ids::READ_RESPONSE,
                    &ReadResponse {
                        response_header: ok_header(req.request_header.request_handle),
                        results,
                        diagnostic_infos: Vec::new(),
                    },
                )
            }
            ids::WRITE_REQUEST => {
                let req: WriteRequest = uacp::decode_body(payload).map_err(|e| e.to_string())?;
                self.shared
                    .lock()
                    .counters
                    .writes
                    .fetch_add(req.nodes_to_write.len() as u64, Ordering::Relaxed);
                let results = req
                    .nodes_to_write
                    .iter()
                    .map(|w| {
                        let val = w.value.value.clone().unwrap_or_default();
                        control::handle_write(&self.shared, &w.node_id, &val, "OPC UA Client")
                    })
                    .collect();
                encode_service(
                    ids::WRITE_RESPONSE,
                    &WriteResponse {
                        response_header: ok_header(req.request_header.request_handle),
                        results,
                        diagnostic_infos: Vec::new(),
                    },
                )
            }
            ids::CREATE_SUBSCRIPTION_REQUEST => {
                let req: CreateSubscriptionRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                encode_service(
                    ids::CREATE_SUBSCRIPTION_RESPONSE,
                    &self.subs.create_subscription(&self.shared, &req),
                )
            }
            ids::MODIFY_SUBSCRIPTION_REQUEST => {
                let req: ModifySubscriptionRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                encode_service(
                    ids::MODIFY_SUBSCRIPTION_RESPONSE,
                    &self.subs.modify_subscription(&req),
                )
            }
            ids::SET_PUBLISHING_MODE_REQUEST => {
                let req: SetPublishingModeRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                encode_service(
                    ids::SET_PUBLISHING_MODE_RESPONSE,
                    &self.subs.set_publishing_mode(&req),
                )
            }
            ids::DELETE_SUBSCRIPTIONS_REQUEST => {
                let req: DeleteSubscriptionsRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                encode_service(
                    ids::DELETE_SUBSCRIPTIONS_RESPONSE,
                    &self.subs.delete_subscriptions(&self.shared, &req),
                )
            }
            ids::CREATE_MONITORED_ITEMS_REQUEST => {
                let req: CreateMonitoredItemsRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                encode_service(
                    ids::CREATE_MONITORED_ITEMS_RESPONSE,
                    &self.subs.create_monitored_items(&self.shared, &req),
                )
            }
            ids::MODIFY_MONITORED_ITEMS_REQUEST => {
                let req: ModifyMonitoredItemsRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                encode_service(
                    ids::MODIFY_MONITORED_ITEMS_RESPONSE,
                    &self.subs.modify_monitored_items(&req),
                )
            }
            ids::DELETE_MONITORED_ITEMS_REQUEST => {
                let req: DeleteMonitoredItemsRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                encode_service(
                    ids::DELETE_MONITORED_ITEMS_RESPONSE,
                    &self.subs.delete_monitored_items(&self.shared, &req),
                )
            }
            ids::PUBLISH_REQUEST => {
                let req: PublishRequest = uacp::decode_body(payload).map_err(|e| e.to_string())?;
                match self.subs.publish(&self.shared, &req, shutdown).await {
                    Ok(r) => encode_service(ids::PUBLISH_RESPONSE, &r),
                    Err(status) => fault(req.request_header.request_handle, status),
                }
            }
            ids::REPUBLISH_REQUEST => {
                let req: RepublishRequest =
                    uacp::decode_body(payload).map_err(|e| e.to_string())?;
                encode_service(ids::REPUBLISH_RESPONSE, &self.subs.republish(&req))
            }
            _ => fault(0, StatusCode::BAD_SERVICE_UNSUPPORTED),
        }
    }
}
