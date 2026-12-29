use crate::api::state::AppState;
use axum::{
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Json, Response},
};
use sensei_store::pg_store::{HookEventRow, SessionOutcomeRow};

// ── Sessions ────────────────────────────────────────────────────────────────

/// Map a range chip to a day cutoff for the Observatory · Sessions digest.
/// `"7d"`/`"30d"`/`"90d"` → the day count; anything else (or absent) → `None`
/// (no time filter). Pure so it is unit-tested without a DB.
pub(crate) fn range_to_days(range: Option<&str>) -> Option<i64> {
    match range {
        Some("7d") => Some(7),
        Some("30d") => Some(30),
        Some("90d") => Some(90),
        _ => None,
    }
}

pub(crate) async fn get_sessions_stub(
    State(state): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let range_days = range_to_days(q.get("range").map(String::as_str));
    // `?workspace=<name-or-uuid>` scopes the digest to one workspace (honours the
    // name-or-UUID contract). An unresolvable name yields None → no scope.
    let workspace = match q.get("workspace") {
        // Fail closed on a resolver DB error (→ 500); a genuine unresolvable name
        // still yields None → no scope (unchanged).
        Some(p) => crate::api::util::resolve_workspace_uuid(&state, p).await?,
        None => None,
    };
    // PgStore uses list_sessions_by_folder(&Uuid, limit) instead of get_sessions(repo_id)
    let sessions = if let Some(folder_str) = q.get("repoId") {
        if let Ok(folder_id) = uuid::Uuid::parse_str(folder_str) {
            state.pg.list_sessions_by_folder(&folder_id, 50).await
                .map_err(|e| { tracing::warn!(error = %e, repo_id = %folder_str, "get_sessions_stub: list_sessions_by_folder failed"); StatusCode::INTERNAL_SERVER_ERROR })?
        } else {
            vec![]
        }
    } else {
        // 500 comfortably covers the real corpus within any range window; range +
        // workspace narrow it. The digest aggregates these client-side per day.
        state.pg.list_all_sessions(500, range_days, workspace.as_ref()).await.map_err(|e| {
            tracing::warn!(error = %e, "get_sessions_stub: list_all_sessions failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?
    };
    let total = sessions.len();
    let completed = sessions.iter().filter(|s| s["outcome"].as_str() == Some("completed")).count();
    // The work by the hour it happened — the charts file it by local day, so a session
    // that ran for days counts on each of them, not on the day it started.
    let activity =
        state.pg.activity_by_hour(range_days, workspace.as_ref()).await.map_err(|e| {
            tracing::warn!(error = %e, "get_sessions_stub: activity_by_hour failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    Ok(Json(serde_json::json!({
        "stats": { "totalSessions": total, "completed": completed },
        "sessions": sessions,
        "activity": activity,
        "toolUsage": [],
        "benchmarkPairs": []
    })))
}

pub(crate) async fn create_session(
    State(state): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let folder_str = body["repoId"].as_str().unwrap_or("");
    let task = body["task"].as_str().unwrap_or("untitled");
    let acp_id = body["acpId"].as_str();

    let folder_id = match uuid::Uuid::parse_str(folder_str) {
        Ok(id) => id,
        Err(_) => {
            return Json(
                serde_json::json!({"ok": false, "error": "invalid repoId (expected UUID)"}),
            );
        }
    };

    match state.pg.create_session(&folder_id, task, acp_id).await {
        Ok(id) => Json(serde_json::json!({"ok": true, "id": id})),
        Err(e) => Json(serde_json::json!({"ok": false, "error": e})),
    }
}

/// GET /api/sessions/{id} — one session row by UUID. Powers hero.source and
/// recent-session link resolution on the Observatory · Today screen. Honors the
/// session-id contract: a well-formed UUID with no row yields 404, not a 500.
pub(crate) async fn get_session(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = uuid::Uuid::parse_str(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    match state.pg.get_session(&uuid).await {
        Ok(Some(row)) => Ok(Json(row)),
        Ok(None) => Err(StatusCode::NOT_FOUND),
        Err(e) => {
            tracing::error!(error = %e, session = %id, "get_session failed");
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

/// GET /api/sessions/{id}/tool-timeline — paired PreToolUse ↔ PostToolUse
/// timeline for one assistant session. Query param `limit` (default 200)
/// caps rows. `id` is the assistant string session id.
pub(crate) async fn get_session_tool_timeline(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if id.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let limit: i32 = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(200).clamp(1, 1000);

    let calls = state.pg.get_session_tool_calls(&id, limit).await.map_err(|e| {
        tracing::error!(error = %e, session = %id, "get_session_tool_calls failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    Ok(Json(serde_json::json!({
        "sessionId": id,
        "calls":     calls,
        "count":     calls.len(),
    })))
}

/// GET /api/sessions/{id}/replay — #84 T2 Slice C. Same paired timeline
/// as `tool-timeline`, but each row also carries the usage verdict from
/// `sensei.tool_call_verdicts` (#90). Rows with no verdict yet ship
/// `verdict: null` — the Replay tab decides whether to render a "—"
/// placeholder or trigger a classify pass.
///
/// If `?classify=true` is set, runs the verdict classifier for this
/// session before returning, so the caller doesn't need two round-trips
/// on first open.
pub(crate) async fn get_session_replay(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if id.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let limit: i32 = q.get("limit").and_then(|v| v.parse().ok()).unwrap_or(200).clamp(1, 1000);
    let classify_first = q.get("classify").is_some_and(|v| v == "true" || v == "1");

    // Resolve the observatory session UUID → assistant-events client
    // session id. Callers (the app's Replay tab) pass `activity.sessions.id`,
    // but `activity.assistant_events.session_id` is the assistant's *own*
    // session identifier (the string the hook writer sends). Without this
    // lookup, `get_session_replay_timeline` reads 0 rows even for sessions
    // with hundreds of PostToolUse events (root cause of the "no tool calls
    // in this session" bug).
    //
    // If parsing `id` as UUID fails, fall back to treating it as an
    // already-resolved client_session_id — some callers already pass that
    // shape.
    let client_sid: String = match uuid::Uuid::parse_str(&id) {
        Ok(uuid) => match state.pg.get_session_client_id(&uuid).await {
            Ok(Some(csid)) => csid,
            Ok(None) => {
                tracing::warn!(session = %id, "replay: no session row for UUID; treating id as client_session_id");
                id.clone()
            }
            Err(e) => {
                tracing::error!(error = %e, session = %id, "replay: get_session_client_id failed");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        },
        Err(_) => id.clone(),
    };

    // Optionally classify first so verdicts are populated before the read.
    // Idempotent — refresh is safe on every open.
    let classified = if classify_first {
        sensei_engine::tasks::verdict_classifier::classify_session(&state.pg, &client_sid).await
            .map_err(|e| {
                tracing::error!(error = %e, session = %client_sid, "replay: classify_session failed");
                StatusCode::INTERNAL_SERVER_ERROR
            })?
    } else {
        0
    };

    let calls = state.pg.get_session_replay_timeline(&client_sid, limit).await.map_err(|e| {
        tracing::error!(error = %e, session = %client_sid, "get_session_replay_timeline failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    let summary = state
        .pg
        .get_verdict_summary_for_session(&client_sid)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, session = %client_sid, "get_verdict_summary_for_session failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;

    Ok(Json(serde_json::json!({
        "sessionId":  id,
        "calls":      calls,
        "count":      calls.len(),
        "summary":    summary,
        "classified": classified,
    })))
}

pub(crate) async fn update_session_handler(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let session_id = match uuid::Uuid::parse_str(&id) {
        Ok(uid) => uid,
        Err(_) => {
            return Json(
                serde_json::json!({"ok": false, "error": "invalid session id (expected UUID)"}),
            );
        }
    };

    // PgStore complete_session: outcome, ftr, turns, corrections + optional summary/tokens.
    let outcome = body["outcome"].as_str().unwrap_or("completed");
    let ftr = body["ftr"].as_bool().unwrap_or(false);
    let turns = body["turns"].as_i64().unwrap_or(0) as i32;
    let corrections = body["corrections"].as_i64().unwrap_or(0) as i32;
    let summary = body["summary"].as_str().filter(|s| !s.is_empty());
    let tokens_in = body["tokensIn"].as_i64().or_else(|| body["tokens_in"].as_i64());
    let tokens_out = body["tokensOut"].as_i64().or_else(|| body["tokens_out"].as_i64());

    match state
        .pg
        .complete_session(&SessionOutcomeRow {
            id: &session_id,
            outcome,
            ftr,
            turns,
            corrections,
            summary,
            tokens_in,
            tokens_out,
        })
        .await
    {
        // A miss is said. This used to answer `{"ok": true}` for an UPDATE of zero
        // rows, which is how every agent's close went nowhere unnoticed (#238).
        Ok(false) => Json(serde_json::json!({"ok": false, "error": "no such session"})),
        Ok(true) => {
            // Fire-and-forget: enqueue verdict measurement after session ends
            let task = sensei_engine::tasks::Task::new(
                sensei_engine::tasks::TaskKind::MeasureVerdicts,
                "",
                "",
            );
            state.task_queue.enqueue(task).await;
            Json(serde_json::json!({"ok": true}))
        }
        Err(e) => Json(serde_json::json!({"ok": false, "error": e})),
    }
}

// ── Hook event ingestion ────────────────────────────────────────────────────

/// Accepts a hook payload from any assistant and stores it in activity.assistant_events.
/// Called by hook scripts (sensei-hook.ts or equivalent) for every event type.
/// Returns 200 with an ack body once stored; a failed insert answers
/// 503 so the forwarder dead-letters the event to the capture spool
/// instead of losing it (#66). Hook scripts POST detached, so a
/// non-2xx can never block the assistant.
pub(crate) async fn ingest_hook_event(
    State(state): State<AppState>,
    Json(mut payload): Json<serde_json::Value>,
) -> (StatusCode, Json<serde_json::Value>) {
    // Strip NULs Postgres jsonb can't store, so a stray NUL byte in captured
    // output doesn't make the insert fail and silently lose the event (the same
    // hazard the drain quarantines). Do this before mapping so the fields agree.
    sensei_engine::tasks::capture_drain::sanitize_nul(&mut payload);
    // Same field mapping the capture drain uses when it imports dead-lettered
    // events from ~/.sensei/events.jsonl, so the live and recovery paths agree
    // column-for-column (sensei_engine::tasks::capture_drain::hook_event_fields).
    let f = sensei_engine::tasks::capture_drain::hook_event_fields(&payload);
    let ts = chrono::Utc::now().timestamp_millis();

    // A failed insert answers 503 (#66): the forwarders dead-letter
    // on non-2xx (curl --fail / response not ok), and the drain
    // replays the event exactly once. Returning 200 here used to
    // lose the event permanently — the insert failed, the forwarder
    // saw success, and nothing spooled a copy. The side effects
    // below are skipped on failure for the same reason: they are
    // part of storing the event, and the drain applies them on
    // import (its insert-if-absent dedupe keeps replay exactly-once).
    if let Err(e) = state
        .pg
        .insert_hook_event(&HookEventRow {
            session_id: f.session_id,
            assistant_family: f.family,
            event_type: f.event_type,
            tool_name: f.tool_name,
            cwd: f.cwd,
            ts,
            success: f.success,
            payload: &payload,
        })
        .await
    {
        tracing::warn!(error = %e, event_type = f.event_type, family = f.family, "ingest_hook_event: insert failed");
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "ok": false, "error": e })),
        );
    }

    // What the event says about its session beyond its own row (a usage-mod
    // measure's cost) — the same step the drain applies to a dead-lettered one.
    sensei_engine::tasks::capture_drain::apply_to_session(&state.pg, &payload).await;

    // Derive/maintain the activity.sessions row from the hook stream (#31).
    // A session is one assistant session_id, attributed to the indexed folder
    // its cwd resolves to; Stop/SessionEnd marks it completed. Best-effort —
    // events whose cwd is under no indexed folder simply aren't attributed.
    if !f.session_id.is_empty()
        && let Some(cwd) = f.cwd
    {
        match state.pg.find_folder_for_path(cwd).await {
            Ok(Some((folder_id, workspace_id))) => {
                let is_end = matches!(f.event_type, "Stop" | "SessionEnd");
                if let Err(e) = state
                    .pg
                    .record_session_event(&sensei_store::pg_store::SessionEventRow {
                        client_session_id: f.session_id,
                        folder_id: &folder_id,
                        workspace_id: workspace_id.as_ref(),
                        family: f.family,
                        is_end,
                    })
                    .await
                {
                    tracing::warn!(error = %e, event_type = f.event_type, "ingest_hook_event: record_session_event failed");
                }
            }
            // Not an error — a cwd outside every tracked repo is normal — but say so,
            // or "my sessions aren't showing" can't be diagnosed from the log (#65).
            Ok(None) => tracing::debug!(
                cwd,
                session = f.session_id,
                "ingest_hook_event: cwd under no tracked folder; session not attributed"
            ),
            Err(e) => tracing::warn!(error = %e, "ingest_hook_event: find_folder_for_path failed"),
        }
    }

    // Return a small JSON body (not a bare 200). The MCP proxy that routes
    // `log_event` here decodes every 2xx as JSON; an empty body surfaces as
    // "unreadable success response" and drops the capture event. Claude Code's
    // hook script ignores the body (it checks only curl's exit), so this ack is
    // backward-compatible.
    (StatusCode::OK, Json(serde_json::json!({ "ok": true })))
}

// ── Hook gate ────────────────────────────────────────────────────────────────

/// How long an add-on decider may take: under Claude Code's 60s hook cap.
const DECIDER_WAIT: std::time::Duration = std::time::Duration::from_secs(50);

fn gate_decision(decision: &str, reason: &str) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": decision,
            "permissionDecisionReason": reason,
        }
    }))
}

