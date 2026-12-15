use std::path::Path;

use tokio::io::AsyncWriteExt;
use ua_wire::crypto::{
    asym_seal, derive_keys, nonce, public_key, sign_rsa_sha256, thumbprint, Identity, Mode, Sym,
    POLICY_BASIC256SHA256, SIGNATURE_ALGORITHM,
};
use ua_wire::services::{
    ids, ActivateSessionRequest, ApplicationDescription, CreateSessionRequest, GetEndpointsResponse,
    OpenSecureChannelRequest, SignatureData, UserNameIdentityToken,
};
use ua_wire::uacp;
use ua_wire::uasc::{self, AsymmetricHeader, CHUNK_HEADER_SIZE};
use ua_wire::{ExtensionObject, StatusCode};

use crate::client::{encode_svc, split_svc, TestClient};

pub(crate) async fn verify_basic256sha256_and_username(
    addr: &str,
    ep_resp: &GetEndpointsResponse,
    tmp: &Path,
) {
    let server_cert = ep_resp.endpoints[0]
        .server_certificate
        .clone()
        .expect("server cert");
    let server_pk = public_key(&server_cert).expect("server pk");
    let pki_dir = tmp.join("pki");
    let cli_cert_pem = std::fs::read_to_string(pki_dir.join("server.pem")).expect("pem");
    let cli_key_pem = std::fs::read_to_string(pki_dir.join("server.key")).expect("key");
    let cli_id = Identity::from_pem(&cli_cert_pem, &cli_key_pem).expect("cli id");

    let mut sec_cli = TestClient::connect(addr).await;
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
}
