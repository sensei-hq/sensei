//! Workflow endpoints (#41/#42 transport): config resolution, gated
//! command runs, approval adjudication, and the atomic actions an ACP
//! agent drives (issue/branch/worktree). Sensei provides primitives
//! and records state; the agent executes the flow — there is no
//! executor loop here by design (see the guideline-workflow design).

use super::err;
use crate::api::state::AppState;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Json;
use sensei_engine::workflow_actions::{
    CommandOutcome, SystemRunner, branch_ensure, issue_ensure, resolve_command_allowlist,
    resolve_workflow_config, resume_command_approval, run_gated_command, worktree_ensure,
};
use sensei_foundation::workflow::WorkflowConfig;
use std::path::PathBuf;

/// The ACP id whose workflow overrides apply for a workspace param
/// (name or uuid), via the workspace row's `preferred_acp`.
async fn resolve_acp_for_workspace(
    state: &AppState,
    workspace: Option<&str>,
) -> Result<Option<String>, (StatusCode, Json<serde_json::Value>)> {
    let Some(ws) = workspace.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let uuid = crate::api::util::resolve_workspace_uuid(state, ws)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let Some(uuid) = uuid else { return Ok(None) };
    // `preferred_acp` is not in get_workspace's projection — read it directly.
    let pool = state.pg.pool().clone();
    let acp: Option<String> = sqlx_core::query_scalar::query_scalar(
        "SELECT preferred_acp FROM sensei.workspaces WHERE id = $1",
    )
    .bind(uuid)
    .fetch_optional(&pool)
    .await
    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .flatten();
    Ok(acp.filter(|s| !s.is_empty()))
}

/// Resolve the effective workflow config for a workspace (or globally
/// when none is named): ACP override (from the workspace's
/// `preferred_acp`) > global `workflow.*` DB keys > shipped defaults.
async fn resolve_for(
    state: &AppState,
    workspace: Option<&str>,
) -> Result<(WorkflowConfig, Option<String>), (StatusCode, Json<serde_json::Value>)> {
    let acp = resolve_acp_for_workspace(state, workspace).await?;
    let config = resolve_workflow_config(&state.pg, acp.as_deref())
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok((config, acp))
}

#[derive(serde::Deserialize)]
pub(crate) struct WorkflowConfigQuery {
    pub workspace: Option<String>,
}

/// GET /api/workflow/config?workspace=<name|uuid>
pub(crate) async fn get_workflow_config(
    State(state): State<AppState>,
    Query(q): Query<WorkflowConfigQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let (config, acp) = resolve_for(&state, q.workspace.as_deref()).await?;
    Ok(Json(serde_json::json!({
        "issue_tool": config.issue_tool,
        "spec_tool": config.spec_tool,
        "flow": config.flow,
        "parallel": config.parallel,
        "pr_approval": config.pr_approval,
        "command_approval": config.command_approval,
        "review_depth": config.review_depth,
        "review_adversarial": config.review_adversarial,
        "acp": acp,
    })))
}

#[derive(serde::Deserialize)]
pub(crate) struct RunCommandBody {
    pub argv: Vec<String>,
    pub cwd: Option<String>,
    pub workspace: Option<String>,
}

fn outcome_json(outcome: &CommandOutcome) -> serde_json::Value {
    match outcome {
        CommandOutcome::Ran { success, output } => {
            serde_json::json!({ "status": "ran", "success": success, "output": output })
        }
        CommandOutcome::PendingApproval { id } => {
            serde_json::json!({ "status": "pending_approval", "id": id })
        }
        CommandOutcome::Denied { reason } => {
            serde_json::json!({ "status": "denied", "reason": reason })
        }
    }
}

