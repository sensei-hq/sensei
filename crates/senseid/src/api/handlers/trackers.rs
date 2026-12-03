//! Tracker connection routes (spec R8). Every route sits behind
//! `origin_guard::local_caller_guard`; reads included, as they return client
//! issue summaries. Errors are fixed codes, never raw messages.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::api::state::AppState;

use crate::api::handlers::err;
use sensei_engine::sdlc::ticket::ticket_figures;
use sensei_engine::tracker::adapter_for_kind;
use sensei_engine::tracker::connect::{ConnectError, connect, disconnect};
use sensei_engine::tracker::runtime::sync_stored;
use sensei_engine::tracker::sync::SyncError;
use sensei_engine::tracker::usage::{
    sprint_usages, ticket_usage_by_repo, ticket_usages, unlinked_in_sprint,
};
use sensei_model::model::tracker::status::{WritebackFacts, status, writeback_state};
use sensei_model::model::tracker::{TrackerError, TrackerKind, TrackerLevel, ValidateError};
use sensei_store::pg_store::trackers::TrackerRow;

/// One-second waits a first sync spends on a running sync before leaving it to the tick.
const FIRST_SYNC_BUSY_RETRIES: u32 = 15 * 60;

/// The house error envelope (`handlers::err`): a status and `{"error": code}`.
/// Helpers return it as their `Err`; handlers turn it into a response at the edge.
pub(crate) type ApiErr = (StatusCode, Json<serde_json::Value>);

fn fail(status: StatusCode, code: &str) -> ApiErr {
    err(status, code)
}

fn internal() -> ApiErr {
    fail(StatusCode::INTERNAL_SERVER_ERROR, "internal")
}

/// The workspace's uuid, or the response to return (404 for an unknown workspace:
/// `resolve_workspace_uuid` accepts any well-formed uuid without checking it).
pub(crate) async fn known_workspace(state: &AppState, id: &str) -> Result<uuid::Uuid, ApiErr> {
    let uuid = crate::api::util::resolve_workspace_uuid(state, id)
        .await
        .map_err(|_| internal())?
        .ok_or_else(|| fail(StatusCode::NOT_FOUND, "workspace_not_found"))?;
    match state.pg.get_workspace(&uuid).await {
        Ok(Some(_)) => Ok(uuid),
        Ok(None) => Err(fail(StatusCode::NOT_FOUND, "workspace_not_found")),
        Err(_) => Err(internal()),
    }
}

/// The connection as the API shows it. Never the token, never the keyring name.
async fn view(state: &AppState, row: &TrackerRow) -> Result<serde_json::Value, ApiErr> {
    let pg = &state.pg;
    let (tasks, sprints) = pg.tracker_counts(row.id).await.map_err(|_| internal())?;
    let (assigned, failing, not_private) =
        pg.writeback_counts(row.id).await.map_err(|_| internal())?;
    let fields = pg.tracker_fields(row.id).await.map_err(|_| internal())?;
    let mapped = fields.iter().filter(|f| f.metric.is_some()).count();
    // What the adapter can write (tracker-forge-comment-writeback F10). A row of an
    // unregistered kind is a defect, never a guessed capability.
    let caps = sensei_engine::tracker::capabilities_of_kind(&row.kind).map_err(|_| internal())?;
    let (wb_state, wb_error) = writeback_state(&WritebackFacts {
        enabled: row.writeback_enabled,
        writeback_error: row.writeback_error.as_deref(),
        owner_known: row.owner_ref.is_some(),
        owner_state: row.owner_state.as_deref(),
        owner_error: row.owner_error.as_deref(),
        assigned,
    });
    // R9: the stale threshold is the schedule's interval; the row is seeded, so a
    // missing one is a defect, not a reason to guess.
    let interval = pg
        .load_schedule("tracker_sync")
        .await
        .map_err(|_| internal())?
        .ok_or_else(internal)?
        .interval_secs;
    let st =
        status(row.last_success_at, row.last_error.is_some(), interval as i64, chrono::Utc::now());
    let (history_error, history_at) =
        pg.tracker_history_state(row.id).await.map_err(|_| internal())?;
    let sdlc_project =
        sensei_engine::sdlc::sprint_replay::project_sdlc(pg, row.id, chrono::Utc::now())
            .await
            .map_err(|_| internal())?;
    Ok(serde_json::json!({
        "id": row.id,
        "kind": row.kind,
        "level": row.level,
        "base_url": row.base_url,
        "account": row.account,
        "external_scope": row.external_scope,
        "board_ref": row.board_ref,
        "board_name": row.params.get("board_name"),
        // GitLab (§G3, §G10): where sprints come from, when that last changed, and
        // the board's current path (Replace token rebuilds the board URL from it).
        // Null for Jira.
        "sprint_source": row.params.get("sprint_source"),
        "sprint_source_changed_at": row.params.get("sprint_source_changed_at"),
        "full_path": row.params.get("full_path"),
        // GitHub (tracker-github §H7): the project's address and the iteration field
        // in use, which Replace token re-sends. Null for Jira and GitLab.
        "url": row.params.get("url"),
        "iteration_field": row.params.get("iteration_field"),
        "status": st.as_str(),
        "last_success_at": row.last_success_at,
        "last_error": row.last_error,
        "counts": {"tasks": tasks, "sprints": sprints},
        // W8: mapped fields make the fields surface.
        "writeback": {
            "enabled": row.writeback_enabled,
            "state": wb_state.as_str(),
            "surface": if mapped > 0 { "fields" } else { "comment" },
            "mapped": mapped,
            "assigned": assigned,
            "failing": failing,
            // F7: assigned tickets skipped because their repository is not private.
            "not_private": not_private,
            "supports": {"comment": caps.comment, "fields": caps.fields},
            "error": wb_error,
        },
        // S4: the ticket-history task's last run.
        "history": {"error": history_error, "at": history_at},
        "sdlc_project": sdlc_project,
    }))
}

/// `GET /api/workspaces/{id}/trackers`
pub(crate) async fn list_trackers(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let workspace = match known_workspace(&state, &id).await {
        Ok(p) => p,
        Err(r) => return r.into_response(),
    };
    let rows = match state.pg.trackers_for_workspace(workspace).await {
        Ok(rows) => rows,
        Err(_) => return internal().into_response(),
    };
    let mut views = Vec::with_capacity(rows.len());
    for row in &rows {
        match view(&state, row).await {
            Ok(v) => views.push(v),
            Err(r) => return r.into_response(),
        }
    }
    Json(views).into_response()
}

/// `POST /api/workspaces/{id}/trackers` — `{kind, level, …adapter fields}`.
pub(crate) async fn connect_tracker(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let workspace = match known_workspace(&state, &id).await {
        Ok(p) => p,
        Err(r) => return r.into_response(),
    };
    let field = |k: &str| body.get(k).and_then(|v| v.as_str());
    let Some(adapter) = field("kind").and_then(TrackerKind::parse).and_then(adapter_for_kind)
    else {
        return fail(StatusCode::UNPROCESSABLE_ENTITY, "unsupported_tracker").into_response();
    };
    let level = match field("level").map(TrackerLevel::parse) {
        Some(Some(level)) => level,
        Some(None) => {
            return fail(StatusCode::UNPROCESSABLE_ENTITY, "invalid_level").into_response();
        }
        None => return fail(StatusCode::UNPROCESSABLE_ENTITY, "level_required").into_response(),
    };
    let params = match adapter.connect_params(&body) {
        Ok(p) => p,
        Err(e) => return fail(StatusCode::UNPROCESSABLE_ENTITY, e.code()).into_response(),
    };
    // Connect stays interactive: no 429 retries during validation.
    let transport = match state.trackers.transports.transport(
        &params.base_url,
        adapter.auth(&params.account, &params.token),
        0,
        adapter.reads_graphql(),
    ) {
        Ok(t) => t,
        Err(e) => return fail(StatusCode::BAD_GATEWAY, e.code()).into_response(),
    };
    let (base_url, board_ref) = (params.base_url.clone(), params.board_ref.clone());
    let rt = state.trackers.clone();
    let pg = &state.pg;
    let connected = match connect(
        pg,
        rt.secrets.clone(),
        adapter,
        transport.as_ref(),
        workspace,
        level,
        params,
    )
    .await
    {
        Ok(c) => c,
        Err(e) => return connect_failure(e, &base_url, &board_ref).into_response(),
    };
    let row = match pg.tracker_by_id(connected.tracker_id).await {
        Ok(Some(row)) => row,
        _ => return internal().into_response(),
    };
    // The first sync runs in the background: connect never waits on a sync. The
    // site's other boards moved to this token, so they sync again too.
    for id in std::iter::once(row.id).chain(connected.rekeyed.iter().copied()) {
        spawn_first_sync(pg.clone(), rt.clone(), id);
    }
    match view(&state, &row).await {
        Ok(v) => (
            StatusCode::CREATED,
            Json(serde_json::json!({"tracker": v, "first_sync": {"pending": true}})),
        )
            .into_response(),
        Err(r) => r.into_response(),
    }
}

/// Sync a just-connected (or just re-keyed) board in the background. A sync
/// already running (e.g. on the old credential) is waited out, bounded, rather
/// than dropping the first sync.
fn spawn_first_sync(
    pg: sensei_store::pg_store::PgStore,
    rt: std::sync::Arc<sensei_engine::tracker::runtime::TrackerRuntime>,
    id: uuid::Uuid,
) {
    tokio::spawn(async move {
        for _ in 0..FIRST_SYNC_BUSY_RETRIES {
            match sync_current(&pg, &rt, id).await {
                Err(SyncError::Busy) => tokio::time::sleep(std::time::Duration::from_secs(1)).await,
                Err(e) => {
                    tracing::warn!(tracker_id = %id, "tracker first sync: {e:?}");
                    return;
                }
                Ok(_) => return,
            }
        }
        tracing::warn!(tracker_id = %id, "tracker first sync: still busy; the scheduled sync will run it");
    });
}

/// Times a sync re-reads its row after the credential changed under it.
const SUPERSEDED_RETRIES: u32 = 3;

/// Sync the tracker on the credential its row names now: a sync superseded by a
/// re-key re-reads the row and runs again, a bounded number of times.
async fn sync_current(
    pg: &sensei_store::pg_store::PgStore,
    rt: &sensei_engine::tracker::runtime::TrackerRuntime,
    id: uuid::Uuid,
) -> Result<sensei_store::pg_store::trackers::ApplyCounts, SyncError> {
    let mut outcome = Err(SyncError::Superseded);
    for _ in 0..SUPERSEDED_RETRIES {
        let row = pg.tracker_by_id(id).await.map_err(SyncError::Db)?.ok_or(SyncError::Gone)?;
        outcome = sync_stored(pg, rt, &row).await;
        if outcome != Err(SyncError::Superseded) {
            break;
        }
    }
    outcome
}

fn connect_failure(e: ConnectError, base_url: &str, board_ref: &str) -> ApiErr {
    match e {
        ConnectError::BoardAlreadyConnected { workspace_id, workspace_name } => (
            StatusCode::CONFLICT,
            Json(serde_json::json!({
                "error": "board_already_connected",
                "workspace": {"id": workspace_id, "name": workspace_name},
            })),
        ),
        ConnectError::Validate(ValidateError::BoardNotFound) => (
            StatusCode::NOT_FOUND,
            Json(
                serde_json::json!({"error": "board_not_found", "base_url": base_url, "board_ref": board_ref}),
            ),
        ),
        ConnectError::Validate(ValidateError::BoardProjectMismatch) => {
            fail(StatusCode::UNPROCESSABLE_ENTITY, "board_project_mismatch")
        }
        ConnectError::Validate(ValidateError::IterationFieldAmbiguous(fields)) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({"error": "iteration_field_ambiguous", "fields": fields})),
        ),
        ConnectError::Validate(ValidateError::Tracker(e)) => {
            fail(tracker_error_status(e), e.code())
        }
        ConnectError::CredentialStore => {
            fail(StatusCode::INTERNAL_SERVER_ERROR, "credential_store")
        }
        ConnectError::Db(_) => internal(),
    }
}

/// The status a tracker route answers a `TrackerError` with (W7): the credential was
/// refused (401/403), sensei could not read its own keyring (500), or the tracker
/// failed (502).
fn tracker_error_status(e: sensei_model::model::tracker::TrackerError) -> StatusCode {
    use sensei_model::model::tracker::TrackerError as E;
    match e {
        E::Unauthorized => StatusCode::UNAUTHORIZED,
        E::Forbidden => StatusCode::FORBIDDEN,
        E::TokenMissing | E::CredentialStore => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::BAD_GATEWAY,
    }
}

/// The mapped fields as the routes return them, in metric order (W7).
fn fields_body(rows: &[sensei_store::pg_store::trackers::FieldRow]) -> serde_json::Value {
    let mapped: Vec<_> = rows
        .iter()
        .filter_map(|r| {
            Some(serde_json::json!({"metric": r.metric.as_deref()?, "field_ref": r.field_ref}))
        })
        .collect();
    serde_json::json!({"fields": mapped})
}

/// `GET /api/workspaces/{id}/trackers/{tracker}/fields`
pub(crate) async fn get_tracker_fields(
    State(state): State<AppState>,
    Path((id, tracker)): Path<(String, String)>,
) -> Response {
    let row = match known_tracker(&state, &id, &tracker).await {
        Ok(row) => row,
        Err(r) => return r.into_response(),
    };
    match state.pg.tracker_fields(row.id).await {
        Ok(rows) => Json(fields_body(&rows)).into_response(),
        Err(_) => internal().into_response(),
    }
}

