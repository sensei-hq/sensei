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
/// Returns 200 OK always — hook scripts must not block on errors.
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

    // Always return 200 so a DB hiccup never blocks the hook — but DON'T
    // swallow the error silently: a failing capture insert is exactly how
    // capture dies invisibly (the bug the capture watchdog exists to catch).
    // Log it so it's inspectable in the daemon log / public.logs.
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
    }

    // What the event says about its session beyond its own row (a usage-mod
    // measure's cost) — the same step the drain applies to a dead-lettered one.
    sensei_engine::tasks::capture_drain::apply_to_session(&state.pg, &payload).await;

    // Relay segment-publish (A2): a TodoWrite carries the run's todo outline —
    // project it into the relay and push to enrolled dojos. Fire-and-forget so
    // the publish (a DB read + bounded HTTP posts) never blocks the hook.
    if f.tool_name == Some("TodoWrite") && !f.session_id.is_empty() {
        let task = sensei_engine::tasks::Task::new(
            sensei_engine::tasks::TaskKind::PublishRelaySegments,
            "",
            f.session_id,
        );
        state.task_queue.enqueue(task).await;
    }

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
            Ok(None) => {} // cwd not under any indexed folder — nothing to attribute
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

// ── Hook gate (relay-engine feature B) ───────────────────────────────────────

/// How long a raised gate waits for the phone: under Claude Code's 60s hook cap.
const GATE_WAIT: std::time::Duration = std::time::Duration::from_secs(50);

/// What `/hook/gate` needs to record a gate's outcome in a run's activity
/// (#312): the run the plugin named, and the call's tool and hard-block.
struct GateRecord<'a> {
    state: &'a AppState,
    run_id: Option<&'a str>,
    session_id: &'a str,
    tool: &'a str,
    hard_block: Option<&'a sensei_model::model::dojo::gate::HardBlock>,
    unattended: bool,
}

