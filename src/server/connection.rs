use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::sync::watch;
use ua_wire::crypto::{
    asym_open, decrypt_password, derive_keys, nonce, public_key, sign_rsa_sha256, split_protected,
    thumbprint, verify_rsa_sha256, Identity, Mode, Protect, RsaPublicKey, Sym, NONCE_LEN,
    POLICY_BASIC256SHA256, SIGNATURE_ALGORITHM,
};
use ua_wire::services::{
    ids, ActivateSessionRequest, ActivateSessionResponse, ApplicationDescription,
    BrowseNextRequest, BrowseRequest, BrowseResponse, ChannelSecurityToken, CloseSessionRequest,
    CloseSessionResponse, CreateMonitoredItemsRequest, CreateSessionRequest, CreateSessionResponse,
    CreateSubscriptionRequest, DeleteMonitoredItemsRequest, DeleteSubscriptionsRequest,
    DiagnosticInfo, EndpointDescription, FindServersRequest, FindServersResponse,
    GetEndpointsRequest, GetEndpointsResponse, ModifyMonitoredItemsRequest,
    ModifySubscriptionRequest, OpenSecureChannelRequest, OpenSecureChannelResponse, PublishRequest,
    ReadRequest, ReadResponse, RepublishRequest, ResponseHeader, ServiceFault,
    SetPublishingModeRequest, SignatureData, TranslateBrowsePathsToNodeIdsRequest,
    TranslateBrowsePathsToNodeIdsResponse, UserNameIdentityToken, UserTokenPolicy, WriteRequest,
    WriteResponse,
};
use ua_wire::uacp::{self, Acknowledge, MAX_HANDSHAKE_FRAME};
use ua_wire::uasc::{self, AsymmetricHeader, CHUNK_HEADER_SIZE, SECURITY_POLICY_NONE};
use ua_wire::{
    DateTime, Decoder, Encoder, ExtensionBody, ExtensionObject, LocalizedText, NodeId, StatusCode,
};

use super::address_space;
use super::subscription::SubManager;
use crate::control;
use crate::state::Shared;

const TRANSPORT_PROFILE: &str = "http://opcfoundation.org/UA-Profile/Transport/uatcp-uasc-uabinary";
static NEXT_CHANNEL_ID: AtomicU32 = AtomicU32::new(1);
static NEXT_SESSION_ID: AtomicU32 = AtomicU32::new(1);

struct SecChan {
    mode: Mode,
    client_cert: Vec<u8>,
    client_pk: RsaPublicKey,
    send: Option<Sym>,
    recv: HashMap<u32, Sym>,
}

pub async fn serve_client(
    mut stream: TcpStream,
    shared: Shared,
    mut shutdown: watch::Receiver<bool>,
) {
    let counters = shared.lock().counters.clone();
    counters.connections_open.fetch_add(1, Ordering::Relaxed);
    let _ = stream.set_nodelay(true);

    let local_addr = stream
        .local_addr()
        .map_or_else(|_| "127.0.0.1:4840".to_owned(), |a| a.to_string());
    let endpoint_url = format!("opc.tcp://{local_addr}");

    let res = run_connection(&mut stream, &shared, &endpoint_url, &mut shutdown).await;
    if let Err(err) = res {
        tracing::debug!(error = %err, "client connection closed");
    }
    counters.connections_open.fetch_sub(1, Ordering::Relaxed);
}

