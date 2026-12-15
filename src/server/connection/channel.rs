use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use ua_wire::crypto::{
    asym_open, derive_keys, nonce, public_key, split_protected, thumbprint, Mode, Protect, Sym,
    NONCE_LEN, POLICY_BASIC256SHA256,
};
use ua_wire::services::{
    ids, ChannelSecurityToken, OpenSecureChannelRequest, OpenSecureChannelResponse,
};
use ua_wire::uacp;
use ua_wire::uasc::{self, AsymmetricHeader, CHUNK_HEADER_SIZE, SECURITY_POLICY_NONE};
use ua_wire::DateTime;

use super::{encode_service, ok_header, split_type, Conn, SecChan};

static NEXT_CHANNEL_ID: AtomicU32 = AtomicU32::new(1);

impl Conn {
    pub(super) async fn handle_opn(
        &mut self,
        stream: &mut TcpStream,
        raw: &[u8],
    ) -> Result<(), String> {
        let payload = raw.get(CHUNK_HEADER_SIZE..).unwrap_or_default();
        let (asym_hdr, hdr_len) =
            uasc::decode_asymmetric(payload).map_err(|e| e.to_string())?;
        let inner = if asym_hdr.policy_uri == POLICY_BASIC256SHA256 {
            let id = self.identity()?;
            let client_cert = asym_hdr
                .sender_certificate
                .clone()
                .ok_or("missing client certificate")?;
            if asym_hdr.receiver_thumbprint.as_deref() != Some(&id.thumbprint[..]) {
                return Err("server certificate thumbprint mismatch".into());
            }
            let client_pk = public_key(&client_cert).map_err(|e| e.to_string())?;
            let plain = asym_open(&id, &client_pk, raw, CHUNK_HEADER_SIZE + hdr_len)
                .map_err(|e| e.to_string())?;
            self.chan = Some(SecChan {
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
        let resp = self.open_secure_channel(&req)?;
        let encoded = encode_service(ids::OPEN_SECURE_CHANNEL_RESPONSE, &resp)?;
        self.write_opn(stream, req_id, &encoded).await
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

    pub(super) async fn write_msg(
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
}