/// `POST /hook/gate`: a Claude `PreToolUse` hook asks whether a tool may
/// proceed. The installed add-ons that decide are asked (relay spec E6); the
/// strictest answer stricter than allow is the gate's. With none, or none
/// answering, the call proceeds — the host itself classifies nothing.
pub(crate) async fn hook_gate(
    State(state): State<AppState>,
    Json(payload): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    if let Some(answer) = super::addons::decide_by_addons(&state, &payload, DECIDER_WAIT).await
        && answer.decision != super::addons::Decision::Allow
    {
        tracing::info!(
            session_id = payload["session_id"].as_str(),
            tool_name = payload["tool_name"].as_str(),
            service = %answer.service,
            decision = answer.decision.as_str(),
            "hook_gate: an add-on decided"
        );
        let reason = format!("{}: {}", answer.service, answer.reason);
        return gate_decision(answer.decision.as_str(), &reason);
    }
    gate_decision("allow", "no add-on decided")
}

/// Sessions already nudged this process lifetime. Once-per-session guard so
/// an un-confirmed session gets suggested `/sensei:intake` a single time
/// instead of on every PreToolUse call (it would otherwise fire on every
/// tool call for the rest of the session — spammy, not a nudge). Mirrors the
/// `inflight()` idiom in `analysis::narration_cache` (`OnceLock` + `Mutex`,
/// poison recovered rather than panicking the daemon). In-process only —
/// resets on daemon restart, which is acceptable for an advisory nudge.
fn nudged_sessions() -> &'static std::sync::Mutex<std::collections::HashSet<uuid::Uuid>> {
    static NUDGED: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<uuid::Uuid>>> =
        std::sync::OnceLock::new();
    NUDGED.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