async fn run_connection(
    stream: &mut TcpStream,
    shared: &Shared,
    endpoint_url: &str,
    shutdown: &mut watch::Receiver<bool>,
) -> Result<(), String> {
    let hel_raw = tokio::select! {
        r = uacp::read_frame(stream, MAX_HANDSHAKE_FRAME) => r.map_err(|e| e.to_string())?,
        _ = shutdown.changed() => return Ok(()),
    };
    if uacp::kind(&hel_raw).map_err(|e| e.to_string())? != uacp::HELLO {
        return Err("expected HEL".into());
    }
    let hello = uacp::decode_hello(hel_raw.get(uacp::HEADER_SIZE..).unwrap_or_default())
        .map_err(|e| e.to_string())?;
    let max_recv = hello
        .receive_buffer_size
        .clamp(uacp::MIN_BUFFER_SIZE, 262_144) as usize;
    let ack = Acknowledge {
        receive_buffer_size: 65_536,
        send_buffer_size: 65_536,
        max_message_size: 4_194_304,
        max_chunk_count: 64,
    };
    stream
        .write_all(&uacp::encode_acknowledge(&ack).map_err(|e| e.to_string())?)
        .await
        .map_err(|e| e.to_string())?;

    let mut conn = Conn {
        shared: shared.clone(),
        endpoint_url: endpoint_url.to_owned(),
        channel_id: 0,
        token_id: 0,
        prev_token: None,
        next_seq: 1,
        client_max_chunk: max_recv,
        chan: None,
        session_nonce: None,
        session_active: false,
        subs: SubManager::default(),
    };

    let mut assembled = Vec::new();
    let mut active_req_id = 0u32;

    loop {
        let raw = tokio::select! {
            r = uacp::read_frame(stream, 262_144) => match r {
                Ok(f) => f,
                Err(_) => break,
            },
            _ = shutdown.changed() => break,
        };
        let hdr = uasc::decode_header(&raw).map_err(|e| e.to_string())?;
        if hdr.kind == uacp::HELLO {
            continue;
        }
        if hdr.kind == uasc::CLO {
            break;
        }
        if hdr.kind == uasc::OPN {
            let payload = raw.get(CHUNK_HEADER_SIZE..).unwrap_or_default();
            let (asym_hdr, hdr_len) =
                uasc::decode_asymmetric(payload).map_err(|e| e.to_string())?;
            let inner = if asym_hdr.policy_uri == POLICY_BASIC256SHA256 {
                let id = conn.identity()?;
                let client_cert = asym_hdr
                    .sender_certificate
                    .clone()
                    .ok_or("missing client certificate")?;
                if asym_hdr.receiver_thumbprint.as_deref() != Some(&id.thumbprint[..]) {
                    return Err("server certificate thumbprint mismatch".into());
                }
                let client_pk = public_key(&client_cert).map_err(|e| e.to_string())?;
                let plain = asym_open(&id, &client_pk, &raw, CHUNK_HEADER_SIZE + hdr_len)
                    .map_err(|e| e.to_string())?;
                conn.chan = Some(SecChan {
                    mode: Mode::Sign,
                    client_cert,
                    client_pk,
                    send: None,
                    recv: HashMap::new(),
                });
                plain
            } else if asym_hdr.policy_uri == SECURITY_POLICY_NONE {
                payload.get(hdr_len..).unwrap_or_default().to_vec()
            } else {
                return Err(format!("unsupported policy: {}", asym_hdr.policy_uri));
            };

            let (_, req_id, body) = uasc::parse_sequence(&inner).map_err(|e| e.to_string())?;
            let (type_id, msg_bytes) = split_type(body)?;
            if type_id != ids::OPEN_SECURE_CHANNEL_REQUEST {
                return Err("expected OpenSecureChannelRequest".into());
            }
            let req: OpenSecureChannelRequest =
                uacp::decode_body(msg_bytes).map_err(|e| e.to_string())?;
            let resp = conn.open_secure_channel(&req)?;
            let encoded = encode_service(ids::OPEN_SECURE_CHANNEL_RESPONSE, &resp)?;
            conn.write_opn(stream, req_id, &encoded).await?;
            continue;
        }

        if hdr.kind != uasc::MSG {
            continue;
        }
        let payload = raw.get(CHUNK_HEADER_SIZE..).unwrap_or_default();
        let (token, after_token) = uasc::parse_token(payload).map_err(|e| e.to_string())?;
        let inner = if let Some(chan) = &conn.chan {
            let sym = chan.recv.get(&token).ok_or("unknown security token")?;
            sym.open(&raw, CHUNK_HEADER_SIZE + 4)
                .map_err(|e| e.to_string())?
        } else {
            after_token.to_vec()
        };
        let (_, req_id, body) = uasc::parse_sequence(&inner).map_err(|e| e.to_string())?;
        if assembled.is_empty() {
            active_req_id = req_id;
        }
        assembled.extend_from_slice(body);
        if hdr.chunk == uasc::CHUNK_CONTINUE {
            continue;
        }
        if hdr.chunk == uasc::CHUNK_ABORT {
            assembled.clear();
            continue;
        }

        let full_body = std::mem::take(&mut assembled);
        let resp_bytes = conn
            .dispatch_service(active_req_id, &full_body, shutdown)
            .await?;
        conn.write_msg(stream, active_req_id, &resp_bytes).await?;
    }

    conn.cleanup();
    Ok(())
}

