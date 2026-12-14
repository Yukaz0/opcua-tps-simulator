pub mod sql_export;

use std::convert::Infallible;
use std::sync::atomic::Ordering;
use std::sync::PoisonError;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use ua_wire::Variant;

use crate::control;
use crate::model::{
    check_conflict, normalize_value, Config, Export, Point, PointInput, PointValue, QualityCode,
    ServerSettings, Simulation,
};
use crate::pki::{self, PemUpload};
use crate::server;
use crate::state::{App, Shared, TpsConfig};
use crate::tps;

const INDEX: &str = include_str!("../../static/index.html");
const TEMPLATE: &str = include_str!("../../static/import-template.json");

macro_rules! assets {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_str!(concat!("../../static/", $path)))),*]
    };
}

const ASSETS: &[(&str, &str)] = assets![
    "css/tokens.css",
    "css/base.css",
    "css/style.css",
    "js/main.js",
    "js/store.js",
    "js/api.js",
    "js/render-bay.js",
    "js/render-space.js",
    "js/render-tps.js",
    "js/render-log.js",
    "js/dialogs.js",
];

struct ApiError(String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (StatusCode::BAD_REQUEST, Json(json!({ "error": self.0 }))).into_response()
    }
}

type ApiResult = Result<Json<Value>, ApiError>;

pub fn router(shared: Shared) -> Router {
    Router::new()
        .route("/", get(|| async { Html(INDEX) }))
        .route("/static/*path", get(asset))
        .route("/css/*path", get(css_asset))
        .route("/js/*path", get(js_asset))
        .route("/api/state", get(get_state))
        .route("/api/events", get(events))
        .route("/api/settings", post(update_settings))
        .route("/api/folders", post(create_folder))
        .route("/api/folders/:name", delete(delete_folder))
        .route("/api/points", post(create_point))
        .route("/api/points/:id", put(update_point).delete(delete_point))
        .route("/api/points/:id/value", post(set_value))
        .route("/api/points/:id/write-sim", post(write_sim))
        .route("/api/points/:id/quality", post(set_quality))
        .route("/api/points/:id/sim", post(set_sim))
        .route("/api/tps/start", post(start_tps))
        .route("/api/tps/stop", post(stop_tps))
        .route("/api/tps/burst", post(burst_tps))
        .route("/api/log", delete(clear_log))
        .route("/api/config/export", get(export_config))
        .route("/api/config/template", get(import_template))
        .route("/api/config/import", post(import_config))
        .route("/api/config/export-sql", get(export_sql))
        .route("/api/pki/generate", post(generate_pki))
        .route("/api/pki/upload", post(upload_pki))
        .with_state(shared)
}

async fn css_asset(Path(path): Path<String>) -> Response {
    asset(Path(format!("css/{path}"))).await
}

async fn js_asset(Path(path): Path<String>) -> Response {
    asset(Path(format!("js/{path}"))).await
}

async fn asset(Path(path): Path<String>) -> Response {
    let Some((_, body)) = ASSETS.iter().find(|(name, _)| *name == path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let content_type = if std::path::Path::new(&path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("css"))
    {
        "text/css; charset=utf-8"
    } else {
        "text/javascript; charset=utf-8"
    };
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        *body,
    )
        .into_response()
}

fn snapshot(app: &App) -> Value {
    let bound_port = app
        .primary
        .as_ref()
        .map_or(app.config.settings.port, |p| p.bound_port);
    let bulk_count = app
        .bulk
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .values
        .len();
    let active_rtu_ports = app
        .tps_runtime
        .as_ref()
        .map(|r| r.active_ports.clone())
        .unwrap_or_default();
    let pki_ready = pki::status(&pki::pki_dir(&app.path));
    let connections_open = app.counters.connections_open.load(Ordering::Relaxed);
    let sessions_active = app.counters.sessions_active.load(Ordering::Relaxed);

    json!({
        "settings": app.config.settings,
        "bound_port": bound_port,
        "running": app.primary.is_some(),
        "connections_open": connections_open,
        "sessions_active": sessions_active,
        "pki_ready": pki_ready,
        "error": app.error,
        "locked_port": app.locked_port,
        "folders": app.config.folders,
        "points": app.config.points,
        "tps": {
            "running": app.tps_running,
            "config": app.tps_config,
            "bulk_active": bulk_count,
            "active_rtu_ports": active_rtu_ports,
            "metrics": app.sampler.latest,
            "history": app.tps_history(),
        },
        "log": app.log,
    })
}

async fn get_state(State(shared): State<Shared>) -> Json<Value> {
    Json(snapshot(&shared.lock()))
}

