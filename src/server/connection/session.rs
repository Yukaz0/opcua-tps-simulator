use std::sync::atomic::{AtomicU32, Ordering};

use ua_wire::crypto::{
    decrypt_password, nonce, sign_rsa_sha256, verify_rsa_sha256, Mode, NONCE_LEN,
    POLICY_BASIC256SHA256, SIGNATURE_ALGORITHM,
};
use ua_wire::services::{
    ids, ActivateSessionRequest, ActivateSessionResponse, ApplicationDescription,
    CreateSessionRequest, CreateSessionResponse, EndpointDescription, FindServersRequest,
    FindServersResponse, GetEndpointsRequest, GetEndpointsResponse, SignatureData,
    UserNameIdentityToken, UserTokenPolicy,
};
use ua_wire::uacp;
use ua_wire::uasc::SECURITY_POLICY_NONE;
use ua_wire::{ExtensionBody, ExtensionObject, LocalizedText, NodeId, StatusCode};

use super::{ok_header, Conn};

const TRANSPORT_PROFILE: &str = "http://opcfoundation.org/UA-Profile/Transport/uatcp-uasc-uabinary";
static NEXT_SESSION_ID: AtomicU32 = AtomicU32::new(1);

impl Conn {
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

    pub(super) fn find_servers(&self, req: &FindServersRequest) -> FindServersResponse {
        FindServersResponse {
            response_header: ok_header(req.request_header.request_handle),
            servers: vec![self.app_desc()],
        }
    }

    pub(super) fn get_endpoints(&self, req: &GetEndpointsRequest) -> GetEndpointsResponse {
        GetEndpointsResponse {
            response_header: ok_header(req.request_header.request_handle),
            endpoints: self.endpoints(),
        }
    }

    pub(super) fn create_session(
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

    pub(super) fn activate_session(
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