struct Conn {
    shared: Shared,
    endpoint_url: String,
    channel_id: u32,
    token_id: u32,
    prev_token: Option<u32>,
    next_seq: u32,
    client_max_chunk: usize,
    chan: Option<SecChan>,
    session_nonce: Option<Vec<u8>>,
    session_active: bool,
    subs: SubManager,
}

impl Conn {
    fn identity(&self) -> Result<Arc<Identity>, String> {
        self.shared
            .lock()
            .identity
            .clone()
            .ok_or_else(|| "sertifikat server belum tersedia".to_owned())
    }

    fn cleanup(&mut self) {
        self.subs.clear_all(&self.shared);
        if self.session_active {
            self.shared
                .lock()
                .counters
                .sessions_active
                .fetch_sub(1, Ordering::Relaxed);
            self.session_active = false;
        }
    }

    fn open_secure_channel(
        &mut self,
        req: &OpenSecureChannelRequest,
    ) -> Result<OpenSecureChannelResponse, String> {
        if self.channel_id == 0 {
            self.channel_id = NEXT_CHANNEL_ID.fetch_add(1, Ordering::Relaxed);
        }
        self.prev_token = (self.token_id != 0).then_some(self.token_id);
        self.token_id = self.token_id.wrapping_add(1).max(1);

        let server_nonce = if let Some(chan) = &mut self.chan {
            chan.mode = Mode::from_wire(req.security_mode).ok_or("invalid security mode")?;
            let client_nonce = req
                .client_nonce
                .as_deref()
                .filter(|n| n.len() == NONCE_LEN)
                .ok_or("invalid client nonce")?;
            let s_nonce = nonce();
            chan.send = Some(Sym::new(
                derive_keys(client_nonce, &s_nonce).map_err(|e| e.to_string())?,
                chan.mode,
            ));
            chan.recv.insert(
                self.token_id,
                Sym::new(
                    derive_keys(&s_nonce, client_nonce).map_err(|e| e.to_string())?,
                    chan.mode,
                ),
            );
            let curr = self.token_id;
            let prev = self.prev_token;
            chan.recv.retain(|t, _| *t == curr || Some(*t) == prev);
            Some(s_nonce)
        } else {
            None
        };

        Ok(OpenSecureChannelResponse {
            response_header: ok_header(req.request_header.request_handle),
            server_protocol_version: 0,
            security_token: ChannelSecurityToken {
                channel_id: self.channel_id,
                token_id: self.token_id,
                created_at: DateTime::now(),
                revised_lifetime: req.requested_lifetime.max(60_000),
            },
            server_nonce,
        })
    }

    async fn write_opn(
        &mut self,
        stream: &mut TcpStream,
        req_id: u32,
        body: &[u8],
    ) -> Result<(), String> {
        if let Some(chan) = &self.chan {
            let id = self.identity()?;
            let hdr = uasc::encode_asymmetric(&AsymmetricHeader {
                policy_uri: POLICY_BASIC256SHA256.to_owned(),
                sender_certificate: Some(id.cert_der.clone()),
                receiver_thumbprint: Some(thumbprint(&chan.client_cert).to_vec()),
            })
            .map_err(|e| e.to_string())?;
            let (chunks, next) = split_protected(
                &Protect::Asym(&id, &chan.client_pk),
                uasc::OPN,
                self.channel_id,
                &hdr,
                self.next_seq,
                req_id,
                body,
                self.client_max_chunk,
            )
            .map_err(|e| e.to_string())?;
            for c in &chunks {
                stream.write_all(c).await.map_err(|e| e.to_string())?;
            }
            self.next_seq = next;
        } else {
            let hdr =
                uasc::encode_asymmetric(&AsymmetricHeader::none()).map_err(|e| e.to_string())?;
            let (chunks, next) = uasc::split_message(
                uasc::OPN,
                self.channel_id,
                &hdr,
                self.next_seq,
                req_id,
                body,
                self.client_max_chunk,
            )
            .map_err(|e| e.to_string())?;
            for c in &chunks {
                stream.write_all(c).await.map_err(|e| e.to_string())?;
            }
            self.next_seq = next;
        }
        Ok(())
    }

