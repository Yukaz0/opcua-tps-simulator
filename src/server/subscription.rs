use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::PoisonError;
use std::time::Duration;

use tokio::sync::watch;
use ua_wire::services::{
    CreateMonitoredItemsRequest, CreateMonitoredItemsResponse, CreateSubscriptionRequest,
    CreateSubscriptionResponse, DeleteMonitoredItemsRequest, DeleteSubscriptionsRequest,
    ModifyMonitoredItemsRequest, ModifyMonitoredItemsResponse, ModifySubscriptionRequest,
    ModifySubscriptionResponse, MonitoredItemCreateResult, MonitoredItemModifyResult,
    MonitoredItemNotification, MonitoringParameters, NotificationMessage, PublishRequest,
    PublishResponse, RepublishRequest, RepublishResponse, SetPublishingModeRequest,
    StatusCodesResponse,
};
use ua_wire::{DataValue, DateTime, ExtensionObject, NodeId, StatusCode, Variant};

use crate::state::Shared;

#[derive(Clone)]
pub enum ItemTarget {
    Point(u64),
    Bulk(usize),
    ServerTime,
}

#[derive(Clone)]
pub struct MonitoredItem {
    pub client_handle: u32,
    pub target: ItemTarget,
    pub last_version: u64,
}

pub struct Subscription {
    pub publish_interval_ms: f64,
    pub max_keep_alive: u32,
    pub publishing_enabled: bool,
    pub next_seq: u32,
    pub items: HashMap<u32, MonitoredItem>,
    pub sent_messages: HashMap<u32, NotificationMessage>,
}

pub struct SubManager {
    pub next_sub_id: u32,
    pub next_item_id: u32,
    pub subs: HashMap<u32, Subscription>,
}

impl Default for SubManager {
    fn default() -> Self {
        Self {
            next_sub_id: 1,
            next_item_id: 1,
            subs: HashMap::new(),
        }
    }
}

impl SubManager {
    pub fn create_subscription(
        &mut self,
        shared: &Shared,
        req: &CreateSubscriptionRequest,
    ) -> CreateSubscriptionResponse {
        let interval = if req.requested_publishing_interval.is_finite()
            && req.requested_publishing_interval > 0.0
        {
            req.requested_publishing_interval
        } else {
            100.0
        };
        let keepalive = req.requested_max_keep_alive_count.max(1);
        let lifetime = req
            .requested_lifetime_count
            .max(keepalive.saturating_mul(3));
        let id = self.next_sub_id;
        self.next_sub_id = self.next_sub_id.saturating_add(1);
        self.subs.insert(
            id,
            Subscription {
                publish_interval_ms: interval,
                max_keep_alive: keepalive,
                publishing_enabled: req.publishing_enabled,
                next_seq: 1,
                items: HashMap::new(),
                sent_messages: HashMap::new(),
            },
        );
        shared
            .lock()
            .counters
            .subscriptions_open
            .fetch_add(1, Ordering::Relaxed);
        CreateSubscriptionResponse {
            response_header: super::connection::ok_header(req.request_header.request_handle),
            subscription_id: id,
            revised_publishing_interval: interval,
            revised_lifetime_count: lifetime,
            revised_max_keep_alive_count: keepalive,
        }
    }

    pub fn modify_subscription(
        &mut self,
        req: &ModifySubscriptionRequest,
    ) -> ModifySubscriptionResponse {
        let mut resp = ModifySubscriptionResponse {
            response_header: super::connection::ok_header(req.request_header.request_handle),
            revised_publishing_interval: req.requested_publishing_interval.max(10.0),
            revised_lifetime_count: req.requested_lifetime_count.max(3),
            revised_max_keep_alive_count: req.requested_max_keep_alive_count.max(1),
        };
        if let Some(sub) = self.subs.get_mut(&req.subscription_id) {
            sub.publish_interval_ms = resp.revised_publishing_interval;
            sub.max_keep_alive = resp.revised_max_keep_alive_count;
        } else {
            resp.response_header.service_result = StatusCode::BAD_SUBSCRIPTION_ID_INVALID;
        }
        resp
    }

