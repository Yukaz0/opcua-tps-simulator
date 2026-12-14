use std::path::{Path, PathBuf};

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, SanType, PKCS_RSA_SHA256,
};
use rsa::pkcs8::{EncodePrivateKey, LineEnding};
use rsa::RsaPrivateKey;
use serde::Deserialize;
use ua_wire::crypto::Identity;

const FILES: [&str; 3] = ["ca.pem", "server.pem", "server.key"];

#[derive(Deserialize)]
pub struct PemUpload {
    pub ca: Option<String>,
    pub server_certificate: Option<String>,
    pub server_key: Option<String>,
}

#[must_use]
pub fn pki_dir(data_path: &Path) -> PathBuf {
    data_path.parent().unwrap_or(Path::new(".")).join("pki")
}

#[must_use]
pub fn status(dir: &Path) -> bool {
    FILES.iter().all(|f| dir.join(f).exists())
}

pub fn ensure_and_load(dir: &Path, app_uri: &str) -> Result<Identity, String> {
    if !status(dir) {
        generate(dir, app_uri)?;
    }
    load_identity(dir)
}

pub fn load_identity(dir: &Path) -> Result<Identity, String> {
    let cert_pem = std::fs::read_to_string(dir.join("server.pem"))
        .map_err(|e| format!("gagal membaca server.pem: {e}"))?;
    let key_pem = std::fs::read_to_string(dir.join("server.key"))
        .map_err(|e| format!("gagal membaca server.key: {e}"))?;
    Identity::from_pem(&cert_pem, &key_pem).map_err(|e| format!("identitas PKI tidak valid: {e}"))
}

pub fn generate(dir: &Path, app_uri: &str) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("gagal membuat {}: {e}", dir.display()))?;
    let ca_key = rsa_key()?;
    let mut ca = CertificateParams::new(Vec::<String>::new()).map_err(text)?;
    ca.distinguished_name
        .push(DnType::CommonName, "OPC UA Simulator CA");
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let ca_pem = ca.self_signed(&ca_key).map_err(text)?.pem();
    let issuer = Issuer::new(ca, ca_key);

    let key = rsa_key()?;
    let mut params = CertificateParams::new(vec!["localhost".to_owned(), "127.0.0.1".to_owned()])
        .map_err(text)?;
    if let Ok(ia5) = app_uri.try_into() {
        params.subject_alt_names.push(SanType::URI(ia5));
    }
    params
        .distinguished_name
        .push(DnType::CommonName, "simulator-opcua-tps");
    params.is_ca = IsCa::ExplicitNoCa;
    params.key_usages = vec![
        KeyUsagePurpose::DigitalSignature,
        KeyUsagePurpose::ContentCommitment,
        KeyUsagePurpose::KeyEncipherment,
        KeyUsagePurpose::DataEncipherment,
    ];
    params.extended_key_usages = vec![
        ExtendedKeyUsagePurpose::ServerAuth,
        ExtendedKeyUsagePurpose::ClientAuth,
    ];
    let cert = params.signed_by(&key, &issuer).map_err(text)?;
    write_file(dir, "ca.pem", &ca_pem)?;
    write_file(dir, "server.pem", &cert.pem())?;
    write_file(dir, "server.key", &key.serialize_pem())
}

pub fn upload(dir: &Path, upload: PemUpload) -> Result<(), String> {
    let files: Vec<(&str, String)> = [
        ("ca.pem", upload.ca),
        ("server.pem", upload.server_certificate),
        ("server.key", upload.server_key),
    ]
    .into_iter()
    .filter_map(|(name, content)| content.filter(|c| !c.trim().is_empty()).map(|c| (name, c)))
    .collect();
    if files.is_empty() {
        return Err("Pilih minimal satu file PEM".into());
    }
    for (name, pem) in &files {
        if !accepts(name, pem) {
            return Err(format!("{name} bukan format PEM yang valid"));
        }
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("gagal membuat {}: {e}", dir.display()))?;
    let backup: Vec<(&str, String)> = files
        .iter()
        .map(|(name, _)| {
            (
                *name,
                std::fs::read_to_string(dir.join(name)).unwrap_or_default(),
            )
        })
        .collect();
    for (name, content) in &files {
        write_file(dir, name, content)?;
    }
    if let Err(err) = load_identity(dir) {
        for (name, old) in &backup {
            if !old.is_empty() {
                let _ = write_file(dir, name, old);
            }
        }
        return Err(format!("Sertifikat ditolak, file lama dipulihkan: {err}"));
    }
    Ok(())
}

#[must_use]
pub fn accepts(file: &str, pem: &str) -> bool {
    let Some(header) = pem.lines().find(|l| l.starts_with("-----BEGIN ")) else {
        return false;
    };
    if std::path::Path::new(file)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("key"))
    {
        header.contains("PRIVATE KEY")
    } else {
        header.contains("CERTIFICATE")
    }
}

fn rsa_key() -> Result<KeyPair, String> {
    let key = RsaPrivateKey::new(&mut rand::thread_rng(), 2048).map_err(text)?;
    let pem = key.to_pkcs8_pem(LineEnding::LF).map_err(text)?;
    KeyPair::from_pem_and_sign_algo(&pem, &PKCS_RSA_SHA256).map_err(text)
}

fn write_file(dir: &Path, file: &str, content: &str) -> Result<(), String> {
    std::fs::write(dir.join(file), content).map_err(|e| format!("gagal menulis {file}: {e}"))
}

fn text(err: impl std::fmt::Display) -> String {
    err.to_string()
}