/// POST /hook/nudge  { session_id }  ->  { nudge: bool, message?: string }
///
/// Non-blocking, informational only (unlike `hook_gate`, which can block a
/// tool call): suggests `/sensei:intake` when a session has started work
/// without a confirmed playbook run. Nudges **once per session** — a second
/// call for the same un-confirmed session returns `{nudge:false}` rather
/// than repeating (see [`nudged_sessions`]). **Fail-open** — mirrors
/// `hook_gate`'s posture: a missing/unparseable `session_id` or any DB error
/// yields `{nudge:false}` and never blocks. Registered in the sensei plugin's
/// `PreToolUse` hooks (activated 2026-07-19); `hooks/nudge` reshapes this
/// response into Claude Code's `additionalContext` so the suggestion surfaces.
pub(crate) async fn hook_nudge(
    State(state): State<AppState>,
    Json(payload): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let Some(session_id) =
        payload["session_id"].as_str().and_then(|s| s.parse::<uuid::Uuid>().ok())
    else {
        return Json(serde_json::json!({ "nudge": false }));
    };

    match state.pg.session_has_confirmed_run(&session_id).await {
        Ok(true) => Json(serde_json::json!({ "nudge": false })),
        Ok(false) => {
            let mut nudged = nudged_sessions().lock().unwrap_or_else(|e| e.into_inner());
            if !nudged.insert(session_id) {
                // Already nudged this session — stay quiet on repeat calls.
                return Json(serde_json::json!({ "nudge": false }));
            }
            Json(serde_json::json!({
                "nudge": true,
                "message": "No playbook chosen for this chunk yet — consider /sensei:intake to pick one."
            }))
        }
        Err(e) => {
            tracing::warn!(error = %e, "hook_nudge: db error — fail-open (no nudge)");
            Json(serde_json::json!({ "nudge": false }))
        }
    }
}