/// `PUT /api/workspaces/{id}/trackers/{tracker}/fields` — replace the mapped set (W7),
/// refused with the first failing check, in order.
pub(crate) async fn put_tracker_fields(
    State(state): State<AppState>,
    Path((id, tracker)): Path<(String, String)>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    use sensei_engine::tracker::writeback::TrackerMetric;
    let refuse = |code: &str, key: &str, value: &str| {
        let mut b = serde_json::json!({"error": code});
        b[key] = serde_json::json!(value);
        (StatusCode::UNPROCESSABLE_ENTITY, Json(b)).into_response()
    };
    // 1. The body's shape.
    let entries: Option<Vec<(String, String)>> =
        body.get("fields").and_then(|f| f.as_array()).and_then(|a| {
            a.iter()
                .map(|e| {
                    Some((
                        e.get("metric")?.as_str()?.to_string(),
                        e.get("field_ref")?.as_str()?.to_string(),
                    ))
                })
                .collect()
        });
    let Some(entries) = entries.filter(|_| body.as_object().is_some_and(|o| o.len() == 1)) else {
        return fail(StatusCode::UNPROCESSABLE_ENTITY, "invalid_body").into_response();
    };
    // 2. Known metrics, then 3. each metric and field once: each check over the whole body.
    if let Some((metric, _)) = entries.iter().find(|(m, _)| TrackerMetric::parse(m).is_none()) {
        return refuse("unknown_metric", "metric", metric);
    }
    let (mut metrics, mut refs) =
        (std::collections::HashSet::new(), std::collections::HashSet::new());
    for (metric, field_ref) in &entries {
        if !metrics.insert(metric.clone()) {
            return refuse("duplicate_mapping", "metric", metric);
        }
        if !refs.insert(field_ref.clone()) {
            return refuse("duplicate_mapping", "field_ref", field_ref);
        }
    }
    // 4. The tracker (its adapter owns the field-id shape); 5. that shape, before any
    // network call.
    let row = match known_tracker(&state, &id, &tracker).await {
        Ok(row) => row,
        Err(r) => return r.into_response(),
    };
    let Some(adapter) = sensei_model::model::tracker::TrackerKind::parse(&row.kind)
        .and_then(sensei_engine::tracker::adapter_for_kind)
    else {
        return fail(StatusCode::UNPROCESSABLE_ENTITY, "unsupported_tracker").into_response();
    };
    if let Some(r) = fields_refusal(adapter.capabilities()) {
        return r.into_response();
    }
    if let Some((_, bad)) = entries.iter().find(|(_, r)| !adapter.field_ref_shape(r)) {
        return refuse("invalid_field_ref", "field_ref", bad);
    }
    // The board's lock, as sync and the pass hold it: a mapping never changes under a pass.
    let Some(_guard) = state.trackers.locks.try_lock(row.id) else {
        return fail(StatusCode::CONFLICT, "busy").into_response();
    };
    // 6–7. What the tracker says, with no 429 retries: Save never waits one out.
    let pg = &state.pg;
    let (known, tasks) =
        match (pg.tracker_fields(row.id).await, pg.writeback_tasks(row.id, false).await) {
            (Ok(rows), Ok(tasks)) => (rows, tasks),
            _ => return internal().into_response(),
        };
    // A field's values are sensei's own while it is mapped, or retired with a clear
    // still pending on some ticket; any other value on the board is someone else's.
    let ours = |field_ref: &str| {
        known.iter().filter(|k| k.field_ref == field_ref).any(|k| match k.retired_at {
            Some(at) if k.metric.is_none() => {
                tasks.iter().any(|t| sensei_engine::tracker::writeback::clear_pending(t, at))
            }
            _ => true,
        })
    };
    let tracker_failed = |e: sensei_model::model::tracker::TrackerError| {
        fail(tracker_error_status(e), e.code()).into_response()
    };
    let t = match sensei_engine::tracker::runtime::transport_for(&state.trackers, adapter, &row, 0)
        .await
    {
        Ok(t) => t,
        Err(e) => return tracker_failed(e),
    };
    let wanted: Vec<String> = entries.iter().map(|(_, r)| r.clone()).collect();
    if !wanted.is_empty() {
        let checks = match adapter.check_fields(t.as_ref(), &wanted).await {
            Ok(c) => c,
            Err(e) => return tracker_failed(e),
        };
        if let Some(c) = checks.iter().find(|c| !c.exists) {
            return refuse("field_not_found", "field_ref", &c.field_ref);
        }
        if let Some(c) = checks.iter().find(|c| !c.numeric) {
            return refuse("field_not_number", "field_ref", &c.field_ref);
        }
        let board = row.board_scope();
        for field_ref in wanted.iter().filter(|r| !ours(r)) {
            match adapter.field_in_use(t.as_ref(), &board, field_ref).await {
                Ok(false) => {}
                Ok(true) => return refuse("field_in_use", "field_ref", field_ref),
                Err(e) => return tracker_failed(e),
            }
        }
    }
    if pg.replace_tracker_fields(row.id, &entries).await.is_err() {
        return internal().into_response();
    }
    match pg.tracker_fields(row.id).await {
        Ok(rows) => Json(fields_body(&rows)).into_response(),
        Err(_) => internal().into_response(),
    }
}

/// `DELETE /api/workspaces/{id}/trackers/{tracker}`
pub(crate) async fn disconnect_tracker(
    State(state): State<AppState>,
    Path((id, tracker)): Path<(String, String)>,
) -> Response {
    let row = match known_tracker(&state, &id, &tracker).await {
        Ok(row) => row,
        Err(r) => return r.into_response(),
    };
    match disconnect(&state.pg, state.trackers.secrets.clone(), row.workspace_id, row.id).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => fail(StatusCode::NOT_FOUND, "tracker_not_found").into_response(),
        Err(_) => internal().into_response(),
    }
}

/// §G8: turning write-back on for a tracker whose adapter cannot write the comment is a
/// 409. Turning it off is always allowed.
fn writeback_refusal(kind: &str, enabling: bool) -> Result<Option<ApiErr>, String> {
    Ok(toggle_refusal(sensei_engine::tracker::capabilities_of_kind(kind)?, enabling))
}

/// Pure: the 409 for turning write-back on with an adapter that cannot write the comment
/// (tracker-forge-comment-writeback F1).
fn toggle_refusal(
    caps: sensei_model::model::tracker::Capabilities,
    enabling: bool,
) -> Option<ApiErr> {
    (enabling && !caps.comment).then(|| fail(StatusCode::CONFLICT, "writeback_unsupported"))
}

/// Pure: the 409 for mapping fields on an adapter that cannot write them (F1).
fn fields_refusal(caps: sensei_model::model::tracker::Capabilities) -> Option<ApiErr> {
    (!caps.fields).then(|| fail(StatusCode::CONFLICT, "fields_unsupported"))
}

/// `PATCH /api/workspaces/{id}/trackers/{tracker}` — exactly `{"writeback_enabled": bool}` (W8).
pub(crate) async fn patch_tracker(
    State(state): State<AppState>,
    Path((id, tracker)): Path<(String, String)>,
    Json(body): Json<serde_json::Value>,
) -> Response {
    let enabled = match body.as_object() {
        Some(o) if o.len() == 1 => o.get("writeback_enabled").and_then(|v| v.as_bool()),
        _ => None,
    };
    let Some(enabled) = enabled else {
        return fail(StatusCode::UNPROCESSABLE_ENTITY, "invalid_body").into_response();
    };
    let row = match known_tracker(&state, &id, &tracker).await {
        Ok(row) => row,
        Err(r) => return r.into_response(),
    };
    match writeback_refusal(&row.kind, enabled) {
        Ok(None) => {}
        Ok(Some(r)) => return r.into_response(),
        Err(_) => return internal().into_response(),
    }
    let pg = &state.pg;
    match pg.set_writeback_enabled(row.id, enabled).await {
        Ok(true) => {}
        Ok(false) => return fail(StatusCode::NOT_FOUND, "tracker_not_found").into_response(),
        Err(_) => return internal().into_response(),
    }
    let row = match pg.tracker_by_id(row.id).await {
        Ok(Some(row)) => row,
        Ok(None) => return fail(StatusCode::NOT_FOUND, "tracker_not_found").into_response(),
        Err(_) => return internal().into_response(),
    };
    match view(&state, &row).await {
        Ok(v) => Json(v).into_response(),
        Err(r) => r.into_response(),
    }
}

/// `POST /api/workspaces/{id}/trackers/{tracker}/sync`
pub(crate) async fn sync_tracker(
    State(state): State<AppState>,
    Path((id, tracker)): Path<(String, String)>,
) -> Response {
    let row = match known_tracker(&state, &id, &tracker).await {
        Ok(row) => row,
        Err(r) => return r.into_response(),
    };
    match sync_current(&state.pg, &state.trackers, row.id).await {
        Ok(c) => Json(serde_json::json!({"counts": {
            "sprints": c.sprints, "tasks": c.tasks, "removed": c.removed,
            "links": c.links, "skipped_members": c.skipped_members,
        }}))
        .into_response(),
        Err(SyncError::Busy) => fail(StatusCode::CONFLICT, "busy").into_response(),
        Err(SyncError::Gone) => fail(StatusCode::NOT_FOUND, "tracker_not_found").into_response(),
        Err(SyncError::Superseded) => fail(StatusCode::CONFLICT, "superseded").into_response(),
        Err(SyncError::Failed(e)) => fail(StatusCode::BAD_GATEWAY, e.code()).into_response(),
        Err(SyncError::Db(_)) => internal().into_response(),
    }
}

/// `GET /api/workspaces/{id}/tracker-tasks/{key}`
pub(crate) async fn get_tracker_task(
    State(state): State<AppState>,
    Path((id, key)): Path<(String, String)>,
) -> Response {
    let workspace = match known_workspace(&state, &id).await {
        Ok(p) => p,
        Err(r) => return r.into_response(),
    };
    let pg = &state.pg;
    let task = match pg.tracker_task_detail(workspace, &key).await {
        Ok(Some(task)) => task,
        Ok(None) => match discover_on_miss(&state, workspace, &key).await {
            Ok(task) => task,
            Err(r) => return r.into_response(),
        },
        Err(_) => return internal().into_response(),
    };
    let usage = match ticket_usages(pg, task.tracker_id, Some(&[task.id])).await {
        Ok(mut u) => u.remove(&task.id).unwrap_or_default(),
        Err(_) => return internal().into_response(),
    };
    let by_repo = match ticket_usage_by_repo(pg, task.tracker_id, task.id).await {
        Ok(r) => r,
        Err(_) => return internal().into_response(),
    };
    let own = std::collections::HashMap::from([(task.id, usage.clone())]);
    let sdlc = match ticket_figures(pg, task.tracker_id, workspace, &[task.id], &own).await {
        Ok(mut f) => f.remove(&task.id),
        Err(_) => return internal().into_response(),
    };
    let sessions: Vec<serde_json::Value> = task
        .sessions
        .iter()
        .map(|s| {
            let links: Vec<serde_json::Value> = s
                .links
                .iter()
                .map(|l| {
                    serde_json::json!({
                        "source": l.source, "matched_key": l.matched_key, "mentions": l.mentions,
                    })
                })
                .collect();
            serde_json::json!({"id": s.id, "started_at": s.started_at, "links": links})
        })
        .collect();
    Json(serde_json::json!({
        "task": {
            "tracker_id": task.tracker_id, "key": task.key, "summary": task.summary, "issue_type": task.issue_type,
            "status": task.status, "removed": task.removed, "assigned_to_me": task.assigned_to_me,
            "writeback_status": task.writeback_status, "writeback_at": task.writeback_at,
        },
        "usage": usage,
        "sdlc": sdlc,
        "by_repo": by_repo,
        "sessions": sessions,
    }))
    .into_response()
}

/// Longest a lookup waits on discovery, across all of the workspace's boards, before answering.
const LOOKUP_DISCOVERY: std::time::Duration = std::time::Duration::from_secs(30);

/// R11 lookup: a key in the shape of one of the workspace's boards that sensei
/// has not synced is fetched once before answering, from each board in level
/// order until one has it, all within one [`LOOKUP_DISCOVERY`]. A board that is
/// busy or failing does not stop the others: a found ticket wins, then a board
/// that answered it has no such ticket, then the first failure.
pub(crate) async fn discover_on_miss(
    state: &AppState,
    workspace: uuid::Uuid,
    key: &str,
) -> Result<sensei_store::pg_store::trackers::TaskDetail, ApiErr> {
    let trackers = state.pg.trackers_for_workspace(workspace).await.map_err(|_| internal())?;
    let until = tokio::time::Instant::now() + LOOKUP_DISCOVERY;
    let (mut not_on_board, mut failure) = (None, None);
    for tracker in &trackers {
        match discover_on(state, workspace, tracker, key, until).await {
            Ok(Discovered::Task(task)) => return Ok(task),
            Ok(Discovered::NotOnBoard(miss)) => {
                not_on_board.get_or_insert(miss);
            }
            Ok(Discovered::Nothing) => {}
            Err(e) => {
                failure.get_or_insert(e);
            }
        }
    }
    Err(not_on_board.or(failure).unwrap_or_else(|| fail(StatusCode::NOT_FOUND, "task_not_found")))
}

/// What asking one board for a missing key found.
enum Discovered {
    Task(sensei_store::pg_store::trackers::TaskDetail),
    /// The key has this board's shape, and the board answered it has no such ticket.
    NotOnBoard(ApiErr),
    /// The key is not in this board's shape, or the board was not asked.
    Nothing,
}

async fn discover_on(
    state: &AppState,
    workspace: uuid::Uuid,
    tracker: &TrackerRow,
    key: &str,
    until: tokio::time::Instant,
) -> Result<Discovered, ApiErr> {
    use sensei_engine::tracker::discover::{DiscoverError, Scope};
    let keys = [key.to_string()];
    let run = sensei_engine::tracker::runtime::discover_stored(
        &state.pg,
        &state.trackers,
        tracker,
        Scope::Keys(&keys),
    );
    match tokio::time::timeout_at(until, run).await {
        Err(_) => Err(fail(StatusCode::BAD_GATEWAY, TrackerError::Transport.code())),
        Ok(Ok(out)) if !out.inserted.is_empty() => {
            match state.pg.tracker_task_detail(workspace, key).await {
                Ok(Some(task)) => Ok(Discovered::Task(task)),
                Ok(None) => Ok(Discovered::Nothing),
                Err(_) => Err(internal()),
            }
        }
        Ok(Ok(out)) => Ok(match out.not_on_board.first() {
            Some(k) => Discovered::NotOnBoard((
                StatusCode::NOT_FOUND,
                Json(
                    serde_json::json!({"error": "task_not_on_board", "key": k, "board_ref": tracker.board_ref}),
                ),
            )),
            None => Discovered::Nothing,
        }),
        Ok(Err(DiscoverError::Busy)) => Err(fail(StatusCode::CONFLICT, "busy")),
        Ok(Err(DiscoverError::Failed(e))) => Err(fail(StatusCode::BAD_GATEWAY, e.code())),
        Ok(Err(DiscoverError::Db(_))) => Err(internal()),
        // Paused after a recent failure, or re-connected meanwhile: answer from what is stored.
        Ok(Err(DiscoverError::Paused | DiscoverError::Gone)) => Ok(Discovered::Nothing),
    }
}

