use axum::extract::Path;
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Response};

pub(super) const INDEX: &str = include_str!("../../static/index.html");
pub(super) const TEMPLATE: &str = include_str!("../../static/import-template.json");

macro_rules! assets {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_str!(concat!("../../static/", $path)))),*]
    };
}

const ASSETS: &[(&str, &str)] = assets![
    "css/tokens.css",
    "css/base.css",
    "css/components.css",
    "css/views.css",
    "css/style.css",
    "js/main.js",
    "js/store.js",
    "js/api.js",
    "js/bay-cards.js",
    "js/bay-events.js",
    "js/render-bay.js",
    "js/render-space.js",
    "js/render-tps.js",
    "js/render-log.js",
    "js/dialogs.js",
];

pub(super) async fn index() -> Html<&'static str> {
    Html(INDEX)
}

pub(super) async fn css_asset(Path(path): Path<String>) -> Response {
    asset(Path(format!("css/{path}"))).await
}

pub(super) async fn js_asset(Path(path): Path<String>) -> Response {
    asset(Path(format!("js/{path}"))).await
}

pub(super) async fn asset(Path(path): Path<String>) -> Response {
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
