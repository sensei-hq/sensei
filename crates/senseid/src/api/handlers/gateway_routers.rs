//! `/api/gateway/routers/*` — read endpoints for the wizard's
//! Inference stage and any future router introspection UI.

use crate::api::state::AppState;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::Json,
};
use sensei_engine::auth_mode::{AuthMode, AuthSurface, TransitionOutcome};
use sensei_engine::gateway_keys;
use sensei_engine::gateway_routers::{REGISTRY, find};
use serde::Deserialize;
use std::collections::HashMap;

/// `configured` and `key_error` for one router (#285): `configured` is `null`
/// when its key exists but could not be read, and `key_error` says why.
fn configured_fields(
    needs_key: bool,
    standing: &gateway_keys::KeyStanding,
) -> (serde_json::Value, serde_json::Value) {
    use gateway_keys::KeyStanding;
    use serde_json::Value;
    match (needs_key, standing) {
        (false, _) | (true, KeyStanding::Set(_)) => (Value::Bool(true), Value::Null),
        (true, KeyStanding::NotSet) => (Value::Bool(false), Value::Null),
        (true, KeyStanding::Unreadable(why)) => (Value::Null, Value::String(why.clone())),
    }
}

type HandlerError = (StatusCode, Json<serde_json::Value>);

fn internal_error(error: String) -> HandlerError {
    (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": error })))
}

/// Every registry router's configured auth kind, from the database —
/// the runtime source of truth for which keychain slot each router
/// resolves. Routers with no row or a `none` type are absent (callers
/// default them to `api_key`, today's behavior).
async fn router_kinds_map(
    pg: &sensei_store::pg_store::PgStore,
) -> Result<HashMap<String, AuthMode>, HandlerError> {
    let mut kinds = HashMap::new();
    for r in REGISTRY {
        let db = pg.router_auth_type(r.id).await.map_err(internal_error)?;
        if let Some(mode) = db.as_deref().and_then(AuthMode::parse_db) {
            kinds.insert(r.id.to_string(), mode);
        }
    }
    Ok(kinds)
}

/// Every router's gateway-literal credential for its CURRENT kind
/// (subscription tokens mapped by `credential_refresh_value`), read in
/// one blocking task for `refresh_router_keys`. Shared by the set,
/// clear, and auth-mode handlers so a kind change takes effect without
/// a daemon restart.
async fn refresh_gateway_keys(state: &AppState) -> Result<(), HandlerError> {
    let kinds = router_kinds_map(&state.pg).await?;
    let snapshot: HashMap<String, Option<String>> = tokio::task::spawn_blocking(move || {
        let resolver = sensei_engine::gateway_setup::init::kind_aware_resolver(&kinds);
        REGISTRY.iter().map(|r| (r.id.to_string(), resolver(r.id))).collect()
    })
    .await
    .map_err(|e| internal_error(format!("keychain refresh spawn failed: {e}")))?;
    state.gateway.refresh_router_keys(|id| snapshot.get(id).cloned().flatten()).await;
    Ok(())
}

/// Whether transitioning `router_id` TO `target` may proceed: the
/// target kind's credential actually resolves — its keychain slot
/// (legacy fallback for `api_key`), or the router's well-known env
/// credential for `api_key`. Subscription additionally requires an
/// adapter shape that carries it. Blocking; callers spawn it.
fn router_target_resolvable(router_id: &str, target: AuthMode) -> bool {
    use sensei_engine::gateway_setup::init::subscription_supported;

    match target {
        AuthMode::Subscription => {
            subscription_supported(router_id)
                && gateway_keys::key_standing_for_mode(router_id, target)
                    .usable(router_id)
                    .is_some()
        }
        AuthMode::ApiKey => {
            gateway_keys::key_standing_for_mode(router_id, target).usable(router_id).is_some()
                || router_env_key_present(router_id)
        }
    }
}

/// The baseline config's `api_key_env` per router — the env fallback a
/// transition to `api_key` may resolve through.
fn router_env_key_present(router_id: &str) -> bool {
    let var = match router_id {
        "anthropic" => "ANTHROPIC_API_KEY",
        "openai" => "OPENAI_API_KEY",
        _ => return false,
    };
    std::env::var_os(var).is_some_and(|v| !v.is_empty())
}

/// The daemon's answer to a completed transition decision, shared by
/// the router and assistant auth-mode endpoints.
pub(crate) fn transition_reply(
    outcome: TransitionOutcome,
) -> Result<Json<serde_json::Value>, HandlerError> {
    match outcome {
        TransitionOutcome::Committed { from, to, .. } => Ok(Json(serde_json::json!({
            "outcome": "committed", "from": from.as_db(), "to": to.as_db()
        }))),
        TransitionOutcome::NoOp { current } => Ok(Json(serde_json::json!({
            "outcome": "noop", "mode": current.as_db()
        }))),
        TransitionOutcome::Refused(why) => Err((
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "outcome": "refused", "error": why })),
        )),
    }
}

