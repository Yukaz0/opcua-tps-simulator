use std::sync::atomic::Ordering;
use std::sync::PoisonError;
use std::time::Duration;

use tokio::sync::watch;
use ua_wire::services::{
    MonitoredItemNotification, NotificationMessage, PublishRequest, PublishResponse,
};
use ua_wire::{DataValue, DateTime, ExtensionObject, StatusCode, Variant};

use super::{ItemTarget, SubManager};
use crate::server::connection::ok_header;
use crate::state::Shared;

impl SubManager {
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
                    response_header: ok_header(req.request_header.request_handle),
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
                    response_header: ok_header(req.request_header.request_handle),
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