    async fn write_msg(
        &mut self,
        stream: &mut TcpStream,
        req_id: u32,
        body: &[u8],
    ) -> Result<(), String> {
        if let Some(chan) = &self.chan {
            let send = chan.send.as_ref().ok_or("missing symmetric send key")?;
            let sec = self.token_id.to_le_bytes();
            let (chunks, next) = split_protected(
                &Protect::Sym(send),
                uasc::MSG,
                self.channel_id,
                &sec,
                self.next_seq,
                req_id,
                body,
                self.client_max_chunk,
            )
            .map_err(|e| e.to_string())?;
            for c in &chunks {
                stream.write_all(c).await.map_err(|e| e.to_string())?;
            }
            self.next_seq = next;
        } else {
            let sec = self.token_id.to_le_bytes();
            let (chunks, next) = uasc::split_message(
                uasc::MSG,
                self.channel_id,
                &sec,
                self.next_seq,
                req_id,
                body,
                self.client_max_chunk,
            )
            .map_err(|e| e.to_string())?;
            for c in &chunks {
                stream.write_all(c).await.map_err(|e| e.to_string())?;
            }
            self.next_seq = next;
        }
        Ok(())
    }

    async fn dispatch_service(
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

    fn app_desc(&self) -> ApplicationDescription {
        let app = self.shared.lock();
        let s = &app.config.settings;
        ApplicationDescription {
            application_uri: s.application_uri.clone(),
            product_uri: s.application_uri.clone(),
            application_name: LocalizedText::new(&s.application_name),
            application_type: 0,
            gateway_server_uri: String::new(),
            discovery_profile_uri: String::new(),
            discovery_urls: vec![self.endpoint_url.clone()],
        }
    }

    fn endpoints(&self) -> Vec<EndpointDescription> {
        let (allow_anon, has_pw, sec_256, cert_der) = {
            let app = self.shared.lock();
            (
                app.config.settings.allow_anonymous,
                !app.config.settings.password.is_empty(),
                app.config.settings.security_basic256sha256,
                app.identity.as_ref().map(|i| i.cert_der.clone()),
            )
        };
        let mut tokens = Vec::new();
        if allow_anon {
            tokens.push(UserTokenPolicy {
                policy_id: "anonymous".to_owned(),
                token_type: 0,
                ..UserTokenPolicy::default()
            });
        }
        if has_pw || !allow_anon {
            tokens.push(UserTokenPolicy {
                policy_id: "username".to_owned(),
                token_type: 1,
                security_policy_uri: if sec_256 && cert_der.is_some() {
                    POLICY_BASIC256SHA256.to_owned()
                } else {
                    SECURITY_POLICY_NONE.to_owned()
                },
                ..UserTokenPolicy::default()
            });
        }
        let server = self.app_desc();
        let mut list = vec![EndpointDescription {
            endpoint_url: self.endpoint_url.clone(),
            server: server.clone(),
            server_certificate: cert_der.clone(),
            security_mode: 1,
            security_policy_uri: SECURITY_POLICY_NONE.to_owned(),
            user_identity_tokens: tokens.clone(),
            transport_profile_uri: TRANSPORT_PROFILE.to_owned(),
            security_level: 1,
        }];
        if sec_256 && cert_der.is_some() {
            for (mode, level) in [(Mode::Sign, 2), (Mode::SignAndEncrypt, 3)] {
                list.push(EndpointDescription {
                    endpoint_url: self.endpoint_url.clone(),
                    server: server.clone(),
                    server_certificate: cert_der.clone(),
                    security_mode: mode.wire(),
                    security_policy_uri: POLICY_BASIC256SHA256.to_owned(),
                    user_identity_tokens: tokens.clone(),
                    transport_profile_uri: TRANSPORT_PROFILE.to_owned(),
                    security_level: level,
                });
            }
        }
        list
    }

    fn find_servers(&self, req: &FindServersRequest) -> FindServersResponse {
        FindServersResponse {
            response_header: ok_header(req.request_header.request_handle),
            servers: vec![self.app_desc()],
        }
    }

    fn get_endpoints(&self, req: &GetEndpointsRequest) -> GetEndpointsResponse {
        GetEndpointsResponse {
            response_header: ok_header(req.request_header.request_handle),
            endpoints: self.endpoints(),
        }
    }

    fn create_session(
        &mut self,
        req: &CreateSessionRequest,
    ) -> Result<CreateSessionResponse, StatusCode> {
        let s_nonce = nonce();
        self.session_nonce = Some(s_nonce.clone());
        let (server_certificate, signature) = if let Some(chan) = &self.chan {
            let client_cert = req
                .client_certificate
                .as_deref()
                .filter(|c| *c == chan.client_cert.as_slice())
                .ok_or(StatusCode::BAD_SECURITY_CHECKS_FAILED)?;
            let client_nonce = req
                .client_nonce
                .as_deref()
                .filter(|n| n.len() >= NONCE_LEN)
                .ok_or(StatusCode::BAD_NONCE_INVALID)?;
            let id = self
                .shared
                .lock()
                .identity
                .clone()
                .ok_or(StatusCode::BAD_SECURITY_CHECKS_FAILED)?;
            let mut data = client_cert.to_vec();
            data.extend_from_slice(client_nonce);
            let sig =
                sign_rsa_sha256(&id, &data).map_err(|_| StatusCode::BAD_SECURITY_CHECKS_FAILED)?;
            (
                Some(id.cert_der.clone()),
                SignatureData {
                    algorithm: SIGNATURE_ALGORITHM.to_owned(),
                    signature: Some(sig),
                },
            )
        } else {
            (None, SignatureData::default())
        };

        let sid = NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed);
        let timeout =
            if req.requested_session_timeout.is_finite() && req.requested_session_timeout > 0.0 {
                req.requested_session_timeout
            } else {
                30_000.0
            };
        Ok(CreateSessionResponse {
            response_header: ok_header(req.request_header.request_handle),
            session_id: NodeId::numeric(1, sid),
            authentication_token: NodeId::numeric(1, sid),
            revised_session_timeout: timeout,
            server_nonce: Some(s_nonce),
            server_certificate,
            server_endpoints: self.endpoints(),
            server_software_certificates: Vec::new(),
            server_signature: signature,
            max_request_message_size: 0,
        })
    }