impl GateRecord<'_> {
    /// Append the outcome to the named run's `activity.run_events`. A run id
    /// that is not a uuid or names no run is a failed record: logged, and it
    /// never changes the gate's answer.
    async fn record(
        &self,
        outcome: sensei_model::model::dojo::gate::GateOutcome,
        why: Option<&str>,
        reason: &str,
    ) {
        let Some(run_id) = self.run_id else { return };
        let (kind, detail) = sensei_model::model::dojo::gate::gate_event(
            outcome,
            self.tool,
            self.hard_block,
            why,
            reason,
        );
        let row = sensei_store::pg_store::RunEventRow {
            kind,
            phase: None,
            feature: None,
            detail: &detail,
        };
        let appended = match uuid::Uuid::parse_str(run_id) {
            Ok(id) => self.state.pg.append_run_event(&id, &row).await.map(|_| ()),
            Err(e) => Err(format!("run_id is not a uuid: {e}")),
        };
        if let Err(e) = appended {
            tracing::warn!(
                run_id,
                session_id = self.session_id,
                tool_name = self.tool,
                error = %e,
                "hook_gate: could not record the gate outcome in the run — answer unchanged"
            );
        }
    }

    /// A gate with no clear answer — no reply, a failed raise, or an unclear
    /// reply (`why` names which). Fails open, except a hard-block in an
    /// unattended run, which is denied with its reason (#312, D28). Recorded.
    async fn unanswered(&self, why: &str) -> Json<serde_json::Value> {
        let (decision, reason) = sensei_model::model::dojo::gate::unanswered_decision(
            self.unattended,
            self.hard_block,
            why,
        );
        if decision == "deny" {
            tracing::warn!(
                session_id = self.session_id,
                tool_name = self.tool,
                why,
                "hook_gate: unanswered hard-block in an unattended run — denied (fail-closed)"
            );
        }
        self.record(
            sensei_model::model::dojo::gate::GateOutcome::unanswered(decision),
            Some(why),
            &reason,
        )
        .await;
        gate_decision(decision, &reason)
    }

    /// Put the gate to the phone through `client` and wait up to `wait` for the
    /// answer: publish the session, raise the inbox item (`gate_raised`), then
    /// map the reply. An approval allows (`gate_passed`), a decline denies
    /// (`flagged`), and an unclear reply, a timeout or a failure is decided like
    /// no answer ([`Self::unanswered`]).
    async fn put_to_phone(
        &self,
        client: &sensei_engine::dojo::client::DojoClient,
        cwd: Option<&str>,
        wait: std::time::Duration,
    ) -> Json<serde_json::Value> {
        use sensei_model::model::dojo::gate::{
            GateOutcome, Reply, UNCLEAR_REPLY, answered_decision, read_reply,
        };
        let tool = self.tool;

        // Ensure the cloud session exists so the phone can render the gate in
        // context (Running status; no segments — the gate carries its own prompt).
        let update = sensei_engine::dojo::relay_project::session_update(
            self.session_id,
            &sensei_engine::dojo::relay_project::title_from_cwd(cwd),
            &[],
        );
        if let Err(e) = client.publish_session_update(&update).await {
            tracing::warn!(session_id = self.session_id, error = %e, "hook_gate: session update failed — no gate raised");
            return self.unanswered("gate unavailable").await;
        }

        // Raise the gate. Zero-knowledge: the payload names the tool and — for a
        // hard-block — the matched danger CATEGORY + REASON only. Never its
        // args/code/diffs (the reason is a fixed daemon-owned phrase, never command or model text).
        let gate_payload = match self.hard_block {
            Some(hb) => serde_json::json!({
                "prompt": format!("Hard-block: {}. Approve {tool}?", hb.reason),
                "tool": self.tool,
                "category": hb.category,
                "reason": hb.reason,
            }),
            None => serde_json::json!({
                "prompt": format!("Approve {tool}?"),
                "tool": self.tool,
            }),
        };
        let item = dojo_protocol::relay::RelayInboxItem {
            id: None,
            run_id: self.session_id.to_string(),
            segment_id: None,
            kind: dojo_protocol::relay::RelayInboxKind::Approval,
            direction: dojo_protocol::relay::RelayMessageDirection::AgentToHuman,
            status: dojo_protocol::relay::RelayInboxStatus::Pending,
            payload: gate_payload,
            reply: None,
            created_at: None,
            answered_at: None,
        };
        let ack = match client.raise_inbox_item(&item).await {
            Ok(ack) => ack,
            Err(e) => {
                tracing::warn!(session_id = self.session_id, tool_name = self.tool, error = %e, "hook_gate: raise failed — no gate raised");
                return self.unanswered("gate unavailable").await;
            }
        };
        self.record(GateOutcome::Raised, None, "put to your phone").await;

        // Block (bounded < Claude's 60s hook cap) for the human's answer.
        //
        // By gate ID, not from `ack.seq`. The cursor form only worked because an
        // in-DB trigger bumped the row's `seq` on the answering UPDATE, lifting it
        // back above a watermark the daemon had already passed — a write-side
        // mechanism compensating for asking the wrong question. The daemon RAISED
        // this gate and holds its id; "has it been answered" is a lookup.
        match client.await_reply(&ack.id, wait).await {
            Ok(None) => self.unanswered("gate timed out").await,
            Ok(Some(reply)) => match read_reply(&reply) {
                Reply::Unclear => self.unanswered(UNCLEAR_REPLY).await,
                answered => {
                    let (decision, reason) =
                        answered_decision(answered, self.unattended, self.hard_block);
                    let outcome = if answered == Reply::Approved {
                        GateOutcome::Approved
                    } else {
                        GateOutcome::Declined
                    };
                    self.record(outcome, None, &reason).await;
                    gate_decision(decision, &reason)
                }
            },
            Err(e) => {
                tracing::warn!(session_id = self.session_id, tool_name = self.tool, error = %e, "hook_gate: await_reply failed — no answer");
                self.unanswered("gate unavailable").await
            }
        }
    }
}

/// Build a Claude Code `PreToolUse` hook decision body. `decision` is `"allow"`
/// or `"deny"`; `reason` is the human-facing explanation the hook surfaces.
fn gate_decision(decision: &str, reason: &str) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": decision,
            "permissionDecisionReason": reason,
        }
    }))
}

