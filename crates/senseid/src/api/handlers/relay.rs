//! Relay lanes slice 1, item 2 — the daemon HTTP surface (phase A part 2).
//!
//! Lane routes under `/api/relay/…` (MCP tools call these; the paths extend
//! the part-1 pins) and person routes exactly as `relay-api.ts` calls them
//! (`/relay/now`, `/relay/queue`, `/relay/tasks/{crew}/{task}`,
//! `/relay/messages`, `/relay/answers`, `/relay/backlog`).
//!
//! URL paths are L3's to publish (Q9). The full table:
//!
//! | Caller | Method + path | Op |
//! |---|---|---|
//! | lane | `POST /api/relay/register` | register (mints the token; no auth) |
//! | lane | `POST /api/relay/heartbeat` | renew the lease |
//! | lane | `POST /api/relay/reregister` | resume with the checkpoint |
//! | lane | `POST /api/relay/unregister` | leave |
//! | lane | `POST /api/relay/limit_pause` | report quota exhaustion |
//! | lane | `GET /api/relay/tasks?lane_id=` | the envelope, now |
//! | lane | `GET /api/relay/tasks/wait?lane_id=&timeout_ms=` | the envelope, held open ≤ 50 s |
//! | lane | `POST /api/relay/tasks/plan` | plan an item (coordinator) |
//! | lane | `POST /api/relay/tasks/{id}/assign` | hand to a lane (coordinator) |
//! | lane | `POST /api/relay/tasks/{id}/report` | a work/rework turn |
//! | lane | `POST /api/relay/tasks/{id}/review` | a review turn |
//! | lane | `POST /api/relay/decisions` | ask |
//! | lane | `POST /api/relay/decisions/{id}/answer` | answer (lane asked) |
//! | lane | `POST /api/relay/messages` | message (lane sent) |
//! | lane | `POST /api/relay/tasks/{id}/merge` | merge (coordinator) |
//! | lane | `POST /api/relay/tasks/{id}/cancel` | cancel (coordinator) |
//! | lane | `POST /api/relay/tasks/{id}/handover` | handover (coordinator) |
//! | lane | `POST /api/relay/tasks/{id}/steps` | step update (holder) |
//! | screen | `GET /api/relay/events` | SSE: task + step + relay-op events |
//! | lane | `POST /api/relay/crews/{id}/close` | close the crew (coordinator) |
//! | person | `GET /relay/now`, `GET /relay/queue`, `GET /relay/tasks/{crew}/{task}` | reads |
//! | person | `POST /relay/messages`, `POST /relay/answers`, `POST /relay/backlog` | writes |
//! | person | `POST /relay/triage` | add a manual triage item (derived: nothing
//! | | else creates one in slice 1 — the tracker pull is slice 2) |
//!
//! Lane calls authenticate over the `Authorization: Bearer <lane_token>`
//! header and name their `lane_id` in the query (GET) or body (POST); the
//! token never appears anywhere else. Person calls ride the daemon's
//! localhost trust; the daemon user comes from `relay_current_user` (the
//! stable machine-local id — local identity, Q19 superseded).
//!
//! Phase A: types and reds only — the handlers and the `routes.rs`
//! registration land in phase B, so every red below fails on the missing
//! route (404 with an empty body) or the missing store op, never on setup.
//! Failure tests assert the `relay_*` error code in the body, so none can
//! pass vacuously on the router's bare 404.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::sse::{Event, Sse},
};
use sensei_relay_store::RelayStoreExt;
use serde::Deserialize;
use uuid::Uuid;

use crate::api::state::AppState;
use sensei_engine::relay_events::{
    decision_asked, item_added, item_leaving, message_sent, with_lane_row, with_run_row,
    with_task_row,
};
use sensei_model::model::events::{LaneChange, LaneReason, RunChange, StateEvent};
use sensei_relay::envelope::{LaneEnvelope, empty_envelope};
use sensei_relay::{
    DepsStatus, RelayError, RelayFindingSeverity, RelayItemKind, RelayLeaseState, RelayLimitScope,
    RelayRole, RelayStepState, RelaySurface, RelayTaskPhase, RelayTicketProvider, ReviewVerdict,
    clamp_wait_timeout,
};
use sensei_relay_store::{
    RelayAnswerInput, RelayAnswerOutput, RelayAskInput, RelayAskedOf, RelayAssignInput,
    RelayCaller, RelayCheckpointInput, RelayClaim, RelayClaimedReview, RelayClaimedTask,
    RelayCreateRunInput, RelayDecisionOption, RelayFileInput, RelayFindingInput, RelayGateInput,
    RelayHandoverInput, RelayHeartbeatOutput, RelayLaneSession, RelayLimitPauseInput,
    RelayMergeInput, RelayMessageInput, RelayMessageTo, RelayNudge, RelayPlanInput,
    RelayReadFilter, RelayRegisterInput, RelayReleaseInput, RelayReportInput, RelayResourceRequest,
    RelayReviewInput, RelayStartedRun, RelayStepInput, RelayStepOutput, RelayTicketInput,
    RelayTriageInput,
};

type RelayResult = Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)>;