    fn activate_session(
        &mut self,
        req: &ActivateSessionRequest,
    ) -> Result<ActivateSessionResponse, StatusCode> {
        if let Some(chan) = &self.chan {
            let id = self
                .shared
                .lock()
                .identity
                .clone()
                .ok_or(StatusCode::BAD_SECURITY_CHECKS_FAILED)?;
            let s_nonce = self
                .session_nonce
                .as_deref()
                .ok_or(StatusCode::BAD_SECURITY_CHECKS_FAILED)?;
            let mut data = id.cert_der.clone();
            data.extend_from_slice(s_nonce);
            verify_rsa_sha256(
                &chan.client_pk,
                &data,
                req.client_signature
                    .signature
                    .as_deref()
                    .unwrap_or_default(),
            )
            .map_err(|_| StatusCode::BAD_APPLICATION_SIGNATURE_INVALID)?;
        }

        self.verify_identity(&req.user_identity_token)?;
        if !self.session_active {
            self.session_active = true;
            let mut app = self.shared.lock();
            app.counters.sessions_active.fetch_add(1, Ordering::Relaxed);
            app.log(
                true,
                "session",
                format!("Sesi OPC UA aktif ({})", self.endpoint_url),
            );
        }
        Ok(ActivateSessionResponse {
            response_header: ok_header(req.request_header.request_handle),
            server_nonce: None,
            results: Vec::new(),
            diagnostic_infos: Vec::new(),
        })
    }

