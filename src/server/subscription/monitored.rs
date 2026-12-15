use std::sync::atomic::Ordering;

use ua_wire::services::{
    CreateMonitoredItemsRequest, CreateMonitoredItemsResponse, DeleteMonitoredItemsRequest,
    ModifyMonitoredItemsRequest, ModifyMonitoredItemsResponse, MonitoredItemCreateResult,
    MonitoredItemModifyResult, MonitoringParameters, StatusCodesResponse,
};
use ua_wire::{ExtensionObject, NodeId, StatusCode};

use super::{ItemTarget, MonitoredItem, SubManager};
use crate::server::connection::ok_header;
use crate::state::Shared;

impl SubManager {
    pub fn create_monitored_items(
        &mut self,
        shared: &Shared,
        req: &CreateMonitoredItemsRequest,
    ) -> CreateMonitoredItemsResponse {
        let Some(sub) = self.subs.get_mut(&req.subscription_id) else {
            return CreateMonitoredItemsResponse {
                response_header: ok_header(req.request_header.request_handle),
                results: req
                    .items_to_create
                    .iter()
                    .map(|_| MonitoredItemCreateResult {
                        status_code: StatusCode::BAD_SUBSCRIPTION_ID_INVALID,
                        ..MonitoredItemCreateResult::default()
                    })
                    .collect(),
                diagnostic_infos: Vec::new(),
            };
        };
        let interval = sub.publish_interval_ms;
        let app = shared.lock();
        let mut results = Vec::with_capacity(req.items_to_create.len());
        let mut added = 0i64;
        for item in &req.items_to_create {
            let node = &item.item_to_monitor.node_id;
            let target = resolve_target(&app, node);
            if let Some(target) = target {
                let id = self.next_item_id;
                self.next_item_id = self.next_item_id.saturating_add(1);
                sub.items.insert(
                    id,
                    MonitoredItem {
                        client_handle: item.requested_parameters.client_handle,
                        target,
                        last_version: 0,
                    },
                );
                added += 1;
                results.push(monitored_result(
                    StatusCode::GOOD,
                    id,
                    &item.requested_parameters,
                    interval,
                ));
            } else {
                results.push(monitored_result(
                    StatusCode::BAD_NODE_ID_UNKNOWN,
                    0,
                    &item.requested_parameters,
                    interval,
                ));
            }
        }
        if added > 0 {
            app.counters
                .monitored_items_open
                .fetch_add(added, Ordering::Relaxed);
        }
        CreateMonitoredItemsResponse {
            response_header: ok_header(req.request_header.request_handle),
            results,
            diagnostic_infos: Vec::new(),
        }
    }

    pub fn modify_monitored_items(
        &mut self,
        req: &ModifyMonitoredItemsRequest,
    ) -> ModifyMonitoredItemsResponse {
        let Some(sub) = self.subs.get_mut(&req.subscription_id) else {
            return ModifyMonitoredItemsResponse {
                response_header: ok_header(req.request_header.request_handle),
                results: req
                    .items_to_modify
                    .iter()
                    .map(|_| MonitoredItemModifyResult {
                        status_code: StatusCode::BAD_SUBSCRIPTION_ID_INVALID,
                        ..MonitoredItemModifyResult::default()
                    })
                    .collect(),
                diagnostic_infos: Vec::new(),
            };
        };
        let results = req
            .items_to_modify
            .iter()
            .map(|m| {
                if sub.items.contains_key(&m.monitored_item_id) {
                    MonitoredItemModifyResult {
                        status_code: StatusCode::GOOD,
                        revised_sampling_interval: m
                            .requested_parameters
                            .sampling_interval
                            .max(sub.publish_interval_ms),
                        revised_queue_size: m.requested_parameters.queue_size.max(1),
                        filter_result: ExtensionObject::default(),
                    }
                } else {
                    MonitoredItemModifyResult {
                        status_code: StatusCode::BAD_MONITORED_ITEM_ID_INVALID,
                        ..MonitoredItemModifyResult::default()
                    }
                }
            })
            .collect();
        ModifyMonitoredItemsResponse {
            response_header: ok_header(req.request_header.request_handle),
            results,
            diagnostic_infos: Vec::new(),
        }
    }

    pub fn delete_monitored_items(
        &mut self,
        shared: &Shared,
        req: &DeleteMonitoredItemsRequest,
    ) -> StatusCodesResponse {
        let Some(sub) = self.subs.get_mut(&req.subscription_id) else {
            return StatusCodesResponse {
                response_header: ok_header(req.request_header.request_handle),
                results: req
                    .monitored_item_ids
                    .iter()
                    .map(|_| StatusCode::BAD_SUBSCRIPTION_ID_INVALID)
                    .collect(),
                diagnostic_infos: Vec::new(),
            };
        };
        let mut removed = 0i64;
        let results = req
            .monitored_item_ids
            .iter()
            .map(|id| {
                if sub.items.remove(id).is_some() {
                    removed += 1;
                    StatusCode::GOOD
                } else {
                    StatusCode::BAD_MONITORED_ITEM_ID_INVALID
                }
            })
            .collect();
        if removed > 0 {
            shared
                .lock()
                .counters
                .monitored_items_open
                .fetch_sub(removed, Ordering::Relaxed);
        }
        StatusCodesResponse {
            response_header: ok_header(req.request_header.request_handle),
            results,
            diagnostic_infos: Vec::new(),
        }
    }
}

fn resolve_target(app: &crate::state::App, node: &NodeId) -> Option<ItemTarget> {
    if node.ns0_numeric() == Some(2258) {
        return Some(ItemTarget::ServerTime);
    }
    if let Some(p) = app.resolve_node(node) {
        return Some(ItemTarget::Point(p.id));
    }
    app.resolve_bulk_index(node).map(ItemTarget::Bulk)
}

fn monitored_result(
    status: StatusCode,
    monitored_item_id: u32,
    params: &MonitoringParameters,
    interval_ms: f64,
) -> MonitoredItemCreateResult {
    let sampling = if params.sampling_interval.is_finite() && params.sampling_interval > 0.0 {
        params.sampling_interval
    } else {
        interval_ms
    };
    MonitoredItemCreateResult {
        status_code: status,
        monitored_item_id,
        revised_sampling_interval: sampling,
        revised_queue_size: params.queue_size.max(1),
        filter_result: ExtensionObject::default(),
    }
}