    pub fn create_monitored_items(
        &mut self,
        shared: &Shared,
        req: &CreateMonitoredItemsRequest,
    ) -> CreateMonitoredItemsResponse {
        let Some(sub) = self.subs.get_mut(&req.subscription_id) else {
            return CreateMonitoredItemsResponse {
                response_header: super::connection::ok_header(req.request_header.request_handle),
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
            response_header: super::connection::ok_header(req.request_header.request_handle),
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
                response_header: super::connection::ok_header(req.request_header.request_handle),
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
            response_header: super::connection::ok_header(req.request_header.request_handle),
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
                response_header: super::connection::ok_header(req.request_header.request_handle),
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
            response_header: super::connection::ok_header(req.request_header.request_handle),
            results,
            diagnostic_infos: Vec::new(),
        }
    }

    pub fn delete_subscriptions(
        &mut self,
        shared: &Shared,
        req: &DeleteSubscriptionsRequest,
    ) -> StatusCodesResponse {
        let counters = shared.lock().counters.clone();
        let results = req
            .subscription_ids
            .iter()
            .map(|id| {
                if let Some(sub) = self.subs.remove(id) {
                    counters.subscriptions_open.fetch_sub(1, Ordering::Relaxed);
                    counters
                        .monitored_items_open
                        .fetch_sub(sub.items.len() as i64, Ordering::Relaxed);
                    StatusCode::GOOD
                } else {
                    StatusCode::BAD_SUBSCRIPTION_ID_INVALID
                }
            })
            .collect();
        StatusCodesResponse {
            response_header: super::connection::ok_header(req.request_header.request_handle),
            results,
            diagnostic_infos: Vec::new(),
        }
    }

    pub fn set_publishing_mode(&mut self, req: &SetPublishingModeRequest) -> StatusCodesResponse {
        let results = req
            .subscription_ids
            .iter()
            .map(|id| match self.subs.get_mut(id) {
                Some(sub) => {
                    sub.publishing_enabled = req.publishing_enabled;
                    StatusCode::GOOD
                }
                None => StatusCode::BAD_SUBSCRIPTION_ID_INVALID,
            })
            .collect();
        StatusCodesResponse {
            response_header: super::connection::ok_header(req.request_header.request_handle),
            results,
            diagnostic_infos: Vec::new(),
        }
    }

    #[must_use]
    pub fn republish(&self, req: &RepublishRequest) -> RepublishResponse {
        let msg = self
            .subs
            .get(&req.subscription_id)
            .and_then(|s| s.sent_messages.get(&req.retransmit_sequence_number))
            .cloned()
            .unwrap_or_else(|| NotificationMessage {
                sequence_number: req.retransmit_sequence_number,
                publish_time: DateTime::now(),
                notification_data: Vec::new(),
            });
        RepublishResponse {
            response_header: super::connection::ok_header(req.request_header.request_handle),
            notification_message: msg,
        }
    }

    pub fn clear_all(&mut self, shared: &Shared) {
        let counters = shared.lock().counters.clone();
        for (_, sub) in self.subs.drain() {
            counters.subscriptions_open.fetch_sub(1, Ordering::Relaxed);
            counters
                .monitored_items_open
                .fetch_sub(sub.items.len() as i64, Ordering::Relaxed);
        }
    }

    pub async fn publish(
        &mut self,
        shared: &Shared,
        req: &PublishRequest,
        shutdown: &mut watch::Receiver<bool>,
    ) -> Result<PublishResponse, StatusCode> {
        let counters = shared.lock().counters.clone();
        counters.publish_requests.fetch_add(1, Ordering::Relaxed);

        let ack_results: Vec<StatusCode> = req
            .subscription_acknowledgements
            .iter()
            .map(|ack| match self.subs.get_mut(&ack.subscription_id) {
                Some(sub) => {
                    sub.sent_messages.remove(&ack.sequence_number);
                    StatusCode::GOOD
                }
                None => StatusCode::BAD_SUBSCRIPTION_ID_INVALID,
            })
            .collect();

        if self.subs.is_empty() {
            return Err(StatusCode::BAD_SUBSCRIPTION_ID_INVALID);
        }

        let (sub_id, interval_ms, keepalive_ms) = {
            let (&id, sub) = self
                .subs
                .iter()
                .next()
                .ok_or(StatusCode::BAD_SUBSCRIPTION_ID_INVALID)?;
            let iv = sub.publish_interval_ms.max(10.0);
            let ka = iv * f64::from(sub.max_keep_alive.max(1));
            (id, iv, ka.min(30_000.0))
        };

        let notify = shared.lock().node_notify.clone();
        let deadline = tokio::time::Instant::now() + Duration::from_secs_f64(keepalive_ms / 1000.0);
        let min_step = Duration::from_secs_f64((interval_ms / 1000.0).min(0.05));

        loop {
            let changes = self.collect_changes(shared, sub_id);
            if !changes.is_empty() {
                let sub = self
                    .subs
                    .get_mut(&sub_id)
                    .ok_or(StatusCode::BAD_SUBSCRIPTION_ID_INVALID)?;
                let seq = sub.next_seq;
                sub.next_seq = sub.next_seq.wrapping_add(1).max(1);
                let count = changes.len() as u64;
                let msg = NotificationMessage {
                    sequence_number: seq,
                    publish_time: DateTime::now(),
                    notification_data: vec![ExtensionObject::data_change(changes)],
                };
                if sub.sent_messages.len() > 64 {
                    sub.sent_messages.clear();
                }
                sub.sent_messages.insert(seq, msg.clone());
                counters.notifications_sent.fetch_add(1, Ordering::Relaxed);
                counters
                    .delivered_values
                    .fetch_add(count, Ordering::Relaxed);
                return Ok(PublishResponse {
                    response_header: super::connection::ok_header(
                        req.request_header.request_handle,
                    ),
                    subscription_id: sub_id,
                    available_sequence_numbers: sub.sent_messages.keys().copied().collect(),
                    more_notifications: false,
                    notification_message: msg,
                    results: ack_results,
                    diagnostic_infos: Vec::new(),
                });
            }

            let now = tokio::time::Instant::now();
            if now >= deadline {
                let sub = self
                    .subs
                    .get(&sub_id)
                    .ok_or(StatusCode::BAD_SUBSCRIPTION_ID_INVALID)?;
                return Ok(PublishResponse {
                    response_header: super::connection::ok_header(
                        req.request_header.request_handle,
                    ),
                    subscription_id: sub_id,
                    available_sequence_numbers: sub.sent_messages.keys().copied().collect(),
                    more_notifications: false,
                    notification_message: NotificationMessage {
                        sequence_number: sub.next_seq,
                        publish_time: DateTime::now(),
                        notification_data: Vec::new(),
                    },
                    results: ack_results,
                    diagnostic_infos: Vec::new(),
                });
            }

            let wait = (deadline - now).min(min_step);
            tokio::select! {
                () = notify.notified() => {}
                () = tokio::time::sleep(wait) => {}
                _ = shutdown.changed() => return Err(StatusCode::BAD_SESSION_CLOSED),
            }
        }
    }

    fn collect_changes(&mut self, shared: &Shared, sub_id: u32) -> Vec<MonitoredItemNotification> {
        let Some(sub) = self.subs.get_mut(&sub_id) else {
            return Vec::new();
        };
        if !sub.publishing_enabled {
            return Vec::new();
        }
        let app = shared.lock();
        let slab = app.bulk.read().unwrap_or_else(PoisonError::into_inner);
        let now = DateTime::now();
        let mut out = Vec::new();

        for item in sub.items.values_mut() {
            match item.target {
                ItemTarget::Point(pid) => {
                    let ver = app.versions.get(&pid).copied().unwrap_or(1);
                    if ver > item.last_version {
                        if let Some(p) = app.config.find_by_id(pid) {
                            let ts = app.updated_at.get(&pid).copied().unwrap_or(now);
                            out.push(MonitoredItemNotification {
                                client_handle: item.client_handle,
                                value: DataValue {
                                    value: Some(p.data.value.to_variant(p.data.data_type)),
                                    status: Some(p.data.quality.status_code()),
                                    source_timestamp: Some(ts),
                                    server_timestamp: Some(now),
                                },
                            });
                            item.last_version = ver;
                        }
                    }
                }
                ItemTarget::Bulk(idx) => {
                    if let (Some(&ver), Some(&val)) = (slab.versions.get(idx), slab.values.get(idx))
                    {
                        if ver > item.last_version {
                            out.push(MonitoredItemNotification {
                                client_handle: item.client_handle,
                                value: DataValue {
                                    value: Some(Variant::Double(val)),
                                    status: Some(StatusCode::GOOD),
                                    source_timestamp: Some(slab.updated_at),
                                    server_timestamp: Some(now),
                                },
                            });
                            item.last_version = ver;
                        }
                    }
                }
                ItemTarget::ServerTime => {
                    if item.last_version == 0 {
                        out.push(MonitoredItemNotification {
                            client_handle: item.client_handle,
                            value: DataValue {
                                value: Some(Variant::DateTime(now)),
                                status: Some(StatusCode::GOOD),
                                source_timestamp: Some(now),
                                server_timestamp: Some(now),
                            },
                        });
                        item.last_version = 1;
                    }
                }
            }
        }
        out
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
