//! `/v1/mods`: Nightmare Redux mod packs, previewed and applied to the running world.
//!
//! The body of a preview or an apply is the file itself (an `.mdb`, or a `.zip` as the mod
//! was posted), and the query says how: `name` (the file's name, for the report),
//! `existing=update|skip`, `only=spells,items` and `file=` (repeatable, to pick packs from
//! a zip of several). `bin` does the work ([`ModInstaller`]): it reads the pack, works out
//! the changes, backs the database up and writes them in one transaction. This module
//! reserves the world from before planning until it is done (so no editor hold is taken
//! meanwhile), holds the game's writes while the tables change (as `/v1/world-hold` does)
//! and has the game take the new world (as `/v1/reload-world` does). A reload the game
//! refuses has the change undone and the world reloaded again.
//!
//! Every answer is the mod's record: what it changed (or would change), the backup, and
//! on a failure what happened and what was put back.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use serde_json::{Value, json};

use crate::auth::{Caller, Scope};
use crate::events::BoxFuture;
use crate::router::{ApiError, ApiState, AuditDetail, require};

/// The largest file a preview or an apply takes. Whole-realm exports (Blank Realm, Lair
/// Mod v2) are about 160 MB unpacked; zipped they are a fraction of that.
pub const MAX_UPLOAD: usize = 256 * 1024 * 1024;

/// A pack as the API was given it.
#[derive(Debug, Clone, Default)]
pub struct ModRequest {
    /// The file's name (`SpellMod_v2.1.zip`).
    pub name: String,
    /// The file.
    pub bytes: Vec<u8>,
    /// Skip the records the world has (`existing=skip`), else update them.
    pub skip_existing: bool,
    /// Only these tables (`only=`), empty for all.
    pub only: Vec<String>,
    /// Only these files of a zip (`file=`), empty for all but undo files.
    pub files: Vec<String>,
}

/// Holds the game's writes until the value is dropped.
pub type Hold = Box<dyn Send + Sync>;

/// What an apply or an undo may ask of the running game.
#[derive(Clone)]
pub struct Game {
    /// Holds the game's own writes while the world tables change.
    pub hold: Arc<dyn Fn() -> BoxFuture<'static, Result<Hold, String>> + Send + Sync>,
    /// Has the game take the world tables: the counts read, or why it would not.
    pub reload: Arc<dyn Fn() -> BoxFuture<'static, Result<Value, String>> + Send + Sync>,
}

/// A mod that was refused or failed: the status, a short code and the record.
#[derive(Debug, Clone)]
pub struct ModFailure {
    pub status: StatusCode,
    pub code: &'static str,
    /// The record (`{"status": "failed", "error": ..., "steps": [...]}`).
    pub record: Value,
}

/// What `/v1/mods` asks of the rest of the process; `bin` implements it.
pub trait ModInstaller: Send + Sync {
    /// The mods applied, newest first, without their change lists.
    fn list(&self) -> BoxFuture<'_, Result<Value, String>>;
    /// One mod's whole record.
    fn get(&self, id: String) -> BoxFuture<'_, Result<Option<Value>, String>>;
    /// What the pack would change; nothing is written.
    fn preview(&self, req: ModRequest) -> BoxFuture<'_, Result<Value, ModFailure>>;
    /// Backs up, writes the pack and has the game take it.
    fn apply(
        &self,
        req: ModRequest,
        by: String,
        game: Game,
    ) -> BoxFuture<'_, Result<Value, ModFailure>>;
    /// Puts back what mod `id` changed. `force`: even where a later mod changed the same
    /// records.
    fn undo(
        &self,
        id: String,
        by: String,
        force: bool,
        game: Game,
    ) -> BoxFuture<'_, Result<Value, ModFailure>>;
}

/// A server that takes no mods (the tests' in-process servers).
pub struct NoMods;

fn unavailable() -> ModFailure {
    ModFailure {
        status: StatusCode::SERVICE_UNAVAILABLE,
        code: "mods_unavailable",
        record: json!({ "error": "this server takes no mod packs" }),
    }
}