// ── Workflow State ──────────────────────────────────────────────────────────

#[derive(serde::Deserialize, Default)]
pub(crate) struct StateQuery {
    /// `md` → a plain-text block for the session hooks to inject; default → JSON
    /// (what the MCP `get_workflow_state`/`update_phase` tools consume).
    pub format: Option<String>,
}

/// Render a `workflow_state` row as the plain-text block the session hooks
/// inject — one `key: value` line per field that is actually set, in a stable
/// order. Empty string when nothing is set (so the hook injects nothing rather
/// than a stale mirror). This replaces the per-repo `.sensei/state.yaml`.
pub(crate) fn workflow_state_md(ws: &serde_json::Value) -> String {
    const FIELDS: [&str; 6] = [
        "active_phase",
        "active_plan",
        "active_task",
        "active_issue",
        "last_checkpoint",
        "rules_hash",
    ];
    let mut out = String::new();
    for f in FIELDS {
        let rendered =
            ws[f].as_str().map(str::to_string).or_else(|| ws[f].as_i64().map(|n| n.to_string()));
        if let Some(val) = rendered.filter(|s| !s.is_empty()) {
            out.push_str(f);
            out.push_str(": ");
            out.push_str(&val);
            out.push('\n');
        }
    }
    out
}

pub(crate) async fn get_workflow_state(
    State(state): State<AppState>,
    Path(workspace): Path<String>,
    Query(q): Query<StateQuery>,
) -> Response {
    let ws = match state.pg.get_workflow_state(&workspace).await {
        Ok(v) => v,
        Err(e) => return Json(serde_json::json!({"error": e})).into_response(),
    };
    // `format=md`: plain text for the SessionStart / PreCompact hooks to inject
    // verbatim (mirrors `GET /api/knowledge/rules?format=md`). Empty when nothing
    // is set — the hook then injects no workflow block, never a stale file.
    if q.format.as_deref() == Some("md") {
        let body = ws.as_ref().map(workflow_state_md).unwrap_or_default();
        return ([(header::CONTENT_TYPE, "text/markdown; charset=utf-8")], body).into_response();
    }
    match ws {
        Some(ws) => Json(ws).into_response(),
        None => Json(serde_json::json!({
            "workspace": workspace,
            "active_phase": null,
            "active_plan": null,
            "active_task": null,
            "active_issue": null,
            "last_checkpoint": null,
            "rules_hash": null,
        }))
        .into_response(),
    }
}

