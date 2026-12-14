#![allow(clippy::expect_used)]

use std::future::IntoFuture;
use std::time::Duration;

use simulator_opcua_tps::model::sample::default_config;
use simulator_opcua_tps::state::Shared;
use simulator_opcua_tps::{server, web};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use ua_wire::crypto::{
    asym_seal, derive_keys, nonce, public_key, sign_rsa_sha256, split_protected, thumbprint,
    Identity, Mode, Protect, Sym, POLICY_BASIC256SHA256, SIGNATURE_ALGORITHM,
};
use ua_wire::services::{
    attr, ids, ActivateSessionRequest, ApplicationDescription, BrowseDescription, BrowseRequest,
    CreateMonitoredItemsRequest, CreateSessionRequest, CreateSubscriptionRequest,
    GetEndpointsRequest, MonitoredItemCreateRequest, MonitoringParameters,
    OpenSecureChannelRequest, PublishRequest, ReadRequest, ReadValueId, RequestHeader,
    SignatureData, UserNameIdentityToken, ViewDescription, WriteRequest, WriteValue,
};
use ua_wire::uacp::{self, Hello, MAX_HANDSHAKE_FRAME};
use ua_wire::uasc::{self, AsymmetricHeader, CHUNK_HEADER_SIZE};
use ua_wire::{
    DataValue, DateTime, Decoder, Encoder, ExtensionObject, NodeId, StatusCode, Variant,
};

async fn http_req(addr: &str, method: &str, path: &str, body: &str) -> String {
    let mut s = TcpStream::connect(addr).await.expect("http connect");
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).await.expect("http write");
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).await.expect("http read");
    String::from_utf8_lossy(&buf).into_owned()
}

struct TestClient {
    stream: TcpStream,
    channel_id: u32,
    token_id: u32,
    seq: u32,
    req_id: u32,
    auth_token: NodeId,
    sym_send: Option<Sym>,
    sym_recv: Option<Sym>,
}

impl TestClient {
    async fn connect(addr: &str) -> Self {
        let mut stream = TcpStream::connect(addr).await.expect("tcp connect");
        let hel = Hello {
            receive_buffer_size: 65_536,
            send_buffer_size: 65_536,
            max_message_size: 4_194_304,
            max_chunk_count: 64,
            endpoint_url: format!("opc.tcp://{addr}"),
        };
        stream
            .write_all(&uacp::encode_hello(&hel).expect("hello"))
            .await
            .expect("send hel");
        let raw = uacp::read_frame(&mut stream, MAX_HANDSHAKE_FRAME)
            .await
            .expect("read ack");
        assert_eq!(uacp::kind(&raw).expect("kind"), uacp::ACKNOWLEDGE);
        Self {
            stream,
            channel_id: 0,
            token_id: 0,
            seq: 1,
            req_id: 1,
            auth_token: NodeId::NULL,
            sym_send: None,
            sym_recv: None,
        }
    }

    fn header(&self) -> RequestHeader {
        RequestHeader {
            authentication_token: self.auth_token.clone(),
            timestamp: DateTime::now(),
            request_handle: self.req_id,
            timeout_hint: 5000,
            ..RequestHeader::default()
        }
    }

    async fn open_none(&mut self) {
        let req = OpenSecureChannelRequest {
            request_header: self.header(),
            client_protocol_version: 0,
            request_type: 0,
            security_mode: 1,
            client_nonce: None,
            requested_lifetime: 60_000,
        };
        let body = encode_svc(ids::OPEN_SECURE_CHANNEL_REQUEST, &req);
        let hdr = uasc::encode_asymmetric(&AsymmetricHeader::none()).expect("asym");
        let (chunks, next) =
            uasc::split_message(uasc::OPN, 0, &hdr, self.seq, self.req_id, &body, 65_536)
                .expect("split");
        self.seq = next;
        self.req_id += 1;
        for c in chunks {
            self.stream.write_all(&c).await.expect("write opn");
        }
        let raw = uacp::read_frame(&mut self.stream, 65_536)
            .await
            .expect("read opn");
        let ch = uasc::decode_header(&raw).expect("hdr");
        self.channel_id = ch.channel_id;
        let payload = &raw[CHUNK_HEADER_SIZE..];
        let (_, hl) = uasc::decode_asymmetric(payload).expect("asym");
        let (_, _, msg) = uasc::parse_sequence(&payload[hl..]).expect("seq");
        let (_, resp_bytes) = split_svc(msg);
        let resp: ua_wire::services::OpenSecureChannelResponse =
            uacp::decode_body(resp_bytes).expect("decode opn resp");
        self.token_id = resp.security_token.token_id;
    }

