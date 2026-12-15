mod channel;
mod dispatch;
mod session;

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::sync::watch;
use ua_wire::crypto::{Identity, Mode, RsaPublicKey, Sym};
use ua_wire::services::{ids, DiagnosticInfo, ResponseHeader, ServiceFault};
use ua_wire::uacp::{self, Acknowledge, MAX_HANDSHAKE_FRAME};
use ua_wire::uasc::{self, CHUNK_HEADER_SIZE};
use ua_wire::{DateTime, Decoder, Encoder, ExtensionObject, NodeId, StatusCode};

use super::subscription::SubManager;
use crate::state::Shared;

pub(super) struct SecChan {
    pub(super) mode: Mode,
    pub(super) client_cert: Vec<u8>,
    pub(super) client_pk: RsaPublicKey,
    pub(super) send: Option<Sym>,
    pub(super) recv: HashMap<u32, Sym>,
}

pub(super) struct Conn {
    pub(super) shared: Shared,
    pub(super) endpoint_url: String,
    pub(super) channel_id: u32,
    pub(super) token_id: u32,
    pub(super) prev_token: Option<u32>,
    pub(super) next_seq: u32,
    pub(super) client_max_chunk: usize,
    pub(super) chan: Option<SecChan>,
    pub(super) session_nonce: Option<Vec<u8>>,
    pub(super) session_active: bool,
    pub(super) subs: SubManager,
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
            conn.handle_opn(stream, &raw).await?;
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

impl Conn {
    pub(super) fn identity(&self) -> Result<Arc<Identity>, String> {
        self.shared
            .lock()
            .identity
            .clone()
            .ok_or_else(|| "sertifikat server belum tersedia".to_owned())
    }

    pub(super) fn cleanup(&mut self) {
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

pub(super) fn split_type(body: &[u8]) -> Result<(u32, &[u8]), String> {
    let mut r = Decoder::new(body);
    let type_id: NodeId = r.read().map_err(|e| e.to_string())?;
    let id = type_id
        .ns0_numeric()
        .ok_or_else(|| format!("non-ns0 service id: {type_id}"))?;
    Ok((id, body.get(r.position()..).unwrap_or_default()))
}

pub(super) fn encode_service<T: ua_wire::Encode>(
    type_id: u32,
    msg: &T,
) -> Result<Vec<u8>, String> {
    let mut w = Encoder::new();
    w.write(&NodeId::numeric(0, type_id));
    w.write(msg);
    w.finish().map_err(|e| e.to_string())
}

pub(super) fn fault(request_handle: u32, status: StatusCode) -> Result<Vec<u8>, String> {
    let mut hdr = ok_header(request_handle);
    hdr.service_result = status;
    encode_service(
        ids::SERVICE_FAULT,
        &ServiceFault {
            response_header: hdr,
        },
    )
}
