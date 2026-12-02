//! The toggles route the app reads for nav gating. What a toggle is, and the
//! guard that enforces one, live in `crate::toggles`.

use crate::api::state::AppState;
use crate::toggles::effective_payload;
use axum::Json;
use axum::extract::State;

/// `GET /api/toggles/effective`: states for nav gating plus the locally
/// overridden ids (for the "modified toggles" badge). Ungated itself (a
/// gate that needs a gate is a deadlock).
pub async fn effective(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(effective_payload(&state.toggles))
}
