mod monitored;
mod publish;

use std::collections::HashMap;
use std::sync::atomic::Ordering;

use ua_wire::services::{
    CreateSubscriptionRequest, CreateSubscriptionResponse, DeleteSubscriptionsRequest,
    ModifySubscriptionRequest, ModifySubscriptionResponse, NotificationMessage, RepublishRequest,
    RepublishResponse, SetPublishingModeRequest, StatusCodesResponse,
};
use ua_wire::{DateTime, StatusCode};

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
}
