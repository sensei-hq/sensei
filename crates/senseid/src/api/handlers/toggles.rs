//! The toggles route the app reads for nav gating. What a toggle is, and the
//! guard that enforces one, live in `sensei_engine::toggles`.

use sensei_engine::toggles::effective_payload;

/// `GET /api/toggles/effective`: states for nav gating plus the locally
/// overridden ids (for the "modified toggles" badge). Ungated itself (a
/// gate that needs a gate is a deadlock).
pub async fn effective(
    axum::extract::State(state): axum::extract::State<crate::api::state::AppState>,
) -> axum::Json<serde_json::Value> {
    axum::Json(effective_payload(&state.toggles))
}
