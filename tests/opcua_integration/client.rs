use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use ua_wire::crypto::{split_protected, Protect, Sym};
use ua_wire::services::{ids, OpenSecureChannelRequest, RequestHeader};
use ua_wire::uacp::{self, Hello, MAX_HANDSHAKE_FRAME};
use ua_wire::uasc::{self, AsymmetricHeader, CHUNK_HEADER_SIZE};
use ua_wire::{DateTime, Decoder, Encoder, NodeId};

pub(crate) async fn http_req(addr: &str, method: &str, path: &str, body: &str) -> String {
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

pub(crate) struct TestClient {
    pub(crate) stream: TcpStream,
    pub(crate) channel_id: u32,
    pub(crate) token_id: u32,
    pub(crate) seq: u32,
    pub(crate) req_id: u32,
    pub(crate) auth_token: NodeId,
    pub(crate) sym_send: Option<Sym>,
    pub(crate) sym_recv: Option<Sym>,
}

impl TestClient {
    pub(crate) async fn connect(addr: &str) -> Self {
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

    pub(crate) fn header(&self) -> RequestHeader {
        RequestHeader {
            authentication_token: self.auth_token.clone(),
            timestamp: DateTime::now(),
            request_handle: self.req_id,
            timeout_hint: 5000,
            ..RequestHeader::default()
        }
    }

    pub(crate) async fn open_none(&mut self) {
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

    pub(crate) async fn call<Req: ua_wire::Encode, Resp: ua_wire::Decode>(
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

pub(crate) fn encode_svc<T: ua_wire::Encode>(id: u32, msg: &T) -> Vec<u8> {
    let mut w = Encoder::new();
    w.write(&NodeId::numeric(0, id));
    w.write(msg);
    w.finish().expect("encode svc")
}

pub(crate) fn split_svc(body: &[u8]) -> (u32, &[u8]) {
    let mut r = Decoder::new(body);
    let nid: NodeId = r.read().expect("type id");
    (nid.ns0_numeric().expect("ns0"), &body[r.position()..])
}