/// One of the workspace's trackers, or the response to return: 404
/// `workspace_not_found`, or 404 `tracker_not_found` for an id that is not a
/// tracker of this workspace.
async fn known_tracker(state: &AppState, id: &str, tracker: &str) -> Result<TrackerRow, ApiErr> {
    let workspace = known_workspace(state, id).await?;
    let not_found = || fail(StatusCode::NOT_FOUND, "tracker_not_found");
    let tracker: uuid::Uuid = tracker.parse().map_err(|_| not_found())?;
    match state.pg.tracker_by_id(tracker).await {
        Ok(Some(row)) if row.workspace_id == workspace => Ok(row),
        Ok(_) => Err(not_found()),
        Err(_) => Err(internal()),
    }
}

/// `?sprint=` as one of the tracker's sprints (404 `sprint_not_found` otherwise).
async fn known_sprint(
    state: &AppState,
    tracker: uuid::Uuid,
    raw: &str,
) -> Result<uuid::Uuid, ApiErr> {
    let not_found = || fail(StatusCode::NOT_FOUND, "sprint_not_found");
    let id: uuid::Uuid = raw.parse().map_err(|_| not_found())?;
    let sprints = state.pg.tracker_sprints(tracker).await.map_err(|_| internal())?;
    sprints.iter().any(|s| s.id == id).then_some(id).ok_or_else(not_found)
}

/// `?sprint=<uuid>&include_removed=<bool>`
#[derive(Debug, serde::Deserialize)]
pub(crate) struct SprintQuery {
    sprint: Option<String>,
    #[serde(default)]
    backlog: bool,
    #[serde(default)]
    include_removed: bool,
}

/// `GET /api/workspaces/{id}/trackers/{tracker}/backlog` — the board's tickets in no sprint.
pub(crate) async fn get_backlog(
    State(state): State<AppState>,
    Path((id, tracker)): Path<(String, String)>,
) -> Response {
    let tracker = match known_tracker(&state, &id, &tracker).await {
        Ok(t) => t,
        Err(r) => return r.into_response(),
    };
    match sensei_engine::tracker::usage::backlog_usage(&state.pg, tracker.id).await {
        Ok(b) => Json(b).into_response(),
        Err(_) => internal().into_response(),
    }
}

/// `GET /api/workspaces/{id}/trackers/{tracker}/sprints` — one Sprints lane (D40).
pub(crate) async fn list_sprints(
    State(state): State<AppState>,
    Path((id, tracker)): Path<(String, String)>,
) -> Response {
    let tracker = match known_tracker(&state, &id, &tracker).await {
        Ok(t) => t,
        Err(r) => return r.into_response(),
    };
    let pg = &state.pg;
    let now = chrono::Utc::now();
    let sprints = match sprint_usages(pg, tracker.id, now).await {
        Ok(s) => s,
        Err(_) => return internal().into_response(),
    };
    let mut sdlc = match sensei_engine::sdlc::sprint_replay::sprint_sdlc(pg, tracker.id, now).await
    {
        Ok(f) => f,
        Err(_) => return internal().into_response(),
    };
    let rows: Vec<serde_json::Value> = sprints
        .into_iter()
        .map(|su| {
            let s = su.sprint;
            let mut row = serde_json::json!({
                "id": s.id, "name": s.name, "state": s.state, "start_at": s.start_at,
                "end_at": s.end_at, "complete_at": s.complete_at, "tasks": s.tasks,
                "sdlc": sdlc.remove(&s.id),
            });
            let parts = match su.parts {
                Ok(p) => serde_json::json!({
                    "candidates_in_window": p.candidates_in_window,
                    "linked_sprint": p.linked_sprint, "linked_other": p.linked_other,
                    "unlinked": p.unlinked, "reason": null,
                }),
                Err(reason) => serde_json::json!({
                    "candidates_in_window": null, "linked_sprint": null,
                    "linked_other": null, "unlinked": null, "reason": reason,
                }),
            };
            if let (Some(row), Some(parts)) = (row.as_object_mut(), parts.as_object()) {
                row.extend(parts.clone());
            }
            row
        })
        .collect();
    Json(rows).into_response()
}

/// `GET /api/workspaces/{id}/trackers/{tracker}/tasks?sprint=|backlog=true/// `GET /api/workspaces/{id}/trackers/{tracker}/tasks?sprint=&include_removed=`include_removed=`
pub(crate) async fn list_tracker_tasks(
    State(state): State<AppState>,
    Path((id, tracker)): Path<(String, String)>,
    axum::extract::Query(q): axum::extract::Query<SprintQuery>,
) -> Response {
    let tracker = match known_tracker(&state, &id, &tracker).await {
        Ok(t) => t,
        Err(r) => return r.into_response(),
    };
    let sprint = match q.sprint.as_deref() {
        Some(raw) => match known_sprint(&state, tracker.id, raw).await {
            Ok(s) => Some(s),
            Err(r) => return r.into_response(),
        },
        None => None,
    };
    use sensei_store::pg_store::tracker_usage::TaskScope;
    let scope = match (sprint, q.backlog) {
        (Some(_), true) => {
            return fail(StatusCode::UNPROCESSABLE_ENTITY, "sprint_or_backlog").into_response();
        }
        (Some(id), false) => TaskScope::Sprint(id),
        (None, true) => TaskScope::Backlog,
        (None, false) => TaskScope::All,
    };
    let pg = &state.pg;
    let tasks = match pg.tracker_task_rows(tracker.id, scope, q.include_removed).await {
        Ok(t) => t,
        Err(_) => return internal().into_response(),
    };
    let ids: Vec<uuid::Uuid> = tasks.iter().map(|t| t.id).collect();
    let mut usage = match ticket_usages(pg, tracker.id, Some(&ids)).await {
        Ok(u) => u,
        Err(_) => return internal().into_response(),
    };
    let mut sdlc = match ticket_figures(pg, tracker.id, tracker.workspace_id, &ids, &usage).await {
        Ok(f) => f,
        Err(_) => return internal().into_response(),
    };
    let named = |(id, name): &(uuid::Uuid, String)| serde_json::json!({"id": id, "name": name});
    let rows: Vec<serde_json::Value> = tasks
        .iter()
        .map(|t| {
            serde_json::json!({
                "key": t.key, "summary": t.summary, "issue_type": t.issue_type,
                "status": t.status, "removed": t.removed, "assigned_to_me": t.assigned_to_me,
                "writeback_status": t.writeback_status, "writeback_at": t.writeback_at,
                "current_sprint": t.current_sprint.as_ref().map(named),
                "sprints": t.sprints.iter().map(named).collect::<Vec<_>>(),
                // No linked sessions is a genuinely empty set: zero sessions, null sums.
                "usage": usage.remove(&t.id).unwrap_or_default(),
                "sdlc": sdlc.remove(&t.id),
            })
        })
        .collect();
    Json(rows).into_response()
}

