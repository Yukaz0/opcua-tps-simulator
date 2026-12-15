mod assets;
mod ops;
mod points;
pub mod sql_export;

use std::convert::Infallible;
use std::sync::atomic::Ordering;
use std::sync::PoisonError;
use std::time::Duration;

use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::pki;
use crate::server;
use crate::state::{App, Shared};

pub(super) struct ApiError(pub(super) String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (StatusCode::BAD_REQUEST, Json(json!({ "error": self.0 }))).into_response()
    }
}

pub(super) type ApiResult = Result<Json<Value>, ApiError>;

pub fn router(shared: Shared) -> Router {
    Router::new()
        .route("/", get(assets::index))
        .route("/static/*path", get(assets::asset))
        .route("/css/*path", get(assets::css_asset))
        .route("/js/*path", get(assets::js_asset))
        .route("/api/state", get(get_state))
        .route("/api/events", get(events))
        .route("/api/settings", post(ops::update_settings))
        .route("/api/folders", post(points::create_folder))
        .route("/api/folders/:name", delete(points::delete_folder))
        .route("/api/points", post(points::create_point))
        .route(
            "/api/points/:id",
            put(points::update_point).delete(points::delete_point),
        )
        .route("/api/points/:id/value", post(points::set_value))
        .route("/api/points/:id/write-sim", post(points::write_sim))
        .route("/api/points/:id/quality", post(points::set_quality))
        .route("/api/points/:id/sim", post(points::set_sim))
        .route("/api/tps/start", post(ops::start_tps))
        .route("/api/tps/stop", post(ops::stop_tps))
        .route("/api/tps/burst", post(ops::burst_tps))
        .route("/api/log", delete(ops::clear_log))
        .route("/api/config/export", get(ops::export_config))
        .route("/api/config/template", get(ops::import_template))
        .route("/api/config/import", post(ops::import_config))
        .route("/api/config/export-sql", get(ops::export_sql))
        .route("/api/pki/generate", post(ops::generate_pki))
        .route("/api/pki/upload", post(ops::upload_pki))
        .with_state(shared)
}

pub(super) fn snapshot(app: &App) -> Value {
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

pub(super) fn download(filename: &str, content_type: &str, body: String) -> Response {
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

pub(super) async fn apply_restart(shared: &Shared) -> ApiResult {
    let res = server::restart(shared).await;
    let mut app = shared.lock();
    if let Err(err) = res {
        app.error = Some(err.clone());
        app.log(false, "error", err.clone());
        return Err(ApiError(err));
    }
    Ok(Json(snapshot(&app)))
}
