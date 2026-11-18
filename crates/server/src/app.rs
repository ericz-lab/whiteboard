//! HTTP routes. The page is the built editor in `dist/`; everything else is JSON under `/api`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use board_core::{Document, Theme, svg};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tower_http::compression::CompressionLayer;
use tower_http::services::{ServeDir, ServeFile};

use crate::image;
use crate::store::{Store, StoreError};

/// The largest image `POST /api/assets` accepts.
pub const MAX_ASSET: usize = 10 * 1024 * 1024;

#[derive(Clone)]
pub struct AppState {
    store: Arc<Mutex<Store>>,
}

impl AppState {
    pub fn new(store: Store) -> Self {
        AppState {
            store: Arc::new(Mutex::new(store)),
        }
    }

    /// Runs a store call on the blocking pool; SQLite calls are short but synchronous.
    async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Store) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || {
            let guard = store
                .lock()
                .map_err(|_| ApiError::Internal("store lock poisoned".into()))?;
            f(&guard).map_err(ApiError::from)
        })
        .await
        .map_err(|e| ApiError::Internal(e.to_string()))?
    }
}

/// Errors as `{ "error": code, ... }`; the page maps codes to its own language.
#[derive(Debug)]
pub enum ApiError {
    NotFound,
    Conflict(i64),
    BadRequest(String),
    /// Not one of the image types the asset store keeps, or bytes that do not match the claim.
    UnsupportedMedia,
    TooLarge,
    Internal(String),
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::NotFound => ApiError::NotFound,
            StoreError::Conflict { revision } => ApiError::Conflict(revision),
            StoreError::Invalid(m) => ApiError::BadRequest(m),
            StoreError::Db(e) => ApiError::Internal(e.to_string()),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, body) = match self {
            ApiError::NotFound => (StatusCode::NOT_FOUND, json!({ "error": "not_found" })),
            ApiError::Conflict(revision) => (
                StatusCode::CONFLICT,
                json!({ "error": "conflict", "revision": revision }),
            ),
            ApiError::BadRequest(m) => (
                StatusCode::BAD_REQUEST,
                json!({ "error": "invalid", "message": m }),
            ),
            ApiError::UnsupportedMedia => (
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                json!({ "error": "unsupported_media_type" }),
            ),
            ApiError::TooLarge => (
                StatusCode::PAYLOAD_TOO_LARGE,
                json!({ "error": "too_large", "max": MAX_ASSET }),
            ),
            ApiError::Internal(m) => {
                eprintln!("internal error: {m}");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    json!({ "error": "internal" }),
                )
            }
        };
        (status, axum::Json(body)).into_response()
    }
}

pub fn router(state: AppState, dist: PathBuf) -> Router {
    let index = dist.join("index.html");
    // The editor's files keep fixed names, so browsers revalidate them on every load; the
    // ETag makes that a 304 when nothing changed.
    let static_files = ServeDir::new(&dist).fallback(ServeFile::new(index));
    let api = Router::new()
        .route("/boards", get(list_boards).post(create_board))
        .route(
            "/boards/{id}",
            get(get_board).put(save_board).delete(delete_board),
        )
        .route("/boards/{id}/export.svg", get(export_svg))
        .route("/widget", get(widget))
        .layer(DefaultBodyLimit::max(32 * 1024 * 1024))
        // Added after the API-wide limit, so only this route's own cap applies: a body over it
        // is refused by the extractor (413) without being buffered in full.
        .route(
            "/assets",
            post(upload_asset).layer(DefaultBodyLimit::max(MAX_ASSET)),
        )
        .route("/assets/{id}", get(get_asset));
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .nest("/api", api)
        .fallback_service(static_files)
        .layer(axum::middleware::from_fn(cache_control))
        .layer(CompressionLayer::new())
        .with_state(state)
}