pub(crate) async fn update_workflow_state(
    State(state): State<AppState>,
    Path(workspace): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let result = state
        .pg
        .upsert_workflow_state(
            &workspace,
            &sensei_store::pg_store::WorkflowStatePatch {
                phase: body["active_phase"].as_str(),
                plan: body["active_plan"].as_str(),
                task: body["active_task"].as_str(),
                issue: body["active_issue"].as_i64(),
                checkpoint: body["last_checkpoint"].as_str(),
                rules_hash: body["rules_hash"].as_str(),
            },
        )
        .await;

    if let Err(e) = result {
        return Json(serde_json::json!({"ok": false, "error": e}));
    }

    // Phase bridge: mirror the workflow phase onto the workspace's active run, so
    // the run record shows the phase the agent is in (status only). Best-effort:
    // a bridge hiccup must never fail the workflow-state write above.
    if let Some(phase) = body["active_phase"].as_str().filter(|s| !s.is_empty()) {
        // Best-effort mirror: a bridge hiccup must never fail the primary write.
        // But surface (log) a resolver DB error rather than swallow it silently.
        match crate::api::util::resolve_workspace_uuid(&state, &workspace).await {
            Ok(Some(workspace_id)) => {
                if let Err(e) = state.pg.advance_run_phase_for_workspace(&workspace_id, phase).await
                {
                    tracing::warn!(workspace = %workspace, error = %e, "update_phase: run phase bridge failed");
                }
            }
            Ok(None) => {}
            Err(_) => tracing::warn!(workspace = %workspace,
                "update_phase: run phase bridge skipped — workspace resolve failed"),
        }
    }

    // Workflow state lives ONLY in Postgres (`sensei.workflow_state`), read back
    // via `GET /api/state/{workspace}`. We no longer mirror it to a per-repo
    // `.sensei/state.yaml`: that file drifted (it was written only when a
    // `workspace_path` was supplied, which the MCP update_phase doesn't send), so
    // the session hooks injected a STALE phase/issue and misdirected the agent.
    // The hooks + `/sensei:session` now read the daemon (the DB) directly.
    Json(serde_json::json!({"ok": true}))
}