    async fn call<Req: ua_wire::Encode, Resp: ua_wire::Decode>(
        &mut self,
        req_id_num: u32,
        req: &Req,
    ) -> Resp {
        let body = encode_svc(req_id_num, req);
        let sec = self.token_id.to_le_bytes();
        let req_id = self.req_id;
        self.req_id += 1;
        if let Some(send) = &self.sym_send {
            let (chunks, next) = split_protected(
                &Protect::Sym(send),
                uasc::MSG,
                self.channel_id,
                &sec,
                self.seq,
                req_id,
                &body,
                65_536,
            )
            .expect("split protected");
            self.seq = next;
            for c in chunks {
                self.stream.write_all(&c).await.expect("write msg");
            }
        } else {
            let (chunks, next) = uasc::split_message(
                uasc::MSG,
                self.channel_id,
                &sec,
                self.seq,
                req_id,
                &body,
                65_536,
            )
            .expect("split msg");
            self.seq = next;
            for c in chunks {
                self.stream.write_all(&c).await.expect("write msg");
            }
        }
        let raw = uacp::read_frame(&mut self.stream, 262_144)
            .await
            .expect("read msg");
        let payload = &raw[CHUNK_HEADER_SIZE..];
        let (tok, after) = uasc::parse_token(payload).expect("tok");
        assert_eq!(tok, self.token_id);
        let inner = if let Some(recv) = &self.sym_recv {
            recv.open(&raw, CHUNK_HEADER_SIZE + 4).expect("sym open")
        } else {
            after.to_vec()
        };
        let (_, _, msg) = uasc::parse_sequence(&inner).expect("seq");
        let (_, resp_bytes) = split_svc(msg);
        uacp::decode_body(resp_bytes).expect("decode resp")
    }
}

fn encode_svc<T: ua_wire::Encode>(id: u32, msg: &T) -> Vec<u8> {
    let mut w = Encoder::new();
    w.write(&NodeId::numeric(0, id));
    w.write(msg);
    w.finish().expect("encode svc")
}

fn split_svc(body: &[u8]) -> (u32, &[u8]) {
    let mut r = Decoder::new(body);
    let nid: NodeId = r.read().expect("type id");
    (nid.ns0_numeric().expect("ns0"), &body[r.position()..])
}

