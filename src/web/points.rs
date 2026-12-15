use axum::extract::{Path, State};
use axum::Json;
use serde::Deserialize;
use ua_wire::Variant;

use super::{snapshot, ApiError, ApiResult};
use crate::control;
use crate::model::{
    check_conflict, normalize_value, Point, PointInput, PointValue, QualityCode, Simulation,
};
use crate::state::Shared;

#[derive(Deserialize)]
pub(super) struct FolderInput {
    name: String,
}

pub(super) async fn create_folder(
    State(shared): State<Shared>,
    Json(input): Json<FolderInput>,
) -> ApiResult {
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

pub(super) async fn delete_folder(
    State(shared): State<Shared>,
    Path(name): Path<String>,
) -> ApiResult {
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

pub(super) async fn create_point(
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

pub(super) async fn update_point(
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

pub(super) async fn delete_point(
    State(shared): State<Shared>,
    Path(id): Path<u64>,
) -> ApiResult {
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
pub(super) struct ValueBody {
    value: PointValue,
}

pub(super) async fn set_value(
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

pub(super) async fn write_sim(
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
pub(super) struct QualityBody {
    quality: QualityCode,
}

pub(super) async fn set_quality(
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
pub(super) struct SimBody {
    sim: Option<Simulation>,
}

pub(super) async fn set_sim(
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