#[cfg(test)]
mod tests {
    use super::{range_to_days, workflow_state_md};

    #[test]
    fn workflow_state_md_renders_only_set_fields_in_stable_order() {
        let ws = serde_json::json!({
            "active_phase": "build",
            "active_plan": null,      // unset → skipped
            "active_task": "",        // empty → skipped
            "active_issue": 108,      // i64 → stringified
            "last_checkpoint": "ckpt",
            "rules_hash": null,
        });
        assert_eq!(
            workflow_state_md(&ws),
            "active_phase: build\nactive_issue: 108\nlast_checkpoint: ckpt\n"
        );
        // Nothing set → empty (the hook injects no workflow block, never a stale one).
        assert_eq!(workflow_state_md(&serde_json::json!({})), "");
    }

    #[test]
    fn range_to_days_maps_known_chips() {
        assert_eq!(range_to_days(Some("7d")), Some(7));
        assert_eq!(range_to_days(Some("30d")), Some(30));
        assert_eq!(range_to_days(Some("90d")), Some(90));
    }

    #[test]
    fn range_to_days_none_for_unknown_or_absent() {
        assert_eq!(range_to_days(Some("1y")), None);
        assert_eq!(range_to_days(Some("")), None);
        assert_eq!(range_to_days(None), None);
    }

    // ── hook_nudge once-per-session guard ────────────────────────────────

    use super::hook_nudge;
    use crate::api::state::SharedState;
    use axum::extract::State;
    use axum::response::Json;
    use std::sync::Arc;

    async fn make_state() -> Option<super::AppState> {
        let queue = Arc::new(sensei_engine::tasks::queue::TaskQueue::new());
        let gateway = sensei_engine::gateway_setup::init::init_gateway_test().await;
        let pg = sensei_store::pg_store::PgStore::connect_test().await.ok()?;
        Some(Arc::new(SharedState {
            task_queue: queue,
            pg,
            gateway,
            event_tx: {
                let (tx, _) = tokio::sync::broadcast::channel(16);
                tx
            },
            breaker: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            toggles: std::sync::Arc::new(sensei_engine::toggles::ToggleState::all_on_for_tests()),
            provisioning: None,
            diagrams: std::sync::Arc::new(crate::api::diagram_cache::DiagramCache::new(
                crate::api::diagram_cache::DIAGRAM_CACHE_ENTRIES,
            )),
            trackers: Default::default(),
            streams: crate::api::stream::StreamHub::new(),
        }))
    }