async fn events(State(shared): State<Shared>) -> Response {
    let changes = shared.lock().changes.subscribe();
    let stream = futures_util::stream::unfold(
        (shared, changes, true),
        |(shared, mut changes, first)| async move {
            if !first {
                changes.changed().await.ok()?;
                tokio::time::sleep(Duration::from_millis(80)).await;
                changes.borrow_and_update();
            }
            let data = snapshot(&shared.lock()).to_string();
            Some((
                Ok::<_, Infallible>(Event::default().data(data)),
                (shared, changes, false),
            ))
        },
    );
    (
        [
            (header::CACHE_CONTROL, "no-cache"),
            (header::HeaderName::from_static("x-accel-buffering"), "no"),
        ],
        Sse::new(stream).keep_alive(KeepAlive::default()),
    )
        .into_response()
}

async fn update_settings(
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

#[derive(Deserialize)]
struct FolderInput {
    name: String,
}

async fn create_folder(State(shared): State<Shared>, Json(input): Json<FolderInput>) -> ApiResult {
    let name = input.name.trim().to_owned();
    if name.is_empty() || name == "TPS_Bulk" {
        return Err(ApiError("Nama folder tidak valid".into()));
    }
    let mut app = shared.lock();
    if !app.config.folders.iter().any(|f| f == &name) {
        app.config.folders.push(name.clone());
        app.persist();
        app.log(true, "system", format!("Folder baru: {name}"));
    }
    Ok(Json(snapshot(&app)))
}

async fn delete_folder(State(shared): State<Shared>, Path(name): Path<String>) -> ApiResult {
    let mut app = shared.lock();
    if app.config.points.iter().any(|p| p.data.folder == name) {
        return Err(ApiError(
            "Folder masih berisi point; pindahkan atau hapus point terlebih dahulu".into(),
        ));
    }
    app.config.folders.retain(|f| f != &name);
    app.persist();
    Ok(Json(snapshot(&app)))
}

async fn create_point(
    State(shared): State<Shared>,
    Json(mut input): Json<PointInput>,
) -> ApiResult {
    input.validate().map_err(ApiError)?;
    let mut app = shared.lock();
    if let Some(conflict) = check_conflict(&app.config.points, &input, None) {
        return Err(ApiError(conflict));
    }
    let id = app.config.next_id;
    app.config.next_id += 1;
    let point = Point { id, data: input };
    let tag = point.data.tag.clone();
    app.config.points.push(point);
    app.config.sync_folders();
    app.bump_point(id);
    app.notify_nodes();
    app.persist();
    app.log(true, "system", format!("Tambah point {tag}"));
    Ok(Json(snapshot(&app)))
}

async fn update_point(
    State(shared): State<Shared>,
    Path(id): Path<u64>,
    Json(mut input): Json<PointInput>,
) -> ApiResult {
    input.validate().map_err(ApiError)?;
    let mut app = shared.lock();
    if let Some(conflict) = check_conflict(&app.config.points, &input, Some(id)) {
        return Err(ApiError(conflict));
    }
    let Some(existing) = app.config.find_by_id_mut(id) else {
        return Err(ApiError("Point tidak ditemukan".into()));
    };
    existing.data = input;
    let tag = existing.data.tag.clone();
    app.config.sync_folders();
    app.bump_point(id);
    app.notify_nodes();
    app.persist();
    app.log(true, "system", format!("Perbarui point {tag}"));
    Ok(Json(snapshot(&app)))
}

async fn delete_point(State(shared): State<Shared>, Path(id): Path<u64>) -> ApiResult {
    let mut app = shared.lock();
    let Some(pos) = app.config.points.iter().position(|p| p.id == id) else {
        return Err(ApiError("Point tidak ditemukan".into()));
    };
    let removed = app.config.points.remove(pos);
    app.versions.remove(&id);
    app.updated_at.remove(&id);
    app.notify_nodes();
    app.persist();
    app.log(true, "system", format!("Hapus point {}", removed.data.tag));
    Ok(Json(snapshot(&app)))
}

#[derive(Deserialize)]
struct ValueBody {
    value: PointValue,
}

async fn set_value(
    State(shared): State<Shared>,
    Path(id): Path<u64>,
    Json(body): Json<ValueBody>,
) -> ApiResult {
    let mut app = shared.lock();
    let Some(p) = app.config.find_by_id(id).cloned() else {
        return Err(ApiError("Point tidak ditemukan".into()));
    };
    let norm = normalize_value(p.data.data_type, &body.value).map_err(ApiError)?;
    app.set_point_value(id, norm);
    app.persist();
    app.log(
        true,
        "control",
        format!("Set manual {} = {:?}", p.data.tag, body.value),
    );
    Ok(Json(snapshot(&app)))
}

async fn write_sim(
    State(shared): State<Shared>,
    Path(id): Path<u64>,
    Json(body): Json<ValueBody>,
) -> ApiResult {
    let (node, dt) = {
        let app = shared.lock();
        let Some(p) = app.config.find_by_id(id) else {
            return Err(ApiError("Point tidak ditemukan".into()));
        };
        (
            ua_wire::NodeId::string(p.data.namespace, p.data.tag.clone()),
            p.data.data_type,
        )
    };
    let variant = match body.value {
        PointValue::Num(n) => PointValue::Num(n).to_variant(dt),
        PointValue::Text(s) => Variant::String(s),
    };
    let status = control::handle_write(&shared, &node, &variant, "UI Simulasi Write");
    if status.is_bad() {
        return Err(ApiError(format!("Write ditolak server: {status}")));
    }
    Ok(Json(snapshot(&shared.lock())))
}

#[derive(Deserialize)]
struct QualityBody {
    quality: QualityCode,
}

async fn set_quality(
    State(shared): State<Shared>,
    Path(id): Path<u64>,
    Json(body): Json<QualityBody>,
) -> ApiResult {
    let mut app = shared.lock();
    let Some(p) = app.set_point_quality(id, body.quality) else {
        return Err(ApiError("Point tidak ditemukan".into()));
    };
    app.persist();
    app.log(
        true,
        "control",
        format!("Quality {} = {:?}", p.data.tag, body.quality),
    );
    Ok(Json(snapshot(&app)))
}

#[derive(Deserialize)]
struct SimBody {
    sim: Option<Simulation>,
}

async fn set_sim(
    State(shared): State<Shared>,
    Path(id): Path<u64>,
    Json(body): Json<SimBody>,
) -> ApiResult {
    let mut app = shared.lock();
    let Some(p) = app.config.find_by_id_mut(id) else {
        return Err(ApiError("Point tidak ditemukan".into()));
    };
    if let Some(s) = &body.sim {
        if s.max < s.min || s.period_s <= 0.0 {
            return Err(ApiError("Parameter simulasi tidak valid".into()));
        }
    }
    p.data.sim = body.sim;
    let tag = p.data.tag.clone();
    app.persist();
    app.log(true, "system", format!("Simulasi {tag} diperbarui"));
    Ok(Json(snapshot(&app)))
}

async fn start_tps(State(shared): State<Shared>, Json(cfg): Json<TpsConfig>) -> ApiResult {
    tps::start(&shared, cfg).await.map_err(ApiError)?;
    Ok(Json(snapshot(&shared.lock())))
}

async fn stop_tps(State(shared): State<Shared>) -> Json<Value> {
    tps::stop(&shared).await;
    shared.lock().log(true, "tps", "Generator TPS dihentikan");
    Json(snapshot(&shared.lock()))
}

#[derive(Deserialize)]
struct BurstBody {
    count: usize,
}

async fn burst_tps(State(shared): State<Shared>, Json(body): Json<BurstBody>) -> ApiResult {
    tps::burst(&shared, body.count).map_err(ApiError)?;
    Ok(Json(snapshot(&shared.lock())))
}

async fn clear_log(State(shared): State<Shared>) -> Json<Value> {
    let mut app = shared.lock();
    app.log.clear();
    app.touch_ui();
    Json(snapshot(&app))
}

fn download(filename: &str, content_type: &str, body: String) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type.to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
        ],
        body,
    )
        .into_response()
}