/// POST /api/workflow/run-command — decide under the resolved config +
/// allowlist, then run / park pending / refuse. The transport behind
/// the MCP `run_command` tool and any future executor.
pub(crate) async fn run_command(
    State(state): State<AppState>,
    Json(body): Json<RunCommandBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if body.argv.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "argv must not be empty"));
    }
    let (config, _acp) = resolve_for(&state, body.workspace.as_deref()).await?;
    let allowlist = resolve_command_allowlist(&state.pg)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let cwd = body.cwd.as_deref().map(PathBuf::from);
    let outcome = run_gated_command(
        &SystemRunner,
        &state.pg,
        &config,
        &allowlist,
        &body.argv,
        cwd.as_deref(),
    )
    .await
    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(outcome_json(&outcome)))
}

/// GET /api/workflow/approvals — pending command approvals, oldest first.
pub(crate) async fn list_approvals(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let rows = state
        .pg
        .list_pending_command_approvals()
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "approvals": rows })))
}

#[derive(serde::Deserialize)]
pub(crate) struct DecideApprovalBody {
    pub approve: bool,
    pub decided_by: Option<String>,
}

/// POST /api/workflow/approvals/{id}/decide — adjudicate a pending
/// approval (Relay inbox or any surface): approved runs the stored
/// argv now, denied records the refusal. Unknown id → 404; already
/// decided → 409 (the first recorded decision stands).
pub(crate) async fn decide_approval(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(body): Json<DecideApprovalBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let row = state
        .pg
        .get_command_approval(id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let Some(row) = row else {
        return Err(err(StatusCode::NOT_FOUND, format!("command approval {id} not found")));
    };
    if row["status"].as_str() != Some("pending") {
        return Err(err(
            StatusCode::CONFLICT,
            format!("command approval {id} is not pending (status: {})", row["status"]),
        ));
    }
    let decided_by =
        body.decided_by.filter(|s| !s.is_empty()).unwrap_or_else(|| "sensei-app".to_string());
    let outcome = resume_command_approval(&SystemRunner, &state.pg, id, body.approve, &decided_by)
        .await
        .map_err(|e| {
            if e.contains("not pending") || e.contains("already decided") {
                err(StatusCode::CONFLICT, e)
            } else {
                err(StatusCode::INTERNAL_SERVER_ERROR, e)
            }
        })?;
    Ok(Json(outcome_json(&outcome)))
}

#[derive(serde::Deserialize)]
pub(crate) struct EnsureIssueBody {
    pub title: String,
    pub body: String,
    pub cwd: Option<String>,
    pub workspace: Option<String>,
}

/// POST /api/workflow/issues — `issue.ensure` under the resolved
/// config's issue tool (find-or-create by exact title).
pub(crate) async fn ensure_issue(
    State(state): State<AppState>,
    Json(body): Json<EnsureIssueBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let (config, _acp) = resolve_for(&state, body.workspace.as_deref()).await?;
    let cwd = body.cwd.as_deref().map(PathBuf::from);
    let ref_url =
        issue_ensure(&SystemRunner, &config.issue_tool, &body.title, &body.body, cwd.as_deref())
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "ref": ref_url })))
}

#[derive(serde::Deserialize)]
pub(crate) struct EnsureBranchBody {
    pub repo: String,
    pub branch: String,
    pub base: Option<String>,
}

/// POST /api/workflow/branch — `branch.create` (idempotent).
pub(crate) async fn ensure_branch(
    State(_state): State<AppState>,
    Json(body): Json<EnsureBranchBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let base = body.base.filter(|s| !s.is_empty()).unwrap_or_else(|| "develop".to_string());
    let created = branch_ensure(&SystemRunner, &PathBuf::from(&body.repo), &body.branch, &base)
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "created": created })))
}

#[derive(serde::Deserialize)]
pub(crate) struct EnsureWorktreeBody {
    pub repo: String,
    pub path: String,
    pub branch: String,
}

/// POST /api/workflow/worktree — `worktree.add` (idempotent).
pub(crate) async fn ensure_worktree(
    State(_state): State<AppState>,
    Json(body): Json<EnsureWorktreeBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let created = worktree_ensure(
        &SystemRunner,
        &PathBuf::from(&body.repo),
        &PathBuf::from(&body.path),
        &body.branch,
    )
    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(serde_json::json!({ "created": created })))
}
