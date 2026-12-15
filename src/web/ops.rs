use axum::extract::{Query, State};
use axum::response::Response;
use axum::Json;
use serde::Deserialize;
use serde_json::Value;

use super::assets::TEMPLATE;
use super::{apply_restart, download, snapshot, sql_export, ApiError, ApiResult};
use crate::model::{Config, Export, ServerSettings};
use crate::pki::{self, PemUpload};
use crate::state::{Shared, TpsConfig};
use crate::tps;

pub(super) async fn update_settings(
    State(shared): State<Shared>,
    Json(mut input): Json<ServerSettings>,
) -> ApiResult {
    input.validate().map_err(ApiError)?;
    {
        let mut app = shared.lock();
        if let Some(port) = app.locked_port {
            input.port = port;
        }
        app.config.settings = input;
        app.persist();
    }
    apply_restart(&shared).await
}

pub(super) async fn start_tps(
    State(shared): State<Shared>,
    Json(cfg): Json<TpsConfig>,
) -> ApiResult {
    tps::start(&shared, cfg).await.map_err(ApiError)?;
    Ok(Json(snapshot(&shared.lock())))
}

pub(super) async fn stop_tps(State(shared): State<Shared>) -> Json<Value> {
    tps::stop(&shared).await;
    shared.lock().log(true, "tps", "Generator TPS dihentikan");
    Json(snapshot(&shared.lock()))
}

#[derive(Deserialize)]
pub(super) struct BurstBody {
    count: usize,
}

pub(super) async fn burst_tps(
    State(shared): State<Shared>,
    Json(body): Json<BurstBody>,
) -> ApiResult {
    tps::burst(&shared, body.count).map_err(ApiError)?;
    Ok(Json(snapshot(&shared.lock())))
}

pub(super) async fn clear_log(State(shared): State<Shared>) -> Json<Value> {
    let mut app = shared.lock();
    app.log.clear();
    app.touch_ui();
    Json(snapshot(&app))
}

pub(super) async fn export_config(State(shared): State<Shared>) -> Result<Response, ApiError> {
    let export = shared.lock().config.export();
    let body = serde_json::to_string_pretty(&export).map_err(|e| ApiError(e.to_string()))?;
    Ok(download(
        "simulator-opcua-tps.json",
        "application/json; charset=utf-8",
        body + "\n",
    ))
}

pub(super) async fn import_template() -> Response {
    download(
        "template-import-simulator-opcua.json",
        "application/json; charset=utf-8",
        TEMPLATE.to_owned(),
    )
}

pub(super) async fn import_config(
    State(shared): State<Shared>,
    Json(input): Json<Export>,
) -> ApiResult {
    let mut cfg = Config::import(input).map_err(ApiError)?;
    {
        let mut app = shared.lock();
        if let Some(port) = app.locked_port {
            cfg.settings.port = port;
        }
        let count = cfg.points.len();
        app.versions.clear();
        app.updated_at.clear();
        let now = ua_wire::DateTime::now();
        for p in &cfg.points {
            app.versions.insert(p.id, 1);
            app.updated_at.insert(p.id, now);
        }
        app.config = cfg;
        app.persist();
        app.log(true, "system", format!("Import konfigurasi: {count} point"));
    }
    apply_restart(&shared).await
}

#[derive(Deserialize)]
pub(super) struct SqlQuery {
    id_rtu: Option<i64>,
    host: Option<String>,
}

pub(super) async fn export_sql(
    State(shared): State<Shared>,
    Query(q): Query<SqlQuery>,
) -> Response {
    let app = shared.lock();
    let id_rtu = q.id_rtu.unwrap_or(1001);
    let host = q.host.as_deref().unwrap_or("127.0.0.1");
    let sql = sql_export::generate_fep_sql(&app, id_rtu, host);
    download("fep-opcua-seed.sql", "application/sql; charset=utf-8", sql)
}

pub(super) async fn generate_pki(State(shared): State<Shared>) -> ApiResult {
    let (dir, uri, sec) = {
        let app = shared.lock();
        (
            pki::pki_dir(&app.path),
            app.config.settings.application_uri.clone(),
            app.config.settings.security_basic256sha256,
        )
    };
    tokio::task::spawn_blocking(move || pki::generate(&dir, &uri))
        .await
        .map_err(|e| ApiError(e.to_string()))?
        .map_err(ApiError)?;
    shared
        .lock()
        .log(true, "system", "Sertifikat PKI server dibuat ulang");
    if sec {
        return apply_restart(&shared).await;
    }
    Ok(Json(snapshot(&shared.lock())))
}

pub(super) async fn upload_pki(
    State(shared): State<Shared>,
    Json(upload): Json<PemUpload>,
) -> ApiResult {
    let (dir, sec) = {
        let app = shared.lock();
        (
            pki::pki_dir(&app.path),
            app.config.settings.security_basic256sha256,
        )
    };
    tokio::task::spawn_blocking(move || pki::upload(&dir, upload))
        .await
        .map_err(|e| ApiError(e.to_string()))?
        .map_err(ApiError)?;
    shared
        .lock()
        .log(true, "system", "Sertifikat PKI server diperbarui");
    if sec {
        return apply_restart(&shared).await;
    }
    Ok(Json(snapshot(&shared.lock())))
}