/// GET /api/gateway/routers — every known router + `configured` flag
/// from Keychain, and its current `auth_mode` (the configured credential
/// kind: `api_key` / `subscription` / `none` for local routers).
pub(crate) async fn list_routers(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    // Current kind per router from the database (the runtime truth);
    // absent rows read as `api_key`, today's behavior everywhere.
    let mut auth_types: HashMap<String, String> = HashMap::new();
    for r in REGISTRY {
        let db = state.pg.router_auth_type(r.id).await.map_err(internal_error)?;
        auth_types.insert(r.id.to_string(), db.unwrap_or_else(|| "api_key".to_string()));
    }
    // Keychain reads are blocking (quiet since #283) — run off-runtime.
    let entries = tokio::task::spawn_blocking(move || {
        REGISTRY
            .iter()
            .map(|r| {
                let auth_mode = auth_types.get(r.id).map(String::as_str).unwrap_or("api_key");
                let kind = AuthMode::parse_db(auth_mode).unwrap_or(AuthMode::ApiKey);
                let standing = if r.needs_key {
                    gateway_keys::key_standing_for_mode(r.id, kind)
                } else {
                    gateway_keys::KeyStanding::NotSet
                };
                let (configured, key_error) = configured_fields(r.needs_key, &standing);
                serde_json::json!({
                    "id":           r.id,
                    "name":         r.name,
                    "providers":    r.providers,
                    "capabilities": r.capabilities,
                    "needs_key":    r.needs_key,
                    "configured":   configured,
                    "key_error":    key_error,
                    "auth_mode":    auth_mode,
                })
            })
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("router enumeration failed: {e}") })),
        )
    })?;
    Ok(Json(serde_json::json!({ "routers": entries })))
}

/// GET /api/gateway/routers/{id}/providers — providers fronted by
/// this router. Single-element today; future multi-provider routers
/// (Bedrock) return many.
pub(crate) async fn router_providers(
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let router = find(&id)
        .ok_or((StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "unknown router" }))))?;
    Ok(Json(serde_json::json!({ "providers": router.providers })))
}

/// GET /api/gateway/routers/{id}/models — models reachable through
/// this router. Walks the gateway's model registry filtered by
/// router id.
pub(crate) async fn router_models(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let _router = find(&id)
        .ok_or((StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "unknown router" }))))?;
    let models = state.gateway.list_models_for_router(&id).await.map_err(|e| {
        (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() })))
    })?;
    Ok(Json(serde_json::json!({ "models": models })))
}

/// GET /api/gateway/models — flat list of all models, each entry
/// router-qualified.
pub(crate) async fn list_all_models(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let models = state.gateway.list_models().await.map_err(|e| {
        (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() })))
    })?;
    Ok(Json(serde_json::json!({ "models": models })))
}

#[derive(Deserialize)]
pub(crate) struct SetKeyBody {
    pub key: String,
    /// Credential kind slot to store into (`api_key` / `subscription`).
    /// Absent keeps the legacy write, exactly as before kind slots.
    pub kind: Option<String>,
}

/// Parse a request `kind`/`mode` value; anything but the two credential
/// kinds is refused by name, never defaulted into a slot.
pub(crate) fn parse_requested_mode(raw: &str) -> Result<AuthMode, HandlerError> {
    AuthMode::parse_db(raw).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": format!("unknown auth kind {raw:?} — use api_key or subscription")
            })),
        )
    })
}

/// POST /api/gateway/routers/{id}/key — store the router's API key
/// in the Keychain and refresh the gateway's in-memory RouterConfig so
/// the next request picks it up without a daemon restart.
pub(crate) async fn set_router_key(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<SetKeyBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let router = find(&id)
        .ok_or((StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "unknown router" }))))?;
    if !router.needs_key {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": format!("{} does not need a key", id) })),
        ));
    }
    if body.key.trim().is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "key must not be empty" })),
        ));
    }
    let kind = match body.kind.as_deref() {
        Some(raw) => Some(parse_requested_mode(raw)?),
        None => None,
    };
    let id_clone = id.clone();
    let key_owned = body.key;
    // Saving a key is the user's own action, so it may prompt (#283).
    tokio::task::spawn_blocking(move || {
        gateway_keys::allow_prompt(|| match kind {
            Some(mode) => gateway_keys::set_key_for_mode(&id_clone, mode, &key_owned),
            None => gateway_keys::set_key(&id_clone, &key_owned),
        })
    })
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("keychain spawn failed: {e}") })),
        )
    })?
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("keychain write failed: {e}") })),
        )
    })?;
    refresh_gateway_keys(&state).await?;
    Ok(Json(serde_json::json!({ "ok": true, "configured": true })))
}