#[tokio::test]
async fn end_to_end_opcua_and_tps_and_web() {
    let tmp = std::env::temp_dir().join(format!(
        "sim-opcua-it-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_nanos()
    ));
    std::fs::create_dir_all(&tmp).expect("mkdir");
    let data_path = tmp.join("sim.json");

    let mut cfg = default_config();
    cfg.settings.bind_ip = "127.0.0.1".into();
    cfg.settings.port = 0;
    cfg.settings.password = "rahasia123".into();

    let shared = Shared::new(cfg, data_path.clone(), None);
    server::start(&shared).await.expect("start server");
    let port = shared.lock().primary.as_ref().expect("primary").bound_port;
    let addr = format!("127.0.0.1:{port}");

    // 1. Anonymous session on SecurityPolicy#None + GetEndpoints check
    let mut cli = TestClient::connect(&addr).await;
    cli.open_none().await;

    let ep_req = GetEndpointsRequest {
        request_header: cli.header(),
        endpoint_url: format!("opc.tcp://{addr}"),
        ..GetEndpointsRequest::default()
    };
    let ep_resp: ua_wire::services::GetEndpointsResponse =
        cli.call(ids::GET_ENDPOINTS_REQUEST, &ep_req).await;
    assert!(ep_resp.endpoints.len() >= 3);
    assert!(ep_resp
        .endpoints
        .iter()
        .all(|e| !e.endpoint_url.contains("0.0.0.0")));

    let cs_req = CreateSessionRequest {
        request_header: cli.header(),
        client_description: ApplicationDescription::default(),
        endpoint_url: format!("opc.tcp://{addr}"),
        session_name: "it-test".into(),
        requested_session_timeout: 30_000.0,
        ..CreateSessionRequest::default()
    };
    let cs_resp: ua_wire::services::CreateSessionResponse =
        cli.call(ids::CREATE_SESSION_REQUEST, &cs_req).await;
    cli.auth_token = cs_resp.authentication_token;

    let act_req = ActivateSessionRequest {
        request_header: cli.header(),
        user_identity_token: ExtensionObject::anonymous_identity("anonymous"),
        ..ActivateSessionRequest::default()
    };
    let act_resp: ua_wire::services::ActivateSessionResponse =
        cli.call(ids::ACTIVATE_SESSION_REQUEST, &act_req).await;
    assert_eq!(act_resp.response_header.service_result, StatusCode::GOOD);

    // 2. Browse + Dual NodeId parity Read
    let br_req = BrowseRequest {
        request_header: cli.header(),
        view: ViewDescription::default(),
        requested_max_references_per_node: 100,
        nodes_to_browse: vec![BrowseDescription {
            node_id: NodeId::numeric(0, 85),
            ..BrowseDescription::default()
        }],
    };
    let br_resp: ua_wire::services::BrowseResponse = cli.call(ids::BROWSE_REQUEST, &br_req).await;
    assert_ne!(br_resp.results[0].references.len(), 0);

    let rd_req = ReadRequest {
        request_header: cli.header(),
        nodes_to_read: vec![
            ReadValueId {
                node_id: NodeId::numeric(2, 101),
                attribute_id: attr::VALUE,
                ..ReadValueId::default()
            },
            ReadValueId {
                node_id: NodeId::string(2, "CB_INC.Status"),
                attribute_id: attr::VALUE,
                ..ReadValueId::default()
            },
            ReadValueId {
                node_id: NodeId::numeric(0, 2255),
                attribute_id: attr::VALUE,
                ..ReadValueId::default()
            },
        ],
        ..ReadRequest::default()
    };
    let rd_resp: ua_wire::services::ReadResponse = cli.call(ids::READ_REQUEST, &rd_req).await;
    assert_eq!(rd_resp.results[0].value, rd_resp.results[1].value);
    assert_eq!(rd_resp.results[0].value, Some(Variant::Int32(2)));
    assert!(matches!(
        rd_resp.results[2].value,
        Some(Variant::Array { .. })
    ));

    // 3. Write CB_INC.Command = 0 (OPEN) -> intermediate (0) -> OPEN (1)
    let wr_req = WriteRequest {
        request_header: cli.header(),
        nodes_to_write: vec![WriteValue {
            node_id: NodeId::string(2, "CB_INC.Command"),
            attribute_id: attr::VALUE,
            index_range: String::new(),
            value: DataValue::new(Variant::Double(0.0)), // tests numeric coercion too
        }],
    };
    let wr_resp: ua_wire::services::WriteResponse = cli.call(ids::WRITE_REQUEST, &wr_req).await;
    assert_eq!(wr_resp.results[0], StatusCode::GOOD);

    let rd_mid: ua_wire::services::ReadResponse = cli
        .call(
            ids::READ_REQUEST,
            &ReadRequest {
                request_header: cli.header(),
                nodes_to_read: vec![ReadValueId {
                    node_id: NodeId::string(2, "CB_INC.Status"),
                    attribute_id: attr::VALUE,
                    ..ReadValueId::default()
                }],
                ..ReadRequest::default()
            },
        )
        .await;
    assert_eq!(rd_mid.results[0].value, Some(Variant::Int32(0)));
    tokio::time::sleep(Duration::from_millis(1650)).await;
    let rd_end: ua_wire::services::ReadResponse = cli
        .call(
            ids::READ_REQUEST,
            &ReadRequest {
                request_header: cli.header(),
                nodes_to_read: vec![ReadValueId {
                    node_id: NodeId::string(2, "CB_INC.Status"),
                    attribute_id: attr::VALUE,
                    ..ReadValueId::default()
                }],
                ..ReadRequest::default()
            },
        )
        .await;
    assert_eq!(rd_end.results[0].value, Some(Variant::Int32(1)));

    // 4. Local/Remote interlock: set CB_INC.LR = false -> Write rejected with BAD_USER_ACCESS_DENIED
    let lr_wr = WriteRequest {
        request_header: cli.header(),
        nodes_to_write: vec![WriteValue {
            node_id: NodeId::string(2, "CB_INC.LR"),
            attribute_id: attr::VALUE,
            index_range: String::new(),
            value: DataValue::new(Variant::Boolean(false)),
        }],
    };
    let lr_resp: ua_wire::services::WriteResponse = cli.call(ids::WRITE_REQUEST, &lr_wr).await;
    assert_eq!(lr_resp.results[0], StatusCode::GOOD);

    let blocked_wr: ua_wire::services::WriteResponse = cli
        .call(
            ids::WRITE_REQUEST,
            &WriteRequest {
                request_header: cli.header(),
                nodes_to_write: vec![WriteValue {
                    node_id: NodeId::string(2, "CB_INC.Command"),
                    attribute_id: attr::VALUE,
                    index_range: String::new(),
                    value: DataValue::new(Variant::Int32(1)),
                }],
            },
        )
        .await;
    assert_eq!(blocked_wr.results[0], StatusCode::BAD_USER_ACCESS_DENIED);

    // 5. TapPosition -> VoltageRatio update
    let tap_wr: ua_wire::services::WriteResponse = cli
        .call(
            ids::WRITE_REQUEST,
            &WriteRequest {
                request_header: cli.header(),
                nodes_to_write: vec![WriteValue {
                    node_id: NodeId::string(2, "TR1.TapPosition"),
                    attribute_id: attr::VALUE,
                    index_range: String::new(),
                    value: DataValue::new(Variant::Int32(11)),
                }],
            },
        )
        .await;
    assert_eq!(tap_wr.results[0], StatusCode::GOOD);
    tokio::time::sleep(Duration::from_millis(900)).await;
    let ratio_rd: ua_wire::services::ReadResponse = cli
        .call(
            ids::READ_REQUEST,
            &ReadRequest {
                request_header: cli.header(),
                nodes_to_read: vec![ReadValueId {
                    node_id: NodeId::string(2, "TR1.VoltageRatio"),
                    attribute_id: attr::VALUE,
                    ..ReadValueId::default()
                }],
                ..ReadRequest::default()
            },
        )
        .await;
    assert_eq!(ratio_rd.results[0].value, Some(Variant::Double(20.5)));

    // 6. Subscription + Publish initial value + TPS Bulk slab
    let http_listener = TcpListener::bind("127.0.0.1:0").await.expect("http bind");
    let http_addr = http_listener.local_addr().expect("http addr").to_string();
    let http_task =
        tokio::spawn(axum::serve(http_listener, web::router(shared.clone())).into_future());

    let tps_res = http_req(
        &http_addr,
        "POST",
        "/api/tps/start",
        r#"{"bulk_nodes":50,"ioa_base":10000,"extra_rtus":0,"port_base":50000,"nodes_per_rtu":10,"change_rate_hz":20,"chaos_drop_pct":0}"#,
    )
    .await;
    assert!(tps_res.starts_with("HTTP/1.1 200"));

    let burst_res = http_req(&http_addr, "POST", "/api/tps/burst", r#"{"count":500}"#).await;
    assert!(burst_res.starts_with("HTTP/1.1 200"));

    let sub_resp: ua_wire::services::CreateSubscriptionResponse = cli
        .call(
            ids::CREATE_SUBSCRIPTION_REQUEST,
            &CreateSubscriptionRequest {
                request_header: cli.header(),
                requested_publishing_interval: 50.0,
                requested_lifetime_count: 30,
                requested_max_keep_alive_count: 5,
                max_notifications_per_publish: 100,
                publishing_enabled: true,
                priority: 0,
            },
        )
        .await;
    let mi_resp: ua_wire::services::CreateMonitoredItemsResponse = cli
        .call(
            ids::CREATE_MONITORED_ITEMS_REQUEST,
            &CreateMonitoredItemsRequest {
                request_header: cli.header(),
                subscription_id: sub_resp.subscription_id,
                timestamps_to_return: 2,
                items_to_create: vec![MonitoredItemCreateRequest {
                    item_to_monitor: ReadValueId {
                        node_id: NodeId::numeric(2, 10_000),
                        attribute_id: attr::VALUE,
                        ..ReadValueId::default()
                    },
                    monitoring_mode: 2,
                    requested_parameters: MonitoringParameters {
                        client_handle: 77,
                        sampling_interval: 50.0,
                        queue_size: 1,
                        discard_oldest: true,
                        ..MonitoringParameters::default()
                    },
                }],
            },
        )
        .await;
    assert_eq!(mi_resp.results[0].status_code, StatusCode::GOOD);

    let pub_resp: ua_wire::services::PublishResponse = cli
        .call(
            ids::PUBLISH_REQUEST,
            &PublishRequest {
                request_header: cli.header(),
                subscription_acknowledgements: Vec::new(),
            },
        )
        .await;
    assert_ne!(pub_resp.notification_message.notification_data.len(), 0);

    // 7. Basic256Sha256 SignAndEncrypt + Username/Password
    let server_cert = ep_resp.endpoints[0]
        .server_certificate
        .clone()
        .expect("server cert");
    let server_pk = public_key(&server_cert).expect("server pk");
    let pki_dir = tmp.join("pki");
    let cli_cert_pem = std::fs::read_to_string(pki_dir.join("server.pem")).expect("pem");
    let cli_key_pem = std::fs::read_to_string(pki_dir.join("server.key")).expect("key");
    let cli_id = Identity::from_pem(&cli_cert_pem, &cli_key_pem).expect("cli id");

    let mut sec_cli = TestClient::connect(&addr).await;
    let c_nonce = nonce();
    let opn_req = OpenSecureChannelRequest {
        request_header: sec_cli.header(),
        client_protocol_version: 0,
        request_type: 0,
        security_mode: Mode::SignAndEncrypt.wire(),
        client_nonce: Some(c_nonce.clone()),
        requested_lifetime: 60_000,
    };
    let opn_body = encode_svc(ids::OPEN_SECURE_CHANNEL_REQUEST, &opn_req);
    let asym_hdr = uasc::encode_asymmetric(&AsymmetricHeader {
        policy_uri: POLICY_BASIC256SHA256.to_owned(),
        sender_certificate: Some(cli_id.cert_der.clone()),
        receiver_thumbprint: Some(thumbprint(&server_cert).to_vec()),
    })
    .expect("asym hdr");
    let mut clear = uasc::encode_header(uasc::OPN, uasc::CHUNK_FINAL, 0, 0).to_vec();
    clear.extend_from_slice(&asym_hdr);
    let mut inner = Vec::new();
    inner.extend_from_slice(&sec_cli.seq.to_le_bytes());
    inner.extend_from_slice(&sec_cli.req_id.to_le_bytes());
    inner.extend_from_slice(&opn_body);
    sec_cli.seq += 1;
    sec_cli.req_id += 1;
    let sealed = asym_seal(&cli_id, &server_pk, clear, &inner).expect("asym seal");
    sec_cli
        .stream
        .write_all(&sealed)
        .await
        .expect("write sec opn");

    let raw_opn = uacp::read_frame(&mut sec_cli.stream, 65_536)
        .await
        .expect("read sec opn");
    let ch = uasc::decode_header(&raw_opn).expect("hdr");
    sec_cli.channel_id = ch.channel_id;
    let (_, hl) = uasc::decode_asymmetric(&raw_opn[CHUNK_HEADER_SIZE..]).expect("asym");
    let opened = ua_wire::crypto::asym_open(&cli_id, &server_pk, &raw_opn, CHUNK_HEADER_SIZE + hl)
        .expect("open sec opn");
    let (_, _, opn_msg) = uasc::parse_sequence(&opened).expect("seq");
    let (_, opn_resp_bytes) = split_svc(opn_msg);
    let opn_resp: ua_wire::services::OpenSecureChannelResponse =
        uacp::decode_body(opn_resp_bytes).expect("opn resp");
    sec_cli.token_id = opn_resp.security_token.token_id;
    let s_nonce = opn_resp.server_nonce.expect("s_nonce");
    sec_cli.sym_send = Some(Sym::new(
        derive_keys(&s_nonce, &c_nonce).expect("keys"),
        Mode::SignAndEncrypt,
    ));
    sec_cli.sym_recv = Some(Sym::new(
        derive_keys(&c_nonce, &s_nonce).expect("keys"),
        Mode::SignAndEncrypt,
    ));

    let sec_cs: ua_wire::services::CreateSessionResponse = sec_cli
        .call(
            ids::CREATE_SESSION_REQUEST,
            &CreateSessionRequest {
                request_header: sec_cli.header(),
                client_description: ApplicationDescription::default(),
                endpoint_url: format!("opc.tcp://{addr}"),
                session_name: "sec-test".into(),
                client_nonce: Some(nonce()),
                client_certificate: Some(cli_id.cert_der.clone()),
                requested_session_timeout: 30_000.0,
                ..CreateSessionRequest::default()
            },
        )
        .await;
    sec_cli.auth_token = sec_cs.authentication_token;
    let mut sig_data = server_cert.clone();
    sig_data.extend_from_slice(sec_cs.server_nonce.as_deref().unwrap_or_default());
    let client_sig = sign_rsa_sha256(&cli_id, &sig_data).expect("sign");
    let sec_act: ua_wire::services::ActivateSessionResponse = sec_cli
        .call(
            ids::ACTIVATE_SESSION_REQUEST,
            &ActivateSessionRequest {
                request_header: sec_cli.header(),
                client_signature: SignatureData {
                    algorithm: SIGNATURE_ALGORITHM.to_owned(),
                    signature: Some(client_sig),
                },
                user_identity_token: ExtensionObject::username_identity(&UserNameIdentityToken {
                    policy_id: "username".into(),
                    user_name: "operator".into(),
                    password: Some(b"rahasia123".to_vec()),
                    encryption_algorithm: String::new(),
                }),
                ..ActivateSessionRequest::default()
            },
        )
        .await;
    assert_eq!(sec_act.response_header.service_result, StatusCode::GOOD);

    // 8. Web REST state, export, SQL export & TPS stop
    let state_res = http_req(&http_addr, "GET", "/api/state", "").await;
    assert!(state_res.starts_with("HTTP/1.1 200"));
    assert!(state_res.contains("CB_INC.Status"));

    let export_res = http_req(&http_addr, "GET", "/api/config/export", "").await;
    assert!(export_res.starts_with("HTTP/1.1 200"));

    let sql_res = http_req(&http_addr, "GET", "/api/config/export-sql?id_rtu=1001", "").await;
    assert!(sql_res.starts_with("HTTP/1.1 200"));
    assert!(sql_res.contains("INSERT INTO opc_uas"));

    let stop_res = http_req(&http_addr, "POST", "/api/tps/stop", "{}").await;
    assert!(stop_res.starts_with("HTTP/1.1 200"));

    http_task.abort();
    server::stop(&shared).await;
    let _ = std::fs::remove_dir_all(&tmp);
}