async fn export_config(State(shared): State<Shared>) -> Result<Response, ApiError> {
    let export = shared.lock().config.export();
    let body = serde_json::to_string_pretty(&export).map_err(|e| ApiError(e.to_string()))?;
    Ok(download(
        "simulator-opcua-tps.json",
        "application/json; charset=utf-8",
        body + "\n",
    ))
}

async fn import_template() -> Response {
    download(
        "template-import-simulator-opcua.json",
        "application/json; charset=utf-8",
        TEMPLATE.to_owned(),
    )
}

async fn import_config(State(shared): State<Shared>, Json(input): Json<Export>) -> ApiResult {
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
struct SqlQuery {
    id_rtu: Option<i64>,
    host: Option<String>,
}

async fn export_sql(State(shared): State<Shared>, Query(q): Query<SqlQuery>) -> Response {
    let app = shared.lock();
    let id_rtu = q.id_rtu.unwrap_or(1001);
    let host = q.host.as_deref().unwrap_or("127.0.0.1");
    let sql = sql_export::generate_fep_sql(&app, id_rtu, host);
    download("fep-opcua-seed.sql", "application/sql; charset=utf-8", sql)
}

async fn generate_pki(State(shared): State<Shared>) -> ApiResult {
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

async fn upload_pki(State(shared): State<Shared>, Json(upload): Json<PemUpload>) -> ApiResult {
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

async fn apply_restart(shared: &Shared) -> ApiResult {
    let res = server::restart(shared).await;
    let mut app = shared.lock();
    if let Err(err) = res {
        app.error = Some(err.clone());
        app.log(false, "error", err.clone());
        return Err(ApiError(err));
    }
    Ok(Json(snapshot(&app)))
}