#[derive(Deserialize)]
pub(crate) struct ClearKeyQuery {
    /// Credential kind slot to clear; absent keeps the legacy delete.
    pub kind: Option<String>,
}

/// DELETE /api/gateway/routers/{id}/key — remove the router's API
/// key from the Keychain and clear the in-memory RouterConfig entry so
/// subsequent requests do not use a stale key. `?kind=` clears that
/// kind's slot instead (the other kind's credential stays for a
/// switch back).
pub(crate) async fn clear_router_key(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<ClearKeyQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let router = find(&id)
        .ok_or((StatusCode::NOT_FOUND, Json(serde_json::json!({ "error": "unknown router" }))))?;
    if !router.needs_key {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": format!("{} does not need a key", id) })),
        ));
    }
    let kind = match query.kind.as_deref() {
        Some(raw) => Some(parse_requested_mode(raw)?),
        None => None,
    };
    let id_clone = id.clone();
    // The user's own action, so it may prompt (#283).
    tokio::task::spawn_blocking(move || {
        gateway_keys::allow_prompt(|| match kind {
            Some(mode) => gateway_keys::delete_key_for_mode(&id_clone, mode),
            None => gateway_keys::delete_key(&id_clone),
        })
    })
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("keychain spawn failed: {e}") })),
        )
    })?
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("keychain delete failed: {e}") })),
        )
    })?;
    refresh_gateway_keys(&state).await?;
    Ok(Json(serde_json::json!({ "ok": true, "configured": false })))
}

#[derive(Deserialize)]
pub(crate) struct AuthModeBody {
    pub mode: String,
    pub reason: Option<String>,
}

/// POST /api/gateway/routers/{id}/auth-mode — transition one router
/// between `api_key` and `subscription`. The target credential must
/// resolve first (its keychain slot, or the env fallback for
/// `api_key`); a refusal changes neither the config nor the history.
/// A commit also re-resolves the gateway's in-memory keys kind-aware,
/// so the new kind serves traffic without a daemon restart.
pub(crate) async fn set_router_auth_mode(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<AuthModeBody>,
) -> Result<Json<serde_json::Value>, HandlerError> {
    // No registry pre-check: the transition service speaks DB truth —
    // a router the DB knows but whose adapter carries no subscription
    // shape refuses (409), only a name with no row is unknown (404).
    let target = parse_requested_mode(&body.mode)?;
    let probe_id = id.clone();
    let resolvable =
        tokio::task::spawn_blocking(move || router_target_resolvable(&probe_id, target))
            .await
            .map_err(|e| internal_error(format!("credential probe spawn failed: {e}")))?;
    let outcome = sensei_engine::auth_mode::transition_auth_mode(
        &state.pg,
        &AuthSurface::Router(id),
        target,
        "user",
        body.reason.as_deref(),
        resolvable,
    )
    .await
    .map_err(internal_error)?;
    if let TransitionOutcome::Refused(why) = &outcome
        && why.starts_with("unknown router")
    {
        return Err((
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "outcome": "refused", "error": why })),
        ));
    }
    let committed = matches!(outcome, TransitionOutcome::Committed { .. });
    let reply = transition_reply(outcome)?;
    if committed {
        refresh_gateway_keys(&state).await?;
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::configured_fields;
    use sensei_engine::gateway_keys::KeyStanding;
    use serde_json::{Value, json};

    /// #285: the listing tells "not set" from "could not read".
    #[test]
    fn a_router_key_is_configured_unset_or_unreadable() {
        assert_eq!(configured_fields(false, &KeyStanding::NotSet), (json!(true), Value::Null));
        assert_eq!(
            configured_fields(true, &KeyStanding::Set("sk".into())),
            (json!(true), Value::Null)
        );
        assert_eq!(configured_fields(true, &KeyStanding::NotSet), (json!(false), Value::Null));
        assert_eq!(
            configured_fields(
                true,
                &KeyStanding::Unreadable("keychain access needs approval".into())
            ),
            (Value::Null, json!("keychain access needs approval"))
        );
    }
}