impl ModInstaller for NoMods {
    fn list(&self) -> BoxFuture<'_, Result<Value, String>> {
        Box::pin(async { Ok(json!({ "mods": [] })) })
    }
    fn get(&self, _id: String) -> BoxFuture<'_, Result<Option<Value>, String>> {
        Box::pin(async { Ok(None) })
    }
    fn preview(&self, _req: ModRequest) -> BoxFuture<'_, Result<Value, ModFailure>> {
        Box::pin(async { Err(unavailable()) })
    }
    fn apply(
        &self,
        _req: ModRequest,
        _by: String,
        _game: Game,
    ) -> BoxFuture<'_, Result<Value, ModFailure>> {
        Box::pin(async { Err(unavailable()) })
    }
    fn undo(
        &self,
        _id: String,
        _by: String,
        _force: bool,
        _game: Game,
    ) -> BoxFuture<'_, Result<Value, ModFailure>> {
        Box::pin(async { Err(unavailable()) })
    }
}

/// The request from the query and the body. `name`, `existing`, `only` (comma separated or
/// repeated) and `file` (repeated).
fn request(query: Option<String>, body: Bytes) -> Result<ModRequest, ApiError> {
    let mut req = ModRequest {
        bytes: body.to_vec(),
        ..ModRequest::default()
    };
    let query = query.unwrap_or_default();
    for (k, v) in form_urlencoded(&query) {
        match k.as_str() {
            "name" => req.name = v,
            "existing" => match v.as_str() {
                "update" => req.skip_existing = false,
                "skip" => req.skip_existing = true,
                _ => return Err(ApiError(StatusCode::BAD_REQUEST, "bad_existing")),
            },
            "only" => req.only.extend(
                v.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from),
            ),
            "file" => req.files.push(v),
            _ => return Err(ApiError(StatusCode::BAD_REQUEST, "bad_query")),
        }
    }
    if req.bytes.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "no_file"));
    }
    if req.name.is_empty() {
        req.name = "upload".into();
    }
    Ok(req)
}

/// `a=1&b=x%20y` as pairs, `+` as a space.
fn form_urlencoded(q: &str) -> Vec<(String, String)> {
    fn decode(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'+' => out.push(b' '),
                b'%' if i + 2 < b.len() => {
                    let hex = |c: u8| char::from(c).to_digit(16);
                    match (hex(b[i + 1]), hex(b[i + 2])) {
                        (Some(h), Some(l)) => {
                            out.push((h * 16 + l) as u8);
                            i += 2;
                        }
                        _ => out.push(b'%'),
                    }
                }
                c => out.push(c),
            }
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    }
    q.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (decode(k), decode(v))
        })
        .collect()
}

/// What the API gives an apply or an undo: holds and reloads, refused while an editor's
/// hold is held.
fn game(state: &ApiState) -> Game {
    let world = state.world.clone();
    let st = state.clone();
    Game {
        hold: Arc::new(move || {
            let world = world.clone();
            Box::pin(async move { world.hold().await.map_err(|e| e.to_string()) })
        }),
        reload: Arc::new(move || {
            let st = st.clone();
            Box::pin(async move {
                crate::reload::reload_reason(&st)
                    .await
                    .map(|(counts, ms)| json!({ "reloaded": counts, "ms": ms }))
            })
        }),
    }
}

fn failed(f: ModFailure) -> Response {
    let mut body = f.record.clone();
    if let Some(o) = body.as_object_mut() {
        o.insert("error_code".into(), json!(f.code));
    }
    let mut resp = (f.status, Json(body)).into_response();
    resp.extensions_mut().insert(AuditDetail(json!({
        "failure": f.code,
        "id": f.record.get("id"),
        "error": f.record.get("error"),
    })));
    resp
}

fn audited(v: Value) -> Response {
    let detail = json!({
        "id": v.get("id"),
        "source": v.get("source"),
        "status": v.get("status"),
        "counts": v.get("counts"),
    });
    let mut resp = Json(v).into_response();
    resp.extensions_mut().insert(AuditDetail(detail));
    resp
}

/// `GET /v1/mods`.
pub async fn list(State(state): State<ApiState>, Extension(caller): Extension<Caller>) -> Response {
    if let Err(e) = require(&caller, Scope::Read) {
        return e.into_response();
    }
    match state.mods.list().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => {
            tracing::error!(%e, "listing the mods");
            ApiError(StatusCode::INTERNAL_SERVER_ERROR, "internal").into_response()
        }
    }
}

