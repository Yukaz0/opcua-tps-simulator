#![allow(clippy::expect_used)]

mod client;
mod security;

use std::future::IntoFuture;
use std::time::Duration;

use client::{http_req, TestClient};
use simulator_opcua_tps::model::sample::default_config;
use simulator_opcua_tps::state::Shared;
use simulator_opcua_tps::{server, web};
use tokio::net::TcpListener;
use ua_wire::services::{
    attr, ids, ActivateSessionRequest, ApplicationDescription, BrowseDescription, BrowseRequest,
    CreateMonitoredItemsRequest, CreateSessionRequest, CreateSubscriptionRequest,
    GetEndpointsRequest, MonitoredItemCreateRequest, MonitoringParameters, PublishRequest,
    ReadRequest, ReadValueId, ViewDescription, WriteRequest, WriteValue,
};
use ua_wire::{DataValue, ExtensionObject, NodeId, StatusCode, Variant};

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

    let wr_req = WriteRequest {
        request_header: cli.header(),
        nodes_to_write: vec![WriteValue {
            node_id: NodeId::string(2, "CB_INC.Command"),
            attribute_id: attr::VALUE,
            index_range: String::new(),
            value: DataValue::new(Variant::Double(0.0)),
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

    security::verify_basic256sha256_and_username(&addr, &ep_resp, &tmp).await;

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