/// Versioned URLs (`?v=<content stamp>`, written by scripts/build.sh) never change, so browsers
/// keep them for a year and a repeat visit loads the editor without asking the server again.
/// Everything else, the page and the API included, is revalidated on every use.
async fn cache_control(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let versioned = req
        .uri()
        .query()
        .is_some_and(|q| q.split('&').any(|p| p.starts_with("v=")));
    let mut res = next.run(req).await;
    if !res.headers().contains_key(header::CACHE_CONTROL) {
        let value = if versioned && res.status().is_success() {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static(value));
    }
    res
}

async fn list_boards(State(s): State<AppState>) -> Result<impl IntoResponse, ApiError> {
    let boards = s.with(|st| st.list()).await?;
    Ok(axum::Json(json!({ "boards": boards })))
}

#[derive(Deserialize)]
struct CreateBody {
    #[serde(default)]
    name: String,
}

async fn create_board(
    State(s): State<AppState>,
    body: Bytes,
) -> Result<impl IntoResponse, ApiError> {
    let body: CreateBody = if body.is_empty() {
        CreateBody {
            name: String::new(),
        }
    } else {
        serde_json::from_slice(&body).map_err(|e| ApiError::BadRequest(e.to_string()))?
    };
    let board = s.with(move |st| st.create(&body.name)).await?;
    Ok((StatusCode::CREATED, axum::Json(json!({ "board": board }))))
}

async fn get_board(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let board = s.with(move |st| st.get(&id)).await?;
    Ok(axum::Json(json!({ "board": board })))
}

#[derive(Deserialize)]
struct SaveBody {
    revision: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    doc: Option<serde_json::Value>,
}

async fn save_board(
    State(s): State<AppState>,
    Path(id): Path<String>,
    body: Bytes,
) -> Result<impl IntoResponse, ApiError> {
    let body: SaveBody =
        serde_json::from_slice(&body).map_err(|e| ApiError::BadRequest(e.to_string()))?;
    let doc = match body.doc {
        Some(v) => {
            let doc: Document =
                serde_json::from_value(v).map_err(|e| ApiError::BadRequest(e.to_string()))?;
            doc.validate()
                .map_err(|e| ApiError::BadRequest(e.to_string()))?;
            Some(doc)
        }
        None => None,
    };
    let (revision, updated_at) = s
        .with(move |st| st.save(&id, body.revision, body.name.as_deref(), doc.as_ref()))
        .await?;
    Ok(axum::Json(
        json!({ "revision": revision, "updated_at": updated_at }),
    ))
}