/// `GET /api/workspaces/{id}/trackers/{tracker}/sessions/unlinked?sprint=`
pub(crate) async fn list_unlinked_sessions(
    State(state): State<AppState>,
    Path((id, tracker)): Path<(String, String)>,
    axum::extract::Query(q): axum::extract::Query<SprintQuery>,
) -> Response {
    let tracker = match known_tracker(&state, &id, &tracker).await {
        Ok(t) => t,
        Err(r) => return r.into_response(),
    };
    let Some(raw) = q.sprint.as_deref() else {
        return fail(StatusCode::UNPROCESSABLE_ENTITY, "sprint_required").into_response();
    };
    let sprint = match known_sprint(&state, tracker.id, raw).await {
        Ok(s) => s,
        Err(r) => return r.into_response(),
    };
    match unlinked_in_sprint(&state.pg, tracker.id, sprint, chrono::Utc::now()).await {
        Ok(Some(sessions)) => Json(
            sessions
                .iter()
                .map(
                    |s| serde_json::json!({"id": s.id, "started_at": s.started_at, "task": s.task}),
                )
                .collect::<Vec<_>>(),
        )
        .into_response(),
        Ok(None) => fail(StatusCode::NOT_FOUND, "sprint_not_found").into_response(),
        Err(_) => internal().into_response(),
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn an_ambiguous_iteration_field_is_422_with_the_names_to_choose_from() {
        let (status, axum::Json(body)) = super::connect_failure(
            sensei_engine::tracker::connect::ConnectError::Validate(
                sensei_model::model::tracker::ValidateError::IterationFieldAmbiguous(vec![
                    "Sprint".into(),
                    "Release".into(),
                ]),
            ),
            "https://api.github.com",
            "orgs/acme/3",
        );
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            body,
            serde_json::json!({"error": "iteration_field_ambiguous", "fields": ["Sprint", "Release"]})
        );
    }
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde_json::{Value, json};
    use std::sync::Arc;
    use tower::ServiceExt;

    /// tracker-forge-comment-writeback F1: the toggle needs the comment surface; mapping
    /// fields needs the fields surface. Turning write-back off is always allowed.
    #[test]
    fn write_back_is_refused_only_when_enabling_it_on_an_adapter_that_cannot() {
        use sensei_model::model::tracker::Capabilities;
        let none = Capabilities { history: false, comment: false, fields: false };
        let comment_only = Capabilities { history: false, comment: true, fields: false };
        let fields_only = Capabilities { history: false, comment: false, fields: true };
        let all = Capabilities { history: true, comment: true, fields: true };

        let (status, body) = super::toggle_refusal(none, true).expect("refused");
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body.0, json!({"error": "writeback_unsupported"}));
        assert!(super::toggle_refusal(none, false).is_none(), "turning it off is allowed");
        assert!(super::toggle_refusal(comment_only, true).is_none(), "the comment is enough");
        assert!(super::toggle_refusal(all, true).is_none());
        assert!(
            super::toggle_refusal(fields_only, true).is_some(),
            "fields alone are not the comment"
        );

        let (status, body) = super::fields_refusal(comment_only).expect("refused");
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(body.0, json!({"error": "fields_unsupported"}));
        assert!(super::fields_refusal(none).is_some());
        assert!(super::fields_refusal(all).is_none());
        assert!(super::fields_refusal(fields_only).is_none(), "the comment is not needed");

        // Through the registry: Jira can, an unknown kind is an error.
        assert!(super::writeback_refusal("jira", true).unwrap().is_none());
        assert!(super::writeback_refusal("not-a-kind", true).is_err());
    }

    use sensei_engine::tracker::runtime::test_support::{FakeFactory, fake_runtime};
    use sensei_engine::tracker::secret::test_support::MemoryStore;
    use sensei_engine::tracker::test_support::FakeBoard;
    use sensei_model::model::tracker::TrackerError;

    const SENTINEL: &str = "SENTINEL-TOKEN-XYZ";

    struct Harness {
        app: axum::Router,
        state: crate::api::state::AppState,
        store: Arc<MemoryStore>,
        factory: Arc<FakeFactory>,
        rt: Arc<sensei_engine::tracker::runtime::TrackerRuntime>,
    }

    async fn harness() -> Harness {
        let (rt, store, factory) = fake_runtime();
        let ctx = sensei_engine::tasks::test_support::make_ctx_with_trackers(rt.clone()).await;
        let state = crate::api::test_support::state_of(&ctx);
        Harness { app: crate::api::routes::create_router(state.clone()), state, store, factory, rt }
    }

    fn site() -> String {
        format!("t{}.atlassian.net", uuid::Uuid::new_v4().simple())
    }

    async fn workspace(h: &Harness) -> uuid::Uuid {
        h.state
            .pg
            .create_workspace(&format!("_test:tracker-api:{}", uuid::Uuid::new_v4()), None, None)
            .await
            .unwrap()
    }

    /// One request through the real router, from the local CLI by default.
    async fn call(
        h: &Harness,
        method: &str,
        uri: &str,
        body: Option<Value>,
        origin: Option<&str>,
    ) -> (StatusCode, String) {
        let mut b = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:7744");
        if let Some(o) = origin {
            b = b.header("origin", o);
        }
        let req = match body {
            Some(v) => b
                .header("content-type", "application/json")
                .body(Body::from(v.to_string()))
                .unwrap(),
            None => b.body(Body::empty()).unwrap(),
        };
        let resp = h.app.clone().oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        (status, String::from_utf8_lossy(&bytes).to_string())
    }

    fn json(s: &str) -> Value {
        serde_json::from_str(s).unwrap_or(Value::Null)
    }

    fn connect_body(site: &str) -> Value {
        board_body(site, "42", "sprint")
    }

    fn board_body(site: &str, board: &str, level: &str) -> Value {
        json!({
            "kind": "jira",
            "level": level,
            "board_url": format!("https://{site}/jira/software/projects/AUTH/boards/{board}"),
            "email": "dev@example.com",
            "api_token": SENTINEL,
        })
    }

    async fn connect(h: &Harness, p: uuid::Uuid, site: &str) -> (StatusCode, String) {
        call(h, "POST", &format!("/api/workspaces/{p}/trackers"), Some(connect_body(site)), None)
            .await
    }

    /// The workspace's first tracker, as `GET …/trackers` lists it.
    async fn tracker(h: &Harness, p: uuid::Uuid) -> String {
        let (_, body) = call(h, "GET", &format!("/api/workspaces/{p}/trackers"), None, None).await;
        json(&body)[0]["id"].as_str().unwrap().to_string()
    }

    /// Poll `GET …/trackers` until the status leaves `pending` (≤ 3 s).
    /// The first sync has FINISHED: its status is written AND its lock released.
    /// It writes the status before the lock drops, so a test that synced on the
    /// status alone could arrive in between and read `busy` — a 409 seen under the
    /// full parallel suite (2026-10-26).
    async fn settled(h: &Harness, p: uuid::Uuid) -> Value {
        for _ in 0..300 {
            let (_, body) =
                call(h, "GET", &format!("/api/workspaces/{p}/trackers"), None, None).await;
            let v = json(&body);
            let ids: Vec<uuid::Uuid> = v
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t["id"].as_str().and_then(|s| s.parse().ok()))
                .collect();
            let idle = ids.iter().all(|id| h.rt.locks.try_lock(*id).is_some());
            if v[0]["status"] != json!("pending") && idle {
                return v;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("first sync never finished");
    }

    #[tokio::test]
    async fn a_workspace_without_a_tracker_lists_empty_and_an_unknown_workspace_is_404() {
        let h = harness().await;
        let p = workspace(&h).await;
        assert_eq!(
            call(&h, "GET", &format!("/api/workspaces/{p}/trackers"), None, None).await,
            (StatusCode::OK, "[]".into())
        );
        let ghost = uuid::Uuid::new_v4();
        assert_eq!(
            call(&h, "GET", &format!("/api/workspaces/{ghost}/trackers"), None, None).await.0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn connect_returns_201_pending_then_the_first_sync_lands() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        let (status, body) = connect(&h, p, &s).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let v = json(&body);
        assert_eq!(v["first_sync"], json!({"pending": true}));
        assert_eq!(v["tracker"]["base_url"], json!(format!("https://{s}")));
        assert_eq!(v["tracker"]["board_ref"], json!("42"));
        let listed = settled(&h, p).await;
        assert_eq!(listed[0]["status"], json!("connected"), "{listed}");
        assert_eq!(listed[0]["counts"], json!({"tasks": 3, "sprints": 2}));
        assert_eq!(listed[0]["board_name"], json!("AUTH Scrum"));
        assert_eq!(listed[0]["external_scope"], json!("AUTH"));
    }

    /// tracker-github E10, E13 and the list fields, end to end: a GitHub project connects
    /// over HTTP against the recorded fixtures, lists the fields Replace token needs,
    /// refuses write-back, and cannot be connected by a second workspace.
    #[tokio::test]
    async fn a_github_project_connects_lists_its_settings_and_is_connected_once() {
        let h = harness().await;
        let (p, other) = (workspace(&h).await, workspace(&h).await);
        h.factory.serve_transport(
            sensei_engine::tracker::github::API_BASE,
            Arc::new(sensei_engine::tracker::github::test_support::RecordedGithub::load(&[
                "project",
            ])),
        );
        let body = json!({
            "kind": "github", "level": "sprint",
            "board_url": "https://github.com/orgs/acme/projects/2",
            "api_token": SENTINEL,
        });
        let (st, b) =
            call(&h, "POST", &format!("/api/workspaces/{p}/trackers"), Some(body.clone()), None)
                .await;
        assert_eq!(st, StatusCode::CREATED, "{b}");
        let row = &json(&b)["tracker"];
        assert_eq!(
            (row["kind"].clone(), row["board_ref"].clone(), row["account"].clone()),
            (json!("github"), json!("project:PVT_1"), json!("user1"))
        );
        assert_eq!(
            (row["url"].clone(), row["iteration_field"].clone()),
            (json!("https://github.com/orgs/acme/projects/2"), json!("Sprint"))
        );
        settled(&h, p).await;
        let t = tracker(&h, p).await;
        let (st, b) = call(
            &h,
            "PATCH",
            &format!("/api/workspaces/{p}/trackers/{t}"),
            Some(json!({"writeback_enabled": true})),
            None,
        )
        .await;
        // A GitHub tracker writes the comment (tracker-forge-comment-writeback F1, gate 3).
        assert_eq!(st, StatusCode::OK, "{b}");
        assert_eq!(json(&b)["writeback"]["enabled"], json!(true));
        // The same project, typed under another spelling, from another workspace.
        let again = json!({
            "kind": "github", "level": "sprint",
            "board_url": "https://github.com/orgs/ACME/projects/2/views/4",
            "api_token": SENTINEL,
        });
        let (st, b) =
            call(&h, "POST", &format!("/api/workspaces/{other}/trackers"), Some(again), None).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::CONFLICT, json!("board_already_connected"))
        );
    }

    /// tracker-github E10: the board is the project's node id, so the same project under
    /// a renamed owner path is still the same board.
    #[tokio::test]
    async fn a_github_project_under_a_renamed_path_is_still_one_board() {
        use sensei_engine::tracker::github::test_support::{RecordedGithub, fixture_body};
        let h = harness().await;
        let (p, other) = (workspace(&h).await, workspace(&h).await);
        let renamed = RecordedGithub::load(&["project"]).with(
            "ValidateOrg",
            json!({"owner": "acme2", "number": 2}),
            fixture_body("project", "validate_org"),
        );
        h.factory.serve_transport(sensei_engine::tracker::github::API_BASE, Arc::new(renamed));
        let connect = |board_url: &str| json!({"kind": "github", "level": "sprint", "board_url": board_url, "api_token": SENTINEL});
        let (st, b) = call(
            &h,
            "POST",
            &format!("/api/workspaces/{p}/trackers"),
            Some(connect("https://github.com/orgs/acme/projects/2")),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "{b}");
        settled(&h, p).await;
        let (st, b) = call(
            &h,
            "POST",
            &format!("/api/workspaces/{other}/trackers"),
            Some(connect("https://github.com/orgs/acme2/projects/2")),
            None,
        )
        .await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::CONFLICT, json!("board_already_connected"))
        );
    }

    /// tracker-github E8, E9, E13, end to end: a project with no Iteration field syncs
    /// with no sprints and no error; a failing items page fails the sync with
    /// `http_error` and leaves the tickets as they were; history-based figures read
    /// `unsupported_by_tracker`; the board holds its repository's scope.
    #[tokio::test]
    async fn a_github_sync_records_its_failure_and_changes_nothing() {
        use sensei_engine::tracker::github::test_support::RecordedGithub;
        let h = harness().await;
        let p = workspace(&h).await;
        h.factory.serve_transport(
            sensei_engine::tracker::github::API_BASE,
            Arc::new(RecordedGithub::load(&["project", "no-field"])),
        );
        let (st, b) = call(
            &h,
            "POST",
            &format!("/api/workspaces/{p}/trackers"),
            Some(json!({"kind": "github", "level": "sprint",
                        "board_url": "https://github.com/orgs/acme/projects/3", "api_token": SENTINEL})),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "{b}");
        let listed = settled(&h, p).await;
        assert_eq!(listed[0]["last_error"], Value::Null, "{listed}");
        assert_eq!(listed[0]["counts"], json!({"tasks": 1, "sprints": 0}));
        assert_eq!(listed[0]["iteration_field"], Value::Null);
        let t = tracker(&h, p).await;
        let (_, b) =
            call(&h, "GET", &format!("/api/workspaces/{p}/trackers/{t}/tasks"), None, None).await;
        assert!(json(&b).to_string().contains("acme/platform#2"), "{b}");
        let tracker_id: uuid::Uuid = t.parse().unwrap();
        assert_eq!(
            h.state.pg.trackers_holding_scope(p, "github.com/acme/platform").await.unwrap(),
            vec![tracker_id]
        );
        assert!(
            h.state.pg.trackers_holding_scope(p, "github.com/acme/none").await.unwrap().is_empty()
        );

        // Now the items page fails: the sync fails whole and the ticket stays.
        let failing = RecordedGithub::load(&["no-field"]).with(
            "Items",
            json!({"id": "PVT_3", "field": "", "after": null}),
            json!({"errors": [{"type": "SOMETHING_ELSE", "path": ["node"]}]}),
        );
        h.factory.serve_transport(sensei_engine::tracker::github::API_BASE, Arc::new(failing));
        let (st, _) =
            call(&h, "POST", &format!("/api/workspaces/{p}/trackers/{t}/sync"), None, None).await;
        assert_eq!(st, StatusCode::BAD_GATEWAY);
        let listed = settled(&h, p).await;
        assert_eq!(listed[0]["last_error"], json!("http_error"));
        assert_eq!(listed[0]["counts"], json!({"tasks": 1, "sprints": 0}), "nothing was removed");

        // A project with sprints: their history-based figures are unsupported, not pending.
        let q = workspace(&h).await;
        h.factory.serve_transport(
            sensei_engine::tracker::github::API_BASE,
            Arc::new(RecordedGithub::load(&["project"])),
        );
        let (st, b) = call(
            &h,
            "POST",
            &format!("/api/workspaces/{q}/trackers"),
            Some(json!({"kind": "github", "level": "sprint",
                        "board_url": "https://github.com/orgs/acme/projects/2", "api_token": SENTINEL})),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::CREATED, "{b}");
        settled(&h, q).await;
        let t = tracker(&h, q).await;
        let (st, b) =
            call(&h, "GET", &format!("/api/workspaces/{q}/trackers/{t}/sprints"), None, None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let reasons: Vec<Value> = json(&b)
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|s| {
                s["sdlc"]["reasons"].as_object().cloned().unwrap_or_default().into_values()
            })
            .collect();
        assert!(reasons.contains(&json!("unsupported_by_tracker")), "{reasons:?}");
        assert!(!reasons.contains(&json!("history_pending")), "{reasons:?}");
    }

    /// A GitHub credential is per owner (user decision 2026-11-09, amending D14 for
    /// GitHub): a fine-grained token covers one owner, so connecting a project of
    /// another owner keeps the first project's token; a project of the same owner
    /// moves it to the newest token, as one site does for Jira and GitLab.
    #[tokio::test]
    async fn github_tokens_are_shared_per_owner_not_per_site() {
        use sensei_engine::tracker::github::test_support::{RecordedGithub, fixture_body};
        let h = harness().await;
        let p = workspace(&h).await;
        let project = |kind: &str, owner: &str, number: u64, id: &str| {
            let mut env = fixture_body("project", "validate_org");
            let mut board = env["data"]["organization"]["projectV2"].take();
            board["id"] = json!(id);
            board["number"] = json!(number);
            board["owner"] = json!({"__typename": kind, "login": owner});
            let segment = if kind == "User" { "users" } else { "orgs" };
            board["url"] = json!(format!("https://github.com/{segment}/{owner}/projects/{number}"));
            if kind == "User" {
                json!({"data": {"user": {"projectV2": board}}})
            } else {
                json!({"data": {"organization": {"projectV2": board}}})
            }
        };
        let (bob, acme9) =
            (project("User", "bob", 5, "PVT_7"), project("Organization", "acme", 9, "PVT_8"));
        let node = |env: &Value, root: &str| json!({"data": {"node": env["data"][root]["projectV2"].clone()}});
        let no_items = json!({"data": {"node": {"items": {"pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": []}}}});
        let gh = RecordedGithub::load(&["project"])
            .with("ValidateUser", json!({"owner": "bob", "number": 5}), bob.clone())
            .with("ValidateOrg", json!({"owner": "acme", "number": 9}), acme9.clone())
            .with("Board", json!({"id": "PVT_7"}), node(&bob, "user"))
            .with("Board", json!({"id": "PVT_8"}), node(&acme9, "organization"))
            .with(
                "Items",
                json!({"id": "PVT_7", "field": "Sprint", "after": null}),
                no_items.clone(),
            )
            .with("Items", json!({"id": "PVT_8", "field": "Sprint", "after": null}), no_items);
        h.factory.serve_transport(sensei_engine::tracker::github::API_BASE, Arc::new(gh));
        let connect = |board_url: &str| json!({"kind": "github", "level": "sprint", "board_url": board_url, "api_token": SENTINEL});
        let uri = format!("/api/workspaces/{p}/trackers");
        let secret_of = |board_ref: &'static str| {
            let pg = h.state.pg.clone();
            async move {
                let (s,): (String,) = sqlx_core::query_as::query_as(
                    "SELECT secret_service FROM sensei.trackers WHERE workspace_id = $1 AND board_ref = $2",
                )
                .bind(p)
                .bind(board_ref)
                .fetch_one(pg.pool())
                .await
                .unwrap();
                s
            }
        };
        let (st, b) =
            call(&h, "POST", &uri, Some(connect("https://github.com/orgs/acme/projects/2")), None)
                .await;
        assert_eq!(st, StatusCode::CREATED, "{b}");
        settled(&h, p).await;
        let acme_token = secret_of("project:PVT_1").await;
        let (st, b) =
            call(&h, "POST", &uri, Some(connect("https://github.com/users/bob/projects/5")), None)
                .await;
        assert_eq!(st, StatusCode::CREATED, "{b}");
        settled(&h, p).await;
        assert_eq!(
            secret_of("project:PVT_1").await,
            acme_token,
            "another owner keeps its own token"
        );
        assert_ne!(secret_of("project:PVT_7").await, acme_token);
        let (st, b) =
            call(&h, "POST", &uri, Some(connect("https://github.com/orgs/acme/projects/9")), None)
                .await;
        assert_eq!(st, StatusCode::CREATED, "{b}");
        settled(&h, p).await;
        assert_eq!(
            secret_of("project:PVT_1").await,
            secret_of("project:PVT_8").await,
            "the same owner moves to the newest token"
        );
        assert_ne!(secret_of("project:PVT_7").await, secret_of("project:PVT_8").await);
    }

    /// D10, end to end: a GitLab board connects over HTTP against the recorded CE,
    /// syncs, takes write-back's comment but refuses mapped fields
    /// (tracker-forge-comment-writeback F1), and reads `unsupported_by_tracker` where its
    /// figures need history.
    #[tokio::test]
    async fn a_gitlab_board_connects_syncs_takes_the_comment_and_refuses_fields() {
        let h = harness().await;
        let p = workspace(&h).await;
        let gitlab = Arc::new(sensei_engine::tracker::gitlab::test_support::RecordedGitlab::load(
            "ce-closed-milestone",
        ));
        h.factory.serve_transport("https://gitlab.example.com", gitlab.clone());
        let body = json!({
            "kind": "gitlab", "level": "sprint",
            "board_url": "https://gitlab.example.com/groups/acme/-/boards",
            "confirm_host": "gitlab.example.com", "api_token": SENTINEL,
        });
        let (st, b) =
            call(&h, "POST", &format!("/api/workspaces/{p}/trackers"), Some(body), None).await;
        assert_eq!(st, StatusCode::CREATED, "{b}");
        let row = &json(&b)["tracker"];
        assert_eq!(
            (row["kind"].clone(), row["board_ref"].clone()),
            (json!("gitlab"), json!("group:857"))
        );
        assert_eq!(row["account"], json!("group_bot"));
        assert_eq!(
            (row["sprint_source"].clone(), row["full_path"].clone()),
            (json!("milestone"), json!("acme"))
        );
        assert_eq!(row["sprint_source_changed_at"], Value::Null, "a first source is not a change");
        settled(&h, p).await;
        let t = tracker(&h, p).await;
        let uri = format!("/api/workspaces/{p}/trackers/{t}");

        // A GitLab tracker writes the comment (tracker-forge-comment-writeback F1, gate 3).
        let (st, b) = call(&h, "PATCH", &uri, Some(json!({"writeback_enabled": true})), None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        assert_eq!(json(&b)["writeback"]["enabled"], json!(true));
        assert_eq!(json(&b)["writeback"]["supports"], json!({"comment": true, "fields": false}));
        let (st, _) =
            call(&h, "PATCH", &uri, Some(json!({"writeback_enabled": false})), None).await;
        assert_eq!(st, StatusCode::OK, "turning it off is allowed");
        // Mapped fields stay Jira-only (tracker-forge-comment-writeback F1): one entry
        // and the empty list are both refused before any request or write. A row seeded
        // under the store's feet proves `[]` did not reach `replace_tracker_fields`.
        let metric = sensei_engine::tracker::writeback::TrackerMetric::ALL[0].as_str();
        let tid: uuid::Uuid = t.parse().unwrap();
        h.state
            .pg
            .replace_tracker_fields(tid, &[(metric.to_string(), "seeded".to_string())])
            .await
            .unwrap();
        let requests = gitlab.calls.lock().unwrap().len();
        for fields in
            [json!({"fields": [{"metric": metric, "field_ref": "x"}]}), json!({"fields": []})]
        {
            let (st, b) = call(&h, "PUT", &format!("{uri}/fields"), Some(fields), None).await;
            assert_eq!(
                (st, json(&b)["error"].clone()),
                (StatusCode::CONFLICT, json!("fields_unsupported"))
            );
        }
        assert_eq!(gitlab.calls.lock().unwrap().len(), requests, "no request reached GitLab");
        let kept = h.state.pg.tracker_fields(tid).await.unwrap();
        assert_eq!(
            kept.iter().map(|r| r.field_ref.as_str()).collect::<Vec<_>>(),
            ["seeded"],
            "the stored mapping is untouched"
        );
        let (st, b) =
            call(&h, "PUT", &format!("{uri}/fields"), Some(json!({"fields": "x"})), None).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_body")),
            "a malformed body is still refused first"
        );

        let (st, b) = call(&h, "GET", &format!("{uri}/sprints"), None, None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let sprints = json(&b);
        assert_eq!(sprints.as_array().unwrap().len(), 1);
        let reasons = sprints[0]["sdlc"]["reasons"].as_object().expect("reasons").clone();
        assert!(!reasons.is_empty());
        assert!(reasons.values().all(|r| r == "unsupported_by_tracker"), "{reasons:?}");
    }

    #[tokio::test]
    async fn connect_refusals_carry_fixed_codes() {
        let h = harness().await;
        let p = workspace(&h).await;
        let uri = format!("/api/workspaces/{p}/trackers");
        let mut gitlab = connect_body(&site());
        gitlab["kind"] = json!("gitlab");
        let mut unknown = connect_body(&site());
        unknown["kind"] = json!("azure_devops");
        let mut no_level = connect_body(&site());
        no_level.as_object_mut().unwrap().remove("level");
        for (body, code) in [
            (gitlab, "host_not_confirmed"),
            (unknown, "unsupported_tracker"),
            (board_body(&site(), "42", "portfolio"), "invalid_level"),
            (no_level, "level_required"),
        ] {
            let (st, b) = call(&h, "POST", &uri, Some(body), None).await;
            assert_eq!(
                (st, json(&b)["error"].clone()),
                (StatusCode::UNPROCESSABLE_ENTITY, json!(code))
            );
        }
        let bad_url = json!({"kind": "jira", "level": "sprint", "board_url": "https://evil.example/boards/42", "email": "dev@example.com", "api_token": "t"});
        let (st, b) = call(&h, "POST", &uri, Some(bad_url), None).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_base_url"))
        );
        let no_email = json!({"kind": "jira", "level": "sprint", "board_url": format!("https://{}/jira/software/projects/AUTH/boards/42", site()), "api_token": "t"});
        let (st, b) = call(&h, "POST", &uri, Some(no_email), None).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("email_required"))
        );
    }

    #[tokio::test]
    async fn connect_maps_validation_failures() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(
            &format!("https://{s}"),
            FakeBoard::standard().fail("/rest/api/3/myself", TrackerError::Unauthorized),
        );
        let (st, b) = connect(&h, p, &s).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::UNAUTHORIZED, json!("unauthorized"))
        );
        assert_eq!(
            call(&h, "GET", &format!("/api/workspaces/{p}/trackers"), None, None).await.1,
            "[]"
        );

        let s2 = site();
        h.factory.serve(
            &format!("https://{s2}"),
            FakeBoard::standard().fail("/rest/agile/1.0/board/42", TrackerError::NotFound),
        );
        let (st, b) = connect(&h, p, &s2).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        assert_eq!(
            json(&b),
            json!({"error": "board_not_found", "base_url": format!("https://{s2}"), "board_ref": "42"})
        );
    }

    #[tokio::test]
    async fn a_board_owned_by_another_workspace_is_409_with_that_workspace() {
        let h = harness().await;
        let (p1, p2) = (workspace(&h).await, workspace(&h).await);
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        assert_eq!(connect(&h, p1, &s).await.0, StatusCode::CREATED);
        let (st, b) = connect(&h, p2, &s).await;
        assert_eq!(st, StatusCode::CONFLICT);
        let v = json(&b);
        assert_eq!(
            (v["error"].clone(), v["workspace"]["id"].clone()),
            (json!("board_already_connected"), json!(p1.to_string()))
        );
        assert!(
            v["workspace"]["name"].as_str().is_some_and(|n| n.starts_with("_test:tracker-api:"))
        );
    }

    #[tokio::test]
    async fn a_keyring_failure_is_500_credential_store() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        *h.store.fail_set.lock().unwrap() = true;
        let (st, b) = connect(&h, p, &s).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::INTERNAL_SERVER_ERROR, json!("credential_store"))
        );
    }

    #[tokio::test]
    async fn sync_returns_counts_busy_and_404() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        let ghost = uuid::Uuid::new_v4();
        let (st, b) =
            call(&h, "POST", &format!("/api/workspaces/{p}/trackers/{ghost}/sync"), None, None)
                .await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::NOT_FOUND, json!("tracker_not_found")),
            "no such tracker"
        );
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let id = tracker(&h, p).await;
        let uri = format!("/api/workspaces/{p}/trackers/{id}/sync");
        let (st, b) = call(&h, "POST", &uri, None, None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        assert_eq!(
            json(&b)["counts"],
            json!({"sprints": 2, "tasks": 3, "removed": 0, "links": 0, "skipped_members": 0})
        );
        // The sync's write-back pass holds the guard for a moment after it (W2).
        let mut held = None;
        for _ in 0..50 {
            held = h.rt.locks.try_lock(id.parse().unwrap());
            if held.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let _held = held.expect("the pass releases the guard");
        let (st, b) = call(&h, "POST", &uri, None, None).await;
        assert_eq!((st, json(&b)["error"].clone()), (StatusCode::CONFLICT, json!("busy")));
    }

    #[tokio::test]
    async fn a_failed_sync_is_502_with_its_code() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        connect(&h, p, &s).await;
        settled(&h, p).await;
        h.factory.serve(
            &format!("https://{s}"),
            FakeBoard::standard().fail("/rest/agile/1.0/board/42/sprint", TrackerError::Forbidden),
        );
        let id = tracker(&h, p).await;
        let (st, b) =
            call(&h, "POST", &format!("/api/workspaces/{p}/trackers/{id}/sync"), None, None).await;
        assert_eq!((st, json(&b)["error"].clone()), (StatusCode::BAD_GATEWAY, json!("forbidden")));
        let listed =
            json(&call(&h, "GET", &format!("/api/workspaces/{p}/trackers"), None, None).await.1);
        assert_eq!(
            (listed[0]["status"].clone(), listed[0]["last_error"].clone()),
            (json!("error"), json!("forbidden"))
        );
    }

    #[tokio::test]
    async fn disconnect_is_204_then_404() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let list = format!("/api/workspaces/{p}/trackers");
        let uri = format!("{list}/{}", tracker(&h, p).await);
        let foreign =
            format!("/api/workspaces/{}/trackers/{}", workspace(&h).await, tracker(&h, p).await);
        assert_eq!(
            call(&h, "DELETE", &foreign, None, None).await.0,
            StatusCode::NOT_FOUND,
            "another workspace cannot remove it"
        );
        assert_eq!(call(&h, "DELETE", &uri, None, None).await.0, StatusCode::NO_CONTENT);
        assert_eq!(call(&h, "GET", &list, None, None).await.1, "[]");
        let (st, b) = call(&h, "DELETE", &uri, None, None).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::NOT_FOUND, json!("tracker_not_found"))
        );
    }

    #[tokio::test]
    async fn the_routes_are_guarded_against_foreign_origins_and_hosts() {
        let h = harness().await;
        let p = workspace(&h).await;
        let uri = format!("/api/workspaces/{p}/trackers");
        assert_eq!(
            call(&h, "GET", &uri, None, Some("https://evil.example")).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call(&h, "GET", &uri, None, Some("tauri://localhost")).await.0,
            StatusCode::OK,
            "the desktop app"
        );
        let rebound = Request::builder()
            .uri(&uri)
            .header("host", "evil.example:7744")
            .body(Body::empty())
            .unwrap();
        assert_eq!(h.app.clone().oneshot(rebound).await.unwrap().status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn the_token_never_appears_in_any_response() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        let mut bodies = vec![connect(&h, p, &s).await.1];
        settled(&h, p).await;
        bodies.push(call(&h, "GET", &format!("/api/workspaces/{p}/trackers"), None, None).await.1);
        let id = tracker(&h, p).await;
        bodies.push(
            call(&h, "POST", &format!("/api/workspaces/{p}/trackers/{id}/sync"), None, None)
                .await
                .1,
        );
        bodies.push(connect(&h, workspace(&h).await, &s).await.1); // 409
        *h.store.fail_set.lock().unwrap() = true;
        bodies.push(connect(&h, p, &s).await.1); // 500
        for b in bodies {
            assert!(!b.contains(SENTINEL), "token leaked: {b}");
        }
        let rows = h.state.pg.trackers_for_workspace(p).await.unwrap();
        assert!(!format!("{rows:?}").contains(SENTINEL));
    }

    #[tokio::test]
    async fn the_same_board_typed_differently_is_still_409() {
        let h = harness().await;
        let (p1, p2) = (workspace(&h).await, workspace(&h).await);
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        assert_eq!(connect(&h, p1, &s).await.0, StatusCode::CREATED);
        let shouted = json!({
            "kind": "jira",
            "level": "sprint",
            "board_url": format!("https://{}/jira/software/projects/AUTH/boards/042?selectedIssue=AUTH-1", s.to_uppercase()),
            "email": "dev@example.com",
            "api_token": SENTINEL,
        });
        let (st, b) =
            call(&h, "POST", &format!("/api/workspaces/{p2}/trackers"), Some(shouted), None).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::CONFLICT, json!("board_already_connected"))
        );
    }

    #[tokio::test]
    async fn the_first_sync_waits_out_a_running_sync_instead_of_being_dropped() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        connect(&h, p, &s).await;
        settled(&h, p).await;
        // A sync is running when the user re-connects.
        let id = tracker(&h, p).await.parse().unwrap();
        let held = h.rt.locks.try_lock(id).unwrap();
        assert_eq!(connect(&h, p, &s).await.0, StatusCode::CREATED);
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        drop(held);
        let listed = settled(&h, p).await;
        assert_eq!(listed[0]["status"], json!("connected"), "{listed}");
    }

    #[tokio::test]
    async fn the_task_routes_say_whether_a_ticket_is_assigned_to_the_token_owner() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(
            &format!("https://{s}"),
            FakeBoard::standard().with_assignees([Some("A1"), Some("B2"), None]),
        );
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let t = tracker(&h, p).await;
        let (st, b) =
            call(&h, "GET", &format!("/api/workspaces/{p}/trackers/{t}/tasks"), None, None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let mine: Vec<(Value, Value)> = json(&b)
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (r["key"].clone(), r["assigned_to_me"].clone()))
            .collect();
        for (key, want) in [("AUTH-1", true), ("AUTH-2", false), ("AUTH-3", false)] {
            assert!(mine.contains(&(json!(key), json!(want))), "{key}: {mine:?}");
        }
        let (_, b) =
            call(&h, "GET", &format!("/api/workspaces/{p}/tracker-tasks/auth-1"), None, None).await;
        assert_eq!(json(&b)["task"]["assigned_to_me"], json!(true), "{b}");
        assert!(!b.contains("B2") && !b.contains("A1"), "no account id in a response: {b}");
    }

    #[tokio::test]
    async fn each_board_reports_its_write_back_state_and_each_ticket_its_last_write() {
        let h = harness().await;
        let cases = [
            (
                json!({"accountId": "A1", "accountType": "atlassian"}),
                [Some("A1"), None, None],
                "active",
                Value::Null,
            ),
            (
                json!({"accountId": "A1", "accountType": "atlassian"}),
                [None, None, None],
                "nothing_assigned",
                Value::Null,
            ),
            (json!({"accountType": "app"}), [None, None, None], "owner_not_a_person", Value::Null),
            (json!({}), [None, None, None], "owner_unknown", Value::Null),
        ];
        for (myself, assignees, want, error) in cases {
            let p = workspace(&h).await;
            let s = site();
            h.factory.serve(
                &format!("https://{s}"),
                FakeBoard::standard().with_myself(myself.clone()).with_assignees(assignees),
            );
            h.factory.serve_writes(
                &format!("https://{s}"),
                sensei_engine::tracker::test_support::RecordingWrites::default(),
            );
            connect(&h, p, &s).await;
            let card = settled(&h, p).await;
            assert_eq!(
                (card[0]["writeback"]["enabled"].clone(), card[0]["writeback"]["state"].clone()),
                (json!(false), json!("disabled")),
                "off by default (D50): {card}"
            );
            let t = tracker(&h, p).await;
            let on = Some(json!({"writeback_enabled": true}));
            let (st, b) =
                call(&h, "PATCH", &format!("/api/workspaces/{p}/trackers/{t}"), on, None).await;
            assert_eq!(st, StatusCode::OK, "{b}");
            let card = json(&b);
            let wb = &card["writeback"];
            assert_eq!(wb["state"], json!(want), "{myself}: {card}");
            assert_eq!(wb["enabled"], json!(true));
            assert_eq!(wb["surface"], json!("comment"));
            assert_eq!(wb["mapped"], json!(0));
            assert_eq!(wb["assigned"], json!(if want == "active" { 1 } else { 0 }));
            assert_eq!(wb["failing"], json!(0));
            assert_eq!(wb["not_private"], json!(0), "F7: present, and none skipped on Jira");
            assert_eq!(wb["supports"], json!({"comment": true, "fields": true}), "F10");
            assert_eq!(wb["error"], error);
        }
        // A lookup that fails is shown with its code.
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        h.factory.serve_writes(
            &format!("https://{s}"),
            sensei_engine::tracker::test_support::RecordingWrites::default(),
        );
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let t = tracker(&h, p).await;
        sqlx_core::query::query(
            "UPDATE sensei.trackers SET owner_ref = NULL, owner_error = 'forbidden',
                    writeback_enabled = true WHERE id = $1::uuid",
        )
        .bind(&t)
        .execute(h.state.pg.pool())
        .await
        .unwrap();
        let (_, b) = call(&h, "GET", &format!("/api/workspaces/{p}/trackers"), None, None).await;
        let wb = &json(&b)[0]["writeback"];
        assert_eq!(
            (wb["state"].clone(), wb["error"].clone()),
            (json!("owner_lookup_failed"), json!("forbidden"))
        );
        // Each ticket says what was last written to it, and when.
        let (_, b) =
            call(&h, "GET", &format!("/api/workspaces/{p}/trackers/{t}/tasks"), None, None).await;
        let row = &json(&b)[0];
        assert!(row.get("writeback_status").is_some() && row.get("writeback_at").is_some(), "{b}");
        let (_, b) =
            call(&h, "GET", &format!("/api/workspaces/{p}/tracker-tasks/auth-1"), None, None).await;
        let task = &json(&b)["task"];
        assert!(
            task.get("writeback_status").is_some() && task.get("writeback_at").is_some(),
            "{b}"
        );
    }

    #[tokio::test]
    async fn write_back_is_switched_with_a_patch_that_says_nothing_else() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(
            &format!("https://{s}"),
            FakeBoard::standard().with_assignees([Some("A1"), None, None]).with_comment_reads(),
        );
        let writes = h.factory.serve_writes(
            &format!("https://{s}"),
            sensei_engine::tracker::test_support::RecordingWrites::default(),
        );
        // A linked session, so a sync with write-back on writes AUTH-1.
        let repo = sensei_engine::tracker::test_support::repo_in(&h.state.pg, p).await;
        sensei_engine::tracker::test_support::session_with(
            &h.state.pg,
            Some(repo),
            &["fix/AUTH-1"],
            &[],
        )
        .await;
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let t = tracker(&h, p).await;
        let uri = format!("/api/workspaces/{p}/trackers/{t}");
        let wrote = |n: usize| {
            let writes = writes.clone();
            async move {
                for _ in 0..50 {
                    if writes.sent().len() >= n {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                writes.sent().len()
            }
        };
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(writes.sent().len(), 0, "off by default (D50): the first sync writes nothing");
        let on = Some(json!({"writeback_enabled": true}));
        let (st, b) = call(&h, "PATCH", &uri, on, None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let (st, _) = call(&h, "POST", &format!("{uri}/sync"), None, None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(wrote(1).await, 1, "switched on, a sync's pass writes AUTH-1");
        settled(&h, p).await;
        for bad in [
            json!({"foo": 1}),
            json!({}),
            json!({"writeback_enabled": "no"}),
            json!({"writeback_enabled": true, "x": 1}),
            json!([true]),
        ] {
            let (st, b) = call(&h, "PATCH", &uri, Some(bad.clone()), None).await;
            assert_eq!(
                (st, json(&b)["error"].clone()),
                (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_body")),
                "{bad}"
            );
        }
        let (st, b) =
            call(&h, "PATCH", &uri, Some(json!({"writeback_enabled": false})), None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let card = json(&b);
        assert_eq!(card["id"], json!(t), "the tracker, in the listing's shape");
        assert_eq!(
            (card["writeback"]["enabled"].clone(), card["writeback"]["state"].clone()),
            (json!(false), json!("disabled"))
        );
        // A sync with a new linked session, while off, writes nothing.
        sensei_engine::tracker::test_support::session_with(
            &h.state.pg,
            Some(repo),
            &["fix/AUTH-1"],
            &[],
        )
        .await;
        let (st, _) = call(&h, "POST", &format!("{uri}/sync"), None, None).await;
        assert_eq!(st, StatusCode::OK);
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(writes.sent().len(), 1, "write-back is off");
        // Switched back on, it answers active, and the next sync writes the change.
        let (st, b) = call(&h, "PATCH", &uri, Some(json!({"writeback_enabled": true})), None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let wb = &json(&b)["writeback"];
        assert_eq!((wb["enabled"].clone(), wb["state"].clone()), (json!(true), json!("active")));
        let (st, _) = call(&h, "POST", &format!("{uri}/sync"), None, None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(wrote(2).await, 2, "the change is written once write-back is on again");
        let ghost = uuid::Uuid::new_v4();
        let (st, b) = call(
            &h,
            "PATCH",
            &format!("/api/workspaces/{p}/trackers/{ghost}"),
            Some(json!({"writeback_enabled": true})),
            None,
        )
        .await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::NOT_FOUND, json!("tracker_not_found"))
        );
        let (st, _) = call(
            &h,
            "PATCH",
            &uri,
            Some(json!({"writeback_enabled": true})),
            Some("https://evil.example"),
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN, "a foreign page cannot switch write-back");
    }

    /// A site field list: 10050 and 10051 numbers, 10060 a number someone already
    /// fills in, 10070 text.
    fn field_board() -> FakeBoard {
        FakeBoard::standard()
            .with(
                "/rest/api/3/field",
                0,
                json!([
                {"id": "customfield_10050", "schema": {"type": "number"}},
                {"id": "customfield_10051", "schema": {"type": "number"}},
                {"id": "customfield_10060", "schema": {"type": "number"}},
                {"id": "customfield_10070", "schema": {"type": "string"}}]),
            )
            .with_jql(
                "cf[10060] is not EMPTY",
                json!([{"id": "10001", "key": "AUTH-1", "fields": {}}]),
            )
    }

    #[tokio::test]
    async fn a_field_mapping_is_refused_with_the_first_reason_in_order() {
        let h = harness().await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        let p = workspace(&h).await;
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let t = tracker(&h, p).await;
        let board = h.factory.serve(&format!("https://{s}"), field_board());
        let uri = format!("/api/workspaces/{p}/trackers/{t}/fields");
        let put = |body: Value| {
            let (h, uri) = (&h, uri.clone());
            async move {
                let (st, b) = call(h, "PUT", &uri, Some(body), None).await;
                (st, json(&b))
            }
        };
        let m = |metric: &str, field: &str| json!({"metric": metric, "field_ref": field});
        for bad in [
            json!([]),
            json!({"fields": "x"}),
            json!({"fields": [{"metric": "sessions"}]}),
            json!({"fields": [{"metric": 1, "field_ref": "customfield_1"}]}),
        ] {
            let (st, b) = put(bad.clone()).await;
            assert_eq!(
                (st, b["error"].clone()),
                (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_body")),
                "{bad}"
            );
        }
        let (st, b) = put(json!({"fields": [m("active_secs", "summary")]})).await;
        assert_eq!(
            (st, b["error"].clone(), b["metric"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("unknown_metric"), json!("active_secs"))
        );
        let (_, b) = put(json!({"fields": [m("sessions", "customfield_10050"), m("sessions", "customfield_10051")]})).await;
        assert_eq!(
            (b["error"].clone(), b["metric"].clone()),
            (json!("duplicate_mapping"), json!("sessions"))
        );
        let (_, b) = put(json!({"fields": [m("sessions", "customfield_10050"), m("api_cost", "customfield_10050")]})).await;
        assert_eq!(
            (b["error"].clone(), b["field_ref"].clone()),
            (json!("duplicate_mapping"), json!("customfield_10050"))
        );
        let (_, b) = put(json!({"fields": [m("sessions", "summary")]})).await;
        assert_eq!(
            (b["error"].clone(), b["field_ref"].clone()),
            (json!("invalid_field_ref"), json!("summary"))
        );
        assert!(board.calls().is_empty(), "every check so far needs no network");
        let ghost = uuid::Uuid::new_v4();
        let (st, b) = call(
            &h,
            "PUT",
            &format!("/api/workspaces/{p}/trackers/{ghost}/fields"),
            Some(json!({"fields": [m("sessions", "customfield_10050")]})),
            None,
        )
        .await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::NOT_FOUND, json!("tracker_not_found"))
        );
        let (_, b) = put(json!({"fields": [m("sessions", "customfield_10099")]})).await;
        assert_eq!(
            (b["error"].clone(), b["field_ref"].clone()),
            (json!("field_not_found"), json!("customfield_10099"))
        );
        let (_, b) = put(json!({"fields": [m("sessions", "customfield_10070")]})).await;
        assert_eq!(
            (b["error"].clone(), b["field_ref"].clone()),
            (json!("field_not_number"), json!("customfield_10070"))
        );
        let (_, b) = put(json!({"fields": [m("sessions", "customfield_10060")]})).await;
        assert_eq!(
            (b["error"].clone(), b["field_ref"].clone()),
            (json!("field_in_use"), json!("customfield_10060"))
        );
        let (st, _) = call(
            &h,
            "PUT",
            &uri,
            Some(json!({"fields": [m("sessions", "customfield_10050")]})),
            Some("https://evil.example"),
        )
        .await;
        assert_eq!(st, StatusCode::FORBIDDEN, "a foreign page cannot map fields");
    }

    #[tokio::test]
    async fn a_saved_mapping_drives_the_card_and_an_unmapped_field_can_come_back() {
        let h = harness().await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        let p = workspace(&h).await;
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let t = tracker(&h, p).await;
        let board = h.factory.serve(&format!("https://{s}"), field_board());
        let uri = format!("/api/workspaces/{p}/trackers/{t}/fields");
        let m = |metric: &str, field: &str| json!({"metric": metric, "field_ref": field});
        let (st, b) = call(&h, "PUT", &uri,
            Some(json!({"fields": [m("api_cost", "customfield_10051"), m("active_hours", "customfield_10050")]})), None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let listed = json!({"fields": [m("active_hours", "customfield_10050"), m("api_cost", "customfield_10051")]});
        assert_eq!(json(&b), listed, "the GET body, in metric order");
        assert_eq!(json(&call(&h, "GET", &uri, None, None).await.1), listed);
        let card = |b: String| json(&b)[0]["writeback"].clone();
        let wb =
            card(call(&h, "GET", &format!("/api/workspaces/{p}/trackers"), None, None).await.1);
        assert_eq!((wb["surface"].clone(), wb["mapped"].clone()), (json!("fields"), json!(2)));
        assert_eq!(
            call(&h, "PUT", &uri, Some(json!({"fields": []})), None).await.0,
            StatusCode::OK
        );
        let wb =
            card(call(&h, "GET", &format!("/api/workspaces/{p}/trackers"), None, None).await.1);
        assert_eq!((wb["surface"].clone(), wb["mapped"].clone()), (json!("comment"), json!(0)));
        // A ticket was tried before 10050 was retired, so its values may be sensei's own:
        // mapping it again is not "in use".
        sqlx_core::query::query(
            "UPDATE sensei.tracker_tasks SET writeback_tried_at = now() - interval '1 day' WHERE tracker_id = $1::uuid",
        )
        .bind(&t)
        .execute(h.state.pg.pool())
        .await
        .unwrap();
        let in_use = h.factory.serve(
            &format!("https://{s}"),
            field_board().with_jql(
                "cf[10050] is not EMPTY",
                json!([{"id": "10001", "key": "AUTH-1", "fields": {}}]),
            ),
        );
        let (st, b) = call(
            &h,
            "PUT",
            &uri,
            Some(json!({"fields": [m("sessions", "customfield_10050")]})),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{b}");
        assert!(
            in_use.jql_calls().is_empty(),
            "a field the board already has a row for is never refused"
        );
        drop(board);
    }

    #[tokio::test]
    async fn the_mapping_checks_run_one_at_a_time_and_a_refusal_saves_nothing() {
        let h = harness().await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        let p = workspace(&h).await;
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let t = tracker(&h, p).await;
        h.factory.serve(&format!("https://{s}"), field_board());
        let uri = format!("/api/workspaces/{p}/trackers/{t}/fields");
        let m = |metric: &str, field: &str| json!({"metric": metric, "field_ref": field});
        let put = |body: Value| {
            let (h, uri) = (&h, uri.clone());
            async move { json(&call(h, "PUT", &uri, Some(body), None).await.1) }
        };
        // An unknown metric anywhere beats a duplicate earlier on.
        let b = put(json!({"fields": [m("sessions", "customfield_1"), m("sessions", "customfield_2"), m("nope", "customfield_3")]})).await;
        assert_eq!(
            (b["error"].clone(), b["metric"].clone()),
            (json!("unknown_metric"), json!("nope"))
        );
        // A missing field beats one that is not a number, whatever their order.
        let b = put(json!({"fields": [m("sessions", "customfield_10070"), m("api_cost", "customfield_10099")]})).await;
        assert_eq!(
            (b["error"].clone(), b["field_ref"].clone()),
            (json!("field_not_found"), json!("customfield_10099"))
        );
        // Nothing was saved by any refusal, nor by a foreign page.
        put(json!({"fields": [m("sessions", "customfield_10060")]})).await;
        call(
            &h,
            "PUT",
            &uri,
            Some(json!({"fields": [m("sessions", "customfield_10050")]})),
            Some("https://evil.example"),
        )
        .await;
        assert_eq!(json(&call(&h, "GET", &uri, None, None).await.1), json!({"fields": []}));
        // While a pass (or a sync) holds the board, a save waits for it.
        let held = h.rt.locks.try_lock(t.parse().unwrap()).unwrap();
        let (st, b) = call(
            &h,
            "PUT",
            &uri,
            Some(json!({"fields": [m("sessions", "customfield_10050")]})),
            None,
        )
        .await;
        assert_eq!((st, json(&b)["error"].clone()), (StatusCode::CONFLICT, json!("busy")));
        drop(held);
        assert_eq!(json(&call(&h, "GET", &uri, None, None).await.1), json!({"fields": []}));
    }

    #[tokio::test]
    async fn a_field_already_mapped_is_not_checked_again_and_a_cleared_retired_one_is() {
        let h = harness().await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        let p = workspace(&h).await;
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let t = tracker(&h, p).await;
        let uri = format!("/api/workspaces/{p}/trackers/{t}/fields");
        let body = json!({"fields": [{"metric": "sessions", "field_ref": "customfield_10050"}]});
        h.factory.serve(&format!("https://{s}"), field_board());
        assert_eq!(call(&h, "PUT", &uri, Some(body.clone()), None).await.0, StatusCode::OK);
        // Now 10050 has values on the board (sensei's own).
        let used = || {
            field_board().with_jql(
                "cf[10050] is not EMPTY",
                json!([{"id": "10001", "key": "AUTH-1", "fields": {}}]),
            )
        };
        let again = h.factory.serve(&format!("https://{s}"), used());
        assert_eq!(call(&h, "PUT", &uri, Some(body.clone()), None).await.0, StatusCode::OK);
        assert!(again.jql_calls().is_empty(), "a mapped field is never refused as in use");
        // Unmapped with no ticket ever written: nothing of sensei's is left there, so
        // the values on the board are someone else's.
        assert_eq!(
            call(&h, "PUT", &uri, Some(json!({"fields": []})), None).await.0,
            StatusCode::OK
        );
        assert_eq!(
            json(&call(&h, "GET", &uri, None, None).await.1),
            json!({"fields": []}),
            "retired rows are not listed"
        );
        h.factory.serve(&format!("https://{s}"), used());
        let (st, b) = call(&h, "PUT", &uri, Some(body.clone()), None).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("field_in_use"))
        );
        // With a ticket tried before the field was retired, the values may be sensei's: allowed.
        sqlx_core::query::query(
            "UPDATE sensei.tracker_tasks SET writeback_tried_at = now() - interval '1 day' WHERE tracker_id = $1::uuid",
        )
        .bind(&t)
        .execute(h.state.pg.pool())
        .await
        .unwrap();
        let pending = h.factory.serve(&format!("https://{s}"), used());
        assert_eq!(call(&h, "PUT", &uri, Some(body), None).await.0, StatusCode::OK);
        assert!(pending.jql_calls().is_empty());
    }

    #[tokio::test]
    async fn a_failing_field_check_says_why_without_waiting() {
        let h = harness().await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        let p = workspace(&h).await;
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let t = tracker(&h, p).await;
        let uri = format!("/api/workspaces/{p}/trackers/{t}/fields");
        let body = json!({"fields": [{"metric": "sessions", "field_ref": "customfield_10050"}]});
        let limited = h.factory.serve(
            &format!("https://{s}"),
            FakeBoard::standard().fail("/rest/api/3/field", TrackerError::RateLimited),
        );
        let (st, b) = call(&h, "PUT", &uri, Some(body.clone()), None).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::BAD_GATEWAY, json!("rate_limited"))
        );
        assert_eq!(limited.calls(), ["/rest/api/3/field"], "one request, no 429 retries");
        *h.store.fail_get.lock().unwrap() = true;
        let (st, b) = call(&h, "PUT", &uri, Some(body), None).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::INTERNAL_SERVER_ERROR, json!("credential_store"))
        );
    }

    #[tokio::test]
    async fn a_ticket_lists_its_linked_sessions_by_current_or_former_key() {
        use sensei_engine::tracker::test_support::{repo_in, session_with};
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        let repo = repo_in(&h.state.pg, p).await;
        let sess = session_with(&h.state.pg, Some(repo), &["fix/auth-3"], &["AUTH-3 please"]).await;
        connect(&h, p, &s).await;
        settled(&h, p).await;

        let (st, b) =
            call(&h, "GET", &format!("/api/workspaces/{p}/tracker-tasks/auth-3"), None, None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let v = json(&b);
        assert_eq!(v["task"]["key"], json!("AUTH-3"));
        assert_eq!(v["task"]["summary"], json!("summary AUTH-3"));
        assert_eq!(v["task"]["removed"], json!(false));
        assert_eq!(v["sessions"].as_array().map(Vec::len), Some(1), "{b}");
        assert_eq!(v["sessions"][0]["id"], json!(sess));
        assert!(v["sessions"][0]["started_at"].is_string());
        assert_eq!(
            v["sessions"][0]["links"],
            json!([
                {"source": "branch", "matched_key": "AUTH-3", "mentions": 1},
                {"source": "prompt", "matched_key": "AUTH-3", "mentions": 1},
            ])
        );

        // Renamed in Jira: the old key still finds the ticket.
        h.factory.serve(
            &format!("https://{s}"),
            FakeBoard::standard().with(
                "/rest/agile/1.0/board/42/issue",
                2,
                json!({"startAt": 2, "total": 3, "issues": [{"id": "10003", "key": "PLAT-9", "fields": {}}]}),
            ),
        );
        let id = tracker(&h, p).await;
        let (st, b) =
            call(&h, "POST", &format!("/api/workspaces/{p}/trackers/{id}/sync"), None, None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let (st, b) =
            call(&h, "GET", &format!("/api/workspaces/{p}/tracker-tasks/AUTH-3"), None, None).await;
        assert_eq!((st, json(&b)["task"]["key"].clone()), (StatusCode::OK, json!("PLAT-9")), "{b}");

        // A key in the board's shape is looked for on the board first (R11).
        let missing =
            call(&h, "GET", &format!("/api/workspaces/{p}/tracker-tasks/AUTH-404"), None, None)
                .await;
        assert_eq!(
            (missing.0, json(&missing.1)["error"].clone()),
            (StatusCode::NOT_FOUND, json!("task_not_on_board"))
        );
        let foreign = call(
            &h,
            "GET",
            &format!("/api/workspaces/{p}/tracker-tasks/AUTH-3"),
            None,
            Some("https://evil.com"),
        )
        .await;
        assert_eq!(foreign.0, StatusCode::FORBIDDEN, "reads are guarded too");
        let unknown = uuid::Uuid::new_v4();
        let gone =
            call(&h, "GET", &format!("/api/workspaces/{unknown}/tracker-tasks/AUTH-3"), None, None)
                .await;
        assert_eq!(json(&gone.1)["error"], json!("workspace_not_found"));
    }

    #[tokio::test]
    async fn ticket_reads_carry_sdlc_figures_with_their_reasons() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let id = tracker(&h, p).await;
        let (st, body) =
            call(&h, "GET", &format!("/api/workspaces/{p}/trackers/{id}/tasks"), None, None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let rows = json(&body);
        let rows = rows.as_array().unwrap();
        assert!(!rows.is_empty());
        for r in rows {
            assert_eq!(r["sdlc"]["worked_minutes"], Value::Null);
            assert_eq!(r["sdlc"]["reasons"]["worked_minutes"], json!("no_sessions"), "{r}");
        }
        // S4: the history run after the first sync is on the tracker's listing. The
        // standard board has no configuration route, so it shows the failure.
        let (_, listing) =
            call(&h, "GET", &format!("/api/workspaces/{p}/trackers"), None, None).await;
        let history = &json(&listing)[0]["history"];
        assert!(history["at"].is_string(), "{listing}");
        assert_eq!(history["error"], json!(TrackerError::NotFound.code()), "{listing}");
        let key = rows[0]["key"].as_str().unwrap();
        let (st, body) =
            call(&h, "GET", &format!("/api/workspaces/{p}/tracker-tasks/{key}"), None, None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(json(&body)["sdlc"]["reasons"]["prompts"], json!("no_sessions"));
    }

    /// End to end: a linked session's hook events, derived by the pass, become the
    /// ticket's figures; before the pass they read `not_derived`.
    #[tokio::test]
    async fn a_linked_sessions_signals_become_the_tickets_figures() {
        use sensei_engine::tracker::test_support::{repo_in, session_with};
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        let repo = repo_in(&h.state.pg, p).await;
        let sess = session_with(&h.state.pg, Some(repo), &["fix/AUTH-2"], &[]).await;
        let (client,): (String,) = sqlx_core::query_as::query_as(
            "SELECT client_session_id FROM activity.sessions WHERE id = $1",
        )
        .bind(sess)
        .fetch_one(h.state.pg.pool())
        .await
        .unwrap();
        let t0 = chrono::Utc::now().timestamp_millis() - 3_600_000;
        for (i, (kind, tool, payload)) in [
            ("PostToolUse", "Edit", json!({"tool_input": {"file_path": "/r/src/a.rs"}})),
            ("PostToolUseFailure", "Bash", json!({"tool_use_id": "b1", "tool_input": {"command": "cargo build"}, "error": "Exit code 101"})),
        ]
        .into_iter()
        .enumerate()
        {
            sqlx_core::query::query(
                "INSERT INTO activity.assistant_events (session_id, family, event_type, tool_name, ts, payload)
                 VALUES ($1, 'claude', $2, $3, $4, $5)",
            )
            .bind(&client)
            .bind(kind)
            .bind(tool)
            .bind(t0 + i as i64 * 30_000)
            .bind(payload)
            .execute(h.state.pg.pool())
            .await
            .unwrap();
        }
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let uri = format!("/api/workspaces/{p}/trackers/{}/tasks", tracker(&h, p).await);
        let auth2 = |body: &str| {
            json(body).as_array().unwrap().iter().find(|t| t["key"] == "AUTH-2").unwrap()["sdlc"]
                .clone()
        };

        let before = auth2(&call(&h, "GET", &uri, None, None).await.1);
        assert_eq!(before["reasons"]["compile_defects"], json!("not_derived"), "{before}");

        sensei_engine::tasks::session_signals::pass(
            &h.state.pg,
            chrono::Utc::now().timestamp_millis(),
            10_000,
        )
        .await
        .unwrap();
        let after = auth2(&call(&h, "GET", &uri, None, None).await.1);
        assert_eq!(after["compile_defects"], json!(1), "{after}");
        assert_eq!(after["build_runs"], json!(1));
        assert_eq!(after["worked_minutes"], json!(0.5));
        let started = after["work_started_at"].as_str().expect("an RFC 3339 instant");
        assert!(chrono::DateTime::parse_from_rfc3339(started).is_ok(), "{started}");
        assert_eq!(after["reasons"]["submitted_at"], json!("not_submitted"));

        // Another ticket is not fed AUTH-2's session.
        let body = call(&h, "GET", &uri, None, None).await.1;
        let auth1 = json(&body).as_array().unwrap().iter().find(|t| t["key"] == "AUTH-1").unwrap()
            ["sdlc"]
            .clone();
        assert_eq!(auth1["reasons"]["compile_defects"], json!("no_sessions"), "{auth1}");

        // Each staleness the pass would act on reads as not derived (S6).
        let stale = |sql: &'static str| {
            let h = &h;
            let client = client.clone();
            async move {
                sqlx_core::query::query(sql)
                    .bind(&client)
                    .bind(sess)
                    .execute(h.state.pg.pool())
                    .await
                    .unwrap();
            }
        };
        stale(
            "INSERT INTO activity.assistant_events (session_id, family, event_type, ts, payload)
             SELECT $1, 'claude', 'Stop', (extract(epoch from now()) * 1000)::bigint, '{}'::jsonb
              WHERE $2::uuid IS NOT NULL",
        )
        .await;
        let new_event = auth2(&call(&h, "GET", &uri, None, None).await.1);
        assert_eq!(new_event["reasons"]["compile_defects"], json!("not_derived"), "a new event");

        sensei_engine::tasks::session_signals::pass(
            &h.state.pg,
            chrono::Utc::now().timestamp_millis(),
            10_000,
        )
        .await
        .unwrap();
        assert_eq!(auth2(&call(&h, "GET", &uri, None, None).await.1)["compile_defects"], json!(1));
        stale(
            "UPDATE activity.session_signal_marks SET error = 'x'
              WHERE session_id = $2 AND $1::text IS NOT NULL",
        )
        .await;
        let failed = auth2(&call(&h, "GET", &uri, None, None).await.1);
        assert_eq!(
            failed["reasons"]["compile_defects"],
            json!("derivation_failed"),
            "a failed mark (A9)"
        );

        stale(
            "UPDATE activity.session_signal_marks SET error = NULL, catalogue_hash = 'old'
              WHERE session_id = $2 AND $1::text IS NOT NULL",
        )
        .await;
        let old = auth2(&call(&h, "GET", &uri, None, None).await.1);
        assert_eq!(old["reasons"]["compile_defects"], json!("not_derived"), "an old catalogue");
    }

    #[tokio::test]
    async fn usage_routes_return_their_shapes_and_fixed_codes() {
        use sensei_engine::tracker::test_support::{repo_in, session_with};
        let h = harness().await;
        let p = workspace(&h).await;
        let get = |uri: String| {
            let h = &h;
            async move { call(h, "GET", &uri, None, None).await }
        };
        let ghost = uuid::Uuid::new_v4();
        assert_eq!(
            json(&get(format!("/api/workspaces/{p}/trackers/{ghost}/sprints")).await.1)["error"],
            json!("tracker_not_found")
        );
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        let repo = repo_in(&h.state.pg, p).await;
        let sess = session_with(&h.state.pg, Some(repo), &["fix/AUTH-2"], &[]).await;
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let t = format!("/api/workspaces/{p}/trackers/{}", tracker(&h, p).await);

        let (st, b) = get(format!("{t}/sprints")).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let sprints = json(&b);
        assert_eq!(sprints.as_array().map(Vec::len), Some(2), "{b}");
        assert_eq!(sprints[0]["name"], json!("Sprint 2"), "newest first");
        assert_eq!(sprints[0]["state"], json!("active"));
        assert_eq!(sprints[0]["tasks"], json!(2), "ticket count");
        assert!(sprints[0]["candidates_in_window"].is_number(), "{b}");
        for part in ["linked_sprint", "linked_other", "unlinked"] {
            assert!(sprints[0][part]["sessions"].is_number(), "{part}: {b}");
        }
        let s101 = sprints[0]["id"].as_str().unwrap().to_string();

        let (st, b) = get(format!("{t}/tasks")).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let tasks = json(&b);
        assert_eq!(tasks.as_array().map(Vec::len), Some(3));
        let auth2 = tasks.as_array().unwrap().iter().find(|t| t["key"] == "AUTH-2").unwrap();
        assert_eq!(auth2["usage"]["sessions"], json!(1));
        assert_eq!(auth2["current_sprint"]["name"], json!("Sprint 2"));
        assert_eq!(auth2["sprints"][0]["name"], json!("Sprint 2"));
        assert_eq!(auth2["removed"], json!(false));
        let none = tasks.as_array().unwrap().iter().find(|t| t["key"] == "AUTH-1").unwrap();
        assert_eq!(none["usage"]["sessions"], json!(0));
        assert!(none["usage"]["active_secs"].is_null());

        let (_, b) = get(format!("{t}/tasks?sprint={s101}")).await;
        assert_eq!(json(&b).as_array().map(Vec::len), Some(2), "{b}");
        let unknown = uuid::Uuid::new_v4();
        let (st, b) = get(format!("{t}/tasks?sprint={unknown}")).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::NOT_FOUND, json!("sprint_not_found"))
        );

        let (st, b) = get(format!("/api/workspaces/{p}/tracker-tasks/AUTH-2")).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let detail = json(&b);
        assert_eq!(detail["usage"]["sessions"], json!(1));
        assert_eq!(detail["by_repo"].as_array().map(Vec::len), Some(1));
        assert_eq!(detail["by_repo"][0]["usage"]["sessions"], json!(1));

        let (st, b) = get(format!("{t}/sessions/unlinked")).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("sprint_required"))
        );
        let (st, b) = get(format!("{t}/sessions/unlinked?sprint={s101}")).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        assert!(
            !json(&b).as_array().unwrap().iter().any(|s| s["id"] == json!(sess)),
            "a linked session is not unlinked"
        );
        let (st, b) = get(format!("{t}/sessions/unlinked?sprint={unknown}")).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::NOT_FOUND, json!("sprint_not_found"))
        );
        let foreign =
            call(&h, "GET", &format!("{t}/sprints"), None, Some("https://evil.com")).await;
        assert_eq!(foreign.0, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn sprints_and_the_tracker_carry_their_sdlc_figures() {
        use sensei_engine::tracker::test_support::{repo_in, session_with};
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(&format!("https://{s}"), FakeBoard::standard());
        let pg = &h.state.pg;
        let repo = repo_in(pg, p).await;
        let exec = |sql: &'static str, id: uuid::Uuid| async move {
            sqlx_core::query::query(sql).bind(id).execute(pg.pool()).await.unwrap();
        };
        // One session on two tickets: its tokens and prompts count once, over two
        // tickets. A second, on one of them, has no cache_write count yet.
        let sess = session_with(pg, Some(repo), &["fix/AUTH-2", "fix/AUTH-3"], &[]).await;
        let other = session_with(pg, Some(repo), &["fix/AUTH-2"], &[]).await;
        exec(
            "UPDATE activity.sessions SET tokens_fresh = 400, cache_read = 300, cache_write = 200,
                    tokens_out = 100 WHERE id = $1",
            sess,
        )
        .await;
        exec(
            "UPDATE activity.sessions SET tokens_fresh = 100, cache_read = 100, tokens_out = 100
              WHERE id = $1",
            other,
        )
        .await;
        exec(
            "INSERT INTO activity.assistant_events (session_id, family, event_type, tool_name, ts, payload)
             SELECT s.client_session_id, 'claude', e.kind, e.tool,
                    (extract(epoch from now()) * 1000)::bigint - 3600000 + e.ts, '{}'::jsonb
               FROM activity.sessions s,
                    (VALUES ('UserPromptSubmit', NULL, 1000), ('UserPromptSubmit', NULL, 2000),
                            ('UserPromptSubmit', NULL, 3000), ('Stop', NULL, 4000)) e(kind, tool, ts)
              WHERE s.id = $1",
            sess,
        )
        .await;
        connect(&h, p, &s).await;
        let listed = settled(&h, p).await;
        let project = &listed[0]["sdlc_project"];
        assert_eq!(project["tickets_with_sessions"], json!(2), "{listed}");
        assert_eq!(project["tokens_per_ticket"], Value::Null);
        assert_eq!(project["reasons"]["tokens_per_ticket"], json!("partial_tokens"));
        assert_eq!(project["sessions_without_tokens"], json!(1));
        assert_eq!(project["prompts_per_ticket"], Value::Null, "before the pass");
        assert_eq!(project["reasons"]["prompts_per_ticket"], json!("not_derived"));
        assert_eq!(project["reasons"]["predictability"], json!("too_few_sprints"));

        exec("UPDATE activity.sessions SET cache_write = 100 WHERE id = $1", other).await;
        let rep = sensei_engine::tasks::session_signals::pass(
            pg,
            chrono::Utc::now().timestamp_millis(),
            10_000,
        )
        .await
        .unwrap();
        assert_eq!(rep.failed, 0, "{rep:?}");
        let (_, listing) =
            call(&h, "GET", &format!("/api/workspaces/{p}/trackers"), None, None).await;
        let project = &json(&listing)[0]["sdlc_project"];
        assert_eq!(project["tokens_per_ticket"], json!(700.0), "(1000 + 400) / 2: {project}");
        assert_eq!(project["sessions_without_tokens"], json!(0));
        assert_eq!(project["prompts_per_ticket"], json!(1.5), "3 prompts / 2: {project}");

        // The standard board has no configuration route, so no history was read:
        // every sprint with a window waits for it rather than replaying today.
        let t = format!("/api/workspaces/{p}/trackers/{}", tracker(&h, p).await);
        let (st, b) = call(&h, "GET", &format!("{t}/sprints"), None, None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let sprints = json(&b);
        let registered = sensei_engine::sdlc::registered_reasons();
        for sprint in sprints.as_array().unwrap() {
            let sdlc = &sprint["sdlc"];
            assert!(sdlc.is_object(), "every sprint carries its figures: {b}");
            assert_eq!(sdlc["commitment_reliability"], Value::Null, "{sdlc}");
            for (key, code) in sdlc["reasons"].as_object().unwrap() {
                assert!(registered.contains(code.as_str().unwrap()), "{key}: {code}");
            }
        }
        let active = sprints.as_array().unwrap().iter().find(|s| s["state"] == "active").unwrap();
        assert_eq!(
            active["sdlc"]["reasons"]["commitment_reliability"],
            json!("history_pending"),
            "{b}"
        );
        for code in project["reasons"].as_object().unwrap().values() {
            assert!(registered.contains(code.as_str().unwrap()), "{code}");
        }
    }

    #[tokio::test]
    async fn a_lookup_miss_in_the_board_shape_discovers_the_ticket_first() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        let board = h.factory.serve(
            &format!("https://{s}"),
            FakeBoard::standard().with_jql(
                "key in (AUTH-900)",
                json!([{"id": "10900", "key": "AUTH-900", "fields": {"summary": "New"}}]),
            ),
        );
        connect(&h, p, &s).await;
        settled(&h, p).await;

        let (st, b) =
            call(&h, "GET", &format!("/api/workspaces/{p}/tracker-tasks/auth-900"), None, None)
                .await;
        assert_eq!(
            (st, json(&b)["task"]["key"].clone()),
            (StatusCode::OK, json!("AUTH-900")),
            "{b}"
        );

        let (st, b) =
            call(&h, "GET", &format!("/api/workspaces/{p}/tracker-tasks/AUTH-404"), None, None)
                .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{b}");
        assert_eq!(
            json(&b),
            json!({"error": "task_not_on_board", "key": "AUTH-404", "board_ref": "42"})
        );

        let asked = board.jql_calls().len();
        let (st, b) =
            call(&h, "GET", &format!("/api/workspaces/{p}/tracker-tasks/UTF-8"), None, None).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::NOT_FOUND, json!("task_not_found"))
        );
        let (_, b) =
            call(&h, "GET", &format!("/api/workspaces/{p}/tracker-tasks/AUTH-404"), None, None)
                .await;
        assert_eq!(
            json(&b)["error"],
            json!("task_not_found"),
            "negative-cached: answered without asking"
        );
        assert_eq!(board.jql_calls().len(), asked, "neither asked the board");
    }

    #[tokio::test]
    async fn the_backlog_routes() {
        use sensei_engine::tracker::test_support::{repo_in, session_with};
        let h = harness().await;
        let p = workspace(&h).await;
        let get = |uri: String| {
            let h = &h;
            async move { call(h, "GET", &uri, None, None).await }
        };
        let ghost = uuid::Uuid::new_v4();
        assert_eq!(
            json(&get(format!("/api/workspaces/{p}/trackers/{ghost}/backlog")).await.1)["error"],
            json!("tracker_not_found")
        );
        let s = site();
        h.factory.serve(
            &format!("https://{s}"),
            FakeBoard::standard().with(
                "/rest/agile/1.0/board/42/issue",
                2,
                json!({"startAt": 2, "total": 4, "issues": [
                    {"id": "10003", "key": "AUTH-3", "fields": {}},
                    {"id": "10004", "key": "AUTH-4", "fields": {"summary": "no sprint"}}]}),
            ),
        );
        let repo = repo_in(&h.state.pg, p).await;
        session_with(&h.state.pg, Some(repo), &["fix/AUTH-4"], &[]).await;
        connect(&h, p, &s).await;
        settled(&h, p).await;
        let t = format!("/api/workspaces/{p}/trackers/{}", tracker(&h, p).await);

        let (st, b) = get(format!("{t}/backlog")).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        assert_eq!(json(&b)["tickets"], json!(1));
        assert_eq!(json(&b)["usage"]["sessions"], json!(1));

        let (st, b) = get(format!("{t}/tasks?backlog=true")).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let keys: Vec<Value> =
            json(&b).as_array().unwrap().iter().map(|t| t["key"].clone()).collect();
        assert_eq!(keys, vec![json!("AUTH-4")]);

        let sprint = json(&get(format!("{t}/sprints")).await.1)[0]["id"].clone();
        let sprint = sprint.as_str().unwrap();
        let (st, b) = get(format!("{t}/tasks?sprint={sprint}&backlog=true")).await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("sprint_or_backlog"))
        );
    }

    #[tokio::test]
    async fn a_workspace_lists_its_boards_by_level_and_each_has_its_own_sprints() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(
            &format!("https://{s}"),
            FakeBoard::standard().with(
                "/rest/agile/1.0/board/43",
                0,
                json!({"id": 43, "name": "Portfolio", "location": {"projectKey": "AUTH"}}),
            ),
        );
        let uri = format!("/api/workspaces/{p}/trackers");
        let (st, b) = call(&h, "POST", &uri, Some(board_body(&s, "42", "sprint")), None).await;
        assert_eq!(st, StatusCode::CREATED, "{b}");
        let (st, b) = call(&h, "POST", &uri, Some(board_body(&s, "43", "epic")), None).await;
        assert_eq!(st, StatusCode::CREATED, "{b}");
        assert_eq!(json(&b)["tracker"]["level"], json!("epic"));

        let listed = json(&call(&h, "GET", &uri, None, None).await.1);
        let boards: Vec<(Value, Value)> = listed
            .as_array()
            .unwrap()
            .iter()
            .map(|t| (t["level"].clone(), t["board_ref"].clone()))
            .collect();
        assert_eq!(boards, [(json!("epic"), json!("43")), (json!("sprint"), json!("42"))]);

        let sprint_board = listed[1]["id"].as_str().unwrap();
        let ghost = workspace(&h).await;
        let (st, b) = call(
            &h,
            "GET",
            &format!("/api/workspaces/{ghost}/trackers/{sprint_board}/sprints"),
            None,
            None,
        )
        .await;
        assert_eq!(
            (st, json(&b)["error"].clone()),
            (StatusCode::NOT_FOUND, json!("tracker_not_found")),
            "a tracker is read through its own workspace only"
        );
    }

    #[tokio::test]
    async fn a_lookup_asks_the_next_board_when_one_is_busy() {
        let h = harness().await;
        let p = workspace(&h).await;
        let s = site();
        h.factory.serve(
            &format!("https://{s}"),
            FakeBoard::standard().with_board(43, "Portfolio").with_jql(
                "key in (AUTH-900)",
                json!([{"id": "10900", "key": "AUTH-900", "fields": {"summary": "New"}}]),
            ),
        );
        let uri = format!("/api/workspaces/{p}/trackers");
        for (board, level) in [("42", "sprint"), ("43", "epic")] {
            let (st, b) = call(&h, "POST", &uri, Some(board_body(&s, board, level)), None).await;
            assert_eq!(st, StatusCode::CREATED, "{b}");
        }
        // Both initial syncs must be FINISHED, not merely connected. A sync marks
        // its board connected inside its last transaction and releases the
        // board's lock only when it returns, so "connected" can be read while
        // the lock is still held. This used to wait 3 s for "connected" and then
        // carry on regardless; on a loaded CI runner the sprint board was still
        // locked and the lookup answered 409 busy (develop, a4e7171c).
        let connected = |l: &serde_json::Value| {
            l.as_array().is_some_and(|l| l.iter().all(|t| t["status"] == json!("connected")))
        };
        let mut listed = json!(null);
        for _ in 0..1000 {
            listed = json(&call(&h, "GET", &uri, None, None).await.1);
            if connected(&listed) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(connected(&listed), "both boards connect within 10 s: {listed}");
        let (epic, sprint) = (listed[0]["id"].as_str().unwrap(), listed[1]["id"].as_str().unwrap());
        assert_eq!(listed[0]["level"], json!("epic"), "{listed}");
        let sprint_id: uuid::Uuid = sprint.parse().unwrap();
        let mut released = false;
        for _ in 0..1000 {
            if h.rt.locks.try_lock(sprint_id).is_some() {
                released = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(released, "the sprint board's initial sync releases its lock within 10 s");
        // The epic board, asked first, is mid-sync.
        let _held = h.rt.locks.try_lock(epic.parse().unwrap()).unwrap();
        let (st, b) =
            call(&h, "GET", &format!("/api/workspaces/{p}/tracker-tasks/AUTH-900"), None, None)
                .await;
        assert_eq!(st, StatusCode::OK, "{b}");
        assert_eq!(json(&b)["task"]["tracker_id"], json!(sprint));
    }
}