    /// The digest carries the work by the hour it happened (`activity`), beside the
    /// sessions — what the Trend, Stream and Tokens charts file by day (2026-10-29).
    #[tokio::test]
    async fn the_digest_carries_activity_by_the_hour() {
        let Some(state) = make_state().await else {
            return;
        };
        let q: std::collections::HashMap<String, String> = [("range".into(), "7d".into())].into();
        let axum::Json(body) =
            super::get_sessions_stub(axum::extract::State(state), axum::extract::Query(q))
                .await
                .expect("the digest answers");
        let activity = body["activity"].as_array().expect("an activity array");
        for h in activity {
            let h = h.as_array().expect("[hour, turns, corrections, tokensIn, tokensOut]");
            assert_eq!(h.len(), 5, "{h:?}");
        }
    }

    #[tokio::test]
    async fn hook_nudge_fires_once_per_unconfirmed_session() {
        let Some(state) = make_state().await else {
            return;
        };
        // Fresh session with no playbook_run row at all → session_has_confirmed_run
        // is Ok(false), so the first call should nudge.
        let session_id = uuid::Uuid::new_v4();
        let payload = serde_json::json!({ "session_id": session_id.to_string() });

        let Json(first) = hook_nudge(State(state.clone()), Json(payload.clone())).await;
        assert_eq!(first["nudge"], serde_json::json!(true));
        assert!(first["message"].as_str().is_some());

        // Second call for the SAME session must stay quiet even though the
        // session is still unconfirmed — the once-per-session guard, not the
        // DB state, suppresses it.
        let Json(second) = hook_nudge(State(state.clone()), Json(payload)).await;
        assert_eq!(second["nudge"], serde_json::json!(false));
    }

    #[tokio::test]
    async fn hook_nudge_missing_session_id_is_fail_open() {
        let Some(state) = make_state().await else {
            return;
        };
        let Json(body) = hook_nudge(State(state), Json(serde_json::json!({}))).await;
        assert_eq!(body["nudge"], serde_json::json!(false));
    }

    // #66: a failed insert must answer 503, not 200 — the hook
    // forwarders dead-letter on non-2xx, so 200-on-failure silently
    // loses the event. The healthy path stays 200 with an ack body.
    #[tokio::test]
    async fn hook_event_insert_failure_answers_503() {
        let Some(state) = make_state().await else {
            return;
        };
        let payload = serde_json::json!({
            "session_id": "sess-66",
            "assistant_family": "claude",
            "hook_event_name": "PostToolUse",
            "tool_name": "Bash",
            "cwd": "/tmp",
        });
        let (status, Json(body)) =
            super::ingest_hook_event(State(state.clone()), Json(payload.clone())).await;
        assert_eq!(status, axum::http::StatusCode::OK);
        assert_eq!(body["ok"], serde_json::json!(true));

        // Force the insert to fail: a closed pool errors every query,
        // the same shape as pool exhaustion in production.
        state.pg.pool().close().await;
        let (status, Json(body)) = super::ingest_hook_event(State(state), Json(payload)).await;
        assert_eq!(status, axum::http::StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["ok"], serde_json::json!(false));
    }
}

/// `/hook/gate` through the real router (#312, D28). A non-uuid session has no
/// gate to raise, so these exercise the no-answer decision without a dōjō.
#[cfg(test)]
mod hook_gate_tests {
    use axum::body::Body;
    use axum::http::Request;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    /// The host classifies nothing: with no add-on deciding, even a deploy
    /// proceeds (the relay add-on's classifier left with it).
    #[tokio::test]
    async fn with_no_add_on_deciding_every_call_proceeds() {
        let ctx = sensei_engine::tasks::test_support::make_ctx().await;
        let app = crate::api::routes::create_router(crate::api::test_support::state_of(&ctx));
        let body = json!({
            "session_id": uuid::Uuid::new_v4().to_string(),
            "tool_name": "Bash",
            "tool_input": {"command": "make deploy"},
            "unattended": true,
        });
        let req = Request::builder()
            .method("POST")
            .uri("/hook/gate")
            .header("host", "127.0.0.1:7744")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let out: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(out["hookSpecificOutput"]["permissionDecision"], "allow", "{out}");
    }
}