/// `GET /v1/mods/{id}`.
pub async fn get(
    State(state): State<ApiState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
) -> Response {
    if let Err(e) = require(&caller, Scope::Read) {
        return e.into_response();
    }
    match state.mods.get(id).await {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => ApiError(StatusCode::NOT_FOUND, "no_such_mod").into_response(),
        Err(e) => {
            tracing::error!(%e, "reading a mod");
            ApiError(StatusCode::INTERNAL_SERVER_ERROR, "internal").into_response()
        }
    }
}

/// `POST /v1/mods/preview`: what the pack would change.
pub async fn preview(
    State(state): State<ApiState>,
    Extension(caller): Extension<Caller>,
    RawQuery(query): RawQuery,
    body: Bytes,
) -> Response {
    if let Err(e) = require(&caller, Scope::Write) {
        return e.into_response();
    }
    let req = match request(query, body) {
        Ok(r) => r,
        Err(e) => return e.into_response(),
    };
    match state.mods.preview(req).await {
        Ok(v) => Json(v).into_response(),
        Err(f) => failed(f),
    }
}

/// `POST /v1/mods/apply`: backs up, applies and reloads; the record.
pub async fn apply(
    State(state): State<ApiState>,
    Extension(caller): Extension<Caller>,
    RawQuery(query): RawQuery,
    body: Bytes,
) -> Response {
    if let Err(e) = require(&caller, Scope::Admin) {
        return e.into_response();
    }
    let _reservation = match state.world_hold.reserve_mod() {
        Some(r) => r,
        None => return ApiError(StatusCode::CONFLICT, "held").into_response(),
    };
    let req = match request(query, body) {
        Ok(r) => r,
        Err(e) => return e.into_response(),
    };
    match state
        .mods
        .apply(req, caller.name.clone(), game(&state))
        .await
    {
        Ok(v) => audited(v),
        Err(f) => failed(f),
    }
}

/// `POST /v1/mods/{id}/undo` (`?force=true` past a later mod's changes).
pub async fn undo(
    State(state): State<ApiState>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Err(e) = require(&caller, Scope::Admin) {
        return e.into_response();
    }
    let _reservation = match state.world_hold.reserve_mod() {
        Some(r) => r,
        None => return ApiError(StatusCode::CONFLICT, "held").into_response(),
    };
    let force = q.get("force").is_some_and(|v| v == "true" || v == "1");
    match state
        .mods
        .undo(id, caller.name.clone(), force, game(&state))
        .await
    {
        Ok(v) => audited(v),
        Err(f) => failed(f),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries_decode() {
        assert_eq!(
            form_urlencoded("name=Spell%20Mod.zip&only=spells,items&file=a+b.mdb&x"),
            vec![
                ("name".into(), "Spell Mod.zip".into()),
                ("only".into(), "spells,items".into()),
                ("file".into(), "a b.mdb".into()),
                ("x".into(), String::new()),
            ]
        );
        assert_eq!(
            form_urlencoded("a=%zz%4"),
            vec![("a".into(), "%zz%4".into())]
        );
    }

    #[tokio::test]
    async fn failures_keep_the_code_and_committed_status() {
        let r = failed(ModFailure {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "record_save_failed",
            record: json!({ "status": "applied", "error": "record.json was not saved" }),
        });
        assert_eq!(r.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let bytes = axum::body::to_bytes(r.into_body(), usize::MAX)
            .await
            .unwrap();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["error_code"], "record_save_failed");
        assert_eq!(v["status"], "applied");
    }

    #[test]
    fn a_request_needs_a_file_and_known_options() {
        let q = |s: &str| Some(s.to_string());
        let r = request(
            q("name=x.zip&existing=skip&only=spells&only=items"),
            Bytes::from_static(b"PK"),
        )
        .unwrap();
        assert!(r.skip_existing);
        assert_eq!(r.only, vec!["spells", "items"]);
        assert!(request(q("name=x.zip"), Bytes::new()).is_err());
        assert!(request(q("existing=maybe"), Bytes::from_static(b"x")).is_err());
        assert!(request(q("color=red"), Bytes::from_static(b"x")).is_err());
        assert_eq!(
            request(None, Bytes::from_static(b"x")).unwrap().name,
            "upload"
        );
    }
}