async fn delete_board(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    s.with(move |st| st.delete(&id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ExportQuery {
    #[serde(default)]
    theme: Option<String>,
    #[serde(default)]
    download: Option<String>,
}

async fn export_svg(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ExportQuery>,
) -> Result<Response, ApiError> {
    let board = s.with(move |st| st.get(&id)).await?;
    let theme = if q.theme.as_deref() == Some("dark") {
        Theme::Dark
    } else {
        Theme::Light
    };
    let body = svg::export(&board.doc, theme);
    let mut res = (
        [(header::CONTENT_TYPE, "image/svg+xml; charset=utf-8")],
        body,
    )
        .into_response();
    if q.download.is_some() {
        let name: String = board
            .name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let name = if name.trim_matches('-').is_empty() {
            "whiteboard".to_owned()
        } else {
            name
        };
        // RFC 5987 form so non-ASCII board names survive.
        let value = format!(
            "attachment; filename=\"board.svg\"; filename*=UTF-8''{}.svg",
            percent(&name)
        );
        if let Ok(v) = HeaderValue::from_str(&value) {
            res.headers_mut().insert(header::CONTENT_DISPOSITION, v);
        }
    }
    Ok(res)
}

/// The panel widget: the most recently changed boards (ai-space docs/app-spec.md, items kind).
async fn widget(State(s): State<AppState>) -> Response {
    match s.with(|st| st.list()).await {
        Ok(boards) => {
            let items: Vec<_> = boards
                .iter()
                .take(20)
                .map(|b| {
                    let text = if b.name.is_empty() { json!({ "en": "Untitled board", "zh": "未命名白板" }) } else { json!(b.name) };
                    json!({ "text": text, "url": format!("/#board={}", b.id), "time": b.updated_at })
                })
                .collect();
            axum::Json(json!({ "ok": true, "items": items })).into_response()
        }
        Err(e) => axum::Json(json!({ "ok": false, "error": format!("{e:?}") })).into_response(),
    }
}

/// `POST /api/assets`: raw image bytes in, `{ id, url, width, height }` out. The id is the
/// SHA-256 of the bytes, so uploading the same image twice stores it once (200 the second time).
async fn upload_asset(
    State(s): State<AppState>,
    headers: axum::http::HeaderMap,
    body: Result<Bytes, axum::extract::rejection::BytesRejection>,
) -> Result<impl IntoResponse, ApiError> {
    let body = body.map_err(|e| {
        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
            ApiError::TooLarge
        } else {
            ApiError::BadRequest(e.body_text())
        }
    })?;
    if body.len() > MAX_ASSET {
        return Err(ApiError::TooLarge);
    }
    let claimed = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(image::Kind::from_mime)
        .ok_or(ApiError::UnsupportedMedia)?;
    if image::Kind::sniff(&body) != Some(claimed) {
        return Err(ApiError::UnsupportedMedia);
    }
    let (width, height) = image::dimensions(claimed, &body).ok_or(ApiError::UnsupportedMedia)?;
    let id: String = Sha256::digest(&body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let key = id.clone();
    let created = s
        .with(move |st| st.put_asset(&key, claimed.mime(), &body))
        .await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        axum::Json(json!({
            "id": id,
            "url": format!("api/assets/{id}"),
            "width": width,
            "height": height,
        })),
    ))
}

/// `GET /api/assets/{id}`: the stored bytes. Content-addressed, so cached for good.
async fn get_asset(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    if id.len() != 64 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(ApiError::NotFound);
    }
    let (mime, bytes) = s.with(move |st| st.get_asset(&id)).await?;
    let content_type =
        HeaderValue::from_str(&mime).map_err(|e| ApiError::Internal(e.to_string()))?;
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=31536000, immutable"),
            ),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
        ],
        bytes,
    )
        .into_response())
}