fn err(e: RelayError) -> (StatusCode, Json<serde_json::Value>) {
    let status = StatusCode::from_u16(e.status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    // Internal detail stays in the log; the wire carries the code only.
    let message = match &e {
        RelayError::Internal(detail) => {
            tracing::warn!(detail = %detail, "relay handler: internal error");
            "internal error".to_string()
        }
        RelayError::Unauthorized(m)
        | RelayError::Forbidden(m)
        | RelayError::NotFound(m)
        | RelayError::Gone(m)
        | RelayError::Conflict(m)
        | RelayError::Validation(m)
        | RelayError::NotImplemented(m)
        | RelayError::DepsUnmet(m)
        | RelayError::PlanInvalid(m)
        | RelayError::ServiceUnavailable(m) => m.clone(),
        RelayError::SignInRequired => "this machine never signed into a dōjō".to_string(),
        RelayError::NoActiveCrew => {
            "no active crew to join: a coordinator mints one, or name crew_id".to_string()
        }
        RelayError::CrewAmbiguous => "more than one active crew: name crew_id".to_string(),
    };
    (status, Json(serde_json::json!({ "error": e.code(), "message": message })))
}

fn ok(value: serde_json::Value) -> RelayResult {
    Ok(Json(value))
}

/// A `relay_*` word off the wire, or 422 when it names nothing.
fn parse_word<T>(text: &str, what: &str) -> Result<T, RelayError>
where
    T: serde::de::DeserializeOwned,
{
    serde_json::from_str::<T>(&format!("\"{text}\""))
        .map_err(|_| RelayError::Validation(format!("unknown {what}: {text}")))
}

fn parse_uuid(text: &str, what: &str) -> Result<Uuid, RelayError> {
    Uuid::parse_str(text).map_err(|_| RelayError::Validation(format!("bad {what}: {text}")))
}

/// A lane call: `lane_id` (query or body) plus the `Authorization: Bearer`
/// token. Unknown tokens and missing headers are 401; a bad lane id is 422.
async fn auth_lane(
    state: &AppState,
    lane_id: &str,
    headers: &HeaderMap,
) -> Result<RelayLaneSession, RelayError> {
    let lane_id = parse_uuid(lane_id, "lane_id")?;
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(|| RelayError::Unauthorized("missing bearer token".into()))?;
    state.pg.relay().relay_auth_lane(lane_id, token).await
}

/// The person behind a person route: the stable machine-local daemon
/// user, always (local identity, Q19 superseded — no sign-in gate).
async fn person_user(state: &AppState) -> Result<Uuid, RelayError> {
    state.pg.relay().relay_current_user().await
}

fn emit(state: &AppState, op: &str) {
    let _ = state.event_tx.send(StateEvent::relay(op));
}

/// A task changed: the screen re-reads that task's view (F8).
/// The event carries the task's header (#418).
async fn emit_task(state: &AppState, op: &str, task_id: &Uuid) {
    let event = with_task_row(&state.pg, StateEvent::relay_task(op, task_id), task_id).await;
    let _ = state.event_tx.send(event);
}

/// A step as the wire carries it (the step route's answer and the step event).
fn step_json(out: &RelayStepOutput) -> serde_json::Value {
    serde_json::json!({
        "key": out.key,
        "title": out.title,
        "state": serde_json::to_value(out.state).unwrap_or(serde_json::Value::Null),
        "reason": out.reason,
        "updated_at": out.updated_at,
    })
}

/// A step was created or restated: the screen applies it without re-reading (F8).
fn emit_step(state: &AppState, task_id: &Uuid, out: &RelayStepOutput) {
    let _ = state.event_tx.send(StateEvent::relay_step(task_id, &step_json(out), out.created));
}

/// A lane's crew membership changed: the Lanes section follows.
/// A run reached a lifecycle point: the event carries its band row (#418).
async fn emit_run(state: &AppState, change: RunChange, run_id: &Uuid, crew_id: &Uuid) {
    let event =
        with_run_row(&state.pg, StateEvent::relay_run(change, run_id, crew_id), run_id).await;
    let _ = state.event_tx.send(event);
}

/// The event carries the lane's Now row (#418); a removal carries its id.
async fn emit_lane(state: &AppState, change: LaneChange, lane_id: &Uuid, crew_id: &Uuid) {
    let removed = matches!(change, LaneChange::Unregistered);
    let event = StateEvent::relay_lane(change, lane_id, crew_id);
    let event = if removed { event } else { with_lane_row(&state.pg, event, lane_id).await };
    let _ = state.event_tx.send(event);
}

// ─── Wire bodies ───

#[derive(Debug, Deserialize)]
pub(crate) struct RegisterBody {
    /// Absent means contributor (#402).
    role: Option<String>,
    /// The name the assistant proposes for itself: the lane's title.
    suggested_name: Option<String>,
    /// The editor the session runs in (#396), as the session says.
    host: Option<String>,
    /// The editor the MCP binary detected (#455); preferred over `host`.
    host_detected: Option<String>,
    family: String,
    version: Option<String>,
    model: Option<String>,
    #[serde(default)]
    capabilities: Vec<String>,
    repo: Option<String>,
    worktree: Option<String>,
    crew_id: Option<String>,
    goal: Option<String>,
    repo_key: Option<String>,
    workspace_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct LaneBody {
    lane_id: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct LimitPauseBody {
    lane_id: String,
    scope: String,
    resumes_at: Option<String>,
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ResourceBody {
    lane_id: String,
    resource: String,
}

/// #444 §10.3: one `make` target offloaded into a volunteered worktree.
#[derive(Debug, Deserialize)]
pub(crate) struct ExecuteResourceBody {
    lane_id: String,
    manifest: String,
    target: String,
    worktree: String,
}

/// F11/#404: a misspelt or stray query key is refused (400), never ignored.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TasksQuery {
    lane_id: String,
}

/// F11/#404: strict keys; the hold is `timeout_ms`, or `timeout_seconds`
/// when `timeout_ms` is absent — the same clamp either way.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WaitQuery {
    lane_id: String,
    timeout_ms: Option<u64>,
    timeout_seconds: Option<u64>,
}

impl WaitQuery {
    fn hold_ms(&self) -> Option<u64> {
        self.timeout_ms.or(self.timeout_seconds.map(|s| s.saturating_mul(1000)))
    }
}

/// `POST /api/relay/tasks/{id}/checkpoint` (F07): an in-turn save by the
/// holder.
#[derive(Debug, Deserialize)]
pub(crate) struct CheckpointBody {
    lane_id: String,
    current_step: Option<String>,
    notes: Option<String>,
    #[serde(default)]
    steps: Vec<CheckpointStepBody>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct CheckpointStepBody {
    key: String,
    title: String,
    state: String,
    #[serde(default)]
    reason: Option<String>,
}

/// `POST /api/relay/tasks/{id}/release`: a claim given back.
#[derive(Debug, Deserialize)]
pub(crate) struct ReleaseBody {
    lane_id: String,
    reason: Option<String>,
}

/// `POST /relay/runs` (person): a sprint run over backlog items.
#[derive(Debug, Deserialize)]
pub(crate) struct CreateRunBody {
    crew_id: Option<String>,
    title: String,
    goal: String,
    #[serde(default)]
    item_ids: Vec<String>,
    repo_key: Option<String>,
    workspace_id: Option<String>,
    config: Option<RunConfigBody>,
    /// Start it in the same step (#419); else the run is a draft.
    #[serde(default)]
    start: bool,
}

/// `POST /relay/runs/{id}/start` (#419): the crew, when the person names one.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StartRunBody {
    crew_id: Option<String>,
}

/// The gate's knobs (F11: an unknown knob is a caller bug, not a silent
/// default).
#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RunConfigBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    base_checkout: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base_branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    verify_cmd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_merge: Option<bool>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PlanBody {
    lane_id: String,
    item_id: Option<String>,
    title: Option<String>,
    phase: String,
    repo_key: Option<String>,
    workspace_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct BriefBody {
    summary: String,
    #[serde(default)]
    docs: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct TicketBody {
    provider: String,
    key: String,
    url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct AssignBody {
    lane_id: String,
    to_lane: String,
    title: String,
    phase: String,
    ticket: Option<TicketBody>,
    #[serde(default)]
    tags: Vec<String>,
    brief: BriefBody,
    #[serde(default)]
    acceptance: Vec<String>,
    #[serde(default)]
    owned_paths: Vec<String>,
    #[serde(default)]
    deps: Vec<String>,
    #[serde(default)]
    resources: Vec<String>,
    lane_title: Option<String>,
}

/// `POST /api/relay/tasks/{id}/claim_review` (queue cutover).
#[derive(Debug, Deserialize)]
pub(crate) struct ClaimReviewBody {
    lane_id: String,
}

// ─── Queue cutover (2.9): the claim loop ───

/// What a lane may do on a claim-early task until its deps are done.
const EARLY_CLAIM_GUIDANCE: &str = "An upstream task is not done yet. You may scaffold \
interfaces and write tests against them, but your full report is refused \
(relay_upstream_deps_unmet) until every dependency is done.";

/// The §6.3 `task` shape for a claimed task.
fn claimed_task_json(task: &RelayClaimedTask) -> serde_json::Value {
    let mut out = serde_json::json!({
        "id": task.task_id.to_string(),
        "run_id": task.run_id.map(|id| id.to_string()),
        "title": task.title,
        "phase": serde_json::to_value(task.phase).unwrap_or(serde_json::Value::Null),
        "round": task.round,
        "repo_key": task.repo_key,
        "deps_status": serde_json::to_value(task.deps_status).unwrap_or(serde_json::Value::Null),
        "unmet_deps": task.unmet_deps.iter().map(|id| id.to_string()).collect::<Vec<_>>(),
        "owned_paths": task.owned_paths,
        "acceptance": task.acceptance,
        "checkpoint": task.checkpoint,
    });
    if task.deps_status == DepsStatus::EarlyClaimGated {
        out["guidance"] = serde_json::Value::String(EARLY_CLAIM_GUIDANCE.into());
    }
    out
}

/// The §6.3 `task` shape for a claimed review (the `claim_review` route's
/// own answer is the same shape, flat).
fn claimed_review_json(review: &RelayClaimedReview) -> serde_json::Value {
    serde_json::json!({
        "id": review.task_id.to_string(),
        "title": review.title,
        "author_lane_code": review.author_lane_code,
        "phase": serde_json::to_value(review.phase).unwrap_or(serde_json::Value::Null),
        "round": review.round,
        "summary": review.summary,
        "report_md": review.report_md,
        "branch": review.branch,
        "files": review.files,
    })
}

pub(crate) async fn claim_next(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LaneBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    sensei_engine::tasks::relay_health::gate_claims().map_err(err)?;
    let lane_id = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let claim = state
        .pg
        .relay()
        .relay_claim_next(session.user_id, lane_id, chrono::Utc::now())
        .await
        .map_err(err)?;
    let (claim_type, task) = match &claim {
        RelayClaim::Review(review) => {
            emit_task(&state, "claim_review", &review.task_id).await;
            ("review", claimed_review_json(review))
        }
        RelayClaim::Task(task) => {
            emit_task(&state, "claim", &task.task_id).await;
            ("task", claimed_task_json(task))
        }
        RelayClaim::None => ("none", serde_json::Value::Null),
    };
    ok(serde_json::json!({ "claim_type": claim_type, "task": task }))
}

pub(crate) async fn claim_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Json(body): Json<LaneBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    sensei_engine::tasks::relay_health::gate_claims().map_err(err)?;
    let lane_id = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let task_id = parse_uuid(&task_id, "task_id").map_err(err)?;
    let task = state
        .pg
        .relay()
        .relay_claim_task(session.user_id, lane_id, task_id, chrono::Utc::now())
        .await
        .map_err(err)?;
    emit_task(&state, "claim", &task_id).await;
    ok(serde_json::json!({ "claim_type": "task", "task": claimed_task_json(&task) }))
}

pub(crate) async fn checkpoint(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Json(body): Json<CheckpointBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let lane_id = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let task_id = parse_uuid(&task_id, "task_id").map_err(err)?;
    let steps = body
        .steps
        .into_iter()
        .map(|s| -> Result<RelayStepInput, RelayError> {
            Ok(RelayStepInput {
                key: s.key,
                title: s.title,
                state: parse_word::<RelayStepState>(&s.state, "steps[].state")?,
                reason: s.reason,
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_checkpoint_task(
            session.user_id,
            lane_id,
            task_id,
            RelayCheckpointInput { current_step: body.current_step, notes: body.notes, steps },
        )
        .await
        .map_err(err)?;
    for step in &out.steps {
        emit_step(&state, &task_id, step);
    }
    emit_task(&state, "checkpoint", &task_id).await;
    ok(serde_json::json!({
        "task_id": task_id.to_string(),
        "checkpointed_at": iso(out.checkpointed_at),
    }))
}

pub(crate) async fn release(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Json(body): Json<ReleaseBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let lane_id = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let task_id = parse_uuid(&task_id, "task_id").map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_release_task(RelayReleaseInput {
            user_id: session.user_id,
            lane_id,
            task_id,
            reason: body.reason,
            now: chrono::Utc::now(),
        })
        .await
        .map_err(err)?;
    emit_task(&state, "release", &task_id).await;
    ok(serde_json::json!({
        "task_id": out.task_id.to_string(),
        "kind": serde_json::to_value(out.kind).unwrap_or(serde_json::Value::Null),
        "state": serde_json::to_value(out.state).unwrap_or(serde_json::Value::Null),
    }))
}

pub(crate) async fn limit_resume(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LaneBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let lane_id = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let resumed = state.pg.relay().relay_limit_resume(lane_id).await.map_err(err)?;
    // Only a pause that ended is announced; a no-op stays quiet.
    if resumed {
        emit_lane(
            &state,
            LaneChange::Resumed(LaneReason::LimitPauseEnded),
            &lane_id,
            &session.crew_id,
        )
        .await;
    }
    ok(serde_json::json!({ "resumed": resumed }))
}

/// `GET /api/relay/queue?lane_id=`: the crew's claimable work, read-only.
pub(crate) async fn lane_queue(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TasksQuery>,
) -> RelayResult {
    let session = auth_lane(&state, &query.lane_id, &headers).await.map_err(err)?;
    let queue =
        state.pg.relay().relay_lane_queue(session.user_id, session.crew_id).await.map_err(err)?;
    let entries: Vec<serde_json::Value> = queue
        .iter()
        .map(|q| {
            serde_json::json!({
                "task_id": q.task_id.to_string(),
                "run_id": q.run_id.map(|id| id.to_string()),
                "title": q.title,
                "phase": serde_json::to_value(q.phase).unwrap_or(serde_json::Value::Null),
                "state": serde_json::to_value(q.state).unwrap_or(serde_json::Value::Null),
                "round": q.round,
                "repo_key": q.repo_key,
                "owned_paths": q.owned_paths,
                "acceptance": q.acceptance,
                "author_lane_id": q.author_lane_id.map(|id| id.to_string()),
                "review_claimed_by": q.review_claimed_by.map(|id| id.to_string()),
                "claim_eligibility": q.claim_eligibility,
                "unmet_deps": q.unmet_deps.iter().map(|id| id.to_string()).collect::<Vec<_>>(),
                "state_changed_at": iso(q.state_changed_at),
            })
        })
        .collect();
    ok(serde_json::json!({ "queue": entries }))
}

/// `POST /relay/runs` (person): 201 with the run, Task 0, and the crew.
pub(crate) async fn create_run(
    State(state): State<AppState>,
    Json(body): Json<CreateRunBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    let user_id = person_user(&state).await.map_err(err)?;
    let item_ids = body
        .item_ids
        .iter()
        .map(|id| parse_uuid(id, "item_ids[]"))
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    // Read before the write: each remove names the id the screen holds.
    let mut leaving = Vec::with_capacity(item_ids.len());
    for item_id in &item_ids {
        leaving.extend(item_leaving(&state.pg, item_id, "planned").await);
    }
    let config = match body.config {
        Some(config) => serde_json::to_value(config)
            .map_err(|e| err(RelayError::Internal(format!("run config: {e}"))))?,
        None => serde_json::json!({}),
    };
    let out = state
        .pg
        .relay()
        .relay_create_run(
            user_id,
            RelayCreateRunInput {
                start: body.start,
                crew_id: body
                    .crew_id
                    .as_deref()
                    .map(|c| parse_uuid(c, "crew_id"))
                    .transpose()
                    .map_err(err)?,
                title: body.title,
                goal: body.goal,
                item_ids,
                repo_key: body.repo_key,
                workspace_id: body
                    .workspace_id
                    .as_deref()
                    .map(|w| parse_uuid(w, "workspace_id"))
                    .transpose()
                    .map_err(err)?,
                config,
            },
            chrono::Utc::now(),
        )
        .await
        .map_err(err)?;
    let Some(started) = out.started else {
        // A draft: no crew, so every stream hears of it (#419).
        let _ =
            state.event_tx.send(StateEvent::relay_run_crewless(RunChange::Drafted, &out.run_id));
        for event in leaving {
            let _ = state.event_tx.send(event);
        }
        return Ok((
            StatusCode::CREATED,
            Json(serde_json::json!({
                "run_id": out.run_id.to_string(),
                "planning_task_id": null,
                "crew_id": null,
                "status": "draft",
            })),
        ));
    };
    emit_run(&state, RunChange::Created, &out.run_id, &started.crew_id).await;
    // The picked items leave the queue (#418).
    for event in leaving {
        let _ = state.event_tx.send(event);
    }
    emit_task(&state, "plan", &started.planning_task_id).await;
    Ok((StatusCode::CREATED, Json(started_json(&started))))
}

fn started_json(started: &RelayStartedRun) -> serde_json::Value {
    serde_json::json!({
        "run_id": started.run_id.to_string(),
        "planning_task_id": started.planning_task_id.to_string(),
        "crew_id": started.crew_id.to_string(),
        "status": "planning",
    })
}

/// `GET /relay/runs` (#419): the open runs and the ended ones (past runs).
pub(crate) async fn runs(State(state): State<AppState>) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    ok(state.pg.relay().relay_runs(user_id).await.map_err(err)?)
}

/// `GET /relay/runs/{id}` (#419): one run, its tasks by state, its members.
pub(crate) async fn run_detail(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let run_id = parse_uuid(&run_id, "run_id").map_err(err)?;
    ok(state.pg.relay().relay_run_detail(user_id, run_id).await.map_err(err)?)
}

/// `POST /relay/runs/{id}/start` (#419): the draft binds the crew (≥ 1 live
/// lane) and Task 0 joins the pool.
pub(crate) async fn start_run(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    body: Option<Json<StartRunBody>>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let run_id = parse_uuid(&run_id, "run_id").map_err(err)?;
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let crew_id =
        body.crew_id.as_deref().map(|c| parse_uuid(c, "crew_id")).transpose().map_err(err)?;
    let started = state
        .pg
        .relay()
        .relay_start_run(user_id, run_id, crew_id, chrono::Utc::now())
        .await
        .map_err(err)?;
    emit_run(&state, RunChange::Started, &run_id, &started.crew_id).await;
    emit_task(&state, "plan", &started.planning_task_id).await;
    ok(started_json(&started))
}

/// `POST /relay/runs/{id}/cancel` (#419): the person stops the run; its open
/// tasks are cancelled and its planned items go back to the backlog.
pub(crate) async fn cancel_run(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let run_id = parse_uuid(&run_id, "run_id").map_err(err)?;
    let out = state.pg.relay().relay_cancel_run(user_id, run_id).await.map_err(err)?;
    let event = match &out.crew_id {
        Some(crew_id) => StateEvent::relay_run(RunChange::Cancelled, &run_id, crew_id),
        None => StateEvent::relay_run_crewless(RunChange::Cancelled, &run_id),
    };
    let _ = state.event_tx.send(event);
    for task_id in &out.cancelled_tasks {
        emit_task(&state, "cancel", task_id).await;
    }
    for item_id in &out.returned_items {
        if let Some(event) = item_added(&state.pg, item_id, "backlogged").await {
            let _ = state.event_tx.send(event);
        }
    }
    ok(serde_json::json!({ "run_id": run_id.to_string(), "status": "cancelled" }))
}

#[derive(Debug, Deserialize)]
pub(crate) struct SummaryBody {
    changed: String,
    look_at: Option<String>,
    flags: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct FileBody {
    path: String,
    added: i64,
    removed: i64,
}

#[derive(Debug, Deserialize)]
pub(crate) struct GateBody {
    cmd: String,
    exit: i32,
    counts: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ReportBody {
    lane_id: String,
    phase: String,
    round: i32,
    /// F1: partial progress — records the action, moves nothing. Omitted
    /// (or explicit null) means a full report.
    partial: Option<bool>,
    summary: SummaryBody,
    report_md: Option<String>,
    base: Option<String>,
    branch: Option<String>,
    #[serde(default)]
    commits: Vec<String>,
    #[serde(default)]
    files: Vec<FileBody>,
    #[serde(default)]
    gates: Vec<GateBody>,
    #[serde(default)]
    telemetry: serde_json::Value,
}

#[derive(Debug, Deserialize)]
pub(crate) struct FindingBody {
    severity: String,
    class: String,
    text: String,
    file: Option<String>,
    line: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ReviewBody {
    lane_id: String,
    verdict: String,
    summary: String,
    #[serde(default)]
    findings: Vec<FindingBody>,
    probes: Option<i64>,
    #[serde(default)]
    telemetry: serde_json::Value,
}

#[derive(Debug, Deserialize)]
pub(crate) struct OptionBody {
    id: String,
    label: String,
    detail: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct AskBody {
    lane_id: String,
    task_id: Option<String>,
    question: String,
    context: Option<String>,
    #[serde(default)]
    options: Vec<OptionBody>,
    recommended: Option<String>,
    /// A form in place of options (#389): `{schema, layout?}`.
    response: Option<serde_json::Value>,
    #[serde(default)]
    blocks: Vec<String>,
    asked_of: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct LaneAnswerBody {
    lane_id: String,
    /// The pick, for an options decision.
    option: Option<String>,
    /// The values, for a form decision (#389).
    values: Option<serde_json::Value>,
    note: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PersonAnswerBody {
    decision_id: String,
    /// The pick, for an options decision.
    option: Option<String>,
    /// The values, for a form decision (#389).
    values: Option<serde_json::Value>,
    note: Option<String>,
    surface: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ToBody {
    kind: String,
    lane_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct PersonMessageBody {
    crew_id: Option<String>,
    to: ToBody,
    task_id: Option<String>,
    text: String,
    surface: String,
    /// A nudge (#419; lanes.md §15): `nudge: true` with its `reason`, and
    /// optionally the wait so far.
    #[serde(default)]
    nudge: bool,
    reason: Option<String>,
    waiting_min: Option<i64>,
}

/// The body's nudge. A reason or a wait without `nudge: true` is refused,
/// not dropped; the reason's vocabulary is the props check's.
fn person_nudge_of(body: &PersonMessageBody) -> Result<Option<RelayNudge>, RelayError> {
    let waiting_min = body
        .waiting_min
        .map(|m| {
            u64::try_from(m).map_err(|_| {
                RelayError::Validation("waiting_min must be a whole number ≥ 0".into())
            })
        })
        .transpose()?;
    if !body.nudge {
        if body.reason.is_some() || waiting_min.is_some() {
            return Err(RelayError::Validation("reason and waiting_min need nudge: true".into()));
        }
        return Ok(None);
    }
    let reason = body
        .reason
        .clone()
        .ok_or_else(|| RelayError::Validation("a nudge needs a reason".into()))?;
    Ok(Some(RelayNudge { reason, waiting_min }))
}

#[derive(Debug, Deserialize)]
pub(crate) struct LaneMessageBody {
    lane_id: String,
    to: ToBody,
    task_id: Option<String>,
    text: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct MergeBody {
    lane_id: String,
    #[serde(default)]
    commits: Vec<String>,
    into: String,
    #[serde(default)]
    gates: Vec<GateBody>,
    note: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct HandoverBody {
    lane_id: String,
    to_lane: String,
    #[serde(default)]
    note: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct StepBody {
    lane_id: String,
    key: String,
    title: String,
    state: String,
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ReadQuery {
    workspace_id: Option<String>,
    repo_key: Option<String>,
}

/// `GET /relay/catalogue` (#513): the context launch templates resolve
/// against. Both optional; both absent leaves every `launch` null.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CatalogueQuery {
    workspace_id: Option<String>,
    crew_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct TriageBody {
    title: String,
    kind: String,
    repo_key: Option<String>,
    workspace_id: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct BacklogBody {
    item_id: Option<String>,
    ticket_provider: Option<String>,
    ticket_key: Option<String>,
}

fn read_filter(query: &ReadQuery) -> Result<RelayReadFilter, RelayError> {
    Ok(RelayReadFilter {
        workspace_id: query
            .workspace_id
            .as_deref()
            .map(|w| parse_uuid(w, "workspace_id"))
            .transpose()?,
        repo_key: query.repo_key.clone(),
    })
}

fn message_to(to: &ToBody) -> Result<RelayMessageTo, RelayError> {
    match to.kind.as_str() {
        "coordinator" => Ok(RelayMessageTo::Coordinator),
        "everyone" => Ok(RelayMessageTo::Everyone),
        "person" => Ok(RelayMessageTo::Person),
        "lane" => {
            let lane_id = to.lane_id.as_deref().ok_or_else(|| {
                RelayError::Validation("to.lane_id is required for kind lane".into())
            })?;
            Ok(RelayMessageTo::Lane { lane_id: parse_uuid(lane_id, "to.lane_id")? })
        }
        other => Err(RelayError::Validation(format!("unknown to.kind {other}"))),
    }
}

fn iso(dt: chrono::DateTime<chrono::Utc>) -> String {
    dt.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
}

// ─── Lane routes ───

pub(crate) async fn register(
    State(state): State<AppState>,
    Json(body): Json<RegisterBody>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_register(
            user_id,
            RelayRegisterInput {
                role: match body.role.as_deref() {
                    Some(role) => parse_word::<RelayRole>(role, "role").map_err(err)?,
                    None => RelayRole::Contributor,
                },
                family: body.family,
                version: body.version,
                model: body.model,
                capabilities: body.capabilities,
                repo: body.repo,
                worktree: body.worktree,
                crew_id: body
                    .crew_id
                    .as_deref()
                    .map(|c| parse_uuid(c, "crew_id"))
                    .transpose()
                    .map_err(err)?,
                goal: body.goal,
                repo_key: body.repo_key,
                workspace_id: body
                    .workspace_id
                    .as_deref()
                    .map(|w| parse_uuid(w, "workspace_id"))
                    .transpose()
                    .map_err(err)?,
                suggested_name: body.suggested_name,
                host: body.host,
                host_detected: body.host_detected,
            },
            chrono::Utc::now(),
        )
        .await
        .map_err(err)?;
    emit_lane(&state, LaneChange::Registered, &out.lane_id, &out.crew_id).await;
    ok(serde_json::json!({
        "lane_token": out.lane_token,
        "lane_id": out.lane_id.to_string(),
        "lane_title": out.lane_title,
        "suggested_name": out.suggested_name,
        "crew_id": out.crew_id.to_string(),
        "guidance": {
            "version": out.guidance.version,
            "generic": out.guidance.generic,
            "family_notes": out.guidance.family_notes,
        },
    }))
}

pub(crate) async fn request_resource(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ResourceBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_request_resource(
            session.user_id,
            caller,
            RelayResourceRequest { resource: body.resource.clone(), floors: None },
            chrono::Utc::now(),
        )
        .await
        .map_err(err)?;
    emit(&state, "resources.request");
    ok(serde_json::json!({
        "lease_id": out.lease_id.to_string(),
        "state": serde_json::to_value(out.state).unwrap_or(serde_json::Value::Null),
        "resource": out.resource,
        "disk_free_gb": out.disk_free_gb,
        "swap_free_gb": out.swap_free_gb,
        "disk_floor_gb": out.disk_floor_gb,
        "swap_floor_gb": out.swap_floor_gb,
        "granted_at": out.granted_at.map(iso),
        "expires_at": out.expires_at.map(iso),
        "position": out.position,
    }))
}

pub(crate) async fn release_resource(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ResourceBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_release_resource(session.user_id, caller, &body.resource, chrono::Utc::now())
        .await
        .map_err(err)?;
    emit(&state, "resources.release");
    ok(serde_json::json!({
        "lease_id": out.lease_id.to_string(),
        "resource": out.resource,
        "state": "released",
        "granted_next": out.granted_next.map(|id| id.to_string()),
    }))
}

/// #444 §10.3: the holder of the `shared-build` lease offloads one `make`
/// target into a worktree; the answer records exit, output, duration and
/// peak RSS. No claim, no build (409 now); a queued waiter polls behind
/// the holder's release (bounded 5 min). The record lands in the grant's
/// `props` and the slot frees on completion. No shell anywhere — `make`
/// is exec'd with argv, the manifest stays inside the worktree, and the
/// pipes drain while the child runs so a chatty build never wedges on a
/// full buffer.
pub(crate) async fn execute_resource(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<ExecuteResourceBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    // Bad input fails before any waiting: a hopeless build never queues.
    let worktree = std::path::Path::new(&body.worktree);
    if !worktree.is_dir() {
        return Err(err(RelayError::Validation("worktree is not a directory".into())));
    }
    let manifest = std::path::Path::new(&body.manifest);
    if manifest.is_absolute()
        || manifest.components().any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(err(RelayError::Validation("manifest stays inside the worktree".into())));
    }
    let target = body.target.trim();
    if target.is_empty() || target.chars().any(char::is_whitespace) {
        return Err(err(RelayError::Validation("target is one word".into())));
    }
    // No claim, no build (409 now). A queued waiter polls behind the
    // holder's release; the wait is bounded so a dead holder surfaces
    // instead of hanging the lane past the lease TTL.
    match state.pg.relay().relay_resource_claim("shared-build", caller).await.map_err(err)? {
        None => return Err(err(RelayError::Conflict("shared-build lease not held".into()))),
        Some(RelayLeaseState::Queued) => {
            let waiting_since = std::time::Instant::now();
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                match state
                    .pg
                    .relay()
                    .relay_resource_claim("shared-build", caller)
                    .await
                    .map_err(err)?
                {
                    Some(RelayLeaseState::Granted) => break,
                    Some(RelayLeaseState::Queued) => {}
                    _ => {
                        return Err(err(RelayError::Conflict(
                            "shared-build claim lapsed while waiting".into(),
                        )));
                    }
                }
                if waiting_since.elapsed() > std::time::Duration::from_secs(300) {
                    return Err(err(RelayError::Conflict(
                        "shared-build grant never arrived".into(),
                    )));
                }
            }
        }
        Some(RelayLeaseState::Granted) => {}
        Some(_) => {
            return Err(err(RelayError::Conflict("shared-build lease not held".into())));
        }
    }
    // One compile at a time across lanes AND the broker's own verify
    // builds: the lease serializes lanes, this guard the daemon.
    let _serial = sensei_relay::gate::SharedBuildSerial::acquire().await;
    let started = std::time::Instant::now();
    let mut child = tokio::process::Command::new("make")
        .arg("-C")
        .arg(worktree)
        .arg("-f")
        .arg(manifest)
        .arg(target)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| err(RelayError::ServiceUnavailable(format!("make did not start: {e}"))))?;
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let drain_out = tokio::spawn(async move {
        let mut buf = Vec::new();
        if let Some(r) = stdout.as_mut() {
            use tokio::io::AsyncReadExt as _;
            let _ = r.read_to_end(&mut buf).await;
        }
        buf
    });
    let drain_err = tokio::spawn(async move {
        let mut buf = Vec::new();
        if let Some(r) = stderr.as_mut() {
            use tokio::io::AsyncReadExt as _;
            let _ = r.read_to_end(&mut buf).await;
        }
        buf
    });
    let pid = child.id().map(sysinfo::Pid::from_u32);
    let mut sys = sysinfo::System::new();
    let mut peak_bytes = 0u64;
    let status = loop {
        match tokio::time::timeout(std::time::Duration::from_millis(50), child.wait()).await {
            Ok(Ok(status)) => break status,
            Ok(Err(e)) => {
                return Err(err(RelayError::Internal(format!("build wait failed: {e}"))));
            }
            Err(_) => {
                if started.elapsed() > std::time::Duration::from_secs(600) {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    return Err(err(RelayError::ServiceUnavailable("build timed out".into())));
                }
                if let Some(pid) = pid {
                    sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
                    if let Some(proc) = sys.process(pid) {
                        peak_bytes = peak_bytes.max(proc.memory());
                    }
                }
            }
        }
    };
    let mut combined = drain_out
        .await
        .map_err(|e| err(RelayError::Internal(format!("build stdout drain died: {e}"))))?;
    let err_buf = drain_err
        .await
        .map_err(|e| err(RelayError::Internal(format!("build stderr drain died: {e}"))))?;
    if !err_buf.is_empty() {
        combined.extend_from_slice(b"\n--- stderr ---\n");
        combined.extend_from_slice(&err_buf);
    }
    const OUTPUT_CAP: usize = 64 * 1024;
    let truncated = combined.len() > OUTPUT_CAP;
    combined.truncate(OUTPUT_CAP);
    let build = serde_json::json!({
        "exit": status.code(),
        "output": String::from_utf8_lossy(&combined),
        "truncated": truncated,
        "duration_ms": u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        "peak_rss_mb": peak_bytes / 1024 / 1024,
    });
    // The record lands before the slot frees: a lost record is a 500 the
    // caller retries, while the release still runs so the next waiter
    // never wedges behind a recorded build.
    let recorded =
        state.pg.relay().relay_record_build("shared-build", caller, &build).await.map_err(err);
    if let Err(e) = state
        .pg
        .relay()
        .relay_release_resource(session.user_id, caller, "shared-build", chrono::Utc::now())
        .await
    {
        tracing::warn!(error = ?e, "execute: slot release failed; the sweeper reaps the TTL");
    }
    recorded?;
    emit(&state, "resources.execute");
    ok(build)
}

pub(crate) async fn heartbeat(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LaneBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let lane_id = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let RelayHeartbeatOutput { expires_at, regranted } =
        state.pg.relay().relay_heartbeat(lane_id, chrono::Utc::now()).await.map_err(err)?;
    // A routine renewal changes nothing the screen shows; only a beat
    // that brings the lane back to work is announced. A beat never ends a
    // limit pause (F03): the sweeper announces that at resumes_at.
    if regranted {
        emit_lane(
            &state,
            LaneChange::Resumed(LaneReason::LeaseRegranted),
            &lane_id,
            &session.crew_id,
        )
        .await;
    }
    ok(serde_json::json!({ "expires_at": iso(expires_at) }))
}

pub(crate) async fn reregister(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LaneBody>,
) -> RelayResult {
    // `Gone` is the resume path (valid token, unregistered lane); a live
    // lane resumes idempotently. Only `Unauthorized` refuses.
    match auth_lane(&state, &body.lane_id, &headers).await {
        Ok(_) | Err(RelayError::Gone(_)) => {}
        Err(e) => return Err(err(e)),
    }
    let out = state
        .pg
        .relay()
        .relay_reregister(parse_uuid(&body.lane_id, "lane_id").map_err(err)?, chrono::Utc::now())
        .await
        .map_err(err)?;
    emit_lane(&state, LaneChange::Reregistered, &out.lane_id, &out.crew_id).await;
    ok(serde_json::json!({
        "lane_id": out.lane_id.to_string(),
        "crew_id": out.crew_id.to_string(),
        "checkpoint": out.checkpoint,
        "expires_at": iso(out.expires_at),
    }))
}

pub(crate) async fn unregister(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LaneBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let lane_id = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let out = state.pg.relay().relay_unregister(lane_id).await.map_err(err)?;
    emit(&state, "unregister");
    emit_lane(&state, LaneChange::Unregistered, &lane_id, &session.crew_id).await;
    if let Some(task_id) = out.interrupted {
        emit_task(&state, "interrupt", &task_id).await;
    }
    ok(serde_json::json!({ "lane_id": body.lane_id }))
}

pub(crate) async fn limit_pause(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LimitPauseBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let lane_id = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let resumes_at = body
        .resumes_at
        .as_deref()
        .map(|s| {
            chrono::DateTime::parse_from_rfc3339(s)
                .map(|dt| dt.to_utc())
                .map_err(|_| RelayError::Validation(format!("bad resumes_at: {s}")))
        })
        .transpose()
        .map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_report_limit_pause(
            lane_id,
            RelayLimitPauseInput {
                scope: parse_word::<RelayLimitScope>(&body.scope, "scope").map_err(err)?,
                resumes_at,
                note: body.note,
            },
            chrono::Utc::now(),
        )
        .await
        .map_err(err)?;
    emit_lane(&state, LaneChange::Suspended(LaneReason::LimitPause), &lane_id, &session.crew_id)
        .await;
    ok(serde_json::json!({
        "scope": out.scope,
        "resumes_at": out.resumes_at.map(iso),
    }))
}

type EnvelopeResult = Result<Json<LaneEnvelope>, (StatusCode, Json<serde_json::Value>)>;

// The envelope answers serialize the STRUCT, never a `Value`: only the
// struct keeps the ruling's key order (messages, answers, reviews,
// assignments) — a `Value` map sorts its keys.

pub(crate) async fn get_tasks(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<TasksQuery>,
) -> EnvelopeResult {
    let session = auth_lane(&state, &query.lane_id, &headers).await.map_err(err)?;
    let lane_id = parse_uuid(&query.lane_id, "lane_id").map_err(err)?;
    let envelope = state.pg.relay().relay_envelope(session.user_id, lane_id).await.map_err(err)?;
    Ok(Json(envelope))
}

pub(crate) async fn wait_for_task(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<WaitQuery>,
) -> EnvelopeResult {
    let session = auth_lane(&state, &query.lane_id, &headers).await.map_err(err)?;
    let lane_id = parse_uuid(&query.lane_id, "lane_id").map_err(err)?;
    let hold = clamp_wait_timeout(query.hold_ms());
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(hold);
    // F06: the hold is a waiter row for its duration — opened before the
    // first read, released on every exit path (the sweeper nudges by it
    // and evicts dead lanes' rows).
    state
        .pg
        .relay()
        .relay_waiter_hold(session.user_id, lane_id, session.crew_id)
        .await
        .map_err(err)?;
    let held = wait_held(&state, &session, lane_id, deadline).await;
    let released =
        state.pg.relay().relay_waiter_release(session.user_id, lane_id).await.map_err(err);
    let envelope = held?;
    released?;
    Ok(Json(envelope))
}

/// The hold itself: re-read on every relay event until the envelope has
/// something or the deadline passes.
async fn wait_held(
    state: &AppState,
    session: &RelayLaneSession,
    lane_id: Uuid,
    deadline: std::time::Instant,
) -> Result<LaneEnvelope, (StatusCode, Json<serde_json::Value>)> {
    // Subscribe before the first read: an event between the read and the
    // subscribe would otherwise sleep through the hold.
    let mut rx = state.event_tx.subscribe();
    loop {
        let envelope =
            state.pg.relay().relay_envelope(session.user_id, lane_id).await.map_err(err)?;
        if !(envelope.messages.is_empty()
            && envelope.answers.is_empty()
            && envelope.reviews.is_empty()
            && envelope.assignments.is_empty())
        {
            return Ok(envelope);
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return Ok(empty_envelope());
        }
        // Any event (or lag, or a closed sender) re-checks; only the
        // deadline returns empty. Spurious wakes are a re-read, never wrong.
        let _ = tokio::time::timeout(remaining, rx.recv()).await;
    }
}

pub(crate) async fn plan(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PlanBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_plan_item(
            session.user_id,
            caller,
            RelayPlanInput {
                item_id: body
                    .item_id
                    .as_deref()
                    .map(|i| parse_uuid(i, "item_id"))
                    .transpose()
                    .map_err(err)?,
                title: body.title,
                phase: parse_word::<RelayTaskPhase>(&body.phase, "phase").map_err(err)?,
                repo_key: body.repo_key,
                workspace_id: body
                    .workspace_id
                    .as_deref()
                    .map(|w| parse_uuid(w, "workspace_id"))
                    .transpose()
                    .map_err(err)?,
            },
        )
        .await
        .map_err(err)?;
    ok(serde_json::json!({ "task_id": out.task_id.to_string() }))
}

pub(crate) async fn assign(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Json(body): Json<AssignBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let task_id = parse_uuid(&task_id, "task_id").map_err(err)?;
    let deps = body
        .deps
        .iter()
        .map(|d| parse_uuid(d, "deps[]"))
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_assign_task(
            session.user_id,
            caller,
            task_id,
            RelayAssignInput {
                to_lane: parse_uuid(&body.to_lane, "to_lane").map_err(err)?,
                title: body.title,
                phase: parse_word::<RelayTaskPhase>(&body.phase, "phase").map_err(err)?,
                ticket: body
                    .ticket
                    .map(|t| -> Result<RelayTicketInput, RelayError> {
                        Ok(RelayTicketInput {
                            provider: parse_word::<RelayTicketProvider>(
                                &t.provider,
                                "ticket.provider",
                            )?,
                            key: t.key,
                            url: t.url,
                        })
                    })
                    .transpose()
                    .map_err(err)?,
                tags: body.tags,
                brief_summary: body.brief.summary,
                brief_docs: body.brief.docs,
                acceptance: body.acceptance,
                owned_paths: body.owned_paths,
                deps,
                resources: body.resources,
                lane_title: body.lane_title,
                now: chrono::Utc::now(),
            },
        )
        .await
        .map_err(err)?;
    emit_task(&state, "assign", &task_id).await;
    ok(serde_json::json!({
        "task_id": out.task_id.to_string(),
        "round": out.round,
        "state": serde_json::to_value(out.state).unwrap_or(serde_json::Value::Null),
    }))
}

pub(crate) async fn report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Json(body): Json<ReportBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let task_id = parse_uuid(&task_id, "task_id").map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_report_task(
            session.user_id,
            caller,
            task_id,
            RelayReportInput {
                phase: parse_word::<RelayTaskPhase>(&body.phase, "phase").map_err(err)?,
                round: body.round,
                partial: body.partial.unwrap_or(false),
                changed: body.summary.changed,
                look_at: body.summary.look_at,
                flags: body.summary.flags,
                report_md: body.report_md,
                base: body.base,
                branch: body.branch,
                commits: body.commits,
                files: body
                    .files
                    .into_iter()
                    .map(|f| RelayFileInput { path: f.path, added: f.added, removed: f.removed })
                    .collect(),
                gates: body
                    .gates
                    .into_iter()
                    .map(|g| RelayGateInput { cmd: g.cmd, exit: g.exit, counts: g.counts })
                    .collect(),
                telemetry: if body.telemetry.is_null() {
                    serde_json::json!({})
                } else {
                    body.telemetry
                },
            },
        )
        .await
        .map_err(err)?;
    emit_task(&state, "report", &task_id).await;
    ok(serde_json::json!({
        "state": serde_json::to_value(out.state).unwrap_or(serde_json::Value::Null),
        "round": out.round,
    }))
}

pub(crate) async fn claim_review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Json(body): Json<ClaimReviewBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let task_id = parse_uuid(&task_id, "task_id").map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_claim_review(session.user_id, caller, task_id, chrono::Utc::now())
        .await
        .map_err(err)?;
    emit_task(&state, "claim_review", &task_id).await;
    ok(serde_json::json!({
        "task_id": out.task_id.to_string(),
        "title": out.title,
        "phase": serde_json::to_value(out.phase).unwrap_or(serde_json::Value::Null),
        "round": out.round,
        "author_lane_code": out.author_lane_code,
        "summary": out.summary,
        "report_md": out.report_md,
        "branch": out.branch,
        "files": out.files,
    }))
}

pub(crate) async fn review(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Json(body): Json<ReviewBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let task_id = parse_uuid(&task_id, "task_id").map_err(err)?;
    let findings = body
        .findings
        .into_iter()
        .map(|f| -> Result<RelayFindingInput, RelayError> {
            Ok(RelayFindingInput {
                severity: parse_word::<RelayFindingSeverity>(&f.severity, "findings[].severity")?,
                class: f.class,
                text: f.text,
                file: f.file,
                line: f.line,
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_submit_review(
            session.user_id,
            caller,
            task_id,
            RelayReviewInput {
                verdict: parse_word::<ReviewVerdict>(&body.verdict, "verdict").map_err(err)?,
                summary: body.summary,
                findings,
                probes: body.probes,
                telemetry: if body.telemetry.is_null() {
                    serde_json::json!({})
                } else {
                    body.telemetry
                },
            },
        )
        .await
        .map_err(err)?;
    emit_task(&state, "review", &task_id).await;
    // An approved Task 0 unpacked its plan: the queue grew and the run is
    // active — both announced beside the review itself.
    if let Some(run_id) = out.run_activated {
        emit_task(&state, "unpack", &task_id).await;
        emit_run(&state, RunChange::Activated, &run_id, &session.crew_id).await;
    }
    ok(serde_json::json!({
        "state": serde_json::to_value(out.state).unwrap_or(serde_json::Value::Null),
        "round": out.round,
    }))
}

pub(crate) async fn ask(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<AskBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let asked_of = if body.asked_of == "person" {
        RelayAskedOf::Person
    } else {
        RelayAskedOf::Lane(parse_uuid(&body.asked_of, "asked_of").map_err(err)?)
    };
    let blocks = body
        .blocks
        .iter()
        .map(|b| parse_uuid(b, "blocks[]"))
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    let task_id =
        body.task_id.as_deref().map(|t| parse_uuid(t, "task_id")).transpose().map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_ask_decision(
            session.user_id,
            caller,
            RelayAskInput {
                task_id,
                question: body.question,
                context: body.context,
                options: body
                    .options
                    .into_iter()
                    .map(|o| RelayDecisionOption { id: o.id, label: o.label, detail: o.detail })
                    .collect(),
                recommended: body.recommended,
                response: body.response,
                blocks,
                asked_of,
            },
        )
        .await
        .map_err(err)?;
    match task_id {
        Some(task_id) => emit_task(&state, "ask", &task_id).await,
        None => emit(&state, "ask"),
    }
    // Asked of the person: Needs you gains the row (#418).
    if let Some(event) = decision_asked(&state.pg, &out.decision_id, &session.crew_id).await {
        let _ = state.event_tx.send(event);
    }
    ok(serde_json::json!({ "decision_id": out.decision_id.to_string() }))
}

pub(crate) async fn lane_answer(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(decision_id): Path<String>,
    Json(body): Json<LaneAnswerBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let decision_id = parse_uuid(&decision_id, "decision_id").map_err(err)?;
    let out: RelayAnswerOutput = state
        .pg
        .relay()
        .relay_answer_decision(
            session.user_id,
            RelayCaller::Lane { lane_id: caller },
            decision_id,
            RelayAnswerInput { option: body.option, values: body.values, note: body.note },
        )
        .await
        .map_err(err)?;
    match out.task_id {
        Some(task_id) => emit_task(&state, "answer", &task_id).await,
        None => emit(&state, "answer"),
    }
    ok(serde_json::json!({ "action_id": out.action_id.to_string() }))
}

pub(crate) async fn lane_message(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<LaneMessageBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let task_id =
        body.task_id.as_deref().map(|t| parse_uuid(t, "task_id")).transpose().map_err(err)?;
    let to = message_to(&body.to).map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_send_message(
            session.user_id,
            RelayCaller::Lane { lane_id: caller },
            RelayMessageInput { to: to.clone(), task_id, text: body.text, nudge: None },
        )
        .await
        .map_err(err)?;
    match task_id {
        Some(task_id) => emit_task(&state, "message", &task_id).await,
        None => emit(&state, "message"),
    }
    // To the person: Needs you gains the row (#418).
    if matches!(to, RelayMessageTo::Person)
        && let Some(event) = message_sent(&state.pg, &out.message_id, &session.crew_id).await
    {
        let _ = state.event_tx.send(event);
    }
    ok(serde_json::json!({ "message_id": out.message_id.to_string() }))
}

pub(crate) async fn merge(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Json(body): Json<MergeBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let task_id = parse_uuid(&task_id, "task_id").map_err(err)?;
    state
        .pg
        .relay()
        .relay_merge_task(
            session.user_id,
            caller,
            task_id,
            RelayMergeInput {
                commits: body.commits,
                into: body.into,
                gates: body
                    .gates
                    .into_iter()
                    .map(|g| RelayGateInput { cmd: g.cmd, exit: g.exit, counts: g.counts })
                    .collect(),
                note: body.note,
            },
        )
        .await
        .map_err(err)?;
    emit_task(&state, "merge", &task_id).await;
    ok(serde_json::json!({ "task_id": task_id.to_string() }))
}

pub(crate) async fn cancel(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Json(body): Json<LaneBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let task_id = parse_uuid(&task_id, "task_id").map_err(err)?;
    let out =
        state.pg.relay().relay_cancel_task(session.user_id, caller, task_id).await.map_err(err)?;
    emit_task(&state, "cancel", &task_id).await;
    ok(serde_json::json!({
        "task_id": out.task_id.to_string(),
        "state": serde_json::to_value(out.state).unwrap_or(serde_json::Value::Null),
    }))
}

pub(crate) async fn handover(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Json(body): Json<HandoverBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let task_id = parse_uuid(&task_id, "task_id").map_err(err)?;
    let to_lane = parse_uuid(&body.to_lane, "to_lane").map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_handover_task(
            session.user_id,
            caller,
            task_id,
            RelayHandoverInput { to_lane, note: body.note },
        )
        .await
        .map_err(err)?;
    emit_task(&state, "handover", &task_id).await;
    ok(serde_json::json!({
        "task_id": out.task_id.to_string(),
        "state": serde_json::to_value(out.state).unwrap_or(serde_json::Value::Null),
        "round": out.round,
    }))
}

pub(crate) async fn post_step(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(task_id): Path<String>,
    Json(body): Json<StepBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let task_id = parse_uuid(&task_id, "task_id").map_err(err)?;
    let step_state = parse_word::<RelayStepState>(&body.state, "state").map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_post_step(
            session.user_id,
            caller,
            task_id,
            RelayStepInput {
                key: body.key,
                title: body.title,
                state: step_state,
                reason: body.reason,
            },
        )
        .await
        .map_err(err)?;
    emit_step(&state, &task_id, &out);
    ok(serde_json::json!({
        "task_id": task_id.to_string(),
        "step": step_json(&out),
    }))
}

/// `GET /api/relay/events` — SSE stream of the relay family's events
/// (F8): task notifications carry the task id (the screen re-reads the
/// view), step events carry the step itself (applied without re-reading),
/// op-only relay events cover the rest (unregister interrupts). Same
/// Framed uniform stream over the state channel, like the scan socket.
///
/// `?crew_id=` narrows the stream to one crew (#418): an event naming
/// another crew is dropped; one naming no crew (a relay op, or a task whose
/// row could not be read) still arrives, and the screen re-reads its own
/// crew's view on it. A malformed
/// id is a 400 from the query extractor.
pub(crate) async fn relay_events_sse(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(filter): Query<RelayEventsFilter>,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let rx = state.streams.state_tx.subscribe();
    let cursor = crate::api::stream::parse_cursor(&headers);
    let crew = filter.crew_id;
    // Crew admission reads the frame payload: relay frames name their crew
    // in data (or none, which passes everywhere).
    let admits = move |f: &crate::api::stream::StreamFrame| {
        crate::api::stream::allows_entity(crate::api::stream::StreamKind::Relay, f.entity())
            && match crew {
                None => true,
                Some(want) => {
                    f.payload_crew().map(|named| named == want.to_string()).unwrap_or(true)
                }
            }
    };
    let stream =
        crate::api::stream::framed_stream(rx, state.streams.state_log.clone(), cursor, admits);
    crate::api::stream::heartbeat(stream)
}

#[derive(Debug, Deserialize)]
pub(crate) struct RelayEventsFilter {
    crew_id: Option<Uuid>,
}

pub(crate) async fn close_crew(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(crew_id): Path<String>,
    Json(body): Json<LaneBody>,
) -> RelayResult {
    let session = auth_lane(&state, &body.lane_id, &headers).await.map_err(err)?;
    let caller = parse_uuid(&body.lane_id, "lane_id").map_err(err)?;
    let crew_id = parse_uuid(&crew_id, "crew_id").map_err(err)?;
    let out =
        state.pg.relay().relay_close_crew(session.user_id, caller, crew_id).await.map_err(err)?;
    emit_released(&state, &out.crew_id, &out.released).await;
    // A crew's lifecycle event: the crew id stands as the run id (§3k).
    emit_run(&state, RunChange::Completed, &out.crew_id, &out.crew_id).await;
    let released: Vec<String> = out.released.iter().map(|(lane, _)| lane.to_string()).collect();
    ok(serde_json::json!({
        "crew_id": out.crew_id.to_string(),
        "status": out.status,
        "released": released,
    }))
}

/// Lanes a close released leave Now on the stream, each followed by the
/// task it held, now interrupted. The lane close (#398) and the person
/// close (#419) share it.
async fn emit_released(state: &AppState, crew_id: &Uuid, released: &[(Uuid, Option<Uuid>)]) {
    for (lane_id, interrupted) in released {
        emit_lane(state, LaneChange::Unregistered, lane_id, crew_id).await;
        if let Some(task_id) = interrupted {
            emit_task(state, "interrupt", task_id).await;
        }
    }
}

// ─── Person routes ───

/// `POST /relay/crews/{id}/close` (#419): the person closes the crew; its
/// lanes are released and leave Now on the stream.
pub(crate) async fn person_close_crew(
    State(state): State<AppState>,
    Path(crew_id): Path<String>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let crew_id = parse_uuid(&crew_id, "crew_id").map_err(err)?;
    let out = state.pg.relay().relay_person_close_crew(user_id, crew_id).await.map_err(err)?;
    emit_released(&state, &out.crew_id, &out.released).await;
    if out.closed_now {
        // A crew's lifecycle event: the crew id stands as the run id (§3k).
        emit_run(&state, RunChange::Completed, &out.crew_id, &out.crew_id).await;
    }
    ok(serde_json::json!({ "crew_id": out.crew_id.to_string(), "status": "closed" }))
}

pub(crate) async fn now(
    State(state): State<AppState>,
    Query(query): Query<ReadQuery>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let now = state
        .pg
        .relay()
        .relay_now(user_id, read_filter(&query).map_err(err)?)
        .await
        .map_err(err)?;
    ok(now)
}

/// `GET /relay/catalogue` (#455): the assistants and editors this machine has
/// seen, for AddMember's picker. `workspace_id` + `crew_id` resolve the repo
/// launch templates start in (#513): the crew's repo, else the workspace's
/// first; without either, every `launch` is null. A failed read is a 500,
/// never empty lists.
pub(crate) async fn catalogue(
    State(state): State<AppState>,
    Query(query): Query<CatalogueQuery>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let crew_id =
        query.crew_id.as_deref().map(|c| parse_uuid(c, "crew_id")).transpose().map_err(err)?;
    let workspace_id = query
        .workspace_id
        .as_deref()
        .map(|w| parse_uuid(w, "workspace_id"))
        .transpose()
        .map_err(err)?;
    let repo = state
        .pg
        .launch_repo_path(user_id, crew_id, workspace_id)
        .await
        .map_err(|e| err(RelayError::Internal(e)))?;
    let catalogue = state
        .pg
        .relay()
        .relay_catalogue(repo.as_deref())
        .await
        .map_err(|e| err(RelayError::Internal(e)))?;
    ok(catalogue)
}

pub(crate) async fn queue(
    State(state): State<AppState>,
    Query(query): Query<ReadQuery>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let queue = state
        .pg
        .relay()
        .relay_queue(user_id, read_filter(&query).map_err(err)?)
        .await
        .map_err(err)?;
    ok(queue)
}

pub(crate) async fn task_view(
    State(state): State<AppState>,
    Path((crew_id, task_id)): Path<(String, String)>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let crew_id = parse_uuid(&crew_id, "crew_id").map_err(err)?;
    let task_id = parse_uuid(&task_id, "task_id").map_err(err)?;
    let view = state.pg.relay().relay_task_view(user_id, crew_id, task_id).await.map_err(err)?;
    ok(view)
}

pub(crate) async fn person_message(
    State(state): State<AppState>,
    Json(body): Json<PersonMessageBody>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    // `crew_id` is the viewing context, accepted but unscoped in slice 1:
    // delivery is by address (the store derives the row's crew).
    let _ = body.crew_id.as_deref().map(|c| parse_uuid(c, "crew_id")).transpose().map_err(err)?;
    let surface = parse_word::<RelaySurface>(&body.surface, "surface").map_err(err)?;
    let task_id =
        body.task_id.as_deref().map(|t| parse_uuid(t, "task_id")).transpose().map_err(err)?;
    let nudge = person_nudge_of(&body).map_err(err)?;
    let out = state
        .pg
        .relay()
        .relay_send_message(
            user_id,
            RelayCaller::Person { surface },
            RelayMessageInput {
                to: message_to(&body.to).map_err(err)?,
                task_id,
                nudge,
                text: body.text,
            },
        )
        .await
        .map_err(err)?;
    match task_id {
        Some(task_id) => emit_task(&state, "message", &task_id).await,
        None => emit(&state, "message"),
    }
    ok(serde_json::json!({ "message_id": out.message_id.to_string() }))
}

pub(crate) async fn person_answer(
    State(state): State<AppState>,
    Json(body): Json<PersonAnswerBody>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let surface = parse_word::<RelaySurface>(&body.surface, "surface").map_err(err)?;
    let decision_id = parse_uuid(&body.decision_id, "decision_id").map_err(err)?;
    let out: RelayAnswerOutput = state
        .pg
        .relay()
        .relay_answer_decision(
            user_id,
            RelayCaller::Person { surface },
            decision_id,
            RelayAnswerInput { option: body.option, values: body.values, note: body.note },
        )
        .await
        .map_err(err)?;
    match out.task_id {
        Some(task_id) => emit_task(&state, "answer", &task_id).await,
        None => emit(&state, "answer"),
    }
    // Answered: the row leaves Needs you (#418).
    let _ = state.event_tx.send(StateEvent::relay_decision(true, &decision_id, &out.crew_id));
    ok(serde_json::json!({ "action_id": out.action_id.to_string() }))
}

pub(crate) async fn triage(
    State(state): State<AppState>,
    Json(body): Json<TriageBody>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let surface = RelaySurface::Desktop;
    let id = state
        .pg
        .relay()
        .relay_triage_add(
            user_id,
            RelayCaller::Person { surface },
            RelayTriageInput {
                title: body.title,
                kind: parse_word::<RelayItemKind>(&body.kind, "kind").map_err(err)?,
                repo_key: body.repo_key,
                workspace_id: body
                    .workspace_id
                    .as_deref()
                    .map(|w| parse_uuid(w, "workspace_id"))
                    .transpose()
                    .map_err(err)?,
                tags: body.tags,
            },
        )
        .await
        .map_err(err)?;
    // The queue gains the row (#418).
    if let Some(event) = item_added(&state.pg, &id, "triaged").await {
        let _ = state.event_tx.send(event);
    }
    ok(serde_json::json!({ "item_id": id.to_string() }))
}

pub(crate) async fn backlog(
    State(state): State<AppState>,
    Json(body): Json<BacklogBody>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let surface = RelaySurface::Desktop;
    match (body.item_id, body.ticket_provider, body.ticket_key) {
        (Some(item_id), None, None) => {
            let item_id = parse_uuid(&item_id, "item_id").map_err(err)?;
            // Read before the write: the remove names the id the screen holds.
            let leaving = item_leaving(&state.pg, &item_id, "backlogged").await;
            let id = state
                .pg
                .relay()
                .relay_backlog_add(user_id, RelayCaller::Person { surface }, item_id)
                .await
                .map_err(err)?;
            // Out of triage, into the backlog with its row (#418).
            let added = item_added(&state.pg, &id, "backlogged").await;
            for event in leaving.into_iter().chain(added) {
                let _ = state.event_tx.send(event);
            }
            ok(serde_json::json!({ "item_id": id.to_string() }))
        }
        (None, Some(provider), Some(key)) => {
            // #419: the synced tracker's ticket, titled as the tracker has it.
            let provider =
                parse_word::<RelayTicketProvider>(&provider, "ticket_provider").map_err(err)?;
            let id = state
                .pg
                .relay()
                .relay_backlog_add_ticket(user_id, provider, &key)
                .await
                .map_err(err)?;
            if let Some(event) = item_added(&state.pg, &id, "backlogged").await {
                let _ = state.event_tx.send(event);
            }
            ok(serde_json::json!({ "item_id": id.to_string() }))
        }
        _ => {
            Err(err(RelayError::Validation("send item_id or a ticket, not both or neither".into())))
        }
    }
}

/// `DELETE /relay/items/{id}` (#419): the item closes and leaves the queue.
pub(crate) async fn close_item(
    State(state): State<AppState>,
    Path(item_id): Path<String>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let item_id = parse_uuid(&item_id, "item_id").map_err(err)?;
    // Read before the write: the remove names the id the screen holds.
    let leaving = item_leaving(&state.pg, &item_id, "closed").await;
    state.pg.relay().relay_close_item(user_id, item_id).await.map_err(err)?;
    if let Some(event) = leaving {
        let _ = state.event_tx.send(event);
    }
    ok(serde_json::json!({ "item_id": item_id.to_string(), "state": "closed" }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PatchItemBody {
    title: Option<String>,
    position: Option<i64>,
}

/// `PATCH /relay/items/{id}` (#419): retitle a hand-added item, or move a
/// backlog item; each changed row rides the stream.
pub(crate) async fn patch_item(
    State(state): State<AppState>,
    Path(item_id): Path<String>,
    Json(body): Json<PatchItemBody>,
) -> RelayResult {
    let user_id = person_user(&state).await.map_err(err)?;
    let item_id = parse_uuid(&item_id, "item_id").map_err(err)?;
    let edited = body.title.is_some();
    let moved = state
        .pg
        .relay()
        .relay_patch_item(user_id, item_id, body.title, body.position)
        .await
        .map_err(err)?;
    if edited
        && !moved.contains(&item_id)
        && let Some(event) = item_added(&state.pg, &item_id, "edited").await
    {
        let _ = state.event_tx.send(event);
    }
    for id in &moved {
        if let Some(event) = item_added(&state.pg, id, "moved").await {
            let _ = state.event_tx.send(event);
        }
    }
    ok(serde_json::json!({ "item_id": item_id.to_string() }))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use sensei_relay_store::RelayStoreExt;
    use serde_json::{Value, json};
    use tower::ServiceExt;

    struct Harness {
        app: axum::Router,
        state: crate::api::state::AppState,
    }

    async fn harness() -> Harness {
        let ctx = sensei_engine::tasks::test_support::make_ctx().await;
        let state = crate::api::test_support::state_of(&ctx);
        // A linked default persona is present — and must not matter: the
        // daemon user is machine-local (local identity, user ruling
        // 2026-11-09; Q19 superseded). The whole suite running green on
        // this harness is the linked-state arm of that proof.
        sqlx_core::query::query(
            "insert into sensei.personas (label, is_chosen_default, principal_id)
             values ('default', true, $1)",
        )
        .bind(uuid::Uuid::now_v7())
        .execute(state.pg.pool())
        .await
        .unwrap();
        Harness { app: crate::api::routes::create_router(state.clone()), state }
    }

    /// The same daemon on an unlinked machine: zero personas rows. Local
    /// identity resolves the machine-local user anyway — no 401.
    async fn harness_bare() -> Harness {
        let ctx = sensei_engine::tasks::test_support::make_ctx().await;
        let state = crate::api::test_support::state_of(&ctx);
        Harness { app: crate::api::routes::create_router(state.clone()), state }
    }

    /// One request through the real router, from this machine by default.
    async fn call(
        h: &Harness,
        method: &str,
        uri: &str,
        body: Option<Value>,
        token: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut b = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:7744");
        if let Some(t) = token {
            b = b.header("authorization", format!("Bearer {t}"));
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
        let json_body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, json_body)
    }

    fn lane_body(lane_id: &str, extra: Value) -> Value {
        let mut obj = extra.as_object().cloned().unwrap_or_default();
        obj.insert("lane_id".into(), json!(lane_id));
        Value::Object(obj)
    }

    /// Register a coordinator (minting its crew) and return
    /// (lane_id, token, crew_id). Every lane-flow test starts here.
    async fn register_coordinator(h: &Harness) -> (String, String, String) {
        let (status, body) = call(
            h,
            "POST",
            "/api/relay/register",
            Some(json!({"role": "coordinator", "family": "claude-code"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        (
            body["lane_id"].as_str().unwrap().to_string(),
            body["lane_token"].as_str().unwrap().to_string(),
            body["crew_id"].as_str().unwrap().to_string(),
        )
    }

    async fn register_contributor(h: &Harness, crew_id: &str) -> (String, String) {
        let (status, body) = call(
            h,
            "POST",
            "/api/relay/register",
            Some(json!({"role": "contributor", "family": "claude-code", "crew_id": crew_id})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        (
            body["lane_id"].as_str().unwrap().to_string(),
            body["lane_token"].as_str().unwrap().to_string(),
        )
    }

    #[tokio::test]
    async fn register_on_unlinked_machine_succeeds() {
        // Local identity (user ruling 2026-11-09; Q19 superseded):
        // register mints on the machine-local user — zero personas rows,
        // no relay_signin_required.
        let h = harness_bare().await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({"role": "coordinator", "family": "test"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["lane_id"].is_string(), "{body}");
    }

    #[tokio::test]
    async fn person_now_on_unlinked_machine_succeeds() {
        // Local identity (user ruling 2026-11-09; Q19 superseded): the
        // person routes share the one choke point (`person_user`), so one
        // route proving 200 unlinked proves the shape — the rest is the
        // same call.
        let h = harness_bare().await;
        let (status, body) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    /// Coordinator plans + assigns a tests-phase task to the lane; returns
    /// the task id.
    async fn assigned_task(h: &Harness, coord: &(String, String, String), lane_id: &str) -> String {
        let (status, body) = call(
            h,
            "POST",
            "/api/relay/tasks/plan",
            Some(lane_body(
                &coord.0,
                json!({"title": "T", "phase": "tests", "repo_key": "github.com/o/r"}),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let task_id = body["task_id"].as_str().unwrap().to_string();
        let (status, body) = call(
            h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/assign"),
            Some(lane_body(
                &coord.0,
                json!({
                    "to_lane": lane_id, "title": "T", "phase": "tests",
                    "brief": {"summary": "Do it.", "docs": []},
                    "acceptance": ["green"], "owned_paths": ["app/**"],
                }),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        task_id
    }

    // ── register / heartbeat ──

    #[tokio::test]
    async fn register_mint_shape_q16rec() {
        let h = harness().await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({"role": "coordinator", "family": "claude-code", "goal": "Ship"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        // Q16-REC: the mint response carries the crew for the paste line.
        assert!(body["lane_token"].is_string());
        assert!(body["lane_id"].is_string());
        // F2: register mints the lane title (code + family), never null.
        assert_eq!(body["lane_title"], "L1 · claude-code");
        assert!(body["crew_id"].is_string());
        assert!(uuid::Uuid::parse_str(body["crew_id"].as_str().unwrap()).is_ok());
    }

    #[tokio::test]
    async fn register_mints_title_each_role_and_census_reflects() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({"role": "contributor", "family": "muse", "crew_id": coord.2})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        // F2: the minted title carries the lane code, each role.
        assert_eq!(body["lane_title"], "L2 · muse");
        // …and census reflects both persisted titles.
        let (status, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{now}");
        let titles: Vec<&str> =
            now["lanes"].as_array().unwrap().iter().map(|l| l["title"].as_str().unwrap()).collect();
        assert!(titles.contains(&"L1 · claude-code"), "{titles:?}");
        assert!(titles.contains(&"L2 · muse"), "{titles:?}");
    }

    #[tokio::test]
    async fn register_empty_family_title_is_bare_code() {
        let h = harness().await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({"role": "coordinator", "family": ""})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        // F2: no dangling separator on an empty family.
        assert_eq!(body["lane_title"], "L1");
    }

    #[tokio::test]
    async fn register_contributor_without_crew_joins_the_single_active_crew_or_is_409() {
        // #402 (queue cutover): a contributor naming no crew joins the
        // user's single active crew; with none to join it is a 409 of
        // its own code, never a guess.
        let h = harness().await;
        let body = json!({"role": "contributor", "family": "claude-code"});
        let (status, out) = call(&h, "POST", "/api/relay/register", Some(body.clone()), None).await;
        assert_eq!(status, StatusCode::CONFLICT, "{out}");
        assert_eq!(out["error"], "relay_no_active_crew");
        let coord = register_coordinator(&h).await;
        let (status, out) = call(&h, "POST", "/api/relay/register", Some(body), None).await;
        assert_eq!(status, StatusCode::OK, "{out}");
        assert_eq!(out["crew_id"], coord.2);
    }

    #[tokio::test]
    async fn resources_request_shape_matches_verdict() {
        // The verdict follows the machine (ambient readings vs the ruled
        // floors — no wire seam by design, decision 7), so the test pins
        // the full wire shape for whichever verdict came back. The handler
        // maps states uniformly (one json! block, no per-state branch), so
        // a mapping regression dies on the common granted branch.
        let h = harness().await;
        let (lane_id, token, _) = register_coordinator(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/resources/request",
            Some(json!({"lane_id": lane_id, "resource": "rust-build"})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["resource"], "rust-build");
        assert!(body["lease_id"].is_string(), "{body}");
        assert!(body["disk_floor_gb"].as_u64() == Some(25), "{body}");
        assert!(body["swap_floor_gb"].as_u64() == Some(1), "{body}");
        assert!(body.get("swap_free_gb").is_some(), "swap key present: {body}");
        assert!(body["position"].is_null(), "position only while queued: {body}");
        match body["state"].as_str() {
            Some("granted") => {
                assert!(body["disk_free_gb"].is_number(), "{body}");
                assert!(body["granted_at"].is_string(), "{body}");
                assert!(body["expires_at"].is_string(), "{body}");
            }
            Some("refused") => {
                assert!(body["disk_free_gb"].is_number(), "{body}");
                assert!(body["granted_at"].is_null(), "{body}");
                assert!(body["expires_at"].is_null(), "{body}");
            }
            s => panic!("a free slot never queues: {s:?} ({body})"),
        }
    }

    /// #444 §10.3: a lane offloads a build only while holding the
    /// `shared-build` lease; the answer records output, duration and peak
    /// RSS. Without the lease it is a 409, never a build.
    #[tokio::test]
    async fn resources_execute_needs_the_lease_then_reports_the_build() {
        let h = harness().await;
        let (lane_id, token, _) = register_coordinator(&h).await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Makefile"), "hello:\n\t@echo built-ok\n").unwrap();
        let body = || {
            serde_json::json!({
                "lane_id": lane_id,
                "manifest": "Makefile",
                "target": "hello",
                "worktree": dir.path().to_string_lossy(),
            })
        };
        let (status, refused) =
            call(&h, "POST", "/api/relay/resources/execute", Some(body()), Some(&token)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{refused}");
        // Zero floors force the grant: the host's own disk never decides
        // this test (a CI runner sits below the 25 GB default floor).
        let user = h.state.pg.relay().relay_current_user().await.unwrap();
        let lease = h
            .state
            .pg
            .relay()
            .relay_request_resource(
                user,
                lane_id.parse::<uuid::Uuid>().unwrap(),
                sensei_relay_store::RelayResourceRequest {
                    resource: "shared-build".into(),
                    floors: Some(sensei_relay::RelayFloors { disk_gb: 0, swap_gb: 0 }),
                },
                chrono::Utc::now(),
            )
            .await
            .unwrap();
        assert_eq!(lease.state, sensei_relay::RelayLeaseState::Granted);
        let (status, ran) =
            call(&h, "POST", "/api/relay/resources/execute", Some(body()), Some(&token)).await;
        assert_eq!(status, StatusCode::OK, "{ran}");
        assert_eq!(ran["exit"], 0);
        assert!(ran["output"].as_str().unwrap().contains("built-ok"), "{ran}");
        assert!(ran["duration_ms"].as_u64().is_some(), "{ran}");
        assert!(ran.get("peak_rss_mb").is_some(), "{ran}");
    }

    /// #444 §10.3: B queues behind A's build, waits for A's release,
    /// then runs — and B's slot frees on completion, so A re-requests a
    /// grant. Zero floors force the grant: the host's own disk never
    /// decides this test.
    #[tokio::test]
    async fn resources_execute_waits_for_the_release_then_frees_the_slot() {
        let h = harness().await;
        let (coord_id, coord_token, crew_id) = register_coordinator(&h).await;
        let (contrib_id, contrib_token) = register_contributor(&h, &crew_id).await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Makefile"), "hello:\n\t@echo built-ok\n").unwrap();
        let user = h.state.pg.relay().relay_current_user().await.unwrap();
        let req = || sensei_relay_store::RelayResourceRequest {
            resource: "shared-build".into(),
            floors: Some(sensei_relay::RelayFloors { disk_gb: 0, swap_gb: 0 }),
        };
        let now = chrono::Utc::now();
        let _a = h
            .state
            .pg
            .relay()
            .relay_request_resource(user, coord_id.parse::<uuid::Uuid>().unwrap(), req(), now)
            .await
            .unwrap();
        let _b = h
            .state
            .pg
            .relay()
            .relay_request_resource(user, contrib_id.parse::<uuid::Uuid>().unwrap(), req(), now)
            .await
            .unwrap();
        let b_body = json!({
            "lane_id": contrib_id,
            "manifest": "Makefile",
            "target": "hello",
            "worktree": dir.path().to_string_lossy(),
        });
        let b_exec =
            call(&h, "POST", "/api/relay/resources/execute", Some(b_body), Some(&contrib_token));
        let a_release = async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            call(
                &h,
                "POST",
                "/api/relay/resources/release",
                Some(json!({"lane_id": coord_id, "resource": "shared-build"})),
                Some(&coord_token),
            )
            .await
        };
        let ((b_status, b_ran), (r_status, _)) = tokio::join!(b_exec, a_release);
        assert_eq!(r_status, StatusCode::OK);
        assert_eq!(b_status, StatusCode::OK, "{b_ran}");
        assert!(b_ran["output"].as_str().unwrap().contains("built-ok"), "{b_ran}");
        let again = h
            .state
            .pg
            .relay()
            .relay_request_resource(user, coord_id.parse::<uuid::Uuid>().unwrap(), req(), now)
            .await
            .unwrap();
        assert_eq!(again.state, sensei_relay::RelayLeaseState::Granted, "{again:?}");
    }

    #[tokio::test]
    async fn resources_two_lane_flow_per_verdict() {
        // The first verdict follows the machine (no wire seam, decision 7):
        // a grant runs the full queue-then-release flow; a refusal leaves
        // the slot free for the second lane's own verdict. Either way the
        // exclusion invariant holds — never two grants on one slot.
        let h = harness().await;
        let (coord_id, coord_token, crew_id) = register_coordinator(&h).await;
        let (contrib_id, contrib_token) = register_contributor(&h, &crew_id).await;
        let (status, first) = call(
            &h,
            "POST",
            "/api/relay/resources/request",
            Some(json!({"lane_id": coord_id, "resource": "rust-build"})),
            Some(&coord_token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{first}");
        assert!(matches!(first["state"].as_str(), Some("granted") | Some("refused")), "{first}");
        let (status, second) = call(
            &h,
            "POST",
            "/api/relay/resources/request",
            Some(json!({"lane_id": contrib_id, "resource": "rust-build"})),
            Some(&contrib_token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{second}");
        assert_ne!(first["lease_id"], second["lease_id"], "distinct rows");
        assert!(
            !(first["state"] == "granted" && second["state"] == "granted"),
            "mutual exclusion on the wire: {first} vs {second}"
        );
        if first["state"] == "granted" {
            assert_eq!(second["state"], "queued");
            assert_eq!(second["position"], 1);
            assert!(second["granted_at"].is_null(), "{second}");
            let (status, released) = call(
                &h,
                "POST",
                "/api/relay/resources/release",
                Some(json!({"lane_id": coord_id, "resource": "rust-build"})),
                Some(&coord_token),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{released}");
            assert_eq!(released["state"], "released");
            assert_eq!(released["lease_id"], first["lease_id"]);
            assert_eq!(released["granted_next"], second["lease_id"]);
            // The waiter re-requests: the same row, now granted.
            let (status, granted) = call(
                &h,
                "POST",
                "/api/relay/resources/request",
                Some(json!({"lane_id": contrib_id, "resource": "rust-build"})),
                Some(&contrib_token),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{granted}");
            assert_eq!(granted["state"], "granted");
            assert_eq!(granted["lease_id"], second["lease_id"]);
        } else {
            assert!(
                matches!(second["state"].as_str(), Some("granted") | Some("refused")),
                "{second}"
            );
        }
    }

    #[tokio::test]
    async fn resources_request_without_token_is_401() {
        let h = harness().await;
        let (lane_id, _, _) = register_coordinator(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/resources/request",
            Some(json!({"lane_id": lane_id, "resource": "rust-build"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
        assert_eq!(body["error"], "relay_unauthorized");
    }

    #[tokio::test]
    async fn resources_non_holder_release_is_403_or_404() {
        // Whether the slot is held follows the machine (no wire seam,
        // decision 7): a grant makes the non-holder's release 403, a
        // refusal leaves nothing live for 404. Either way the status and
        // the code agree — and a 500 dies on every run.
        let h = harness().await;
        let (coord_id, coord_token, crew_id) = register_coordinator(&h).await;
        let (contrib_id, contrib_token) = register_contributor(&h, &crew_id).await;
        let (status, first) = call(
            &h,
            "POST",
            "/api/relay/resources/request",
            Some(json!({"lane_id": coord_id, "resource": "rust-build"})),
            Some(&coord_token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{first}");
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/resources/release",
            Some(json!({"lane_id": contrib_id, "resource": "rust-build"})),
            Some(&contrib_token),
        )
        .await;
        if first["state"] == "granted" {
            assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
            assert_eq!(body["error"], "relay_forbidden");
        } else {
            assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
            assert_eq!(body["error"], "relay_not_found");
        }
    }

    #[tokio::test]
    async fn resources_release_unknown_is_404() {
        let h = harness().await;
        let (lane_id, token, _) = register_coordinator(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/resources/release",
            Some(json!({"lane_id": lane_id, "resource": "e2e"})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert_eq!(body["error"], "relay_not_found");
    }

    #[tokio::test]
    async fn heartbeat_renews_and_auth_is_checked() {
        let h = harness().await;
        let (lane_id, token, _) = register_coordinator(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/heartbeat",
            Some(json!({"lane_id": lane_id})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["expires_at"].is_string());
        // No header, wrong token: 401 with the code (never the bare 404).
        let (status, body) =
            call(&h, "POST", "/api/relay/heartbeat", Some(json!({"lane_id": lane_id})), None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
        assert_eq!(body["error"], "relay_unauthorized");
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/heartbeat",
            Some(json!({"lane_id": lane_id})),
            Some("tok-bogus"),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
        assert_eq!(body["error"], "relay_unauthorized");
    }

    // ── get_tasks / wait_for_task ──

    #[tokio::test]
    async fn get_tasks_envelope_keys_and_assignment() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        let (status, body) =
            call(&h, "GET", &format!("/api/relay/tasks?lane_id={lane_id}"), None, Some(&token))
                .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        // Keys in ruling order; the assignment carries the frozen brief.
        let obj = body.as_object().unwrap();
        let keys: Vec<&str> = obj.keys().map(String::as_str).collect();
        assert_eq!(keys, vec!["messages", "answers", "reviews", "assignments"]);
        assert_eq!(body["assignments"][0]["task_id"], task_id);
        assert_eq!(body["assignments"][0]["brief"]["summary"], "Do it.");
    }

    #[tokio::test]
    async fn wait_for_task_timeout_returns_empty_envelope() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let (status, body) = call(
            &h,
            "GET",
            &format!("/api/relay/tasks/wait?lane_id={lane_id}&timeout_ms=10"),
            None,
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["messages"], json!([]));
        assert_eq!(body["answers"], json!([]));
        assert_eq!(body["reviews"], json!([]));
        assert_eq!(body["assignments"], json!([]));
    }

    #[tokio::test]
    async fn wait_for_task_wakes_on_message() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        // A person message 100 ms in must wake the 5 s hold promptly.
        let app = h.app.clone();
        let crew = coord.2.clone();
        let lane = lane_id.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            let req = Request::builder()
                .method("POST")
                .uri("/relay/messages")
                .header("host", "127.0.0.1:7744")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({
                        "crew_id": crew,
                        "to": {"kind": "lane", "lane_id": lane},
                        "task_id": Value::Null, "text": "ping", "surface": "desktop",
                    })
                    .to_string(),
                ))
                .unwrap();
            let _ = app.oneshot(req).await.unwrap();
        });
        let start = std::time::Instant::now();
        let (status, body) = call(
            &h,
            "GET",
            &format!("/api/relay/tasks/wait?lane_id={lane_id}&timeout_ms=5000"),
            None,
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["messages"][0]["text"], "ping");
        assert!(start.elapsed() < std::time::Duration::from_millis(4000), "woke, not timed out");
    }

    // ── report / review / merge ──

    /// A full report naming a branch: approval holds the task for the
    /// merge (a report with nothing to merge ends it done at once — the
    /// store's pin).
    fn report_body(lane_id: &str) -> Value {
        lane_body(
            lane_id,
            json!({
                "phase": "tests", "round": 1,
                "summary": {"changed": "Wired it.", "look_at": "app/", "flags": null},
                "files": [{"path": "app/a.ts", "added": 1, "removed": 0}],
                "branch": "lane/l2",
            }),
        )
    }

    /// Claim a floating review as `lane`.
    async fn claim_review(
        h: &Harness,
        task_id: &str,
        lane_id: &str,
        token: &str,
    ) -> (StatusCode, Value) {
        call(
            h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/claim_review"),
            Some(lane_body(lane_id, json!({}))),
            Some(token),
        )
        .await
    }

    #[tokio::test]
    async fn report_then_claim_then_review_then_merge_flow() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        // The holder's report is its first write (F01: it starts the task);
        // the report moves to in_review and floats on the review queue
        // (queue cutover: nobody is picked)…
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/report"),
            Some(report_body(&lane_id)),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["state"], "in_review");
        assert!(body.get("reviewer_lane_id").is_none(), "nothing is picked: {body}");
        // …the coordinator claims the review and reads the report…
        let (status, body) = claim_review(&h, &task_id, &coord.0, &coord.1).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["task_id"], task_id);
        assert_eq!(body["round"], 1);
        assert_eq!(body["phase"], "tests");
        assert!(body["author_lane_code"].is_string(), "{body}");
        assert_eq!(body["summary"], "Wired it.");
        // …approves…
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/review"),
            Some(lane_body(&coord.0, json!({"verdict": "approved", "summary": "Clean."}))),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["state"], "approved");
        // …and merges.
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/merge"),
            Some(lane_body(&coord.0, json!({"commits": ["abc"], "into": "develop", "note": "M."}))),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["task"]["state"], "done");
    }

    // ── Fix gate F1: partial reports ──

    fn partial_report_body(lane_id: &str) -> Value {
        lane_body(
            lane_id,
            json!({
                "phase": "tests", "round": 1, "partial": true,
                "summary": {"changed": "Halfway.", "look_at": null, "flags": null},
            }),
        )
    }

    #[tokio::test]
    async fn report_partial_stays_working_no_reviewer_pick() {
        // F1: a partial report records progress without moving the task:
        // still working, same round, no reviewer picked, and the
        // reported action carries props.partial=true.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        let _ = call(&h, "GET", &format!("/api/relay/tasks?lane_id={lane_id}"), None, Some(&token))
            .await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/report"),
            Some(partial_report_body(&lane_id)),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["state"], "working");
        assert!(body["reviewer_lane_id"].is_null(), "{body}");
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["task"]["state"], "working");
        assert_eq!(view["task"]["round"], 1);
        let reported =
            view["history"].as_array().unwrap().iter().find(|a| a["kind"] == "reported").unwrap();
        assert_eq!(reported["props"]["partial"], true);
    }

    #[tokio::test]
    async fn report_full_after_partial_lands_in_review() {
        // F1: a full report after partials moves to in_review and picks
        // the reviewer, on the same round the partials kept.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        let _ = call(&h, "GET", &format!("/api/relay/tasks?lane_id={lane_id}"), None, Some(&token))
            .await;
        let (status, _) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/report"),
            Some(partial_report_body(&lane_id)),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/report"),
            Some(report_body(&lane_id)),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["state"], "in_review");
        assert_eq!(body["round"], 1);
        // Queue cutover: the review floats; the response names no reviewer.
        assert!(body.get("reviewer_lane_id").is_none(), "{body}");
    }

    #[tokio::test]
    async fn claim_review_refuses_author_second_claim_and_paused_lane() {
        // Queue cutover: a floating review is claimed by any live, unpaused,
        // non-author lane — once. The author is refused (422), a second
        // claimant finds it taken (409), a limit-paused lane cannot claim
        // (409).
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (holder, token) = register_contributor(&h, &coord.2).await;
        let (other, other_token) = register_contributor(&h, &coord.2).await;
        let (paused, paused_token) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &holder).await;
        let _ = call(&h, "GET", &format!("/api/relay/tasks?lane_id={holder}"), None, Some(&token))
            .await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/report"),
            Some(report_body(&holder)),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        // The author never reviews its own task.
        let (status, body) = claim_review(&h, &task_id, &holder, &token).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["error"], "relay_invalid");
        // A paused lane sits out.
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/limit_pause",
            Some(lane_body(&paused, json!({"scope": "daily"}))),
            Some(&paused_token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = claim_review(&h, &task_id, &paused, &paused_token).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
        // The first live claimant takes it; the next finds it taken.
        let (status, body) = claim_review(&h, &task_id, &other, &other_token).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = claim_review(&h, &task_id, &coord.0, &coord.1).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
        // The claim is visible on the task view as the reviewer.
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["task"]["reviewer"]["id"], other, "{view}");
        assert!(view["task"]["reviewer"]["code"].is_string(), "{view}");
    }

    // ── Fix gate F9: register guidance ──

    #[tokio::test]
    async fn register_returns_versioned_guidance() {
        // F9(a): every register carries a guidance block — a version plus
        // self-sufficient generic contract lines (TTL/cadence, poll paths,
        // report flow, re-offer/wait pickup, no-transcript rule).
        let h = harness().await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({"role": "coordinator", "family": "muse"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let guidance = &body["guidance"];
        assert_eq!(guidance["version"], "2", "{body}");
        let generic = guidance["generic"].as_str().unwrap();
        for line in ["300", "heartbeat", "tasks/wait", "report", "transcript", "claim_next"] {
            assert!(generic.contains(line), "generic lacks {line:?}: {generic}");
        }
    }

    // ── queue cutover (2.9): the claim loop over HTTP ──

    /// Plan a task into the pool (coordinator) and return its id.
    async fn pool_task(h: &Harness, coord: &(String, String, String), title: &str) -> String {
        let (status, body) = call(
            h,
            "POST",
            "/api/relay/tasks/plan",
            Some(lane_body(
                &coord.0,
                json!({"title": title, "phase": "tests", "repo_key": "github.com/o/r"}),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["task_id"].as_str().unwrap().to_string()
    }

    async fn claim_next(h: &Harness, lane_id: &str, token: &str) -> (StatusCode, Value) {
        call(
            h,
            "POST",
            "/api/relay/tasks/claim_next",
            Some(lane_body(lane_id, json!({}))),
            Some(token),
        )
        .await
    }

    async fn claim_task(
        h: &Harness,
        task_id: &str,
        lane_id: &str,
        token: &str,
    ) -> (StatusCode, Value) {
        call(
            h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/claim"),
            Some(lane_body(lane_id, json!({}))),
            Some(token),
        )
        .await
    }

    /// A triage item (person) for a run.
    async fn triage_item(h: &Harness) -> String {
        let (status, body) = call(
            h,
            "POST",
            "/relay/triage",
            Some(json!({"title": "Gap", "kind": "gap", "tags": []})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["item_id"].as_str().unwrap().to_string()
    }

    /// A queue row exactly as `/relay/queue` shows it, in `stage`, found by
    /// its item id.
    async fn queue_row(h: &Harness, stage: &str, item_id: &str) -> Value {
        let (status, queue) = call(h, "GET", "/relay/queue", None, None).await;
        assert_eq!(status, StatusCode::OK, "{queue}");
        queue[stage]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["item_id"] == item_id)
            .cloned()
            .unwrap_or_else(|| panic!("{item_id} not in {stage}: {queue}"))
    }

    fn item_event(action: &str, op: &str, stage: &str, id: &str, row: Option<Value>) -> Value {
        let mut data = row.unwrap_or_else(|| json!({}));
        data["op"] = json!(op);
        data["id"] = json!(id);
        data["stage"] = json!(stage);
        json!({"action": action, "entity": "item", "key": id, "data": data})
    }

    // ── #419: the queue's item ops and the ticketed backlog add ──

    /// A Jira board synced into a workspace, with its tickets: AUTH-1 (a
    /// bug, once called AUTH-OLD), AUTH-2 (no summary), AUTH-3 (removed).
    async fn synced_jira(h: &Harness) -> String {
        let ws: uuid::Uuid = sqlx_core::query_scalar::query_scalar(
            "insert into sensei.workspaces (name) values ('relay-ticket-ws') returning id",
        )
        .fetch_one(h.state.pg.pool())
        .await
        .unwrap();
        let tracker: uuid::Uuid = sqlx_core::query_scalar::query_scalar(
            "insert into sensei.trackers
               (workspace_id, kind, base_url, account, external_scope, board_ref, secret_service)
             values ($1, 'jira', $2, 'dev@example.com', 'AUTH', '42', 'svc') returning id",
        )
        .bind(ws)
        .bind(format!("https://h{}.atlassian.net", uuid::Uuid::new_v4().simple()))
        .fetch_one(h.state.pg.pool())
        .await
        .unwrap();
        for sql in [
            "insert into sensei.tracker_tasks (tracker_id, external_id, key, summary, issue_type)
             values ($1, '1', 'AUTH-1', 'Fix the login redirect', 'Bug')",
            "insert into sensei.tracker_tasks (tracker_id, external_id, key, summary)
             values ($1, '2', 'AUTH-2', null)",
            "insert into sensei.tracker_tasks (tracker_id, external_id, key, summary, removed_at)
             values ($1, '3', 'AUTH-3', 'Gone', now())",
            "insert into sensei.tracker_task_keys (task_id, key)
             select id, 'AUTH-OLD' from sensei.tracker_tasks where tracker_id = $1 and key = 'AUTH-1'",
        ] {
            sqlx_core::query::query(sql)
                .bind(tracker)
                .execute(h.state.pg.pool())
                .await
                .unwrap_or_else(|e| panic!("{sql}: {e}"));
        }
        ws.to_string()
    }

    async fn ticket_add(h: &Harness, key: &str) -> (StatusCode, Value) {
        call(
            h,
            "POST",
            "/relay/backlog",
            Some(json!({"ticket_provider": "jira", "ticket_key": key})),
            None,
        )
        .await
    }

    #[tokio::test]
    async fn a_ticket_joins_the_backlog_titled_from_its_synced_tracker() {
        // The title is the tracker's (D83: never invented); the kind its type.
        let h = harness().await;
        let ws = synced_jira(&h).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = ticket_add(&h, "AUTH-1").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let item = body["item_id"].as_str().unwrap().to_string();
        let row = queue_row(&h, "backlog", &item).await;
        assert_eq!(row["title"], "Fix the login redirect");
        assert_eq!(row["kind"], "bug");
        assert_eq!(row["workspace_id"], ws.as_str());
        assert_eq!(row["ticket"]["provider"], "jira");
        assert_eq!(row["ticket"]["key"], "AUTH-1");
        let added = serde_json::to_value(event_for_entity(&mut rx, "item").await).unwrap();
        assert_eq!(added, item_event("add", "backlogged", "backlog", &item, Some(row)));
        // Once open in the queue, the same ticket (by any key it had) is a conflict.
        for key in ["AUTH-1", "AUTH-OLD"] {
            let (status, body) = ticket_add(&h, key).await;
            assert_eq!(status, StatusCode::CONFLICT, "{key}: {body}");
        }
        // Not synced, removed from the tracker, or without a title: refused.
        for (key, want) in [
            ("AUTH-404", StatusCode::NOT_FOUND),
            ("AUTH-3", StatusCode::NOT_FOUND),
            ("AUTH-2", StatusCode::UNPROCESSABLE_ENTITY),
        ] {
            let (status, body) = ticket_add(&h, key).await;
            assert_eq!(status, want, "{key}: {body}");
        }
        let (status, body) = call(
            &h,
            "POST",
            "/relay/backlog",
            Some(json!({"ticket_provider": "linear", "ticket_key": "X-1"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }

    #[tokio::test]
    async fn a_queue_item_is_closed_and_leaves_the_queue() {
        let h = harness().await;
        let item = triage_item(&h).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = call(&h, "DELETE", &format!("/relay/items/{item}"), None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body, json!({"item_id": item, "state": "closed"}));
        let gone = serde_json::to_value(event_for_entity(&mut rx, "item").await).unwrap();
        assert_eq!(gone, item_event("remove", "closed", "triage", &item, None));
        assert_eq!(item_state(&h, &item).await, "closed");
        let (status, _) = call(&h, "DELETE", &format!("/relay/items/{item}"), None, None).await;
        assert_eq!(status, StatusCode::CONFLICT);
        // An item taken by a run is the run's: cancel the run to free it.
        let planned = triage_item(&h).await;
        draft_run(&h, &planned).await;
        let (status, _) = call(&h, "DELETE", &format!("/relay/items/{planned}"), None, None).await;
        assert_eq!(status, StatusCode::CONFLICT);
        let (status, _) =
            call(&h, "DELETE", "/relay/items/01931560-9000-7000-8000-000000000099", None, None)
                .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    async fn to_backlog(h: &Harness) -> String {
        let item = triage_item(h).await;
        let (status, body) =
            call(h, "POST", "/relay/backlog", Some(json!({"item_id": item})), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        item
    }

    async fn patch_item(h: &Harness, item: &str, body: Value) -> (StatusCode, Value) {
        call(h, "PATCH", &format!("/relay/items/{item}"), Some(body), None).await
    }

    #[tokio::test]
    async fn the_backlog_reorders_and_a_hand_added_title_edits() {
        let h = harness().await;
        let (a, b, c) = (to_backlog(&h).await, to_backlog(&h).await, to_backlog(&h).await);
        let mut rx = h.state.event_tx.subscribe();
        // C to the top: the rest move down one, in their order.
        let (status, body) = patch_item(&h, &c, json!({"position": 1})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (_, queue) = call(&h, "GET", "/relay/queue", None, None).await;
        let order: Vec<&str> = queue["backlog"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["item_id"].as_str().unwrap())
            .collect();
        assert_eq!(order, vec![c.as_str(), a.as_str(), b.as_str()], "{queue}");
        let positions: Vec<i64> = queue["backlog"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["position"].as_i64().unwrap())
            .collect();
        assert_eq!(positions, vec![1, 2, 3]);
        // Every row that moved rides the stream with its new row.
        let mut moved = Vec::new();
        for _ in 0..3 {
            let event = serde_json::to_value(event_for_entity(&mut rx, "item").await).unwrap();
            assert_eq!(event["data"]["op"], "moved", "{event}");
            let id = event["data"]["id"].as_str().unwrap().to_string();
            assert_eq!(
                event,
                item_event(
                    "add",
                    "moved",
                    "backlog",
                    &id,
                    Some(queue_row(&h, "backlog", &id).await)
                )
            );
            moved.push(id);
        }
        moved.sort();
        let mut want = vec![a.clone(), b.clone(), c.clone()];
        want.sort();
        assert_eq!(moved, want);
        // A hand-added item's title edits; the row rides the stream.
        let (status, body) = patch_item(&h, &a, json!({"title": "Sharper title"})).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(queue_row(&h, "backlog", &a).await["title"], "Sharper title");
        let edited = serde_json::to_value(event_for_entity(&mut rx, "item").await).unwrap();
        assert_eq!(edited["data"]["op"], "edited", "{edited}");
        // Refusals: nothing to change, an empty title, a position past the end
        // or below 1, a triage item's position, a ticket's title (the
        // tracker's), an unknown item.
        let triage = triage_item(&h).await;
        let ws = synced_jira(&h).await;
        let _ = ws;
        let (_, body) = ticket_add(&h, "AUTH-1").await;
        let ticketed = body["item_id"].as_str().unwrap().to_string();
        for (case, item, body, want) in [
            ("nothing", a.clone(), json!({}), StatusCode::UNPROCESSABLE_ENTITY),
            ("empty title", a.clone(), json!({"title": " "}), StatusCode::UNPROCESSABLE_ENTITY),
            ("position 0", a.clone(), json!({"position": 0}), StatusCode::UNPROCESSABLE_ENTITY),
            ("past the end", a.clone(), json!({"position": 9}), StatusCode::UNPROCESSABLE_ENTITY),
            ("triage position", triage.clone(), json!({"position": 1}), StatusCode::CONFLICT),
            ("ticket title", ticketed.clone(), json!({"title": "Mine"}), StatusCode::CONFLICT),
            (
                "unknown",
                "01931560-9000-7000-8000-000000000099".to_string(),
                json!({"title": "x"}),
                StatusCode::NOT_FOUND,
            ),
        ] {
            let (status, out) = patch_item(&h, &item, body).await;
            assert_eq!(status, want, "{case}: {out}");
        }
    }

    #[tokio::test]
    async fn queue_writes_ride_the_stream_as_item_rows() {
        // #418: each queue write is confirmed by the item events it causes —
        // the row added to triage; moved to the backlog (out of triage, into
        // the backlog with its row); taken into a sprint (out of the queue).
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let mut rx = h.state.event_tx.subscribe();
        let item = triage_item(&h).await;
        let added = serde_json::to_value(event_for_entity(&mut rx, "item").await).unwrap();
        let row = queue_row(&h, "triage", &item).await;
        assert_eq!(added, item_event("add", "triaged", "triage", &item, Some(row)));
        let (status, body) =
            call(&h, "POST", "/relay/backlog", Some(json!({"item_id": item})), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let out = serde_json::to_value(event_for_entity(&mut rx, "item").await).unwrap();
        let into = serde_json::to_value(event_for_entity(&mut rx, "item").await).unwrap();
        assert_eq!(out, item_event("remove", "backlogged", "triage", &item, None));
        let row = queue_row(&h, "backlog", &item).await;
        assert_eq!(into, item_event("add", "backlogged", "backlog", &item, Some(row)));
        let run = json!({
            "title": "Sprint 1", "goal": "Ship", "item_ids": [item],
            "repo_key": "github.com/o/r", "config": {"auto_merge": false}, "start": true,
        });
        let (status, body) = call(&h, "POST", "/relay/runs", Some(run), None).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["crew_id"], coord.2);
        let planned = serde_json::to_value(event_for_entity(&mut rx, "item").await).unwrap();
        assert_eq!(planned, item_event("remove", "planned", "backlog", &item, None));
    }

    fn task_op(event: &sensei_model::model::events::StateEvent) -> (String, String, String) {
        (
            event.entity.clone(),
            event.data["op"].as_str().unwrap_or("").to_string(),
            event.data["task_id"].as_str().unwrap_or("").to_string(),
        )
    }

    #[tokio::test]
    async fn a_critical_host_refuses_claims_with_503() {
        // #444 §10.1: the claim gate holds at the endpoint — simulated here,
        // since the test host's real disk must not decide the outcome.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (a, token_a) = register_contributor(&h, &coord.2).await;
        let _full = sensei_engine::tasks::relay_health::test_probe::set((Some(1), None));
        let (status, body) = claim_next(&h, &a, &token_a).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert_eq!(body["error"], "relay_host_disk_exhausted");
    }

    #[tokio::test]
    async fn claim_next_answers_review_then_task_then_none_with_the_design_shape() {
        // §6.3: a ready task comes back as the task shape, a floating review
        // as the review shape, nothing as `none`; each claim is announced.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (a, token_a) = register_contributor(&h, &coord.2).await;
        let (b, token_b) = register_contributor(&h, &coord.2).await;
        let task_id = pool_task(&h, &coord, "Wire it").await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = claim_next(&h, &a, &token_a).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["claim_type"], "task");
        let task = &body["task"];
        assert_eq!(task["id"], task_id);
        assert_eq!(task["title"], "Wire it");
        assert_eq!(task["phase"], "tests");
        assert_eq!(task["round"], 1);
        assert_eq!(task["deps_status"], "satisfied");
        assert_eq!(task["unmet_deps"], json!([]));
        assert!(task["owned_paths"].is_array() && task["acceptance"].is_array(), "{task}");
        assert_eq!(
            task_op(&next_event(&mut rx).await),
            ("task".into(), "claim".into(), task_id.clone())
        );
        // A reports: the review floats; B takes it as the review shape.
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/report"),
            Some(report_body(&a)),
            Some(&token_a),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = claim_next(&h, &b, &token_b).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["claim_type"], "review");
        let review = &body["task"];
        assert_eq!(review["id"], task_id);
        assert_eq!(review["title"], "Wire it");
        assert!(review["author_lane_code"].is_string(), "{review}");
        assert_eq!(review["phase"], "tests");
        assert_eq!(review["round"], 1);
        assert_eq!(review["summary"], "Wired it.");
        assert_eq!(review["branch"], "lane/l2");
        // B holds the review and nothing else is claimable: none.
        let (status, body) = claim_next(&h, &b, &token_b).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["claim_type"], "none");
        assert!(body["task"].is_null(), "{body}");
    }

    #[tokio::test]
    async fn claim_task_by_id_and_release_back_to_the_pool() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (a, token_a) = register_contributor(&h, &coord.2).await;
        let (b, token_b) = register_contributor(&h, &coord.2).await;
        let first = pool_task(&h, &coord, "First").await;
        let second = pool_task(&h, &coord, "Second").await;
        let (status, body) = claim_task(&h, &second, &a, &token_a).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["claim_type"], "task");
        assert_eq!(body["task"]["id"], second);
        assert_eq!(body["task"]["deps_status"], "satisfied");
        // A busy lane takes no second task.
        let (status, body) = claim_task(&h, &first, &a, &token_a).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        // Release: back to the pool, the reason on the row, announced; B
        // takes it.
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{second}/release"),
            Some(lane_body(&a, json!({"reason": "Blocked on the schema."}))),
            Some(&token_a),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["task_id"], second);
        assert_eq!(body["kind"], "task");
        assert_eq!(body["state"], "ready");
        assert_eq!(
            task_op(&next_event(&mut rx).await),
            ("task".into(), "release".into(), second.clone())
        );
        let (status, body) = claim_task(&h, &second, &b, &token_b).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{second}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        let kinds: Vec<&str> =
            view["history"].as_array().unwrap().iter().filter_map(|a| a["kind"].as_str()).collect();
        assert!(kinds.contains(&"claimed") && kinds.contains(&"released"), "{kinds:?}");
    }

    #[tokio::test]
    async fn checkpoint_saves_in_turn_progress_and_answers_checkpointed_at() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let mut rx = h.state.event_tx.subscribe();
        let save = json!({
            "current_step": "running clippy",
            "notes": "Three warnings left.",
            "steps": [
                {"key": "ddl", "title": "Apply the schema", "state": "done"},
                {"key": "clippy", "title": "Run clippy", "state": "open"},
            ],
        });
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/checkpoint"),
            Some(lane_body(&holder, save.clone())),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["task_id"], task_id);
        assert!(body["checkpointed_at"].is_string(), "{body}");
        // #418: each step lands as a step event carrying the stored step, so the
        // screen applies it without re-reading; then the task notification.
        for (key, state) in [("ddl", "done"), ("clippy", "open")] {
            let step = next_event(&mut rx).await;
            assert_eq!(step.entity, "step", "{:?}", step.data);
            assert_eq!(serde_json::to_value(&step.action).unwrap(), "add");
            assert_eq!(step.data["task_id"], task_id);
            assert_eq!(step.data["step"]["key"], key);
            assert_eq!(step.data["step"]["state"], state);
            assert!(step.data["step"]["updated_at"].is_string(), "{:?}", step.data);
        }
        assert_eq!(
            task_op(&next_event(&mut rx).await),
            ("task".into(), "checkpoint".into(), task_id.clone())
        );
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        let steps = view["steps"].as_array().unwrap();
        assert!(steps.iter().any(|s| s["key"] == "ddl" && s["state"] == "done"), "{view}");
        assert!(steps.iter().any(|s| s["key"] == "clippy" && s["state"] == "open"), "{view}");
        // Only the holder saves.
        let (other, other_token) = register_contributor(&h, &coord.2).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/checkpoint"),
            Some(lane_body(&other, save)),
            Some(&other_token),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    }

    #[tokio::test]
    async fn now_lane_task_reads_its_current_step_and_step_counts() {
        // #418: the Now lane row says where the holder is — the checkpoint's
        // current step and the checklist's settled/total counts (done and
        // skipped are settled). Nothing reported reads null, never a guess.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let lane_task = |now: &Value| {
            now["lanes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|l| l["task"]["id"] == task_id)
                .map(|l| l["task"].clone())
                .expect("the holder's lane carries the task")
        };
        let (status, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{now}");
        let task = lane_task(&now);
        assert_eq!(task["current_step"], Value::Null, "{task}");
        assert_eq!(task["steps_done"], 0, "{task}");
        assert_eq!(task["steps_total"], 1, "{task}");
        let save = json!({
            "current_step": "running clippy",
            "steps": [
                {"key": "ddl", "title": "Apply the schema", "state": "done"},
                {"key": "lint", "title": "Lint", "state": "skipped", "reason": "clippy covers it"},
            ],
        });
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/checkpoint"),
            Some(lane_body(&holder, save)),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        let task = lane_task(&now);
        assert_eq!(task["current_step"], "running clippy", "{task}");
        assert_eq!(task["steps_done"], 2, "{task}");
        assert_eq!(task["steps_total"], 3, "{task}");
    }

    #[tokio::test]
    async fn limit_resume_ends_a_pause_early_and_emits_resumed() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane, token) = register_contributor(&h, &coord.2).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/limit_pause",
            Some(lane_body(&lane, json!({"scope": "daily"}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/limit_resume",
            Some(lane_body(&lane, json!({}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["resumed"], true);
        let event = next_event(&mut rx).await;
        assert_eq!(event.entity, "lane");
        assert_eq!(event.data["op"], "resumed");
        assert_eq!(event.data["reason"], "limit_pause_ended");
        assert_eq!(event.data["lane_id"], lane);
        // Not paused: nothing to end, nothing announced.
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/limit_resume",
            Some(lane_body(&lane, json!({}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["resumed"], false);
        let quiet = tokio::time::timeout(std::time::Duration::from_millis(200), rx.recv()).await;
        assert!(quiet.is_err(), "no second event: {quiet:?}");
    }

    #[tokio::test]
    async fn queue_lists_the_crews_claimable_work_read_only() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (a, token_a) = register_contributor(&h, &coord.2).await;
        let t1 = pool_task(&h, &coord, "One").await;
        let t2 = pool_task(&h, &coord, "Two").await;
        // A works and reports t1: a floating review beside a ready task.
        let (status, body) = claim_task(&h, &t1, &a, &token_a).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{t1}/report"),
            Some(report_body(&a)),
            Some(&token_a),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) =
            call(&h, "GET", &format!("/api/relay/queue?lane_id={a}"), None, Some(&token_a)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let queue = body["queue"].as_array().unwrap();
        assert_eq!(queue.len(), 2, "{queue:?}");
        let review = queue.iter().find(|q| q["task_id"] == t1).unwrap();
        assert_eq!(review["claim_eligibility"], "review_floating");
        assert_eq!(review["state"], "in_review");
        assert_eq!(review["author_lane_id"], a);
        let ready = queue.iter().find(|q| q["task_id"] == t2).unwrap();
        assert_eq!(ready["claim_eligibility"], "ready_unblocked");
        assert_eq!(ready["unmet_deps"], json!([]));
        assert_eq!(ready["title"], "Two");
        assert_eq!(ready["phase"], "tests");
        // Reading claimed nothing: A (its own report is not its to review)
        // takes t2 as a task.
        let (status, body) = claim_next(&h, &a, &token_a).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["claim_type"], "task");
        assert_eq!(body["task"]["id"], t2);
        // Another crew's lane sees its own, empty queue.
        let other = register_coordinator(&h).await;
        let (status, body) =
            call(&h, "GET", &format!("/api/relay/queue?lane_id={}", other.0), None, Some(&other.1))
                .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["queue"], json!([]));
    }

    /// #418: a run event carries the run's band row exactly as `/relay/now`
    /// shows it, named by `id` so the screen applies it in place.
    async fn assert_carries_run_row(h: &Harness, data: &Value, run_id: &str) {
        let (status, now) = call(h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{now}");
        let row = now["runs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["run_id"] == run_id)
            .unwrap_or_else(|| panic!("run {run_id} not in the band: {now}"));
        for (key, value) in row.as_object().unwrap() {
            assert_eq!(&data[key], value, "{key} in {data}");
        }
        assert_eq!(data["id"], run_id, "{data}");
    }

    #[tokio::test]
    async fn create_run_is_201_with_task0_and_emits_run_created() {
        let h = harness().await;
        let item_id = triage_item(&h).await;
        let run_body = json!({
            "title": "Sprint 1", "goal": "Ship the queue", "item_ids": [item_id],
            "repo_key": "github.com/o/r", "config": {"auto_merge": false}, "start": true,
        });
        // No active crew: nothing to run in.
        let (status, body) = call(&h, "POST", "/relay/runs", Some(run_body.clone()), None).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_no_active_crew");
        let coord = register_coordinator(&h).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = call(&h, "POST", "/relay/runs", Some(run_body), None).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["status"], "planning");
        assert_eq!(body["crew_id"], coord.2);
        let run_id = body["run_id"].as_str().unwrap().to_string();
        let task0 = body["planning_task_id"].as_str().unwrap().to_string();
        assert_ne!(run_id, task0);
        let event = next_event(&mut rx).await;
        assert_eq!(event.entity, "run");
        assert_eq!(event.data["op"], "created");
        assert_eq!(event.data["run_id"], run_id);
        assert_eq!(event.data["crew_id"], coord.2);
        assert_carries_run_row(&h, &event.data, &run_id).await;
        // Task 0 waits in the pool for a claim.
        let (lane, token) = register_contributor(&h, &coord.2).await;
        let (status, body) = claim_next(&h, &lane, &token).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["claim_type"], "task");
        assert_eq!(body["task"]["id"], task0);
        assert_eq!(body["task"]["phase"], "planning");
        // An unknown config knob is a caller bug (F11).
        let (status, body) = call(
            &h,
            "POST",
            "/relay/runs",
            Some(json!({"title": "S", "goal": "G", "item_ids": [], "config": {"bogus": 1}})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }

    // ── #419: draft → start → cancel (design 2026-11-12 §2d; the run journey) ──

    async fn draft_run(h: &Harness, item_id: &str) -> String {
        let (status, body) = call(
            h,
            "POST",
            "/relay/runs",
            Some(json!({"title": "Sprint 1", "goal": "Ship", "item_ids": [item_id],
                        "repo_key": "github.com/o/r"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["status"], "draft", "{body}");
        body["run_id"].as_str().unwrap().to_string()
    }

    async fn run_verb(h: &Harness, run_id: &str, verb: &str) -> (StatusCode, Value) {
        call(h, "POST", &format!("/relay/runs/{run_id}/{verb}"), Some(json!({})), None).await
    }

    async fn item_state(h: &Harness, item_id: &str) -> String {
        sqlx_core::query_scalar::query_scalar(
            "select state::text from relay.items where id = $1::uuid",
        )
        .bind(item_id)
        .fetch_one(h.state.pg.pool())
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn a_run_is_drafted_with_its_items_and_no_crew_or_task0() {
        // The journey's first step: no crew yet, so the run waits as a draft.
        let h = harness().await;
        let item = triage_item(&h).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = call(
            &h,
            "POST",
            "/relay/runs",
            Some(json!({"title": "Sprint 1", "goal": "Ship", "item_ids": [item],
                        "repo_key": "github.com/o/r"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        assert_eq!(body["status"], "draft");
        assert_eq!(body["crew_id"], Value::Null);
        assert_eq!(body["planning_task_id"], Value::Null);
        let run_id = body["run_id"].as_str().unwrap().to_string();
        let tasks: i64 = sqlx_core::query_scalar::query_scalar(
            "select count(*) from relay.tasks where run_id = $1::uuid",
        )
        .bind(&run_id)
        .fetch_one(h.state.pg.pool())
        .await
        .unwrap();
        assert_eq!(tasks, 0, "a draft mints no Task 0");
        // Its items are taken for it: they leave the queue.
        assert_eq!(item_state(&h, &item).await, "planned");
        let event = event_for_entity(&mut rx, "run").await;
        assert_eq!(event.data["op"], "drafted", "{:?}", event.data);
        assert_eq!(event.data["run_id"], run_id.as_str());
        assert_eq!(event.data["crew_id"], Value::Null);
        // Not on Now's band until it starts.
        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert!(now["runs"].as_array().unwrap().iter().all(|r| r["run_id"] != run_id.as_str()));
    }

    #[tokio::test]
    async fn start_binds_the_active_crew_and_mints_task0() {
        let h = harness().await;
        let item = triage_item(&h).await;
        let run_id = draft_run(&h, &item).await;
        let coord = register_coordinator(&h).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) =
            call(&h, "POST", &format!("/relay/runs/{run_id}/start"), Some(json!({})), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["run_id"], run_id.as_str());
        assert_eq!(body["status"], "planning");
        assert_eq!(body["crew_id"], coord.2);
        let task0 = body["planning_task_id"].as_str().unwrap().to_string();
        let event = event_for_entity(&mut rx, "run").await;
        assert_eq!(event.data["op"], "started", "{:?}", event.data);
        assert_carries_run_row(&h, &event.data, &run_id).await;
        // Task 0 waits in the pool, under the run's repository.
        let (lane, token) = register_contributor(&h, &coord.2).await;
        let (status, body) = claim_next(&h, &lane, &token).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["task"]["id"], task0);
        assert_eq!(body["task"]["phase"], "planning");
        assert_eq!(body["task"]["repo_key"], "github.com/o/r", "{body}");
        // Started once: a second start is refused.
        let (status, body) =
            call(&h, "POST", &format!("/relay/runs/{run_id}/start"), Some(json!({})), None).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
    }

    #[tokio::test]
    async fn start_needs_a_crew_with_a_live_lane() {
        let h = harness().await;
        let item = triage_item(&h).await;
        let run_id = draft_run(&h, &item).await;
        // No crew at all.
        let (status, body) = run_verb(&h, &run_id, "start").await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        // A crew whose only lane stopped answering.
        let coord = register_coordinator(&h).await;
        sqlx_core::query::query(
            "update relay.leases set expires_at = current_timestamp - interval '1 minute'
             where lane_id = $1::uuid and kind = 'lane'",
        )
        .bind(&coord.0)
        .execute(h.state.pg.pool())
        .await
        .unwrap();
        let (status, body) = run_verb(&h, &run_id, "start").await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert!(body["message"].as_str().unwrap().contains("live lane"), "{body}");
        // Still a draft; unknown runs are not found.
        let (status, body) = call(
            &h,
            "POST",
            "/relay/runs/01931560-9000-7000-8000-000000000099/start",
            Some(json!({})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }

    #[tokio::test]
    async fn cancelling_a_draft_gives_its_items_back_to_the_backlog() {
        let h = harness().await;
        let item = triage_item(&h).await;
        let run_id = draft_run(&h, &item).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) =
            call(&h, "POST", &format!("/relay/runs/{run_id}/cancel"), Some(json!({})), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "cancelled");
        assert_eq!(item_state(&h, &item).await, "backlog");
        let event = event_for_entity(&mut rx, "run").await;
        assert_eq!(event.data["op"], "cancelled", "{:?}", event.data);
        // The item is back on the backlog list, with its row.
        let back = serde_json::to_value(event_for_entity(&mut rx, "item").await).unwrap();
        let row = queue_row(&h, "backlog", &item).await;
        assert_eq!(back, item_event("add", "backlogged", "backlog", &item, Some(row)));
        // Cancelled is final.
        for verb in ["cancel", "start"] {
            let (status, body) =
                call(&h, "POST", &format!("/relay/runs/{run_id}/{verb}"), Some(json!({})), None)
                    .await;
            assert_eq!(status, StatusCode::CONFLICT, "{verb}: {body}");
        }
    }

    #[tokio::test]
    async fn cancelling_a_started_run_cancels_its_open_tasks() {
        // The person may stop a run at any time, a lane on its task or not.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let item = triage_item(&h).await;
        let run_id = draft_run(&h, &item).await;
        let (status, body) =
            call(&h, "POST", &format!("/relay/runs/{run_id}/start"), Some(json!({})), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let task0 = body["planning_task_id"].as_str().unwrap().to_string();
        let (lane, token) = register_contributor(&h, &coord.2).await;
        let (status, _) = claim_next(&h, &lane, &token).await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) =
            call(&h, "POST", &format!("/relay/runs/{run_id}/cancel"), Some(json!({})), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task0}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["task"]["state"], "cancelled", "{view}");
        assert_eq!(item_state(&h, &item).await, "backlog");
        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert!(now["runs"].as_array().unwrap().iter().all(|r| r["run_id"] != run_id.as_str()));
        // The lane is free again: its lane row holds no task.
        assert_eq!(now_lane(&h, &lane).await["task"], Value::Null);
    }

    // ── #419: the run list and one run (CONTRACT §1i, §3k) ──

    #[tokio::test]
    async fn runs_list_the_open_ones_and_the_ended_ones_with_their_delete_date() {
        // Open: draft, planning, active. Ended (the past runs): completed or
        // cancelled, each deleted 30 days after it ended.
        let h = harness().await;
        let draft = draft_run(&h, &triage_item(&h).await).await;
        let cancelled = draft_run(&h, &triage_item(&h).await).await;
        let (status, _) = run_verb(&h, &cancelled, "cancel").await;
        assert_eq!(status, StatusCode::OK);
        let completed = draft_run(&h, &triage_item(&h).await).await;
        sqlx_core::query::query(
            "update relay.runs set state = 'completed',
                    completed_at = timestamptz '2026-11-01T10:00:00Z'
             where id = $1::uuid",
        )
        .bind(&completed)
        .execute(h.state.pg.pool())
        .await
        .unwrap();
        let (status, body) = call(&h, "GET", "/relay/runs", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let ids = |key: &str| -> Vec<String> {
            body[key]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["id"].as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(ids("active"), vec![draft.clone()], "{body}");
        let mut ended = ids("archived");
        ended.sort();
        let mut want = vec![cancelled.clone(), completed.clone()];
        want.sort();
        assert_eq!(ended, want, "{body}");
        let row = |key: &str, id: &str| {
            body[key].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap().clone()
        };
        let done = row("archived", &completed);
        assert_eq!(done["state"], "completed");
        assert_eq!(done["title"], "Sprint 1");
        assert!(
            done["delete_after"].as_str().unwrap().starts_with("2026-12-01T10:00:00"),
            "30 days after it completed: {done}"
        );
        let stopped = row("archived", &cancelled);
        assert_eq!(stopped["state"], "cancelled");
        assert!(stopped["completed_at"].is_string(), "cancel stamps when it ended: {stopped}");
        assert!(stopped["delete_after"].is_string(), "{stopped}");
        let open = row("active", &draft);
        assert_eq!(open["state"], "draft");
        assert_eq!(open["delete_after"], Value::Null);
        assert_eq!(open["crew_id"], Value::Null);
        assert_eq!((open["total_tasks"].as_i64(), open["done_tasks"].as_i64()), (Some(0), Some(0)));
    }

    #[tokio::test]
    async fn one_run_shows_its_tasks_by_state_with_lane_and_steps_and_its_members() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let run_id = draft_run(&h, &triage_item(&h).await).await;
        let (status, body) = run_verb(&h, &run_id, "start").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let task0 = body["planning_task_id"].as_str().unwrap().to_string();
        let (lane, token) = register_contributor(&h, &coord.2).await;
        let (status, _) = claim_next(&h, &lane, &token).await;
        assert_eq!(status, StatusCode::OK);
        let save = json!({"current_step": "Reading the items", "steps": [
            {"key": "read", "title": "Read the items", "state": "done"},
            {"key": "plan", "title": "Write the plan", "state": "open"},
        ]});
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task0}/checkpoint"),
            Some(lane_body(&lane, save)),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, run) = call(&h, "GET", &format!("/relay/runs/{run_id}"), None, None).await;
        assert_eq!(status, StatusCode::OK, "{run}");
        assert_eq!(run["run"]["id"], run_id.as_str());
        assert_eq!(run["run"]["state"], "planning");
        assert_eq!(run["run"]["crew_id"], coord.2);
        assert_eq!(run["run"]["total_tasks"], 1);
        let working =
            run["tasks_by_state"]["working"].as_array().unwrap_or_else(|| panic!("{run}"));
        assert_eq!(working.len(), 1, "{run}");
        let task = &working[0];
        assert_eq!(task["id"], task0.as_str());
        assert_eq!(task["phase"], "planning");
        assert_eq!(task["lane"]["id"], lane.as_str());
        assert_codename(&task["lane"]["suggested_name"]);
        assert_eq!((task["steps_done"].as_i64(), task["steps_total"].as_i64()), (Some(1), Some(2)));
        assert_eq!(task["current_step"], "Reading the items");
        // Only states that hold a task appear.
        assert_eq!(run["tasks_by_state"].as_object().unwrap().len(), 1, "{run}");
        // The members: the crew's lanes on this run, each named.
        let members = run["members"].as_array().unwrap();
        let ids: Vec<&str> = members.iter().map(|m| m["id"].as_str().unwrap()).collect();
        assert!(ids.contains(&lane.as_str()) && ids.contains(&coord.0.as_str()), "{run}");
        for m in members {
            assert_codename(&m["suggested_name"]);
            assert!(m["role"].is_string() && m["code"].is_string(), "{m}");
        }
        let (status, body) =
            call(&h, "GET", "/relay/runs/01931560-9000-7000-8000-000000000099", None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }

    // ── #419: the person closes a crew (CONTRACT §3k: lanes released) ──

    async fn person_close(h: &Harness, crew_id: &str) -> (StatusCode, Value) {
        call(h, "POST", &format!("/relay/crews/{crew_id}/close"), Some(json!({})), None).await
    }

    #[tokio::test]
    async fn the_person_closes_a_crew_and_its_lanes_leave_now() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane, token) = register_contributor(&h, &coord.2).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = person_close(&h, &coord.2).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body, json!({"crew_id": coord.2, "status": "closed"}));
        // Each lane leaves Now on the stream, named by its id.
        let mut removed = Vec::new();
        while removed.len() < 2 {
            let event = event_for_entity(&mut rx, "lane").await;
            assert_eq!(
                serde_json::to_value(&event.action).unwrap(),
                json!("remove"),
                "{:?}",
                event.data
            );
            removed.push(event.data["id"].as_str().unwrap().to_string());
        }
        removed.sort();
        let mut want = vec![coord.0.clone(), lane.clone()];
        want.sort();
        assert_eq!(removed, want);
        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(now["lanes"].as_array().unwrap().len(), 0, "{now}");
        // Released: the session takes no more work.
        let (status, body) = claim_next(&h, &lane, &token).await;
        assert!(status.is_client_error(), "{status}: {body}");
        // Closing a closed crew is a no-op; an unknown crew is not found.
        let (status, _) = person_close(&h, &coord.2).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = person_close(&h, "01931560-9000-7000-8000-000000000099").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_crew_with_an_open_run_does_not_close() {
        // The run is stopped first, so closing never strands its tasks.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let run_id = draft_run(&h, &triage_item(&h).await).await;
        let (status, _) = run_verb(&h, &run_id, "start").await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = person_close(&h, &coord.2).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert!(body["message"].as_str().unwrap().contains("open run"), "{body}");
        let (status, _) = run_verb(&h, &run_id, "cancel").await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = person_close(&h, &coord.2).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    #[tokio::test]
    async fn approving_task0_emits_unpack_and_run_activated() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (a, token_a) = register_contributor(&h, &coord.2).await;
        let (b, token_b) = register_contributor(&h, &coord.2).await;
        let item_id = triage_item(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            "/relay/runs",
            Some(json!({
                "title": "Sprint 1", "goal": "Ship", "item_ids": [item_id],
                "repo_key": "github.com/o/r", "config": {"auto_merge": false}, "start": true,
            })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let run_id = body["run_id"].as_str().unwrap().to_string();
        let task0 = body["planning_task_id"].as_str().unwrap().to_string();
        let (status, body) = claim_next(&h, &a, &token_a).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["task"]["id"], task0);
        let plan = json!({"tasks": [
            {"key": "t1", "title": "Apply schema deltas", "phase": "impl",
             "owned_paths": ["database/ddl/table/relay/runs.ddl"],
             "acceptance": ["psql -f runs.ddl succeeds"], "deps": []},
            {"key": "t2", "title": "Add claim handlers", "phase": "impl",
             "owned_paths": ["crates/senseid/src/api/handlers/relay.rs"],
             "acceptance": ["cargo check succeeds"], "deps": ["t1"]},
        ]});
        let report = lane_body(
            &a,
            json!({
                "phase": "planning", "round": 1,
                "summary": {"changed": "Planned the sprint."},
                "report_md": format!("Plan:\n\n```json\n{plan}\n```\n"),
            }),
        );
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task0}/report"),
            Some(report),
            Some(&token_a),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = claim_review(&h, &task0, &b, &token_b).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task0}/review"),
            Some(lane_body(&b, json!({"verdict": "approved", "summary": "Sound."}))),
            Some(&token_b),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["state"], "done");
        let mut seen = Vec::new();
        for _ in 0..3 {
            let event = next_event(&mut rx).await;
            seen.push((event.entity.clone(), event.data.clone()));
        }
        assert!(
            seen.iter().any(|(entity, data)| entity == "task"
                && data["op"] == "unpack"
                && data["task_id"] == task0),
            "{seen:?}"
        );
        let activated = seen
            .iter()
            .find(|(entity, data)| entity == "run" && data["op"] == "activated")
            .map(|(_, data)| data.clone())
            .unwrap_or_else(|| panic!("no run/activated: {seen:?}"));
        assert_eq!(activated["run_id"], run_id);
        assert_eq!(activated["crew_id"], coord.2);
        assert_carries_run_row(&h, &activated, &run_id).await;
        let (status, body) =
            call(&h, "GET", &format!("/api/relay/queue?lane_id={a}"), None, Some(&token_a)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["queue"].as_array().unwrap().len(), 2, "{body}");
    }

    #[tokio::test]
    async fn register_defaults_role_to_contributor_and_keeps_suggested_name() {
        // #402: no role means contributor; no crew_id joins the single
        // active crew; the suggested name is the lane's title.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({"family": "claude-code", "suggested_name": "worker-alpha"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["crew_id"], coord.2);
        assert_eq!(body["lane_title"], "worker-alpha");
        // A contributor: planning is the coordinator's.
        let lane = body["lane_id"].as_str().unwrap().to_string();
        let token = body["lane_token"].as_str().unwrap().to_string();
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/tasks/plan",
            Some(lane_body(&lane, json!({"title": "T", "phase": "tests"}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    }

    // ── #419: codenames (lanes.md §16; CONTRACT §1h) ──

    fn assert_codename(name: &Value) {
        let name = name.as_str().unwrap_or_else(|| panic!("a codename: {name}"));
        let (colour, star) = name.split_once('-').unwrap_or_else(|| panic!("colour-star: {name}"));
        assert!(sensei_relay::CODENAME_COLOURS.contains(&colour), "{name}");
        assert!(sensei_relay::CODENAME_STARS.contains(&star), "{name}");
    }

    #[tokio::test]
    async fn register_mints_a_codename_when_the_lane_offers_none() {
        // The broker names every lane; two lanes of a crew never share one.
        // The title is unchanged: the codename is the "who", not the title.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let mut names = Vec::new();
        for _ in 0..3 {
            let (status, body) = call(
                &h,
                "POST",
                "/api/relay/register",
                Some(json!({"family": "claude-code", "crew_id": coord.2})),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_codename(&body["suggested_name"]);
            assert!(body["lane_title"].as_str().unwrap().ends_with(" · claude-code"), "{body}");
            names.push(body["suggested_name"].as_str().unwrap().to_string());
        }
        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        let coordinator = now["lanes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["id"] == coord.0.as_str())
            .unwrap_or_else(|| panic!("coordinator in now: {now}"));
        assert_codename(&coordinator["suggested_name"]);
        names.push(coordinator["suggested_name"].as_str().unwrap().to_string());
        let mut unique = names.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), names.len(), "{names:?}");
    }

    #[tokio::test]
    async fn an_offered_name_is_kept_and_answered_back() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({"family": "muse", "crew_id": coord.2, "suggested_name": "Gold Antares"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["suggested_name"], "Gold Antares");
    }

    #[tokio::test]
    async fn the_task_view_names_its_lanes_by_codename() {
        // task.lane and lanes[] carry the codename, as the now rows do.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, _) = working_task(&h, &coord).await;
        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        let name_in_now = |id: &str| {
            now["lanes"].as_array().unwrap().iter().find(|l| l["id"] == id).unwrap()
                ["suggested_name"]
                .clone()
        };
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_codename(&view["task"]["lane"]["suggested_name"]);
        assert_eq!(view["task"]["lane"]["suggested_name"], name_in_now(&holder), "{view}");
        for lane in view["lanes"].as_array().unwrap() {
            assert_codename(&lane["suggested_name"]);
            assert_eq!(lane["suggested_name"], name_in_now(lane["id"].as_str().unwrap()));
        }
    }

    #[tokio::test]
    async fn wait_query_refuses_unknown_keys_and_takes_timeout_seconds() {
        // F11/#404: a misspelt query key is refused, never ignored; the
        // hold takes seconds as well as milliseconds.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane, token) = register_contributor(&h, &coord.2).await;
        let (status, _) = call(
            &h,
            "GET",
            &format!("/api/relay/tasks/wait?lane_id={lane}&timeout_ms=10&bogus=1"),
            None,
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = call(
            &h,
            "GET",
            &format!("/api/relay/tasks?lane_id={lane}&bogus=1"),
            None,
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let start = std::time::Instant::now();
        let (status, body) = call(
            &h,
            "GET",
            &format!("/api/relay/tasks/wait?lane_id={lane}&timeout_seconds=1"),
            None,
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "timeout_seconds bounds the hold: {:?}",
            start.elapsed()
        );
    }

    #[tokio::test]
    async fn wait_for_task_holds_a_waiter_row_while_waiting_and_drops_it_after() {
        // F06: the hold is a row in relay.lane_waiters for its duration.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane, token) = register_contributor(&h, &coord.2).await;
        let app = h.app.clone();
        let (lane2, token2) = (lane.clone(), token.clone());
        let waiting = tokio::spawn(async move {
            let req = Request::builder()
                .method("GET")
                .uri(format!("/api/relay/tasks/wait?lane_id={lane2}&timeout_ms=1500"))
                .header("host", "127.0.0.1:7744")
                .header("authorization", format!("Bearer {token2}"))
                .body(Body::empty())
                .unwrap();
            app.oneshot(req).await.unwrap().status()
        });
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let lane_uuid = uuid::Uuid::parse_str(&lane).unwrap();
        let held: i64 = sqlx_core::query_scalar::query_scalar(
            "select count(*) from relay.lane_waiters where lane_id = $1",
        )
        .bind(lane_uuid)
        .fetch_one(h.state.pg.pool())
        .await
        .unwrap();
        assert_eq!(held, 1, "the hold is a waiter row");
        assert_eq!(waiting.await.unwrap(), StatusCode::OK);
        let held: i64 = sqlx_core::query_scalar::query_scalar(
            "select count(*) from relay.lane_waiters where lane_id = $1",
        )
        .bind(lane_uuid)
        .fetch_one(h.state.pg.pool())
        .await
        .unwrap();
        assert_eq!(held, 0, "the row goes with the hold");
    }

    #[tokio::test]
    async fn register_known_family_gets_override() {
        // F9(b): a known family gets generic PLUS its override note.
        let h = harness().await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({"role": "coordinator", "family": "claude-code"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let notes = body["guidance"]["family_notes"].as_str().unwrap();
        assert!(notes.contains("claude"), "{notes}");
    }

    #[tokio::test]
    async fn register_unknown_family_gets_generic_only() {
        // F9(c): an unknown family (codex is a documented family outside
        // the four) gets a full generic block and null notes — no crash,
        // no empty block.
        let h = harness().await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({"role": "coordinator", "family": "codex"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let guidance = &body["guidance"];
        assert!(!guidance["generic"].as_str().unwrap().is_empty(), "{body}");
        assert!(guidance["family_notes"].is_null(), "{body}");
    }

    // ── Fix gate F1: force-handover ──

    async fn handover(
        h: &Harness,
        coord: &(String, String, String),
        task_id: &str,
        to_lane: &str,
    ) -> (StatusCode, Value) {
        call(
            h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/handover"),
            Some(lane_body(&coord.0, json!({"to_lane": to_lane}))),
            Some(&coord.1),
        )
        .await
    }

    async fn working_task(
        h: &Harness,
        coord: &(String, String, String),
    ) -> (String, String, String) {
        // A held working task: returns (task_id, holder_lane, holder_token).
        // F01 (queue cutover): reading the envelope starts nothing; the
        // holder's first write — a step here — does.
        let (holder, token) = register_contributor(h, &coord.2).await;
        let task_id = assigned_task(h, coord, &holder).await;
        let _ =
            call(h, "GET", &format!("/api/relay/tasks?lane_id={holder}"), None, Some(&token)).await;
        let (status, body) = call(
            h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/steps"),
            Some(lane_body(&holder, json!({"key": "start", "title": "Start", "state": "open"}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        (task_id, holder, token)
    }

    #[tokio::test]
    async fn handover_happy_path_reassigns_with_note() {
        // F1: the coordinator pulls a working task off its holder — the
        // task lands assigned on to_lane with a fresh round, the brief
        // frozen from the prior brief plus a handoff note, and a
        // handed_over event in history.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, _) = working_task(&h, &coord).await;
        let (to_lane, _) = register_contributor(&h, &coord.2).await;
        let (status, body) = handover(&h, &coord, &task_id, &to_lane).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["state"], "assigned");
        assert_eq!(body["round"], 2);
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["task"]["state"], "assigned");
        assert_eq!(view["task"]["round"], 2);
        let history = view["history"].as_array().unwrap();
        let handoff = history.iter().find(|a| a["kind"] == "handed_over").unwrap();
        assert!(handoff["body_md"].as_str().unwrap().contains("Handed over"), "{handoff:?}");
        // The event names both parties plus the state left (shaped, not raw).
        assert_eq!(handoff["props"]["from_lane"], holder);
        assert_eq!(handoff["props"]["from_state"], "working");
        assert_eq!(handoff["props"]["to_lane"], to_lane);
        // History reads newest-first: the first `assigned` is the fresh
        // round-2 brief.
        let brief = history.iter().find(|a| a["kind"] == "assigned").unwrap();
        assert_eq!(brief["round"], 2);
        assert!(brief["body_md"].as_str().unwrap().contains("Handed over"), "{brief:?}");
    }

    #[tokio::test]
    async fn handover_requires_coordinator() {
        // RC-1 (beige-aster r1): handover is coordinator-only — a
        // contributor caller 403s, like every sibling route pins.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, _, _) = working_task(&h, &coord).await;
        let (caller, caller_token) = register_contributor(&h, &coord.2).await;
        let (to_lane, _) = register_contributor(&h, &coord.2).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/handover"),
            Some(lane_body(&caller, json!({"to_lane": to_lane}))),
            Some(&caller_token),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(body["error"], "relay_forbidden");
    }

    // ── F8-B: step progress ──

    async fn post_step(
        h: &Harness,
        lane_id: &str,
        token: &str,
        task_id: &str,
        extra: Value,
    ) -> (StatusCode, Value) {
        call(
            h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/steps"),
            Some(lane_body(lane_id, extra)),
            Some(token),
        )
        .await
    }

    #[tokio::test]
    async fn step_create_posts_open_and_view_serves_it() {
        // F8: the holder posts a step; the task view serves the checklist.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let (status, body) = post_step(
            &h,
            &holder,
            &token,
            &task_id,
            json!({"key": "scaffold", "title": "Scaffold the crate", "state": "open"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["step"]["key"], "scaffold");
        assert_eq!(body["step"]["state"], "open");
        assert!(body["step"]["updated_at"].is_string(), "{body}");
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        // Beside the starting step the helper posted (F01).
        let steps = view["steps"].as_array().unwrap();
        let step =
            steps.iter().find(|s| s["key"] == "scaffold").unwrap_or_else(|| panic!("{view}"));
        assert_eq!(step["title"], "Scaffold the crate");
        assert_eq!(step["state"], "open");
    }

    #[tokio::test]
    async fn step_update_open_to_done() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let (status, _) = post_step(
            &h,
            &holder,
            &token,
            &task_id,
            json!({"key": "scaffold", "title": "Scaffold the crate", "state": "open"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = post_step(
            &h,
            &holder,
            &token,
            &task_id,
            json!({"key": "scaffold", "title": "Scaffold the crate", "state": "done"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["step"]["state"], "done");
    }

    #[tokio::test]
    async fn step_skipped_needs_reason() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let (status, body) = post_step(
            &h,
            &holder,
            &token,
            &task_id,
            json!({"key": "bench", "title": "Benchmark", "state": "skipped"}),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["error"], "relay_invalid");
        let (status, body) = post_step(
            &h,
            &holder,
            &token,
            &task_id,
            json!({"key": "bench", "title": "Benchmark", "state": "skipped", "reason": "No perf gate this slice"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["step"]["reason"], "No perf gate this slice");
    }

    #[tokio::test]
    async fn step_done_is_terminal_but_idempotent() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let (status, _) = post_step(
            &h,
            &holder,
            &token,
            &task_id,
            json!({"key": "scaffold", "title": "Scaffold the crate", "state": "done"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        // Re-posting done is a no-op…
        let (status, body) = post_step(
            &h,
            &holder,
            &token,
            &task_id,
            json!({"key": "scaffold", "title": "Scaffold the crate", "state": "done"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        // …but done never reopens.
        let (status, body) = post_step(
            &h,
            &holder,
            &token,
            &task_id,
            json!({"key": "scaffold", "title": "Scaffold the crate", "state": "open"}),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
    }

    #[tokio::test]
    async fn step_non_holder_is_403() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, _, _) = working_task(&h, &coord).await;
        let (other, other_token) = register_contributor(&h, &coord.2).await;
        let (status, body) = post_step(
            &h,
            &other,
            &other_token,
            &task_id,
            json!({"key": "scaffold", "title": "Scaffold the crate", "state": "open"}),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(body["error"], "relay_forbidden");
    }

    #[tokio::test]
    async fn step_wrong_state_is_409() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        // In review: the turn is over, steps with it. (An assigned task
        // takes the holder's first step — it starts the work (F01), the
        // store's pin. Cancelled needs no pin: cancel refuses a live holder
        // while steps require one. Done shares this same state gate.)
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let (status, _) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/report"),
            Some(report_body(&holder)),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = post_step(
            &h,
            &holder,
            &token,
            &task_id,
            json!({"key": "scaffold", "title": "Scaffold the crate", "state": "open"}),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
    }

    // ── F8-C: relay SSE ──

    async fn next_event(
        rx: &mut tokio::sync::broadcast::Receiver<sensei_model::model::events::StateEvent>,
    ) -> sensei_model::model::events::StateEvent {
        tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
            .await
            .expect("event arrives")
            .expect("channel open")
    }

    #[tokio::test]
    async fn relay_report_emits_task_event() {
        // F8: a task mutation emits a task-entity event naming the task.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, _) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/report"),
            Some(report_body(&holder)),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let event = next_event(&mut rx).await;
        assert_eq!(event.entity, "task");
        assert_eq!(event.data["op"], "report");
        assert_eq!(event.data["task_id"], task_id);
    }

    /// #418: a task event carries the task's header exactly as the task view
    /// serves it, named by `id`.
    async fn assert_carries_task_row(h: &Harness, data: &Value, crew_id: &str, task_id: &str) {
        let (status, view) =
            call(h, "GET", &format!("/relay/tasks/{crew_id}/{task_id}"), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        for (key, value) in view["task"].as_object().unwrap() {
            assert_eq!(&data[key], value, "{key} in {data}");
        }
        assert_eq!(data["id"], task_id, "{data}");
    }

    #[tokio::test]
    async fn task_events_carry_the_task_header() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, _) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/report"),
            Some(report_body(&holder)),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let reported = event_for(&mut rx, "task", "report").await;
        assert_eq!(reported["data"]["task_id"], task_id);
        assert_carries_task_row(&h, &reported["data"], &coord.2, &task_id).await;
        // The sweep's events carry it too: a lapsed lease interrupts the task.
        let (task_id, _, _) = working_task(&h, &coord).await;
        let past_lease = chrono::Utc::now() + chrono::Duration::seconds(301);
        sensei_engine::tasks::relay_lease_sweep::sweep_at(
            &h.state.pg,
            &h.state.event_tx,
            past_lease,
        )
        .await
        .unwrap();
        let interrupted = loop {
            let e = event_for(&mut rx, "task", "interrupt").await;
            if e["data"]["task_id"] == task_id {
                break e;
            }
        };
        assert_carries_task_row(&h, &interrupted["data"], &coord.2, &task_id).await;
    }

    #[tokio::test]
    async fn relay_step_post_emits_step_event() {
        // F8: step posts stream the step itself (add on create, update on
        // restate) — the screen applies them without re-reading.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, _) = post_step(
            &h,
            &holder,
            &token,
            &task_id,
            json!({"key": "scaffold", "title": "Scaffold the crate", "state": "open"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let event = next_event(&mut rx).await;
        assert_eq!(event.entity, "step");
        assert!(matches!(event.action, sensei_model::model::events::Action::Add));
        assert_eq!(event.data["task_id"], task_id);
        assert_eq!(event.data["step"]["key"], "scaffold");
        let (status, _) = post_step(
            &h,
            &holder,
            &token,
            &task_id,
            json!({"key": "scaffold", "title": "Scaffold the crate", "state": "done"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let event = next_event(&mut rx).await;
        assert!(matches!(event.action, sensei_model::model::events::Action::Update));
        assert_eq!(event.data["step"]["state"], "done");
    }

    #[tokio::test]
    async fn relay_answer_emits_task_event() {
        // F8: answering a task-bound decision names the task (the store
        // already reads it — the event just carries it).
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/decisions",
            Some(lane_body(
                &holder,
                json!({
                    "task_id": task_id, "question": "Where?",
                    "options": [{"id": "db", "label": "Db"}],
                    "blocks": [], "asked_of": "person",
                }),
            )),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let decision_id = body["decision_id"].as_str().unwrap().to_string();
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = call(
            &h,
            "POST",
            "/relay/answers",
            Some(json!({"decision_id": decision_id, "option": "db", "note": null, "surface": "desktop"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let event = next_event(&mut rx).await;
        assert_eq!(event.entity, "task");
        assert_eq!(event.data["op"], "answer");
        assert_eq!(event.data["task_id"], task_id);
    }

    #[tokio::test]
    async fn person_decision_rides_the_stream_as_its_row() {
        // #418: asked of the person, the decision arrives with its Needs-you
        // row (exactly as /relay/now shows it); answered, it leaves by id.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/decisions",
            Some(lane_body(
                &holder,
                json!({
                    "task_id": task_id, "question": "Where?",
                    "options": [{"id": "db", "label": "Db"}],
                    "blocks": [], "asked_of": "person",
                }),
            )),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let decision_id = body["decision_id"].as_str().unwrap().to_string();
        let asked = serde_json::to_value(event_for_entity(&mut rx, "decision").await).unwrap();
        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        let mut row = now["decisions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["id"] == decision_id)
            .cloned()
            .unwrap_or_else(|| panic!("decision not on Now: {now}"));
        row["op"] = json!("asked");
        assert_eq!(
            asked,
            json!({"action": "add", "entity": "decision", "key": decision_id, "data": row})
        );
        let (status, body) = call(
            &h,
            "POST",
            "/relay/answers",
            Some(json!({"decision_id": decision_id, "option": "db", "note": null, "surface": "desktop"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let answered = serde_json::to_value(event_for_entity(&mut rx, "decision").await).unwrap();
        assert_eq!(
            answered,
            json!({"action": "remove", "entity": "decision", "key": decision_id,
                   "data": {"op": "answered", "id": decision_id, "crew_id": coord.2}})
        );
    }

    #[tokio::test]
    async fn a_decision_asked_of_a_lane_sends_no_decision_event() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/decisions",
            Some(lane_body(
                &holder,
                json!({
                    "task_id": task_id, "question": "Which?",
                    "options": [{"id": "a", "label": "A"}],
                    "blocks": [], "asked_of": coord.0,
                }),
            )),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        // The task notification arrives; nothing names a decision.
        assert_eq!(event_for(&mut rx, "task", "ask").await["data"]["task_id"], task_id);
        while let Ok(event) = rx.try_recv() {
            assert_ne!(event.entity, "decision", "{:?}", event.data);
        }
    }

    fn form_response() -> serde_json::Value {
        json!({"schema": {"type": "object", "properties": {
            "path": {"type": "string", "pattern": "^src/"},
            "count": {"type": "integer", "minimum": 1, "maximum": 5},
            "ship": {"type": "boolean"}
        }, "required": ["path"]}})
    }

    /// A lane asks the person a form decision; its id.
    async fn ask_form(h: &Harness, task_id: &str, holder: &str, token: &str) -> String {
        let (status, body) = call(
            h,
            "POST",
            "/api/relay/decisions",
            Some(lane_body(
                holder,
                json!({
                    "task_id": task_id, "question": "Where does it go?",
                    "response": form_response(),
                    "blocks": [], "asked_of": "person",
                }),
            )),
            Some(token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["decision_id"].as_str().unwrap().to_string()
    }

    #[tokio::test]
    async fn a_form_decision_rides_now_and_the_stream_and_is_answered_with_values() {
        // #389: the Now row and the stream's add row carry the response; the
        // person answers with values; the row leaves.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let mut rx = h.state.event_tx.subscribe();
        let decision_id = ask_form(&h, &task_id, &holder, &token).await;
        let asked = serde_json::to_value(event_for_entity(&mut rx, "decision").await).unwrap();
        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        let mut row = now["decisions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["id"] == decision_id)
            .cloned()
            .unwrap_or_else(|| panic!("decision not on Now: {now}"));
        // The schema as sent; no layout was sent, so the stored one lists the
        // fields in the order the lane wrote them (jsonb reorders `properties`).
        let mut stored = form_response();
        stored["layout"] = json!({"type": "vertical", "elements": [
            {"scope": "#/path"}, {"scope": "#/count"}, {"scope": "#/ship"}]});
        assert_eq!(row["response"], stored);
        assert_eq!(row["options"], json!([]));
        row["op"] = json!("asked");
        assert_eq!(
            asked,
            json!({"action": "add", "entity": "decision", "key": decision_id, "data": row})
        );
        let (status, body) = call(
            &h,
            "POST",
            "/relay/answers",
            Some(json!({"decision_id": decision_id, "values": {"path": "src/x", "ship": true},
                        "note": null, "surface": "desktop"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let answered = serde_json::to_value(event_for_entity(&mut rx, "decision").await).unwrap();
        assert_eq!(answered["action"], "remove");
        assert_eq!(answered["data"]["id"], decision_id);
    }

    #[tokio::test]
    async fn a_form_outside_the_subset_is_422_naming_the_property() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/decisions",
            Some(lane_body(
                &holder,
                json!({
                    "task_id": task_id, "question": "Which files?",
                    "response": {"schema": {"type": "object", "properties": {
                        "files": {"type": "array", "items": {"type": "string"}}}}},
                    "blocks": [], "asked_of": "person",
                }),
            )),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        let message = body["message"].as_str().unwrap_or_default();
        assert!(message.contains("files") && message.contains("array"), "{body}");
    }

    #[tokio::test]
    async fn bad_values_are_422_naming_the_field_and_record_nothing() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let decision_id = ask_form(&h, &task_id, &holder, &token).await;
        for (values, needle) in [
            (json!({"count": 2}), "values.path is required"),
            (json!({"path": "src/x", "count": 9}), "values.count"),
            (json!({"path": "lib/x"}), "values.path"),
        ] {
            let (status, body) = call(
                &h,
                "POST",
                "/relay/answers",
                Some(json!({"decision_id": decision_id, "values": values, "surface": "desktop"})),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
            assert!(body["message"].as_str().unwrap_or_default().contains(needle), "{body}");
        }
        // Still open: Now lists it.
        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert!(now["decisions"].as_array().unwrap().iter().any(|d| d["id"] == decision_id));
    }

    #[tokio::test]
    async fn a_lane_answers_a_form_asked_of_it_with_values() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/decisions",
            Some(lane_body(
                &coord.0,
                json!({"question": "Where?", "response": form_response(),
                       "blocks": [], "asked_of": lane_id}),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let decision_id = body["decision_id"].as_str().unwrap().to_string();
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/decisions/{decision_id}/answer"),
            Some(lane_body(&lane_id, json!({"values": {"path": "src/a"}}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    /// The next event naming `entity`, skipping others (5 s).
    async fn event_for_entity(
        rx: &mut tokio::sync::broadcast::Receiver<sensei_model::model::events::StateEvent>,
        entity: &str,
    ) -> sensei_model::model::events::StateEvent {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut seen = Vec::new();
        loop {
            match tokio::time::timeout_at(deadline, rx.recv()).await {
                Ok(Ok(event)) if event.entity == entity => return event,
                Ok(Ok(event)) => seen.push(event.entity),
                _ => panic!("no {entity} event; saw {seen:?}"),
            }
        }
    }

    #[tokio::test]
    async fn relay_events_endpoint_streams_event_stream() {
        // F8: GET /api/relay/events speaks SSE (headers only — the stream
        // never ends, so the test never reads the body).
        let h = harness().await;
        let req = axum::http::Request::builder()
            .method("GET")
            .uri("/api/relay/events")
            .header("host", "127.0.0.1:7744")
            .body(axum::body::Body::empty())
            .unwrap();
        let resp = h.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let content_type = resp.headers()["content-type"].to_str().unwrap().to_string();
        assert!(content_type.starts_with("text/event-stream"), "{content_type}");
    }

    /// The SSE frames' data, read off a stream until `n` arrive.
    async fn sse_frames(resp: axum::response::Response, n: usize) -> Vec<Value> {
        use tokio_stream::StreamExt;
        let mut stream = resp.into_body().into_data_stream();
        let mut buf = String::new();
        let mut out = Vec::new();
        while out.len() < n {
            let chunk = tokio::time::timeout(std::time::Duration::from_secs(5), stream.next())
                .await
                .expect("a frame arrives")
                .expect("stream open")
                .unwrap();
            buf.push_str(std::str::from_utf8(&chunk).unwrap());
            while let Some(end) = buf.find("\n\n") {
                let frame: String = buf.drain(..end + 2).collect();
                if let Some(data) = frame.lines().find_map(|l| l.strip_prefix("data:")) {
                    out.push(serde_json::from_str(data.trim()).unwrap());
                }
            }
        }
        out
    }

    #[tokio::test]
    async fn relay_events_crew_filter_drops_other_crews() {
        // #418: `?crew_id=` narrows the stream to one crew. An event naming
        // another crew never arrives; one naming no crew (a task op) does —
        // the screen re-reads its own crew's view on it.
        let h = harness().await;
        let (crew_a, crew_b) = (uuid::Uuid::now_v7(), uuid::Uuid::now_v7());
        let req = Request::builder()
            .method("GET")
            .uri(format!("/api/relay/events?crew_id={crew_a}"))
            .header("host", "127.0.0.1:7744")
            .body(Body::empty())
            .unwrap();
        let resp = h.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let lane = uuid::Uuid::now_v7();
        let tx = &h.state.event_tx;
        use sensei_model::model::events::{LaneChange, StateEvent};
        tx.send(StateEvent::relay_lane(LaneChange::Registered, &lane, &crew_b)).unwrap();
        tx.send(StateEvent::relay_lane(LaneChange::Registered, &lane, &crew_a)).unwrap();
        tx.send(StateEvent::relay_task("report", &lane)).unwrap();
        let frames = sse_frames(resp, 2).await;
        assert_eq!(frames[0]["entity"], "lane");
        assert_eq!(frames[0]["data"]["crew_id"], crew_a.to_string());
        assert_eq!(frames[1]["entity"], "task");
    }

    #[tokio::test]
    async fn relay_events_without_crew_filter_carry_every_crew() {
        let h = harness().await;
        let (crew_a, crew_b) = (uuid::Uuid::now_v7(), uuid::Uuid::now_v7());
        let req = Request::builder()
            .method("GET")
            .uri("/api/relay/events")
            .header("host", "127.0.0.1:7744")
            .body(Body::empty())
            .unwrap();
        let resp = h.app.clone().oneshot(req).await.unwrap();
        let lane = uuid::Uuid::now_v7();
        use sensei_model::model::events::{LaneChange, StateEvent};
        h.state
            .event_tx
            .send(StateEvent::relay_lane(LaneChange::Registered, &lane, &crew_b))
            .unwrap();
        h.state
            .event_tx
            .send(StateEvent::relay_lane(LaneChange::Registered, &lane, &crew_a))
            .unwrap();
        let frames = sse_frames(resp, 2).await;
        assert_eq!(frames[0]["data"]["crew_id"], crew_b.to_string());
        assert_eq!(frames[1]["data"]["crew_id"], crew_a.to_string());
    }

    #[tokio::test]
    async fn relay_events_bad_crew_id_is_400() {
        let h = harness().await;
        let req = Request::builder()
            .method("GET")
            .uri("/api/relay/events?crew_id=nope")
            .header("host", "127.0.0.1:7744")
            .body(Body::empty())
            .unwrap();
        let resp = h.app.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn step_reason_only_on_skipped() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let (status, body) = post_step(
            &h,
            &holder,
            &token,
            &task_id,
            json!({"key": "scaffold", "title": "Scaffold the crate", "state": "open", "reason": "why"}),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["error"], "relay_invalid");
    }

    #[tokio::test]
    async fn handover_terminal_task_is_409() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let task_id = planned_task(&h, &coord).await;
        let (status, _) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/cancel"),
            Some(lane_body(&coord.0, json!({}))),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (to_lane, _) = register_contributor(&h, &coord.2).await;
        let (status, body) = handover(&h, &coord, &task_id, &to_lane).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
    }

    #[tokio::test]
    async fn handover_to_dead_lane_is_409() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, _, _) = working_task(&h, &coord).await;
        let (to_lane, _) = register_contributor(&h, &coord.2).await;
        sqlx_core::query::query("update relay.leases set expires_at = $1 where lane_id = $2")
            .bind(chrono::Utc::now() - chrono::Duration::seconds(1))
            .bind(to_lane.parse::<uuid::Uuid>().unwrap())
            .execute(h.state.pg.pool())
            .await
            .unwrap();
        let (status, body) = handover(&h, &coord, &task_id, &to_lane).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
    }

    #[tokio::test]
    async fn handover_cross_crew_lane_is_409() {
        // Cross-crew reads as not-found at assign; handover says 409 with
        // a specific error instead (F1 brief).
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, _, _) = working_task(&h, &coord).await;
        let coord2 = register_coordinator(&h).await;
        let (other_lane, _) = register_contributor(&h, &coord2.2).await;
        let (status, body) = handover(&h, &coord, &task_id, &other_lane).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
    }

    #[tokio::test]
    async fn handover_to_claimed_reviewer_is_409() {
        // A task never reviews itself: the lane holding the review claim
        // cannot take over the task.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let (reviewer, reviewer_token) = register_contributor(&h, &coord.2).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/report"),
            Some(report_body(&holder)),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = claim_review(&h, &task_id, &reviewer, &reviewer_token).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = handover(&h, &coord, &task_id, &reviewer).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
    }

    #[tokio::test]
    async fn handover_interrupted_task_is_409() {
        // Interrupted tasks re-offer through the sweeper; handover is refused.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let (status, _) = call(
            &h,
            "POST",
            "/api/relay/unregister",
            Some(lane_body(&holder, json!({}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (to_lane, _) = register_contributor(&h, &coord.2).await;
        let (status, body) = handover(&h, &coord, &task_id, &to_lane).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
    }

    #[tokio::test]
    async fn handover_rejects_non_handoff_states() {
        // F1 interpretation: handover pulls from working/in_review/rework
        // only — assigned (no holder), blocked, approved, and same-holder
        // handoffs all 409 with specific errors. One holder per case (one
        // active task per lane).
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (to_lane, _) = register_contributor(&h, &coord.2).await;
        // Assigned: nothing held yet.
        let (holder_a, _) = register_contributor(&h, &coord.2).await;
        let fresh = assigned_task(&h, &coord, &holder_a).await;
        let (status, body) = handover(&h, &coord, &fresh, &to_lane).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        // Blocked: resolve it first.
        let (holder_b, token_b) = register_contributor(&h, &coord.2).await;
        let blocked = assigned_task(&h, &coord, &holder_b).await;
        let _ =
            call(&h, "GET", &format!("/api/relay/tasks?lane_id={holder_b}"), None, Some(&token_b))
                .await;
        let (status, _) = call(
            &h,
            "POST",
            "/api/relay/decisions",
            Some(lane_body(
                &coord.0,
                json!({
                    "task_id": blocked, "question": "Where?",
                    "options": [{"id": "db", "label": "Db"}],
                    "blocks": [blocked], "asked_of": "person",
                }),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = handover(&h, &coord, &blocked, &to_lane).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        // Same holder: nothing to pull.
        let (holder_c, token_c) = register_contributor(&h, &coord.2).await;
        let working = assigned_task(&h, &coord, &holder_c).await;
        let _ =
            call(&h, "GET", &format!("/api/relay/tasks?lane_id={holder_c}"), None, Some(&token_c))
                .await;
        let (status, body) = handover(&h, &coord, &working, &holder_c).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        // Approved: the work is done; merge it. Own two-lane crew; the
        // coordinator claims the floating review and approves.
        let coord_b = register_coordinator(&h).await;
        let (worker_b, token_wb) = register_contributor(&h, &coord_b.2).await;
        let approved = assigned_task(&h, &coord_b, &worker_b).await;
        let _ =
            call(&h, "GET", &format!("/api/relay/tasks?lane_id={worker_b}"), None, Some(&token_wb))
                .await;
        let (status, _) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{approved}/report"),
            Some(report_body(&worker_b)),
            Some(&token_wb),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = claim_review(&h, &approved, &coord_b.0, &coord_b.1).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{approved}/review"),
            Some(lane_body(&coord_b.0, json!({"verdict": "approved", "summary": "Clean."}))),
            Some(&coord_b.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (to_lane_b, _) = register_contributor(&h, &coord_b.2).await;
        let (status, body) = handover(&h, &coord_b, &approved, &to_lane_b).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
    }

    #[tokio::test]
    async fn handover_note_is_a_checked_summary() {
        // F1: the handoff note is person-facing (it lands in the brief and
        // the handed_over body), so it keeps the house summary bar: ≤ 600
        // chars, no secrets.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, _, _) = working_task(&h, &coord).await;
        let (to_lane, _) = register_contributor(&h, &coord.2).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/handover"),
            Some(lane_body(&coord.0, json!({"to_lane": to_lane, "note": "x".repeat(700)}))),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["error"], "relay_invalid");
    }

    #[tokio::test]
    async fn assign_merge_phase_is_422_q3() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, _) = register_contributor(&h, &coord.2).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/tasks/plan",
            Some(lane_body(
                &coord.0,
                json!({"title": "T", "phase": "tests", "repo_key": "github.com/o/r"}),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let task_id = body["task_id"].as_str().unwrap().to_string();
        // No merge phase (Q3): merging is the merged action.
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/assign"),
            Some(lane_body(
                &coord.0,
                json!({
                    "to_lane": lane_id, "title": "T", "phase": "merge",
                    "brief": {"summary": "x", "docs": []},
                }),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["error"], "relay_invalid");
    }

    #[tokio::test]
    async fn assign_to_expired_lane_is_409() {
        // The F5 bar, end to end: assigning onto a dead lease 409s instead
        // of stranding the task where no sweep, cancel, or re-assign frees it.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, _) = register_contributor(&h, &coord.2).await;
        let task_id = planned_task(&h, &coord).await;
        sqlx_core::query::query("update relay.leases set expires_at = $1 where lane_id = $2")
            .bind(chrono::Utc::now() - chrono::Duration::seconds(1))
            .bind(lane_id.parse::<uuid::Uuid>().unwrap())
            .execute(h.state.pg.pool())
            .await
            .unwrap();
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/assign"),
            Some(lane_body(
                &coord.0,
                json!({
                    "to_lane": lane_id, "title": "T", "phase": "tests",
                    "brief": {"summary": "Do it.", "docs": []},
                    "acceptance": ["green"], "owned_paths": ["app/**"],
                }),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
    }

    #[tokio::test]
    async fn unknown_task_is_404_with_code() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let missing = "01938931-0000-7000-8000-000000000099";
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{missing}/report"),
            Some(report_body(&coord.0)),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert_eq!(body["error"], "relay_not_found");
    }

    #[tokio::test]
    async fn plan_requires_coordinator_403() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/tasks/plan",
            Some(lane_body(&lane_id, json!({"title": "T", "phase": "tests"}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(body["error"], "relay_forbidden");
    }

    // ── Fix gate F2: repo_key is required (null rejected) ──

    #[tokio::test]
    async fn plan_explicit_null_repo_key_rejected_422() {
        // F2: the plan body accepts explicit null syntactically, but a
        // task needs a repository — the rejection is 422 +
        // relay_invalid, documented on RelayPlanInput (never a silent
        // accept, never a 500).
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/tasks/plan",
            Some(lane_body(&coord.0, json!({"title": "T", "phase": "tests", "repo_key": null}))),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["error"], "relay_invalid");
        assert_eq!(body["message"], "a task needs a repository");
    }

    // ── decisions / messages ──

    #[tokio::test]
    async fn ask_then_person_answers_flow() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, _) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/decisions",
            Some(lane_body(
                &coord.0,
                json!({
                    "task_id": task_id, "question": "Where?",
                    "options": [{"id": "db", "label": "Db"}],
                    "blocks": [task_id], "asked_of": "person",
                }),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let decision_id = body["decision_id"].as_str().unwrap().to_string();
        let (status, body) = call(
            &h,
            "POST",
            "/relay/answers",
            Some(json!({"decision_id": decision_id, "option": "db", "note": null, "surface": "desktop"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["action_id"].is_string());
    }

    #[tokio::test]
    async fn lane_answers_lane_asked_decision() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/decisions",
            Some(lane_body(
                &coord.0,
                json!({
                    "task_id": task_id, "question": "Which?",
                    "options": [{"id": "a", "label": "A"}],
                    "blocks": [], "asked_of": lane_id,
                }),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let decision_id = body["decision_id"].as_str().unwrap().to_string();
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/decisions/{decision_id}/answer"),
            Some(lane_body(&lane_id, json!({"option": "a"}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    #[tokio::test]
    async fn person_and_lane_messages_shape() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        // Person → lane (relay-api.ts shape)…
        let (status, body) = call(
            &h,
            "POST",
            "/relay/messages",
            Some(json!({
                "crew_id": coord.2,
                "to": {"kind": "lane", "lane_id": lane_id},
                "task_id": Value::Null, "text": "hi", "surface": "desktop",
            })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["message_id"].is_string());
        // …lane → coordinator (lane shape)…
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/messages",
            Some(lane_body(&lane_id, json!({"to": {"kind": "coordinator"}, "text": "ack"}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["message_id"].is_string());
    }

    // ── #419: the person's nudge (CONTRACT §3f-bis; lanes.md §15) ──

    async fn person_nudge(h: &Harness, body: serde_json::Value) -> (StatusCode, Value) {
        call(h, "POST", "/relay/messages", Some(body), None).await
    }

    #[tokio::test]
    async fn a_person_nudge_is_a_message_with_its_reason_in_the_history() {
        // A nudge is a message with props.nudge, the reason and the wait so
        // far; the task's history row says so ("Nudge · to … · from you").
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, _) = working_task(&h, &coord).await;
        let (status, body) = person_nudge(
            &h,
            json!({
                "crew_id": coord.2, "to": {"kind": "lane", "lane_id": holder},
                "task_id": task_id, "text": "Waiting on you: your verdict is filed.",
                "surface": "desktop", "nudge": true, "reason": "verdict_unread", "waiting_min": 41,
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let message_id = body["message_id"].as_str().unwrap().to_string();
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        let row = view["history"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == message_id.as_str())
            .unwrap_or_else(|| panic!("nudge in history: {view}"));
        assert_eq!(row["kind"], "message", "{row}");
        assert_eq!(row["props"]["nudge"], true, "{row}");
        assert_eq!(row["props"]["reason"], "verdict_unread", "{row}");
        assert_eq!(row["props"]["waiting_min"], 41, "{row}");
        assert_eq!(row["props"]["surface"], "desktop", "{row}");
    }

    #[tokio::test]
    async fn a_plain_message_carries_no_nudge_in_the_history() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, _) = working_task(&h, &coord).await;
        let (status, body) = person_nudge(
            &h,
            json!({"to": {"kind": "lane", "lane_id": holder}, "task_id": task_id,
                   "text": "hi", "surface": "desktop"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let message_id = body["message_id"].as_str().unwrap().to_string();
        let (_, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        let row = view["history"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == message_id.as_str())
            .unwrap_or_else(|| panic!("message in history: {view}"));
        assert_eq!(
            row["props"],
            json!({"to": {"kind": "lane", "lane_id": holder}, "surface": "desktop"})
        );
    }

    #[tokio::test]
    async fn a_person_nudge_needs_a_known_reason_and_a_party_to_nudge() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, _) = working_task(&h, &coord).await;
        let base = |extra: serde_json::Value| {
            let mut b = json!({"to": {"kind": "lane", "lane_id": holder}, "task_id": task_id,
                               "text": "nudge", "surface": "desktop"});
            b.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            b
        };
        for (case, body) in [
            ("no reason", base(json!({"nudge": true}))),
            ("unknown reason", base(json!({"nudge": true, "reason": "bored"}))),
            ("reason without nudge", base(json!({"reason": "verdict_unread"}))),
            ("wait without nudge", base(json!({"waiting_min": 3}))),
            ("negative wait", base(json!({"nudge": true, "reason": "no_work", "waiting_min": -1}))),
            (
                "the person nudging the person",
                base(json!({"to": {"kind": "person"}, "nudge": true, "reason": "decision"})),
            ),
        ] {
            let (status, out) = person_nudge(&h, body).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{case}: {out}");
            assert_eq!(out["error"], "relay_invalid", "{case}: {out}");
        }
        // The wait so far is optional: the person may nudge at any time.
        let (status, out) =
            person_nudge(&h, base(json!({"nudge": true, "reason": "merge_pending"}))).await;
        assert_eq!(status, StatusCode::OK, "{out}");
    }

    // ── Q2 part 2: crew → person messages in Needs-you ──

    async fn send_lane_message(
        h: &Harness,
        lane_id: &str,
        token: &str,
        task_id: Option<&str>,
        to: serde_json::Value,
        text: &str,
    ) {
        let (status, body) = call(
            h,
            "POST",
            "/api/relay/messages",
            Some(lane_body(lane_id, json!({"to": to, "task_id": task_id, "text": text}))),
            Some(token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    #[tokio::test]
    async fn a_lane_message_to_the_person_rides_the_stream_as_its_row() {
        // #418: Needs you gains the message from the stream, its row exactly
        // as /relay/now shows it. A message to a lane is not Needs you's.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (task_id, holder, token) = working_task(&h, &coord).await;
        let mut rx = h.state.event_tx.subscribe();
        send_lane_message(
            &h,
            &holder,
            &token,
            Some(&task_id),
            json!({"kind": "person"}),
            "Look here",
        )
        .await;
        let sent = serde_json::to_value(event_for_entity(&mut rx, "message").await).unwrap();
        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        let mut row = now["person_messages"][0].clone();
        assert_eq!(row["text"], "Look here", "{now}");
        row["op"] = json!("sent");
        let mid = row["id"].clone();
        assert_eq!(sent, json!({"action": "add", "entity": "message", "key": mid, "data": row}));
        send_lane_message(&h, &holder, &token, None, json!({"kind": "coordinator"}), "ack").await;
        while let Ok(event) = rx.try_recv() {
            assert_ne!(event.entity, "message", "{:?}", event.data);
        }
    }

    #[tokio::test]
    async fn now_serves_person_messages_newest_first() {
        // Q2-2(a): to.person messages from a lane surface in the person
        // feed newest-first with lane code, text, and task link.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        send_lane_message(
            &h,
            &lane_id,
            &token,
            Some(&task_id),
            json!({"kind": "person"}),
            "first, needs your eyes",
        )
        .await;
        send_lane_message(
            &h,
            &lane_id,
            &token,
            Some(&task_id),
            json!({"kind": "person"}),
            "second, blocks the merge",
        )
        .await;
        let (status, body) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let messages = body["person_messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2, "{body}");
        assert_eq!(messages[0]["text"], "second, blocks the merge");
        assert_eq!(messages[1]["text"], "first, needs your eyes");
        let lanes = body["lanes"].as_array().unwrap();
        let code = lanes.iter().find(|l| l["id"] == lane_id).unwrap()["code"].as_str().unwrap();
        assert_eq!(messages[0]["from_lane_code"], code);
        assert_eq!(messages[0]["task_id"], task_id);
        assert_eq!(messages[0]["crew_id"], coord.2);
        assert!(messages[0]["sent_at"].is_string());
        assert!(messages[0]["task_title"].is_string());
    }

    #[tokio::test]
    async fn now_person_message_clears_after_read() {
        // Q2-2(b): the envelope's receipt walk, mirrored for the person —
        // first read delivers, second read reads, third read is clear.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        send_lane_message(
            &h,
            &lane_id,
            &token,
            Some(&task_id),
            json!({"kind": "person"}),
            "read me twice",
        )
        .await;
        for expected in [1, 1, 0] {
            let (status, body) = call(&h, "GET", "/relay/now", None, None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            assert_eq!(body["person_messages"].as_array().unwrap().len(), expected, "{body}");
        }
    }

    #[tokio::test]
    async fn now_person_messages_exclude_other_addresses() {
        // Q2-2(c): everyone/coordinator/lane mail stays out of the person
        // feed — only to.person arrives.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        send_lane_message(
            &h,
            &lane_id,
            &token,
            Some(&task_id),
            json!({"kind": "everyone"}),
            "to all",
        )
        .await;
        send_lane_message(
            &h,
            &lane_id,
            &token,
            Some(&task_id),
            json!({"kind": "coordinator"}),
            "to coord",
        )
        .await;
        let (status, body) = call(
            &h,
            "POST",
            "/relay/messages",
            Some(json!({
                "crew_id": coord.2,
                "to": {"kind": "lane", "lane_id": lane_id},
                "task_id": Value::Null, "text": "to lane", "surface": "desktop",
            })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["person_messages"].as_array().unwrap().len(), 0, "{body}");
    }

    // ── Limit exhaustion: lanes report quota pauses ──

    async fn limit_pause(
        h: &Harness,
        lane_id: &str,
        token: &str,
        scope: &str,
        resumes_at: serde_json::Value,
        note: Option<&str>,
    ) -> (StatusCode, serde_json::Value) {
        call(
            h,
            "POST",
            "/api/relay/limit_pause",
            Some(lane_body(
                lane_id,
                json!({"scope": scope, "resumes_at": resumes_at, "note": note}),
            )),
            Some(token),
        )
        .await
    }

    async fn now_lane(h: &Harness, lane_id: &str) -> serde_json::Value {
        let (status, body) = call(h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["lanes"].as_array().unwrap().iter().find(|l| l["id"] == lane_id).cloned().unwrap()
    }

    // ── #419: now lists the live lanes, each with its presence (CONTRACT §1h) ──

    async fn now_lane_ids(h: &Harness) -> Vec<String> {
        let (status, body) = call(h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let mut ids: Vec<String> = body["lanes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["id"].as_str().unwrap().to_string())
            .collect();
        ids.sort();
        ids
    }

    #[tokio::test]
    async fn now_leaves_out_unregistered_lanes_and_closed_crews() {
        // A lane that left, and every lane of a closed crew, leave the list
        // (their rows stay for history; the past-runs archive shows them).
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (stays, _) = register_contributor(&h, &coord.2).await;
        let (leaves, token) = register_contributor(&h, &coord.2).await;
        unregister_lane(&h, &leaves, &token).await;
        let other = register_coordinator(&h).await;
        assert_ne!(other.2, coord.2, "a second crew");
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/crews/{}/close", other.2),
            Some(json!({"lane_id": other.0})),
            Some(&other.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let mut expected = vec![coord.0.clone(), stays];
        expected.sort();
        assert_eq!(now_lane_ids(&h).await, expected);
    }

    #[tokio::test]
    async fn now_leaves_out_a_closed_crews_open_questions() {
        // #426: a question a lane of a now-closed crew asked stayed in Needs you,
        // where answering it reaches no one. Now's decisions are the open crews'.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/decisions",
            Some(lane_body(
                &coord.0,
                json!({
                    "question": "Left behind?",
                    "options": [{"id": "yes", "label": "Yes"}],
                    "blocks": [], "asked_of": "person",
                }),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let question = |now: &serde_json::Value| {
            now["decisions"].as_array().unwrap().iter().any(|d| d["question"] == "Left behind?")
        };
        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert!(question(&now), "an open crew's question is on Now: {now}");
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/crews/{}/close", coord.2),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert!(!question(&now), "a closed crew's question is not: {now}");
    }

    /// #396: a session in an editor says so at register; the lane keeps its host and
    /// Now serves it. No host given (or a blank one) is no host, never a guess.
    #[tokio::test]
    async fn register_keeps_the_host_editor_and_now_serves_it() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let mut lanes = Vec::new();
        for host in [json!("cursor"), json!("  "), Value::Null] {
            let (status, body) = call(
                &h,
                "POST",
                "/api/relay/register",
                Some(json!({"family": "claude-code", "crew_id": coord.2, "host": host})),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            lanes.push(body["lane_id"].as_str().unwrap().to_string());
        }
        let (status, body) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let host = |id: &str| {
            body["lanes"].as_array().unwrap().iter().find(|l| l["id"] == id).unwrap()["host"]
                .clone()
        };
        assert_eq!(host(&lanes[0]), "cursor");
        assert_eq!(host(&lanes[1]), Value::Null);
        assert_eq!(host(&lanes[2]), Value::Null);
    }

    /// #396: a host is an editor's name, not prose — a long one is refused.
    #[tokio::test]
    async fn register_refuses_a_host_longer_than_a_name() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({"family": "claude-code", "crew_id": coord.2, "host": "x".repeat(65)})),
            None,
        )
        .await;
        // A refusal of the body's values is relay_invalid, 422, like every other.
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }

    /// #455 5.5: the detected host wins; the self-report is the fallback. A
    /// detection the catalogue does not know as an editor is never stored.
    #[tokio::test]
    async fn register_prefers_the_detected_host_over_the_reported_one() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let cases = [
            (json!({"host_detected": "zed"}), json!("zed")),
            (json!({"host": "cursor", "host_detected": "zed"}), json!("zed")),
            (json!({"host": "cursor"}), json!("cursor")),
            (json!({"host": "cursor", "host_detected": "claude"}), json!("cursor")),
            (json!({"host_detected": "muse"}), Value::Null),
        ];
        let mut lanes = Vec::new();
        for (extra, _) in &cases {
            let mut req = json!({"family": "claude-code", "crew_id": coord.2});
            for (k, v) in extra.as_object().unwrap() {
                req[k] = v.clone();
            }
            let (status, body) = call(&h, "POST", "/api/relay/register", Some(req), None).await;
            assert_eq!(status, StatusCode::OK, "{extra}: {body}");
            lanes.push(body["lane_id"].as_str().unwrap().to_string());
        }
        let (status, body) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        for ((extra, want), id) in cases.iter().zip(&lanes) {
            let lane = body["lanes"].as_array().unwrap().iter().find(|l| l["id"] == **id).unwrap();
            assert_eq!(&lane["host"], want, "{extra}");
        }
    }

    /// #455 5.5: a detected host is an editor's name too — a long one is refused.
    #[tokio::test]
    async fn register_refuses_a_detected_host_longer_than_a_name() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({
                "family": "claude-code", "crew_id": coord.2, "host_detected": "x".repeat(65)
            })),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }

    #[tokio::test]
    async fn now_lists_open_crews_only() {
        // #426: a closed crew stayed in now.crews, and the screen took the first
        // crew as its own — a run created there tried to start on a closed crew
        // ("crew is closed"). Now is the live state; a closed crew is the archive's.
        let h = harness().await;
        let open = register_coordinator(&h).await;
        let closed = register_coordinator(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/crews/{}/close", closed.2),
            Some(json!({"lane_id": closed.0})),
            Some(&closed.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let crews: Vec<&str> =
            body["crews"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
        assert!(crews.contains(&open.2.as_str()), "the open crew is listed: {crews:?}");
        assert!(!crews.contains(&closed.2.as_str()), "the closed crew is not: {crews:?}");
    }

    #[tokio::test]
    async fn now_lanes_carry_their_presence() {
        // active: on a task (or a review) under a live lease; idle: a live
        // lease and nothing held; not_responding: the lease is no longer live.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (_, holder, _) = working_task(&h, &coord).await;
        let (idle, _) = register_contributor(&h, &coord.2).await;
        let (silent, _) = register_contributor(&h, &coord.2).await;
        sqlx_core::query::query(
            "update relay.leases set expires_at = current_timestamp - interval '1 minute'
             where lane_id = $1::uuid and kind = 'lane'",
        )
        .bind(&silent)
        .execute(h.state.pg.pool())
        .await
        .unwrap();
        assert_eq!(now_lane(&h, &holder).await["presence"], "active");
        assert_eq!(now_lane(&h, &idle).await["presence"], "idle");
        assert_eq!(now_lane(&h, &silent).await["presence"], "not_responding");
        // The sweeper's verdict reads the same: an expired lease is not live.
        sqlx_core::query::query(
            "update relay.leases set state = 'expired'::relay.lease_state,
                    expires_at = current_timestamp + interval '1 minute'
             where lane_id = $1::uuid and kind = 'lane'",
        )
        .bind(&idle)
        .execute(h.state.pg.pool())
        .await
        .unwrap();
        assert_eq!(now_lane(&h, &idle).await["presence"], "not_responding");
    }

    #[tokio::test]
    async fn limit_pause_records_scope_and_resume() {
        // The lane reports quota exhaustion; the person feed echoes scope
        // + resume time on the lane row (lease untouched — still live).
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let (status, body) = limit_pause(
            &h,
            &lane_id,
            &token,
            "weekly",
            json!("2030-01-01T00:00:00Z"),
            Some("weekly cap hit during backfill"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let lane = now_lane(&h, &lane_id).await;
        assert_eq!(lane["limit_scope"], "weekly", "{lane}");
        // Timestamptz renders zone-dependent (lease_expires_at precedent),
        // so the resume instant — not the string — is the assertion.
        let resumes =
            chrono::DateTime::parse_from_rfc3339(lane["limit_resumes_at"].as_str().unwrap())
                .unwrap()
                .to_utc();
        assert_eq!(
            resumes,
            chrono::DateTime::parse_from_rfc3339("2030-01-01T00:00:00Z").unwrap().to_utc()
        );
        assert_eq!(lane["lease_state"], "granted", "{lane}");
    }

    #[tokio::test]
    async fn limit_pause_unknown_scope_rejected() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let (status, body) =
            limit_pause(&h, &lane_id, &token, "monthly", serde_json::Value::Null, None).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }

    #[tokio::test]
    async fn sweep_paused_lane_task_interrupts_without_lease_expiry() {
        // A paused lane's held task suspends for re-offer elsewhere, but
        // the lane itself is not swept: no expiry, no failure.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        let (status, _) =
            limit_pause(&h, &lane_id, &token, "daily", serde_json::Value::Null, None).await;
        assert_eq!(status, StatusCode::OK);
        h.state.pg.relay().relay_sweep_leases(chrono::Utc::now()).await.unwrap();
        let lane = now_lane(&h, &lane_id).await;
        assert_eq!(lane["lease_state"], "granted", "{lane}");
        assert_eq!(lane["limit_scope"], "daily", "{lane}");
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["task"]["state"], "interrupted", "{view}");
    }

    #[tokio::test]
    async fn heartbeat_never_ends_a_pause() {
        // F03 (queue cutover): a beat renews the lease and nothing else —
        // before resumes_at, past it, and with no resume time at all. The
        // sweeper ends a pause at resumes_at; the lane ends it early with
        // limit_resume.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let (status, _) =
            limit_pause(&h, &lane_id, &token, "daily", json!("2030-01-01T00:00:00Z"), None).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = call(
            &h,
            "POST",
            "/api/relay/heartbeat",
            Some(lane_body(&lane_id, json!({}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let lane = now_lane(&h, &lane_id).await;
        assert_eq!(lane["limit_scope"], "daily", "{lane}");
        h.state
            .pg
            .relay()
            .relay_heartbeat(
                lane_id.parse().unwrap(),
                chrono::DateTime::parse_from_rfc3339("2030-01-02T00:00:00Z").unwrap().to_utc(),
            )
            .await
            .unwrap();
        let lane = now_lane(&h, &lane_id).await;
        assert_eq!(lane["limit_scope"], "daily", "a beat past resumes_at: {lane}");
        let (status, _) =
            limit_pause(&h, &lane_id, &token, "other", serde_json::Value::Null, None).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = call(
            &h,
            "POST",
            "/api/relay/heartbeat",
            Some(lane_body(&lane_id, json!({}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let lane = now_lane(&h, &lane_id).await;
        assert_eq!(lane["limit_scope"], "other", "an unknown resume: {lane}");
    }

    #[tokio::test]
    async fn reregister_clears_pause() {
        // Leaving and resuming returns the lane to live duty: no stale
        // pause survives the round trip.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let (status, _) =
            limit_pause(&h, &lane_id, &token, "other", serde_json::Value::Null, None).await;
        assert_eq!(status, StatusCode::OK);
        for route in ["/api/relay/unregister", "/api/relay/reregister"] {
            let (status, body) =
                call(&h, "POST", route, Some(lane_body(&lane_id, json!({}))), Some(&token)).await;
            assert_eq!(status, StatusCode::OK, "{body}");
        }
        let lane = now_lane(&h, &lane_id).await;
        assert!(lane["limit_scope"].is_null(), "{lane}");
    }

    // ── person reads ──

    #[tokio::test]
    async fn now_queue_read_and_filter() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, _) = register_contributor(&h, &coord.2).await;
        let _ = assigned_task(&h, &coord, &lane_id).await;
        let (status, body) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["crews"].as_array().unwrap().len(), 1);
        assert!(body["lanes"].is_array() && body["decisions"].is_array());
        let (status, body) =
            call(&h, "GET", "/relay/now?repo_key=github.com/nope", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["crews"], json!([]));
        let (status, body) = call(&h, "GET", "/relay/queue", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["triage"].is_array() && body["backlog"].is_array());
    }

    #[tokio::test]
    async fn task_view_cross_crew_is_404() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, _) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        // A second crew: its id with the first crew's task is not found.
        let (_, _, crew2) = register_coordinator(&h).await;
        let (status, body) =
            call(&h, "GET", &format!("/relay/tasks/{crew2}/{task_id}"), None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert_eq!(body["error"], "relay_not_found");
    }

    #[tokio::test]
    async fn unregister_then_reregister_flow() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let (status, _) = call(
            &h,
            "POST",
            "/api/relay/unregister",
            Some(json!({"lane_id": lane_id})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        // Left: the lane reads gone…
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/heartbeat",
            Some(json!({"lane_id": lane_id})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::GONE, "{body}");
        assert_eq!(body["error"], "relay_lane_gone");
        // …until it reregisters with the same token.
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/reregister",
            Some(json!({"lane_id": lane_id})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["lane_id"], lane_id);
        let (status, _) = call(
            &h,
            "POST",
            "/api/relay/heartbeat",
            Some(json!({"lane_id": lane_id})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn backlog_add_item_and_ticket_is_501() {
        let h = harness().await;
        let _ = register_coordinator(&h).await;
        // A manual triage item, then the person's +.
        let (status, body) = call(
            &h,
            "POST",
            "/relay/triage",
            Some(json!({"title": "Gap", "kind": "gap", "tags": ["ux"]})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let item_id = body["item_id"].as_str().unwrap().to_string();
        let (status, body) =
            call(&h, "POST", "/relay/backlog", Some(json!({"item_id": item_id})), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["item_id"], item_id);
        // #419: a ticketed add takes its title from the synced tracker; a
        // ticket no tracker synced is not found — never a fabricated title.
        let (status, body) = call(
            &h,
            "POST",
            "/relay/backlog",
            Some(json!({"ticket_provider": "github", "ticket_key": "SEN-52"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }

    // ── F3: triage / cancel / close ──

    /// Coordinator plans a tests-phase task without assigning; returns the
    /// task id. The task sits `assigned` with NULL lane: run-01's M2/M3.
    async fn planned_task(h: &Harness, coord: &(String, String, String)) -> String {
        let (status, body) = call(
            h,
            "POST",
            "/api/relay/tasks/plan",
            Some(lane_body(
                &coord.0,
                json!({"title": "T", "phase": "tests", "repo_key": "github.com/o/r"}),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["task_id"].as_str().unwrap().to_string()
    }

    async fn unregister_lane(h: &Harness, lane_id: &str, token: &str) {
        let (status, body) = call(
            h,
            "POST",
            "/api/relay/unregister",
            Some(json!({"lane_id": lane_id})),
            Some(token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    #[tokio::test]
    async fn triage_surfaces_planned_task_with_full_identity() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let task_id = planned_task(&h, &coord).await;
        let (status, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{now}");
        let bucket = now["triage"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["provider"] == "unassigned")
            .expect("unassigned bucket");
        assert_eq!(bucket["count"], 1);
        assert_eq!(bucket["sprint"], Value::Null);
        let tasks = bucket["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), 1);
        let t = &tasks[0];
        assert_eq!(t["id"], task_id);
        assert_eq!(t["crew_id"], coord.2);
        assert_eq!(t["title"], "T");
        assert_eq!(t["phase"], "tests");
        // Queue cutover: a planned task waits in the pool as `ready`.
        assert_eq!(t["state"], "ready");
        assert_eq!(t["round"], 1);
        assert_eq!(t["repo_key"], "github.com/o/r");
    }

    #[tokio::test]
    async fn triage_excludes_lane_held_tasks() {
        // A held task rides its lane's census row, never the unassigned
        // bucket. (Pin: green before F3, guards the triage write.)
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, _) = register_contributor(&h, &coord.2).await;
        assigned_task(&h, &coord, &lane_id).await;
        let (status, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{now}");
        assert!(
            now["triage"].as_array().unwrap().iter().all(|e| e["provider"] != "unassigned"),
            "{now}"
        );
    }

    #[tokio::test]
    async fn cancel_unassigned_task_happy_path() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let task_id = planned_task(&h, &coord).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/cancel"),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["task_id"], task_id);
        assert_eq!(body["state"], "cancelled");
        // Cancelled leaves triage: it is no longer unassigned work.
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["task"]["state"], "cancelled");
        let (status, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{now}");
        assert!(
            now["triage"].as_array().unwrap().iter().all(|e| e["provider"] != "unassigned"),
            "{now}"
        );
    }

    #[tokio::test]
    async fn cancel_requires_coordinator() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let task_id = planned_task(&h, &coord).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/cancel"),
            Some(json!({"lane_id": lane_id})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(body["error"], "relay_forbidden");
    }

    #[tokio::test]
    async fn cancel_terminal_task_is_409() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let task_id = planned_task(&h, &coord).await;
        let (status, _) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/cancel"),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        // A cancelled task is terminal: the second cancel is a 409, never
        // a silent no-op.
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/cancel"),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
    }

    #[tokio::test]
    async fn cancel_live_held_task_is_409() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, _) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/cancel"),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
        // The 409 changed nothing: the task is still assigned to its lane.
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["task"]["state"], "assigned");
    }

    #[tokio::test]
    async fn cancel_dead_holder_task_succeeds() {
        // Unregister suspends the holder's task to interrupted (lane id
        // stays); the coordinator cancels the orphan instead of reoffering.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        unregister_lane(&h, &lane_id, &token).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/cancel"),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["state"], "cancelled");
    }

    #[tokio::test]
    async fn cancel_blocked_task_with_live_holder_is_409() {
        // Blocked does not bypass the holder rule: a live holder still
        // 409s, and the task (with its block memory) is untouched — any
        // partial write would 500 on the blocked-memory check. The clear
        // itself is pinned at the store level
        // (`cancel_blocked_task_clears_block_memory`).
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, _) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/decisions",
            Some(lane_body(
                &coord.0,
                json!({
                    "task_id": task_id, "question": "Which?",
                    "options": [{"id": "a", "label": "A"}],
                    "blocks": [task_id], "asked_of": "person",
                }),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["task"]["state"], "blocked");
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/cancel"),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["task"]["state"], "blocked");
    }

    // ── Follow-up: unregister clears block memory (F3 ruling-4) ──

    #[tokio::test]
    async fn unregister_blocked_task_holder_clears_block_memory() {
        // Unregister suspends the lane's task via LeaseLost; a BLOCKED
        // holder must land interrupted with its block memory cleared —
        // without the clear the suspend write 500s on the
        // tasks_blocked_memory check (cancel's precedent: the memory
        // clear rides the state write).
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/decisions",
            Some(lane_body(
                &coord.0,
                json!({
                    "task_id": task_id, "question": "Which?",
                    "options": [{"id": "a", "label": "A"}],
                    "blocks": [task_id], "asked_of": "person",
                }),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["task"]["state"], "blocked");
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/unregister",
            Some(json!({"lane_id": lane_id})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{}/{task_id}", coord.2), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["task"]["state"], "interrupted");
        let memory: Option<String> = sqlx_core::query_scalar::query_scalar(
            "select blocked_from_state::text from relay.tasks where id = $1",
        )
        .bind(task_id.parse::<uuid::Uuid>().unwrap())
        .fetch_one(h.state.pg.pool())
        .await
        .unwrap();
        assert_eq!(memory, None);
    }

    #[tokio::test]
    async fn cancelled_task_never_reoffers() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, _) = register_contributor(&h, &coord.2).await;
        let task_id = planned_task(&h, &coord).await;
        let (status, _) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/cancel"),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        // A sweeper pass far past every lease and grace touches nothing.
        let far = chrono::Utc::now() + chrono::Duration::days(30);
        let report = h.state.pg.relay().relay_sweep_leases(far).await.unwrap();
        assert_eq!(report.interrupted_tasks, 0);
        assert_eq!(report.reoffered_tasks, 0);
        // Still cancelled after the sweep: assign refuses it.
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/assign"),
            Some(lane_body(
                &coord.0,
                json!({
                    "to_lane": lane_id, "title": "T", "phase": "tests",
                    "brief": {"summary": "Do it.", "docs": []},
                    "acceptance": ["green"], "owned_paths": ["app/**"],
                }),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
    }

    #[tokio::test]
    async fn close_happy_path() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        unregister_lane(&h, &lane_id, &token).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/crews/{}/close", coord.2),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["crew_id"], coord.2);
        assert_eq!(body["status"], "closed");
        // A closed crew leaves Now (#426: the screen would take it as its own).
        let (status, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{now}");
        assert!(
            !now["crews"].as_array().unwrap().iter().any(|c| c["id"] == coord.2),
            "the closed crew is not on Now: {now}"
        );
        // The census crew row carries no completed_at (out of brief scope
        // to add one); the stamp itself is pinned at the store level
        // (`close_crew_stamps_completed_at`).
    }

    #[tokio::test]
    async fn close_with_live_lane_is_409() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (_lane_id, _token) = register_contributor(&h, &coord.2).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/crews/{}/close", coord.2),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
        let (status, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{now}");
        assert_eq!(now["crews"][0]["status"], "active");
    }

    /// Back-date a lane's lease past its end: the session died and the
    /// sweeper has not run yet (#398).
    async fn kill_lane_lease(h: &Harness, lane_id: &str) {
        sqlx_core::query::query(
            "update relay.leases set expires_at = current_timestamp - interval '1 minute'
             where lane_id = $1::uuid and kind = 'lane' and state = 'granted'",
        )
        .bind(lane_id)
        .execute(h.state.pg.pool())
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn close_with_dead_lane_closes() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        kill_lane_lease(&h, &lane_id).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/crews/{}/close", coord.2),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "closed");
        assert_eq!(body["released"], json!([lane_id]));
        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        assert!(
            !now["crews"].as_array().unwrap().iter().any(|c| c["id"] == coord.2),
            "the closed crew is not on Now: {now}"
        );
        // The dead session comes back: gone, and the crew is closed to it.
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/heartbeat",
            Some(json!({"lane_id": lane_id})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::GONE, "{body}");
        assert_eq!(body["error"], "relay_lane_gone");
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/reregister",
            Some(json!({"lane_id": lane_id})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert!(body["message"].as_str().unwrap_or("").contains("crew is closed"), "{body}");
    }

    #[tokio::test]
    async fn close_emits_lane_unregistered_for_released_lanes() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, _) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        kill_lane_lease(&h, &lane_id).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/crews/{}/close", coord.2),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        // In order: the lane leaves, its task is interrupted, the crew completes.
        let mut seen = Vec::new();
        loop {
            let event = serde_json::to_value(next_event(&mut rx).await).unwrap();
            let done = event["entity"] == "run" && event["data"]["op"] == "completed";
            seen.push(event);
            if done {
                break;
            }
        }
        let at = |pred: &dyn Fn(&Value) -> bool| seen.iter().position(pred);
        let lane_gone =
            at(&|e| e["entity"] == "lane" && e["action"] == "remove" && e["data"]["id"] == lane_id);
        let interrupted = at(&|e| {
            e["entity"] == "task"
                && e["data"]["op"] == "interrupt"
                && e["data"]["task_id"] == task_id
        });
        let completed = seen.len() - 1;
        assert!(lane_gone.is_some_and(|i| i < completed), "{seen:?}");
        assert!(interrupted.is_some_and(|i| i < completed), "{seen:?}");
    }

    #[tokio::test]
    async fn close_requires_coordinator() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/crews/{}/close", coord.2),
            Some(json!({"lane_id": lane_id})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
        assert_eq!(body["error"], "relay_forbidden");
    }

    #[tokio::test]
    async fn closed_crew_rejects_register_plan_assign() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        // Planned before the close so assign has a task to refuse.
        let task_id = planned_task(&h, &coord).await;
        unregister_lane(&h, &lane_id, &token).await;
        let (status, _) = call(
            &h,
            "POST",
            &format!("/api/relay/crews/{}/close", coord.2),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        // Join the closed crew: 409.
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({"role": "contributor", "family": "claude-code", "crew_id": coord.2})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
        // Plan on the closed crew: 409.
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/tasks/plan",
            Some(lane_body(
                &coord.0,
                json!({"title": "Late", "phase": "tests", "repo_key": "github.com/o/r"}),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
        // Assign on the closed crew: 409.
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/tasks/{task_id}/assign"),
            Some(lane_body(
                &coord.0,
                json!({
                    "to_lane": lane_id, "title": "T", "phase": "tests",
                    "brief": {"summary": "Do it.", "docs": []},
                    "acceptance": ["green"], "owned_paths": ["app/**"],
                }),
            )),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
    }

    #[tokio::test]
    async fn closed_crew_rejects_reregister() {
        // r2 (L0 ruling): a closed crew refuses resumes too — reregister is
        // register by another name, and a live lane on a closed crew strands
        // work no coordinator action can touch.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        unregister_lane(&h, &lane_id, &token).await;
        let (status, _) = call(
            &h,
            "POST",
            &format!("/api/relay/crews/{}/close", coord.2),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/reregister",
            Some(json!({"lane_id": lane_id})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "relay_conflict");
        // Still unregistered: the 409 wrote nothing (heartbeat stays 410).
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/heartbeat",
            Some(json!({"lane_id": lane_id})),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::GONE, "{body}");
        assert_eq!(body["error"], "relay_lane_gone");
    }

    #[tokio::test]
    async fn close_is_idempotent() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/crews/{}/close", coord.2),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/crews/{}/close", coord.2),
            Some(json!({"lane_id": coord.0})),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "closed");
    }

    // ── Crew-change + run-lifecycle SSE ──

    /// The first event matching `entity` + `op`, skipping others (a
    /// mutation can emit several: a lane event plus its tasks'). Fails
    /// naming everything seen when none arrives.
    async fn event_for(
        rx: &mut tokio::sync::broadcast::Receiver<sensei_model::model::events::StateEvent>,
        entity: &str,
        op: &str,
    ) -> Value {
        let mut seen = Vec::new();
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            match tokio::time::timeout_at(deadline, rx.recv()).await {
                Ok(Ok(event)) => {
                    let json = serde_json::to_value(&event).unwrap();
                    if json["entity"] == entity && json["data"]["op"] == op {
                        return json;
                    }
                    seen.push(json);
                }
                _ => panic!("no {entity}/{op} event; saw {seen:?}"),
            }
        }
    }

    /// A lane event as #418 shapes it: the lane's row exactly as `/relay/now`
    /// shows it, plus the op, the lane id and (on suspend/resume) the reason.
    async fn lane_event(
        h: &Harness,
        action: &str,
        op: &str,
        lane_id: &str,
        crew_id: &str,
    ) -> Value {
        let (status, now) = call(h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::OK, "{now}");
        let mut data = now["lanes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["id"] == lane_id)
            .cloned()
            .unwrap_or_else(|| panic!("lane {lane_id} not on Now: {now}"));
        assert_eq!(data["crew_id"], crew_id);
        data["op"] = json!(op);
        data["lane_id"] = json!(lane_id);
        json!({"action": action, "entity": "lane", "key": lane_id, "data": data})
    }

    async fn lane_event_why(
        h: &Harness,
        action: &str,
        op: &str,
        lane_id: &str,
        crew_id: &str,
        reason: &str,
    ) -> Value {
        let mut event = lane_event(h, action, op, lane_id, crew_id).await;
        event["data"]["reason"] = json!(reason);
        event
    }

    #[tokio::test]
    async fn register_emits_lane_registered() {
        // The first live run's hole: a lane joined and the screen stayed
        // still. Join must fire, naming the lane and its crew.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let mut rx = h.state.event_tx.subscribe();
        let (lane_id, _) = register_contributor(&h, &coord.2).await;
        let event = event_for(&mut rx, "lane", "registered").await;
        assert_eq!(event, lane_event(&h, "add", "registered", &lane_id, &coord.2).await);
    }

    #[tokio::test]
    async fn coordinator_register_emits_lane_registered() {
        // The crew-minting register is a join too.
        let h = harness().await;
        let mut rx = h.state.event_tx.subscribe();
        let coord = register_coordinator(&h).await;
        let event = event_for(&mut rx, "lane", "registered").await;
        assert_eq!(event, lane_event(&h, "add", "registered", &coord.0, &coord.2).await);
    }

    #[tokio::test]
    async fn unregister_emits_lane_unregistered() {
        // Leaving removes the row.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/unregister",
            Some(lane_body(&lane_id, json!({}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let event = event_for(&mut rx, "lane", "unregistered").await;
        // A removal names the row by its id: the screen drops it in place.
        assert_eq!(
            event,
            json!({"action": "remove", "entity": "lane", "key": lane_id,
                   "data": {"op": "unregistered", "id": lane_id, "lane_id": lane_id, "crew_id": coord.2}})
        );
    }

    #[tokio::test]
    async fn unregister_keeps_the_legacy_relay_op() {
        // The app's task stream re-reads on `relay`/`unregister` today;
        // the lane event rides beside it until the screen moves over.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, _) = call(
            &h,
            "POST",
            "/api/relay/unregister",
            Some(lane_body(&lane_id, json!({}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let legacy = event_for(&mut rx, "relay", "unregister").await;
        assert_eq!(legacy["action"], "add");
    }

    #[tokio::test]
    async fn unregister_names_the_interrupted_task() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, _) = call(
            &h,
            "POST",
            "/api/relay/unregister",
            Some(lane_body(&lane_id, json!({}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let event = event_for(&mut rx, "task", "interrupt").await;
        assert_eq!(event["action"], "update");
        assert_eq!(event["data"]["task_id"], task_id);
    }

    #[tokio::test]
    async fn reregister_emits_lane_reregistered() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let (status, _) = call(
            &h,
            "POST",
            "/api/relay/unregister",
            Some(lane_body(&lane_id, json!({}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/reregister",
            Some(lane_body(&lane_id, json!({}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let event = event_for(&mut rx, "lane", "reregistered").await;
        assert_eq!(event, lane_event(&h, "add", "reregistered", &lane_id, &coord.2).await);
    }

    #[tokio::test]
    async fn limit_pause_emits_lane_suspended() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, _) =
            limit_pause(&h, &lane_id, &token, "daily", serde_json::Value::Null, None).await;
        assert_eq!(status, StatusCode::OK);
        let event = event_for(&mut rx, "lane", "suspended").await;
        assert_eq!(
            event,
            lane_event_why(&h, "update", "suspended", &lane_id, &coord.2, "limit_pause").await
        );
    }

    #[tokio::test]
    async fn heartbeat_on_a_paused_lane_emits_nothing() {
        // F03 (queue cutover): a beat ends no pause, so it announces no
        // resume — not even with an unknown resume time.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let (status, _) =
            limit_pause(&h, &lane_id, &token, "daily", serde_json::Value::Null, None).await;
        assert_eq!(status, StatusCode::OK);
        let mut rx = h.state.event_tx.subscribe();
        let (status, _) = call(
            &h,
            "POST",
            "/api/relay/heartbeat",
            Some(lane_body(&lane_id, json!({}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(rx.try_recv().is_err(), "a beat on a paused lane emitted an event");
    }

    #[tokio::test]
    async fn plain_heartbeat_emits_nothing() {
        // A routine renewal changes nothing the screen shows: no event
        // every 60 s per lane.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, _) = call(
            &h,
            "POST",
            "/api/relay/heartbeat",
            Some(lane_body(&lane_id, json!({}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(rx.try_recv().is_err(), "a plain beat emitted an event");
    }

    #[tokio::test]
    async fn sweep_lease_loss_emits_lane_suspended_then_beat_resumes() {
        // Lease loss: the sweeper expires the lane (row → suspended), then
        // a late beat re-grants the lease (row → resumed).
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, token) = register_contributor(&h, &coord.2).await;
        let mut rx = h.state.event_tx.subscribe();
        let past_lease = chrono::Utc::now() + chrono::Duration::seconds(301);
        sensei_engine::tasks::relay_lease_sweep::sweep_at(
            &h.state.pg,
            &h.state.event_tx,
            past_lease,
        )
        .await
        .unwrap();
        // Every lane's lease lapsed: one suspend per lane, the
        // coordinator's and this one's.
        let mut suspended = vec![
            event_for(&mut rx, "lane", "suspended").await,
            event_for(&mut rx, "lane", "suspended").await,
        ];
        suspended.sort_by_key(|e| e["data"]["lane_id"].as_str().unwrap().to_string());
        let mut expected = vec![
            lane_event_why(&h, "update", "suspended", &coord.0, &coord.2, "lease_expired").await,
            lane_event_why(&h, "update", "suspended", &lane_id, &coord.2, "lease_expired").await,
        ];
        expected.sort_by_key(|e| e["data"]["lane_id"].as_str().unwrap().to_string());
        assert_eq!(suspended, expected);
        let mut rx = h.state.event_tx.subscribe();
        let (status, _) = call(
            &h,
            "POST",
            "/api/relay/heartbeat",
            Some(lane_body(&lane_id, json!({}))),
            Some(&token),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let event = event_for(&mut rx, "lane", "resumed").await;
        assert_eq!(
            event,
            lane_event_why(&h, "update", "resumed", &lane_id, &coord.2, "lease_regranted").await
        );
    }

    #[tokio::test]
    async fn sweep_names_the_interrupted_task() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let (lane_id, _) = register_contributor(&h, &coord.2).await;
        let task_id = assigned_task(&h, &coord, &lane_id).await;
        let mut rx = h.state.event_tx.subscribe();
        let past_lease = chrono::Utc::now() + chrono::Duration::seconds(301);
        sensei_engine::tasks::relay_lease_sweep::sweep_at(
            &h.state.pg,
            &h.state.event_tx,
            past_lease,
        )
        .await
        .unwrap();
        let event = event_for(&mut rx, "task", "interrupt").await;
        assert_eq!(event["action"], "update");
        assert_eq!(event["data"]["task_id"], task_id);
    }

    #[tokio::test]
    async fn sweep_with_nothing_lapsed_emits_nothing() {
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let _ = register_contributor(&h, &coord.2).await;
        let mut rx = h.state.event_tx.subscribe();
        sensei_engine::tasks::relay_lease_sweep::sweep_at(
            &h.state.pg,
            &h.state.event_tx,
            chrono::Utc::now(),
        )
        .await
        .unwrap();
        assert!(rx.try_recv().is_err(), "an idle sweep emitted an event");
    }

    #[tokio::test]
    async fn close_crew_emits_run_completed() {
        // CONTRACT §3k: the run (the crew's lifecycle) completes on close.
        let h = harness().await;
        let coord = register_coordinator(&h).await;
        let mut rx = h.state.event_tx.subscribe();
        let (status, body) = call(
            &h,
            "POST",
            &format!("/api/relay/crews/{}/close", coord.2),
            Some(lane_body(&coord.0, json!({}))),
            Some(&coord.1),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let event = event_for(&mut rx, "run", "completed").await;
        assert_eq!(
            event,
            json!({
                "action": "update", "entity": "run", "key": coord.2,
                "data": {"op": "completed", "run_id": coord.2, "crew_id": coord.2},
            })
        );
    }

    // ── failure paths ──

    #[tokio::test]
    async fn read_failure_is_500_never_empty() {
        let h = harness().await;
        h.state.pg.pool().close().await;
        let (status, body) = call(&h, "GET", "/relay/now", None, None).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
        assert_eq!(body["error"], "relay_internal");
        // A failed read never answers 200-with-empty either.
        assert_ne!(status, StatusCode::OK);
    }

    // ── #455: the catalogue read and the names every relay read serves ──

    async fn seed_session(
        h: &Harness,
        sid: &str,
        acp: &str,
        host: Option<&str>,
        model: Option<&str>,
        age_days: i32,
    ) {
        sqlx_core::query::query(
            "insert into activity.sessions (client_session_id, acp_id, host, model, started_at)
             values ($1, $2, $3, $4, now() - make_interval(days => $5))",
        )
        .bind(sid)
        .bind(acp)
        .bind(host)
        .bind(model)
        .bind(age_days)
        .execute(h.state.pg.pool())
        .await
        .unwrap();
    }

    async fn clean_slate(h: &Harness) {
        for sql in ["delete from activity.sessions", "delete from sensei.assistant_installs"] {
            sqlx_core::query::query(sql).execute(h.state.pg.pool()).await.unwrap();
        }
    }

    #[tokio::test]
    async fn catalogue_serves_what_this_machine_has_seen() {
        let h = harness().await;
        clean_slate(&h).await;
        seed_session(&h, "cat-claude", "claude", None, Some("claude-opus-4-1"), 0).await;
        seed_session(&h, "cat-cursor", "cursor", Some("cursor"), Some("claude-sonnet-4-5"), 1)
            .await;
        seed_session(&h, "cat-codex", "codex", None, None, 9).await;
        seed_session(&h, "cat-cowork", "cowork", None, None, 2).await;
        sqlx_core::query::query(
            "insert into sensei.assistant_installs (catalogue_id, installed, config_path, configured, detected_at)
             values ('cursor', true, '/home/x/.cursor/mcp.json', true, now()),
                    ('claude-desktop', true, '/home/x/claude.json', true, now())",
        )
        .execute(h.state.pg.pool())
        .await
        .unwrap();
        let (status, body) = call(&h, "GET", "/relay/catalogue", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let assistants = body["assistants"].as_array().unwrap_or_else(|| panic!("{body}"));
        let ids: Vec<&str> = assistants.iter().map(|a| a["id"].as_str().unwrap()).collect();
        assert_eq!(
            ids,
            ["claude", "codex"],
            "ordered by sessions this week, Claude Desktop never offered: {body}"
        );
        assert_eq!(assistants[0]["name"], "Claude Code");
        assert_eq!(assistants[0]["kind"], "assistant");
        assert_eq!(assistants[0]["sessions_week"], 1);
        assert_eq!(
            assistants[0]["launch"],
            Value::Null,
            "no workspace/crew context, no launch (#513)"
        );
        assert_eq!(assistants[0]["installed"], Value::Null, "never detected reads null");
        assert!(assistants[0]["last_used_at"].is_string());
        assert_eq!(assistants[1]["name"], "Codex");
        assert_eq!(assistants[1]["sessions_week"], 0);
        assert!(assistants[1]["last_used_at"].is_string(), "{body}");
        let editors = body["editors"].as_array().unwrap();
        assert_eq!(editors.len(), 1, "{body}");
        assert_eq!(editors[0]["id"], "cursor");
        assert_eq!(editors[0]["name"], "Cursor");
        assert_eq!(editors[0]["kind"], "editor");
        assert_eq!(editors[0]["installed"], true);
        assert_eq!(editors[0]["models"], json!(["claude-sonnet-4-5"]));
        assert_eq!(editors[0]["mcp_config"], "/home/x/.cursor/mcp.json");
        assert!(editors[0]["last_used_at"].is_string());
        let unknown = body["unknown"].as_array().unwrap();
        assert_eq!(unknown.len(), 1, "{body}");
        assert_eq!(unknown[0]["id"], "cowork");
        assert_eq!(unknown[0]["name"], "Cowork");
        assert_eq!(unknown[0]["kind"], "unknown");
    }

    #[tokio::test]
    async fn an_installed_tool_is_seen_without_a_session_and_unconfigured_has_no_config() {
        let h = harness().await;
        clean_slate(&h).await;
        sqlx_core::query::query(
            "insert into sensei.assistant_installs (catalogue_id, installed, config_path, configured, detected_at)
             values ('zed', true, '/home/x/.config/zed/settings.json', false, now())",
        )
        .execute(h.state.pg.pool())
        .await
        .unwrap();
        let (status, body) = call(&h, "GET", "/relay/catalogue", None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let zed = &body["editors"][0];
        assert_eq!(zed["id"], "zed", "{body}");
        assert_eq!(zed["last_used_at"], Value::Null);
        assert_eq!(zed["models"], json!([]));
        assert_eq!(zed["mcp_config"], Value::Null, "sensei is not configured there");
    }

    #[tokio::test]
    async fn catalogue_launch_resolves_the_crew_repo_then_the_workspace_first() {
        let h = harness().await;
        clean_slate(&h).await;
        seed_session(&h, "cat-launch", "claude", None, None, 0).await;
        let (_, _, crew_id) = register_coordinator(&h).await;
        let ws: (uuid::Uuid,) = sqlx_core::query_as::query_as(
            "insert into sensei.workspaces (name) values ('launch-probe-ep-ws') returning id",
        )
        .fetch_one(h.state.pg.pool())
        .await
        .unwrap();
        for (tag, join_ws) in ["crew", "ws"].iter().map(|t| (*t, *t == "ws")) {
            let key = format!("launch-probe-ep-{tag}");
            let path = format!("/tmp/launch-probe-ep-{tag}");
            let repo: (uuid::Uuid,) = sqlx_core::query_as::query_as(
                "insert into sensei.repositories (repo_key, name) values ($1, $2)
                 on conflict (repo_key) do update set repo_key = excluded.repo_key returning id",
            )
            .bind(&key)
            .bind(format!("probe-ep-{tag}"))
            .fetch_one(h.state.pg.pool())
            .await
            .unwrap();
            let root: (uuid::Uuid,) = sqlx_core::query_as::query_as(
                "insert into sensei.folders_to_watch (path, name) values ($1, $2)
                 on conflict (path) do update set path = excluded.path returning id",
            )
            .bind(&path)
            .bind(format!("probe-ep-{tag}"))
            .fetch_one(h.state.pg.pool())
            .await
            .unwrap();
            sqlx_core::query::query(
                "insert into sensei.folders (root_id, repository_id, name, path, abs_path, kind)
                 values ($1, $2, $3, $4, $5, 'git') on conflict (abs_path) do nothing",
            )
            .bind(root.0)
            .bind(repo.0)
            .bind(format!("probe-ep-{tag}"))
            .bind(&path)
            .bind(&path)
            .execute(h.state.pg.pool())
            .await
            .unwrap();
            if join_ws {
                sqlx_core::query::query(
                    "insert into sensei.repositories_in_workspaces (workspace_id, repository_id)
                     values ($1, $2) on conflict do nothing",
                )
                .bind(ws.0)
                .bind(repo.0)
                .execute(h.state.pg.pool())
                .await
                .unwrap();
            }
        }
        sqlx_core::query::query(
            "update relay.crews set repo_key = 'launch-probe-ep-crew' where id = $1",
        )
        .bind(uuid::Uuid::parse_str(&crew_id).unwrap())
        .execute(h.state.pg.pool())
        .await
        .unwrap();
        // The crew's checkout wins.
        let uri = format!("/relay/catalogue?workspace_id={}&crew_id={crew_id}", ws.0);
        let (status, body) = call(&h, "GET", &uri, None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let claude = body["assistants"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == "claude")
            .unwrap()
            .clone();
        assert_eq!(claude["launch"], json!("cd \"/tmp/launch-probe-ep-crew\" && claude"), "{body}");
        // No crew repo: the workspace's first checkout.
        sqlx_core::query::query("update relay.crews set repo_key = null where id = $1")
            .bind(uuid::Uuid::parse_str(&crew_id).unwrap())
            .execute(h.state.pg.pool())
            .await
            .unwrap();
        let (status, body) = call(&h, "GET", &uri, None, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let claude = body["assistants"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == "claude")
            .unwrap()
            .clone();
        assert_eq!(claude["launch"], json!("cd \"/tmp/launch-probe-ep-ws\" && claude"), "{body}");
        // Cleanup: leases, then lanes, then the crew.
        sqlx_core::query::query(
            "delete from relay.leases where lane_id in (select id from relay.lanes where crew_id = $1)",
        )
        .bind(uuid::Uuid::parse_str(&crew_id).unwrap())
        .execute(h.state.pg.pool())
        .await
        .unwrap();
        sqlx_core::query::query("delete from relay.lanes where crew_id = $1")
            .bind(uuid::Uuid::parse_str(&crew_id).unwrap())
            .execute(h.state.pg.pool())
            .await
            .unwrap();
        sqlx_core::query::query("delete from relay.crews where id = $1")
            .bind(uuid::Uuid::parse_str(&crew_id).unwrap())
            .execute(h.state.pg.pool())
            .await
            .unwrap();
        sqlx_core::query::query(
            "delete from sensei.repositories_in_workspaces where workspace_id = $1",
        )
        .bind(ws.0)
        .execute(h.state.pg.pool())
        .await
        .unwrap();
        sqlx_core::query::query("delete from sensei.workspaces where id = $1")
            .bind(ws.0)
            .execute(h.state.pg.pool())
            .await
            .unwrap();
        for tag in ["crew", "ws"] {
            let path = format!("/tmp/launch-probe-ep-{tag}");
            sqlx_core::query::query("delete from sensei.folders where abs_path = $1")
                .bind(&path)
                .execute(h.state.pg.pool())
                .await
                .unwrap();
            sqlx_core::query::query("delete from sensei.folders_to_watch where path = $1")
                .bind(&path)
                .execute(h.state.pg.pool())
                .await
                .unwrap();
            sqlx_core::query::query("delete from sensei.repositories where repo_key = $1")
                .bind(format!("launch-probe-ep-{tag}"))
                .execute(h.state.pg.pool())
                .await
                .unwrap();
        }
    }

    #[tokio::test]
    async fn a_failed_catalogue_read_is_a_500_with_no_lists() {
        let h = harness().await;
        sqlx_core::query::query("alter view sensei.assistant_catalogue_words rename to gone_words")
            .execute(h.state.pg.pool())
            .await
            .unwrap();
        let (status, body) = call(&h, "GET", "/relay/catalogue", None, None).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
        assert!(body.get("assistants").is_none(), "{body}");
    }

    #[tokio::test]
    async fn every_relay_read_names_the_lane_from_the_catalogue() {
        let h = harness().await;
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({"role": "coordinator", "family": "claude-code", "host": "zed"})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let crew = body["crew_id"].as_str().unwrap().to_string();
        let (status, body) = call(
            &h,
            "POST",
            "/api/relay/register",
            Some(json!({"role": "contributor", "family": "muse", "crew_id": crew})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (muse, muse_token) = (
            body["lane_id"].as_str().unwrap().to_string(),
            body["lane_token"].as_str().unwrap().to_string(),
        );

        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        let lanes = now["lanes"].as_array().unwrap();
        let coord = lanes.iter().find(|l| l["role"] == "coordinator").unwrap();
        assert_eq!(coord["family_name"], "Claude Code", "{coord}");
        assert_eq!(coord["family_kind"], "assistant");
        assert_eq!(coord["host_name"], "Zed");
        assert_eq!(coord["host_kind"], "editor");
        let m = lanes.iter().find(|l| l["id"] == muse).unwrap();
        assert_eq!(m["family_name"], "Muse", "{m}");
        assert_eq!(m["family_kind"], "assistant");
        assert_eq!(m["host_name"], Value::Null);
        assert_eq!(m["host_kind"], Value::Null);

        // A run: Task 0 claimed by the muse lane.
        let item = triage_item(&h).await;
        let (status, body) = call(
            &h,
            "POST",
            "/relay/runs",
            Some(json!({"title": "S", "goal": "G", "item_ids": [item], "repo_key": "github.com/o/r", "start": true})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        let run_id = body["run_id"].as_str().unwrap().to_string();
        let task0 = body["planning_task_id"].as_str().unwrap().to_string();
        let (status, body) = claim_next(&h, &muse, &muse_token).await;
        assert_eq!(status, StatusCode::OK, "{body}");

        let (_, now) = call(&h, "GET", "/relay/now", None, None).await;
        let task =
            now["run_tasks"].as_array().unwrap().iter().find(|t| t["task_id"] == task0).unwrap();
        assert_eq!(task["lane"]["family_name"], "Muse", "{task}");

        let (status, detail) = call(&h, "GET", &format!("/relay/runs/{run_id}"), None, None).await;
        assert_eq!(status, StatusCode::OK, "{detail}");
        let members = detail["members"].as_array().unwrap();
        assert!(!members.is_empty(), "{detail}");
        for m in members {
            let want = if m["family"] == "muse" { "Muse" } else { "Claude Code" };
            assert_eq!(m["family_name"], want, "{m}");
        }

        let (status, view) =
            call(&h, "GET", &format!("/relay/tasks/{crew}/{task0}"), None, None).await;
        assert_eq!(status, StatusCode::OK, "{view}");
        assert_eq!(view["task"]["lane"]["family_name"], "Muse", "{view}");
    }
}