    fn verify_identity(&self, token: &ExtensionObject) -> Result<(), StatusCode> {
        let (allow_anon, want_user, want_pw, id) = {
            let app = self.shared.lock();
            (
                app.config.settings.allow_anonymous,
                app.config.settings.username.clone(),
                app.config.settings.password.clone(),
                app.identity.clone(),
            )
        };
        match token.type_id.ns0_numeric() {
            Some(ids::ANONYMOUS_IDENTITY_TOKEN) => {
                if allow_anon {
                    Ok(())
                } else {
                    self.shared.lock().log(
                        false,
                        "session",
                        "Autentikasi Anonymous ditolak (dinonaktifkan)",
                    );
                    Err(StatusCode::BAD_USER_ACCESS_DENIED)
                }
            }
            Some(ids::USERNAME_IDENTITY_TOKEN) => {
                let ExtensionBody::Binary(bytes) = &token.body else {
                    return Err(StatusCode::BAD_IDENTITY_TOKEN_INVALID);
                };
                let ut: UserNameIdentityToken =
                    uacp::decode_body(bytes).map_err(|_| StatusCode::BAD_IDENTITY_TOKEN_INVALID)?;
                let raw_pw = ut.password.unwrap_or_default();
                let pw = if ut.encryption_algorithm.is_empty() {
                    String::from_utf8(raw_pw).map_err(|_| StatusCode::BAD_IDENTITY_TOKEN_INVALID)?
                } else {
                    let id = id.ok_or(StatusCode::BAD_IDENTITY_TOKEN_REJECTED)?;
                    decrypt_password(
                        &id,
                        &raw_pw,
                        &ut.encryption_algorithm,
                        self.session_nonce.as_deref(),
                    )
                    .map_err(|_| StatusCode::BAD_IDENTITY_TOKEN_REJECTED)?
                };
                if ut.user_name == want_user && pw == want_pw {
                    Ok(())
                } else {
                    self.shared.lock().log(
                        false,
                        "session",
                        format!("Login username '{}' ditolak", ut.user_name),
                    );
                    Err(StatusCode::BAD_USER_ACCESS_DENIED)
                }
            }
            _ => {
                if allow_anon && token.type_id == NodeId::NULL {
                    Ok(())
                } else {
                    Err(StatusCode::BAD_IDENTITY_TOKEN_INVALID)
                }
            }
        }
    }
}

#[must_use]
pub fn ok_header(request_handle: u32) -> ResponseHeader {
    ResponseHeader {
        timestamp: DateTime::now(),
        request_handle,
        service_result: StatusCode::GOOD,
        service_diagnostics: DiagnosticInfo,
        string_table: Vec::new(),
        additional_header: ExtensionObject::default(),
    }
}

fn split_type(body: &[u8]) -> Result<(u32, &[u8]), String> {
    let mut r = Decoder::new(body);
    let type_id: NodeId = r.read().map_err(|e| e.to_string())?;
    let id = type_id
        .ns0_numeric()
        .ok_or_else(|| format!("non-ns0 service id: {type_id}"))?;
    Ok((id, body.get(r.position()..).unwrap_or_default()))
}

fn encode_service<T: ua_wire::Encode>(type_id: u32, msg: &T) -> Result<Vec<u8>, String> {
    let mut w = Encoder::new();
    w.write(&NodeId::numeric(0, type_id));
    w.write(msg);
    w.finish().map_err(|e| e.to_string())
}

fn fault(request_handle: u32, status: StatusCode) -> Result<Vec<u8>, String> {
    let mut hdr = ok_header(request_handle);
    hdr.service_result = status;
    encode_service(
        ids::SERVICE_FAULT,
        &ServiceFault {
            response_header: hdr,
        },
    )
}