/// `POST /hook/gate` — the daemon↔agent control leg (relay-engine feature B).
///
/// A Claude `PreToolUse` hook POSTs the tool-call payload here; the daemon
/// decides whether the tool may proceed. When the tool is in the
/// `SENSEI_RELAY_GATE_TOOLS` allow-list AND a Dōjō is enrolled, it raises a
/// blocking relay gate to the phone, waits (bounded ~50s) for the human's
/// answer, and returns allow/deny. A reply is read as approved, declined or
/// unclear (`read_reply`). Everything else — gating off, non-uuid session, no
/// dojo, any raise/poll error, timeout, an unclear reply — is **fail-open →
/// allow**, with one exception (#312, D28): a hard-block in an **unattended**
/// run (the body's `unattended: true`) without a clear human answer is
/// **denied**, with its reason.
///
/// When the body names a run (`run_id`), every gated outcome is appended to that
/// run's `activity.run_events` (`gate_raised`, `gate_passed`, `flagged`); a
/// failed append is logged and never changes the answer. An ungated call is not
/// recorded.
///
/// ALWAYS returns 200 with an allow/deny body; NEVER a 5xx. Fail-open error
/// paths `tracing::warn!` (never swallowed). Otherwise only an explicit human
/// decline, or no clear answer to an unattended hard-block, blocks. The payload raised to the phone carries only the tool NAME —
/// no tool args, code, or diffs (zero-knowledge, D10).
pub(crate) async fn hook_gate(
    State(state): State<AppState>,
    Json(payload): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    use sensei_model::model::dojo::gate::{
        classify_hard_block, gated_tools_from_env, needs_semantic_review, parse_semantic_verdict,
        semantic_system_prompt, semantic_user_message, should_gate,
    };

    let session_id = payload["session_id"].as_str().unwrap_or("");
    let tool_name = payload["tool_name"].as_str().unwrap_or("");
    let cwd = payload["cwd"].as_str();
    // The plugin's gate hook says when nobody is at the keyboard: a step the
    // daemon spawned (SENSEI_RUN_ID) or a session its run drive steers. Absent
    // means interactive (#312, D28).
    let unattended = payload["unattended"].as_bool() == Some(true);
    // The run the plugin named (#312): its activity records the gate's outcome.
    let run_id = payload["run_id"].as_str();
    // The PreToolUse event carries the tool's input alongside its name. Parse
    // defensively — a missing/malformed `tool_input` defaults to `{}`, which the
    // classifier treats as progress (no danger inferable ⇒ don't over-block).
    let tool_input = payload.get("tool_input").cloned().unwrap_or_else(|| serde_json::json!({}));

    // Installed add-ons that decide before a tool runs (relay spec E6). A stricter
    // answer than allow is the gate's answer; allow, or no answer, goes on to the
    // host's own gate below. A decider that cannot answer is failed open on.
    if let Some(answer) = super::addons::decide_by_addons(&state, &payload, GATE_WAIT).await
        && answer.decision != super::addons::Decision::Allow
    {
        tracing::info!(
            session_id,
            tool_name,
            service = %answer.service,
            decision = answer.decision.as_str(),
            "hook_gate: an add-on decided"
        );
        let reason = format!("{}: {}", answer.service, answer.reason);
        return gate_decision(answer.decision.as_str(), &reason);
    }

    // Two ways a call gates (relay-engine.md §5, P3.5):
    //  1. static allow-list — a tool named in SENSEI_RELAY_GATE_TOOLS, OR
    //  2. hard-block — a genuinely dangerous action (deploy / main-branch /
    //     destructive / credentials / money), even with NO allow-list set.
    // Everything else PROGRESSES (progress-over-asking). The hard-block only
    // RAISES a gate for a human to approve/deny — it never auto-denies.
    let gate_env = std::env::var("SENSEI_RELAY_GATE_TOOLS").ok();
    let gated = gated_tools_from_env(gate_env.as_deref());
    let mut hard_block = classify_hard_block(tool_name, &tool_input);

    // gemma4 semantic backstop (pre-drive hardening). The deterministic classifier
    // above is a literal-matching FLOOR; a determined obfuscation can evade it.
    // ORDER MATTERS: only when the deterministic verdict is `None` AND the command
    // carries an obfuscation/indirection marker do we ask gemma4 for a second
    // opinion — so the benign 99% keeps the byte-for-byte fast path (no model call).
    // FAIL-OPEN: timeout, gateway error, !success, or an unparseable/`dangerous:false`
    // answer all keep the deterministic verdict (progress). Only a parsed
    // `dangerous:true` becomes an effective hard-block. A gemma4 outage must never
    // start blocking everything and never stop the run.
    if hard_block.is_none()
        && let Some(cmd) = needs_semantic_review(tool_name, &tool_input)
    {
        use gateway::types::capability::Capability;
        use gateway::types::request::{InferenceRequest, Message, MessageRole, Payload};
        let request = InferenceRequest {
            capability: Capability::TextChat,
            model: None,
            router: None,
            chain: Some("reasoning".into()),
            payload: Payload::Chat {
                messages: vec![Message::text(MessageRole::User, semantic_user_message(&cmd))],
                system: Some(semantic_system_prompt().to_string()),
                max_tokens: Some(200),
                temperature: None,
                tools: Vec::new(),
            },
            budget: None,
            auth: None,
            panel: None,
            consensus: None,
            allow_fallback: true,
            credentials: std::collections::HashMap::new(),
            routing: None,
        };
        // Bound the call so a cold / wedged embedded inference can't hang the
        // PreToolUse gate. Timeout → fail-open (keep the deterministic verdict).
        let fut = state.gateway.execute(&request);
        match tokio::time::timeout(std::time::Duration::from_secs(8), fut).await {
            Ok(Ok(resp)) if resp.success => {
                match resp.content.as_deref().and_then(parse_semantic_verdict) {
                    Some(hb) => {
                        // A semantic backstop raised a gate. Zero-knowledge: log the
                        // tool + category only — NEVER the command text.
                        tracing::info!(
                            session_id,
                            tool_name,
                            category = hb.category,
                            "hook_gate: semantic backstop raised a gate"
                        );
                        hard_block = Some(hb);
                    }
                    None => {
                        // dangerous:false / unparseable → defer to progress.
                        tracing::warn!(
                            session_id,
                            tool_name,
                            "hook_gate: semantic backstop returned no block — progressing (fail-open)"
                        );
                    }
                }
            }
            Ok(Ok(_)) => tracing::warn!(
                session_id,
                tool_name,
                "hook_gate: semantic backstop response not successful — progressing (fail-open)"
            ),
            Ok(Err(e)) => tracing::warn!(
                session_id,
                tool_name,
                error = %e,
                "hook_gate: semantic backstop gateway error — progressing (fail-open)"
            ),
            Err(_) => tracing::warn!(
                session_id,
                tool_name,
                "hook_gate: semantic backstop timed out — progressing (fail-open)"
            ),
        }
    }

    if !should_gate(tool_name, &gated) && hard_block.is_none() {
        return gate_decision("allow", "not gated");
    }
    if let Some(hb) = &hard_block {
        tracing::info!(
            session_id,
            tool_name,
            category = hb.category,
            "hook_gate: hard-block classified — raising gate"
        );
    }

    // Every outcome from here on is recorded in the named run. No human answer
    // fails open, except a hard-block in an unattended run (#312, D28).
    let gate = GateRecord {
        state: &state,
        run_id,
        session_id,
        tool: tool_name,
        hard_block: hard_block.as_ref(),
        unattended,
    };

    // Fail-open: a non-uuid session (non-Claude harness) would 500 the Worker
    // (relay run_id is uuid NOT NULL), so never gate it.
    if uuid::Uuid::parse_str(session_id).is_err() {
        tracing::warn!(session_id, tool_name, "hook_gate: non-uuid session — no gate to raise");
        return gate.unanswered("gate unavailable").await;
    }

    // Fail-open: no enrolled Dōjō ⇒ nowhere to raise the gate ⇒ allow.
    let memberships = match state.pg.list_dojo_memberships().await {
        Ok(ms) => ms.into_iter().filter(|m| m.enabled).collect::<Vec<_>>(),
        Err(e) => {
            tracing::warn!(error = %e, "hook_gate: list_dojo_memberships failed — no gate to raise");
            return gate.unanswered("gate unavailable").await;
        }
    };
    // Personal beta = one dōjō. Multi-dōjō gating (which phone answers, quorum,
    // races) is a tracked follow-up (relay-engine.md feature B); until then we
    // ask the FIRST enabled membership. The gate is fail-OPEN by design, so this
    // never turns into a cross-tenant *block* — but surface the ambiguity rather
    // than silently picking, so a multi-dōjō setup is visible in the logs.
    if memberships.len() > 1 {
        tracing::warn!(
            session_id,
            count = memberships.len(),
            "hook_gate: multiple enabled memberships — asking the first (multi-dōjō gating deferred)"
        );
    }
    let Some(membership) = memberships.into_iter().next() else {
        return gate.unanswered("no dōjō enrolled").await;
    };
    let client = sensei_engine::dojo::client::DojoClient::for_membership(&membership);
    gate.put_to_phone(&client, cwd, GATE_WAIT).await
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
fn workflow_state_md(ws: &serde_json::Value) -> String {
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

    // Phase bridge: mirror the workflow phase onto the workspace's active run so a
    // daemon-owned run streams phases→segments to the relay while the agent works
    // (drive stays OFF — this is status only, and it's how the "watch me build
    // through phases" view is fed). Best-effort: a bridge hiccup must never fail
    // the workflow-state write above.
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
}

/// `/hook/gate` through the real router (#312, D28). A non-uuid session has no
/// gate to raise, so these exercise the no-answer decision without a dōjō.
#[cfg(test)]
mod hook_gate_tests {
    use axum::body::Body;
    use axum::http::Request;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    async fn gate(body: Value) -> Value {
        let ctx = sensei_engine::tasks::test_support::make_ctx().await;
        gate_on(&ctx, body).await
    }

    async fn gate_on(ctx: &sensei_engine::tasks::executor::TaskContext, body: Value) -> Value {
        let app = crate::api::routes::create_router(crate::api::test_support::state_of(ctx));
        let req = Request::builder()
            .method("POST")
            .uri("/hook/gate")
            .header("host", "127.0.0.1:7744")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        serde_json::from_slice::<Value>(&bytes).unwrap()["hookSpecificOutput"].clone()
    }

    fn deploy(unattended: Option<bool>) -> Value {
        let mut body = json!({
            "session_id": "not-a-uuid",
            "tool_name": "Bash",
            "tool_input": { "command": "make deploy" },
        });
        if let Some(u) = unattended {
            body["unattended"] = json!(u);
        }
        body
    }

    #[tokio::test]
    async fn an_unanswered_deploy_in_an_unattended_run_is_denied() {
        let out = gate(deploy(Some(true))).await;
        assert_eq!(out["permissionDecision"], "deny", "{out}");
        assert!(out["permissionDecisionReason"].as_str().unwrap().contains("unattended"), "{out}");
    }

    #[tokio::test]
    async fn an_unanswered_deploy_in_an_interactive_session_is_allowed() {
        assert_eq!(gate(deploy(None)).await["permissionDecision"], "allow");
        assert_eq!(gate(deploy(Some(false))).await["permissionDecision"], "allow");
    }

    #[tokio::test]
    async fn an_ordinary_call_in_an_unattended_run_progresses() {
        let out = gate(json!({
            "session_id": "not-a-uuid",
            "tool_name": "Bash",
            "tool_input": { "command": "cargo test" },
            "unattended": true,
        }))
        .await;
        assert_eq!(out["permissionDecision"], "allow", "{out}");
    }

    // ── #312: the gate's outcome in the run's activity ──────────────────────

    /// A fresh run on the test DB the router reads, and the state to post with.
    async fn run() -> (std::sync::Arc<sensei_engine::tasks::executor::TaskContext>, uuid::Uuid) {
        let ctx = sensei_engine::tasks::test_support::make_ctx().await;
        let new = sensei_model::runs::NewRun {
            workspace_id: None,
            plan_ref: None,
            goal: Some("hook gate record (#312)".into()),
            dojo_session_id: None,
            max_concurrency: None,
            author_name: None,
            author_email: None,
            plan_graph: None,
            assistant: None,
        };
        let id = ctx.pg().create_run(&new).await.expect("a run");
        (ctx, id)
    }

    /// The run's events the gate wrote (`detail.via` = `hook_gate`).
    async fn gate_events(
        ctx: &sensei_engine::tasks::executor::TaskContext,
        run_id: &uuid::Uuid,
    ) -> Vec<sensei_model::runs::RunEvent> {
        let events = ctx.pg().list_run_events(run_id, 100).await.expect("events");
        events.into_iter().filter(|e| e.detail["via"] == "hook_gate").collect()
    }

    fn with_run(mut body: Value, run_id: &str) -> Value {
        body["run_id"] = json!(run_id);
        body
    }

    #[tokio::test]
    async fn an_unattended_deploy_with_a_run_id_is_denied_and_recorded() {
        let (ctx, run_id) = run().await;
        let mut body = with_run(deploy(Some(true)), &run_id.to_string());
        body["tool_input"]["command"] = json!("make deploy TARGET=arg-marker-312");
        let out = gate_on(&ctx, body).await;
        assert_eq!(out["permissionDecision"], "deny", "{out}");

        let events = gate_events(&ctx, &run_id).await;
        assert_eq!(events.len(), 1, "{events:?}");
        let e = &events[0];
        assert_eq!(e.kind, sensei_model::runs::RunEventKind::Flagged);
        assert_eq!(e.detail["outcome"], "denied", "{}", e.detail);
        assert_eq!(e.detail["category"], "deploy", "{}", e.detail);
        assert_eq!(e.detail["tool"], "Bash", "{}", e.detail);
        assert_eq!(e.detail["reason"], out["permissionDecisionReason"], "{}", e.detail);
        assert!(!e.detail.to_string().contains("arg-marker-312"), "no command text: {}", e.detail);
        assert!(e.detail.get("tool_input").is_none(), "{}", e.detail);
    }

    #[tokio::test]
    async fn an_interactive_deploy_with_a_run_id_is_allowed_and_recorded() {
        let (ctx, run_id) = run().await;
        let out = gate_on(&ctx, with_run(deploy(None), &run_id.to_string())).await;
        assert_eq!(out["permissionDecision"], "allow", "{out}");

        let events = gate_events(&ctx, &run_id).await;
        assert_eq!(events.len(), 1, "{events:?}");
        assert_eq!(events[0].kind, sensei_model::runs::RunEventKind::Flagged);
        assert_eq!(events[0].detail["outcome"], "allowed", "{}", events[0].detail);
    }

    #[tokio::test]
    async fn an_ordinary_call_with_a_run_id_is_not_recorded() {
        let (ctx, run_id) = run().await;
        let body = json!({
            "session_id": "not-a-uuid",
            "tool_name": "Bash",
            "tool_input": { "command": "cargo test" },
            "unattended": true,
            "run_id": run_id.to_string(),
        });
        let out = gate_on(&ctx, body).await;
        assert_eq!(out["permissionDecision"], "allow", "{out}");
        assert!(gate_events(&ctx, &run_id).await.is_empty());
    }

    #[tokio::test]
    async fn a_bad_run_id_does_not_change_the_answer() {
        let ctx = sensei_engine::tasks::test_support::make_ctx().await;
        let plain = gate_on(&ctx, deploy(Some(true))).await;
        for bad in ["not-a-uuid", &uuid::Uuid::new_v4().to_string()] {
            let out = gate_on(&ctx, with_run(deploy(Some(true)), bad)).await;
            assert_eq!(out, plain, "run_id {bad}");
        }
    }

    // ── #312: a gate put to a phone, answered through a mock dōjō ───────────

    /// What the mock dōjō saw and how it answers the gate.
    #[derive(Clone, Default)]
    struct Phone {
        /// The gate's reply; `None` leaves it pending (a timeout).
        reply: Option<Value>,
        /// The payloads raised to the inbox.
        raised: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
    }

    /// A mock dōjō: accepts the session publish, acks the raised gate as
    /// `gate-1`, and answers lookups of it with the phone's reply.
    async fn mock_dojo(phone: Phone) -> sensei_store::pg_store::DojoMembership {
        use axum::extract::State;
        use axum::{Json, Router, routing::post};
        use dojo_protocol::relay::{
            RelayInboxAck, RelayInboxItem, RelayInboxKind, RelayInboxPull, RelayInboxStatus,
            RelayMessageDirection,
        };

        async fn session() -> Json<Value> {
            Json(json!({ "id": "session-1" }))
        }
        async fn raise(State(p): State<Phone>, Json(item): Json<Value>) -> Json<RelayInboxAck> {
            p.raised.lock().unwrap().push(item["payload"].clone());
            Json(RelayInboxAck { id: "gate-1".into(), seq: 1 })
        }
        async fn lookup(State(p): State<Phone>) -> Json<RelayInboxPull> {
            let status = if p.reply.is_some() {
                RelayInboxStatus::Answered
            } else {
                RelayInboxStatus::Pending
            };
            Json(RelayInboxPull {
                items: vec![RelayInboxItem {
                    id: Some("gate-1".into()),
                    run_id: "run-1".into(),
                    segment_id: None,
                    kind: RelayInboxKind::Approval,
                    direction: RelayMessageDirection::AgentToHuman,
                    status,
                    payload: json!({}),
                    reply: p.reply.clone(),
                    created_at: None,
                    answered_at: None,
                }],
                cursor: 1,
            })
        }

        let app = Router::new()
            .route("/v1/t/{origin}/{org}/relay/session", post(session))
            .route("/v1/t/{origin}/{org}/relay/inbox", post(raise).get(lookup))
            .with_state(phone);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let id = uuid::Uuid::new_v4();
        sensei_engine::dojo::client::test_bearers::set(id, "device-token-gate");
        sensei_store::pg_store::DojoMembership {
            id,
            registry_url: format!("http://{addr}"),
            tenant_key: "github/acme".into(),
            dojo_url: format!("http://{addr}/github/acme"),
            kind: "client".into(),
            org_slugs: vec![],
            role: "contributor".into(),
            authenticated_via: "github_oauth".into(),
            attribution_default: "anonymous".into(),
            sync_status: "connected".into(),
            last_seq: 0,
            last_heartbeat_at: None,
            enabled: true,
            persona: None,
        }
    }

    /// Put an unattended-or-not `make deploy` gate to the mock phone, recording in
    /// a fresh run. Returns the gate's answer, the run's gate events in order,
    /// and the payloads raised to the phone.
    async fn put_deploy(
        reply: Option<Value>,
        unattended: bool,
    ) -> (Value, Vec<sensei_model::runs::RunEvent>, Vec<Value>) {
        let (ctx, run_id) = run().await;
        let raised = std::sync::Arc::default();
        let phone = Phone { reply, raised: std::sync::Arc::clone(&raised) };
        let client =
            sensei_engine::dojo::client::DojoClient::for_membership(&mock_dojo(phone).await);
        let hard_block = sensei_model::model::dojo::gate::classify_hard_block(
            "Bash",
            &json!({ "command": "make deploy TARGET=arg-marker-312" }),
        );
        assert!(hard_block.is_some(), "make deploy is a hard-block");
        let run = run_id.to_string();
        let session = uuid::Uuid::new_v4().to_string();
        let gate = super::GateRecord {
            state: &crate::api::test_support::state_of(&ctx),
            run_id: Some(&run),
            session_id: &session,
            tool: "Bash",
            hard_block: hard_block.as_ref(),
            unattended,
        };
        let out = gate.put_to_phone(&client, None, std::time::Duration::from_secs(2)).await;
        let mut events = gate_events(&ctx, &run_id).await;
        events.sort_by_key(|e| e.id);
        let raised = raised.lock().unwrap().clone();
        (out.0["hookSpecificOutput"].clone(), events, raised)
    }

    fn kinds(events: &[sensei_model::runs::RunEvent]) -> Vec<sensei_model::runs::RunEventKind> {
        events.iter().map(|e| e.kind).collect()
    }

    #[tokio::test]
    async fn an_approved_gate_allows_and_records_raised_then_passed() {
        use sensei_model::runs::RunEventKind::{GatePassed, GateRaised};
        let (out, events, raised) = put_deploy(Some(json!({ "verdict": "approve" })), true).await;
        assert_eq!(out["permissionDecision"], "allow", "{out}");
        assert_eq!(kinds(&events), [GateRaised, GatePassed], "{events:?}");
        assert_eq!(events[0].detail["outcome"], "raised", "{}", events[0].detail);
        assert_eq!(events[1].detail["outcome"], "approved", "{}", events[1].detail);
        assert_eq!(events[1].detail["category"], "deploy", "{}", events[1].detail);
        assert_eq!(raised.len(), 1, "one gate raised: {raised:?}");
        assert_eq!(raised[0]["category"], "deploy", "{}", raised[0]);
        for e in &events {
            assert!(!e.detail.to_string().contains("arg-marker-312"), "{}", e.detail);
        }
        assert!(!raised[0].to_string().contains("arg-marker-312"), "{}", raised[0]);
    }

    #[tokio::test]
    async fn a_declined_gate_denies_and_records_flagged_declined() {
        use sensei_model::runs::RunEventKind::{Flagged, GateRaised};
        let (out, events, _) = put_deploy(Some(json!({ "verdict": "deny" })), false).await;
        assert_eq!(out["permissionDecision"], "deny", "{out}");
        assert_eq!(kinds(&events), [GateRaised, Flagged], "{events:?}");
        assert_eq!(events[1].detail["outcome"], "declined", "{}", events[1].detail);
        assert!(events[1].detail.get("why").is_none(), "{}", events[1].detail);
    }

    /// Spec: "Unattended deploy with a garbled reply" — `/hook/gate` denies.
    #[tokio::test]
    async fn an_unattended_deploy_with_a_garbled_reply_is_denied() {
        use sensei_model::runs::RunEventKind::{Flagged, GateRaised};
        let (out, events, _) = put_deploy(Some(json!({ "text": "sure" })), true).await;
        assert_eq!(out["permissionDecision"], "deny", "{out}");
        assert_eq!(kinds(&events), [GateRaised, Flagged], "{events:?}");
        assert_eq!(events[1].detail["outcome"], "denied", "{}", events[1].detail);
        assert_eq!(events[1].detail["why"], sensei_model::model::dojo::gate::UNCLEAR_REPLY);
        assert_eq!(events[1].detail["reason"], out["permissionDecisionReason"]);
    }

    /// Spec: "Interactive deploy with a garbled reply" — `/hook/gate` allows.
    #[tokio::test]
    async fn an_interactive_deploy_with_a_garbled_reply_is_allowed() {
        use sensei_model::runs::RunEventKind::{Flagged, GateRaised};
        let (out, events, _) = put_deploy(Some(json!({ "text": "sure" })), false).await;
        assert_eq!(out["permissionDecision"], "allow", "{out}");
        assert_eq!(kinds(&events), [GateRaised, Flagged], "{events:?}");
        assert_eq!(events[1].detail["outcome"], "allowed", "{}", events[1].detail);
        assert_eq!(events[1].detail["why"], sensei_model::model::dojo::gate::UNCLEAR_REPLY);
    }

    #[tokio::test]
    async fn an_unattended_deploy_with_no_reply_in_time_is_denied() {
        use sensei_model::runs::RunEventKind::{Flagged, GateRaised};
        let (out, events, _) = put_deploy(None, true).await;
        assert_eq!(out["permissionDecision"], "deny", "{out}");
        assert_eq!(kinds(&events), [GateRaised, Flagged], "{events:?}");
        assert_eq!(events[1].detail["outcome"], "denied", "{}", events[1].detail);
        assert_eq!(events[1].detail["why"], "gate timed out", "{}", events[1].detail);
    }
}
