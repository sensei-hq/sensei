//! Health endpoint — thin wrapper over `sensei_bootstrap::check`.
//!
//! The daemon does NOT reshape the response. Every consumer (Tauri app,
//! external clients) gets the same `HealthPayload` shape the bootstrap
//! crate produces.

use crate::api::state::AppState;
use axum::{extract::State, response::Json};
use sensei_bootstrap::{self as bootstrap, HealthPayload};
use std::time::Instant;

static START_TIME: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

pub(crate) fn init_uptime() {
    START_TIME.get_or_init(Instant::now);
}

fn uptime_seconds() -> u64 {
    START_TIME.get().map(|t| t.elapsed().as_secs()).unwrap_or(0)
}

/// GET /live — cheap liveness (#102): version + uptime only, no component
/// check, so it answers immediately even when `/health` (the full
/// Foundation probe — Podman VM calls on Windows, the database, Ollama)
/// takes seconds. `senseid status` and the CLI's alive/version probes use
/// this; `/health` stays the full check the app renders. The pid is the
/// daemon's own (#72): `senseid stop` ends the pid that answered, never
/// a recycled pid from a stale pid file.
pub(crate) async fn live() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "ok": true,
        "version": env!("CARGO_PKG_VERSION"),
        "uptime_seconds": uptime_seconds(),
        "pid": std::process::id(),
    }))
}

/// How long a `/health` probe result may be reused (#134). The probe spawns
/// subprocesses (brew/pg_isready/psql) and costs ~0.5s; the app boot gate
/// polls `/health` in a loop, so a short TTL collapses poll bursts to one
/// probe per window. Uptime and `daemon_db_mode` are refreshed per
/// response, so only the component snapshot ages — by at most this much.
const HEALTH_TTL: std::time::Duration = std::time::Duration::from_millis(2_000);

static HEALTH_CACHE: std::sync::OnceLock<
    std::sync::Mutex<Option<(std::time::Instant, HealthPayload)>>,
> = std::sync::OnceLock::new();

fn health_cache() -> &'static std::sync::Mutex<Option<(std::time::Instant, HealthPayload)>> {
    HEALTH_CACHE.get_or_init(|| std::sync::Mutex::new(None))
}

fn cache_fresh(cached_at: std::time::Instant, now: std::time::Instant) -> bool {
    now.duration_since(cached_at) < HEALTH_TTL
}

pub(crate) async fn health() -> Json<HealthPayload> {
    let now = std::time::Instant::now();
    // Lock only to read/clone a fresh entry — never held across the probe
    // await below (the handler future must stay Send).
    let fresh_hit = {
        let slot = health_cache().lock().expect("health cache poisoned");
        match &*slot {
            Some((at, cached)) if cache_fresh(*at, now) => Some(cached.clone()),
            _ => None,
        }
    };
    let mut payload = match fresh_hit {
        Some(cached) => cached,
        None => {
            let probed =
                tokio::task::spawn_blocking(|| bootstrap::check(env!("CARGO_PKG_VERSION")))
                    .await
                    .expect("health check task panicked");
            *health_cache().lock().expect("health cache poisoned") = Some((now, probed.clone()));
            probed
        }
    };
    payload.uptime_seconds = uptime_seconds();
    // Report the daemon's own DB-connection mode. The component probe above only
    // says whether Postgres is reachable; this says whether *this* daemon has a
    // working pool — the two diverge when the daemon lost the cold-boot race and
    // is degraded while Postgres is up (until the background self-heal reconnects).
    payload.daemon_db_mode = Some(crate::api::resilience::db_mode());
    Json(payload)
}

// ── Watcher endpoints (unchanged) ───────────────────────────────────────────

pub(crate) async fn watcher_status(State(state): State<AppState>) -> Json<serde_json::Value> {
    let watcher =
        sensei_engine::watcher::root_watcher::RootWatcher::instance(state.task_queue.clone());

    if let Ok(w) = watcher.lock() {
        let status = format!("{:?}", w.status());
        let roots: Vec<serde_json::Value> = w
            .roots()
            .iter()
            .map(|(path, root)| {
                serde_json::json!({
                    "path": path.to_string_lossy(),
                    "excluded": root.excluded,
                })
            })
            .collect();
        // Liveness surface (P1): so a stalled/dead watcher is never silent again.
        // The watchdog owns `healthy`; `last_event_at_ms` is the heartbeat the
        // watch thread updates on every fs event, queryable from out here.
        let h = w.health();
        Json(serde_json::json!({
            "status": status,
            "roots": roots,
            "healthy": h.healthy(),
            "thread_alive": h.thread_alive(),
            "stream_healthy": h.stream_healthy(),
            "last_event_at_ms": h.last_event_at_ms(),
            "started_at_ms": h.started_at_ms(),
            "roots_watched": h.roots_watched(),
        }))
    } else {
        Json(serde_json::json!({ "status": "error", "message": "lock poisoned" }))
    }
}

pub(crate) async fn watcher_unregister(
    axum::extract::Json(body): axum::extract::Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let path = body.get("path").and_then(|v| v.as_str()).unwrap_or("");
    if path.is_empty() {
        return Json(serde_json::json!({ "error": "path required" }));
    }

    let queue = std::sync::Arc::new(sensei_engine::tasks::queue::TaskQueue::new());
    let watcher = sensei_engine::watcher::root_watcher::RootWatcher::instance(queue);

    if let Ok(mut w) = watcher.lock() {
        w.unregister(&std::path::PathBuf::from(path));
        Json(serde_json::json!({ "ok": true, "unregistered": path }))
    } else {
        Json(serde_json::json!({ "error": "lock poisoned" }))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_is_fresh_within_ttl_and_stale_beyond_it() {
        let t0 = std::time::Instant::now();
        assert!(cache_fresh(t0, t0), "same instant is fresh");
        assert!(cache_fresh(t0, t0 + HEALTH_TTL / 2), "half-TTL is fresh");
        assert!(!cache_fresh(t0, t0 + HEALTH_TTL), "exactly TTL is stale");
        assert!(!cache_fresh(t0, t0 + HEALTH_TTL * 2), "past TTL is stale");
    }
}
