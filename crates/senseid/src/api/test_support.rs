//! Test fixtures that need the HTTP API's state: an `AppState` built around a
//! task context, with its stream hub and diagram cache. They moved up from
//! `tasks::test_support` (architecture step 9c) because nothing below the API
//! may name it.

use std::sync::Arc;

/// The API state around `ctx`'s own store, queue, gateway, event channel and
/// tracker runtime, for a test that drives a route and a handler against the
/// same database and queue.
pub(crate) fn state_of(
    ctx: &sensei_engine::tasks::executor::TaskContext,
) -> crate::api::state::AppState {
    // As `main` records it at startup: the version the core stamps a
    // configuration with.
    sensei_foundation::product::record_version(env!("CARGO_PKG_VERSION")).unwrap();
    let state = Arc::new(crate::api::state::SharedState {
        task_queue: ctx.queue.clone(),
        pg: ctx.pg().clone(),
        gateway: ctx.gateway.clone(),
        event_tx: ctx.event_tx.clone(),
        breaker: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
        toggles: std::sync::Arc::new(sensei_engine::toggles::ToggleState::all_on_for_tests()),
        provisioning: None,
        diagrams: std::sync::Arc::new(crate::api::diagram_cache::DiagramCache::new(
            crate::api::diagram_cache::DIAGRAM_CACHE_ENTRIES,
        )),
        trackers: ctx.trackers.clone(),
        streams: crate::api::stream::StreamHub::new(),
    });
    // Mirror server boot: framed SSE runs behind every broadcast, so
    // route-level stream tests see what production subscribers see.
    // (Per-test runtimes drop these tasks with the test.)
    crate::api::stream::spawn_frame_loggers(
        &state.streams,
        state.event_tx.subscribe(),
        ctx.queue.sender().subscribe(),
    );
    state
}

/// [`make_ctx`]'s API state, for a test that needs only the routes.
pub(crate) async fn make_state() -> crate::api::state::AppState {
    state_of(&*sensei_engine::tasks::test_support::make_ctx().await)
}