fn percent(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    async fn call(
        app: &Router,
        method: &str,
        uri: &str,
        body: &str,
    ) -> (StatusCode, serde_json::Value) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(body.to_owned()))
            .unwrap_or_default();
        let res = app
            .clone()
            .oneshot(req)
            .await
            .unwrap_or_else(|e| match e {});
        let status = res.status();
        let bytes = res
            .into_body()
            .collect()
            .await
            .map(|b| b.to_bytes())
            .unwrap_or_default();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
        )
    }

    fn app() -> Router {
        let store = Store::open_in_memory().unwrap_or_else(|e| panic!("{e:?}"));
        router(AppState::new(store), PathBuf::from("/nonexistent"))
    }

    async fn raw(
        app: &Router,
        method: &str,
        uri: &str,
        content_type: &str,
        body: Vec<u8>,
    ) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", content_type)
            .body(Body::from(body))
            .unwrap_or_default();
        let res = app
            .clone()
            .oneshot(req)
            .await
            .unwrap_or_else(|e| match e {});
        let (parts, body) = res.into_parts();
        let bytes = body
            .collect()
            .await
            .map(|b| b.to_bytes().to_vec())
            .unwrap_or_default();
        (parts.status, parts.headers, bytes)
    }

    fn json_of(bytes: &[u8]) -> serde_json::Value {
        serde_json::from_slice(bytes).unwrap_or(serde_json::Value::Null)
    }

    #[tokio::test]
    async fn asset_upload_and_fetch() {
        let app = app();
        let png = crate::image::tests::png(640, 480);
        let (st, _, body) = raw(&app, "POST", "/api/assets", "image/png", png.clone()).await;
        assert_eq!(st, StatusCode::CREATED);
        let created = json_of(&body);
        let id = created["id"].as_str().unwrap_or_default().to_owned();
        assert_eq!(id.len(), 64);
        assert_eq!(created["url"], format!("api/assets/{id}"));
        assert_eq!(
            (created["width"].as_u64(), created["height"].as_u64()),
            (Some(640), Some(480))
        );

        let (st, headers, bytes) = raw(&app, "GET", &format!("/api/assets/{id}"), "", vec![]).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(bytes, png);
        assert_eq!(headers[header::CONTENT_TYPE], "image/png");
        assert_eq!(
            headers[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");

        // Same bytes again: same id, nothing new stored.
        let (st, _, again) = raw(&app, "POST", "/api/assets", "image/png", png).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(json_of(&again)["id"], id);
    }

    #[tokio::test]
    async fn asset_refusals() {
        let app = app();
        let png = crate::image::tests::png(4, 4);
        for (ct, body) in [
            ("image/svg+xml", b"<svg/>".to_vec()),
            ("text/plain", png.clone()),
            // Claimed JPEG, PNG bytes.
            ("image/jpeg", png.clone()),
            ("image/png", b"not an image".to_vec()),
        ] {
            let (st, _, _) = raw(&app, "POST", "/api/assets", ct, body).await;
            assert_eq!(st, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{ct}");
        }

        let mut big = png.clone();
        big.resize(MAX_ASSET + 1, 0);
        let (st, _, _) = raw(&app, "POST", "/api/assets", "image/png", big).await;
        assert_eq!(st, StatusCode::PAYLOAD_TOO_LARGE);
        // Exactly at the cap is accepted.
        let mut max = png;
        max.resize(MAX_ASSET, 0);
        let (st, _, _) = raw(&app, "POST", "/api/assets", "image/png", max).await;
        assert_eq!(st, StatusCode::CREATED);

        for id in ["nope", &"A".repeat(64), &"0".repeat(63), &"0".repeat(64)] {
            let (st, _, _) = raw(&app, "GET", &format!("/api/assets/{id}"), "", vec![]).await;
            assert_eq!(st, StatusCode::NOT_FOUND, "{id}");
        }
    }

    #[tokio::test]
    async fn board_lifecycle_over_http() {
        let app = app();
        let (st, created) = call(&app, "POST", "/api/boards", r#"{"name":"计划"}"#).await;
        assert_eq!(st, StatusCode::CREATED);
        let id = created["board"]["id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();

        let doc = r#"{"format":1,"next_id":2,"shapes":[{"id":"s1","type":"pen","points":[{"x":0,"y":0},{"x":5,"y":5}]}]}"#;
        let (st, saved) = call(
            &app,
            "PUT",
            &format!("/api/boards/{id}"),
            &format!(r#"{{"revision":1,"doc":{doc}}}"#),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{saved}");
        assert_eq!(saved["revision"], 2);

        // A second tab still on revision 1 is refused and told the current revision.
        let (st, conflict) = call(
            &app,
            "PUT",
            &format!("/api/boards/{id}"),
            r#"{"revision":1,"name":"x"}"#,
        )
        .await;
        assert_eq!(
            (st, conflict["revision"].as_i64()),
            (StatusCode::CONFLICT, Some(2))
        );

        // An invalid document is refused before it reaches the database.
        let bad =
            r#"{"revision":2,"doc":{"format":1,"shapes":[{"id":"a","type":"pen","points":[]}]}}"#;
        let (st, _) = call(&app, "PUT", &format!("/api/boards/{id}"), bad).await;
        assert_eq!(st, StatusCode::BAD_REQUEST);

        let (_, list) = call(&app, "GET", "/api/boards", "").await;
        assert_eq!(list["boards"][0]["shapes"], 1);
        let (_, w) = call(&app, "GET", "/api/widget", "").await;
        assert_eq!(w["items"][0]["text"], "计划");

        let (st, _) = call(&app, "DELETE", &format!("/api/boards/{id}"), "").await;
        assert_eq!(st, StatusCode::NO_CONTENT);
        let (st, _) = call(&app, "GET", &format!("/api/boards/{id}"), "").await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }
}
