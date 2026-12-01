//! `/api/knowledge/*` — memory CRUD, proposals, outcomes, context assembly.

use crate::api::handlers::err;
use crate::api::state::AppState;
use crate::db::pg_store::{InsertMemory, OutcomeRow};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::Json,
};
use serde::Deserialize;

/// Resolve a governance namespace from either an explicit `namespace_id` or a
/// `(gov_scope, folder)` pair against the repo's namespace memberships. Shared
/// by rule authoring and promotion so the resolution rule lives in one place.
async fn resolve_target_namespace(
    state: &AppState,
    namespace_id: Option<&str>,
    gov_scope: Option<&str>,
    folder: Option<&str>,
    workspace: Option<&str>,
) -> Result<Option<uuid::Uuid>, (StatusCode, Json<serde_json::Value>)> {
    if let Some(ns) = namespace_id.filter(|s| !s.is_empty()) {
        return Ok(Some(
            uuid::Uuid::parse_str(ns)
                .map_err(|_| err(StatusCode::BAD_REQUEST, "bad namespace_id"))?,
        ));
    }
    let Some(scope) = gov_scope.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    // `general`/`user` are always-on rungs with no namespace row — a NULL
    // namespace_id is the CORRECT resolution for them.
    if matches!(scope, "general" | "user") {
        return Ok(None);
    }
    // No target at all → preserve the historical NULL resolution (the caller gave
    // a scope but nothing to resolve it against).
    if folder.filter(|s| !s.is_empty()).is_none() && workspace.filter(|s| !s.is_empty()).is_none() {
        return Ok(None);
    }
    // Resolve the target repo from folder OR workspace (#109: the MCP forwards a cwd
    // `folder` that mis-resolves to the container; an explicit `workspace` resolves
    // server-side via resolve_folder). FAIL CLOSED: a *specific* gov_scope whose
    // namespace can't be resolved errors rather than falling back to the always-on
    // `general` rung (which would govern every workspace at the caller's enforcement).
    let (_path, fid) = resolve_folder(state, folder, workspace).await?;
    match state
        .pg
        .namespace_for_folder_scope(&fid, scope)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?
    {
        Some(ns) => Ok(Some(ns)),
        None => Err(err(
            StatusCode::BAD_REQUEST,
            format!(
                "cannot resolve gov_scope '{scope}': the target repo is not a member of any '{scope}'-scoped namespace — bind it to one, or pass an explicit namespace_id"
            ),
        )),
    }
}

// ============================================================================
// GET /api/knowledge/memories?status=&scope=&workspace_id=&limit=
// ============================================================================

#[derive(Deserialize)]
pub(crate) struct ListQuery {
    pub status: Option<String>,
    pub scope: Option<String>,
    pub workspace_id: Option<String>,
    pub limit: Option<i64>,
}

/// Valid `?status=` values: the `sensei.memory_status` labels, pinned to the
/// enum by `memory_status_filter_matches_enum` below.
const MEMORY_STATUSES: &[&str] =
    &["proposed", "active", "reinforced", "challenged", "battle_tested", "archived", "rejected"];

pub(crate) async fn list_memories(
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if let Some(s) = q.status.as_deref()
        && !MEMORY_STATUSES.contains(&s)
    {
        return Err(err(
            StatusCode::BAD_REQUEST,
            format!("unknown status '{s}' (want one of: {})", MEMORY_STATUSES.join(", ")),
        ));
    }
    let pid = match q.workspace_id {
        Some(s) => Some(
            uuid::Uuid::parse_str(&s)
                .map_err(|_| err(StatusCode::BAD_REQUEST, "bad workspace_id"))?,
        ),
        None => None,
    };
    let rows = state
        .pg
        .list_memories(pid, q.status.as_deref(), q.scope.as_deref(), q.limit.unwrap_or(200))
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(serde_json::json!({ "memories": rows })))
}

// ============================================================================
// GET /api/knowledge/memories/:id
// ============================================================================

pub(crate) async fn get_memory(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let mid = uuid::Uuid::parse_str(&id).map_err(|_| err(StatusCode::BAD_REQUEST, "bad id"))?;
    // get_memory_detail already surfaces `evidence` (session rows + save-time source
    // notes, nullable session_id) — no extra merge needed here.
    let detail = state.pg.get_memory_detail(mid).await.map_err(|e| {
        if e.contains("not found") {
            err(StatusCode::NOT_FOUND, "memory not found")
        } else {
            err(StatusCode::INTERNAL_SERVER_ERROR, &e)
        }
    })?;
    Ok(Json(detail))
}

// ============================================================================
// GET /api/knowledge/context?workspace_id=&limit=&tags=csv&slot=&feature=
// ============================================================================

#[derive(Deserialize)]
pub(crate) struct ContextQuery {
    /// Workspace UUID (the historical contract).
    pub workspace_id: Option<String>,
    /// Workspace name OR UUID — the shape the sensei MCP proxy sends, since
    /// `resolve_workspace` yields a name. Resolved daemon-side to the UUID via the
    /// shared `resolve_workspace_uuid`, mirroring `get_folder_commands`.
    pub workspace: Option<String>,
    pub limit: Option<i64>,
    pub tags: Option<String>,
    /// Optional spine slot hint (`sensei.spine_slot`) — when present, memories
    /// anchored to this slot (+ optional `feature`) lead the assembled bundle
    /// (see `PgStore::assemble_context`'s `slot` param). Absent → unchanged
    /// general blend, exactly the prior behavior.
    pub slot: Option<String>,
    /// Feature name for a feature-scope slot (brief/plan/tests). Ignored when
    /// `slot` is absent.
    pub feature: Option<String>,
}

pub(crate) async fn get_context(
    State(state): State<AppState>,
    Query(q): Query<ContextQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    // Accept EITHER `workspace_id` (uuid) OR `workspace` (name or uuid). Both go
    // through the shared resolver so a name resolves to the real UUID and a raw
    // UUID passes straight through — additive, the uuid contract is unchanged.
    let ident = q
        .workspace_id
        .as_deref()
        .or(q.workspace.as_deref())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "workspace_id or workspace required"))?;
    let pid = crate::api::util::resolve_workspace_uuid(&state, ident)
        .await
        .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "workspace lookup failed"))?
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "bad workspace_id"))?;
    let tags: Option<Vec<String>> = q.tags.map(|s| {
        s.split(',').filter(|t| !t.trim().is_empty()).map(|t| t.trim().to_string()).collect()
    });
    let stack_ids = state
        .pg
        .get_workspace_stack_ids(&pid)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    let slot = q
        .slot
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(|s| (s, q.feature.as_deref().filter(|f| !f.is_empty())));
    let blob = state
        .pg
        .assemble_context(&crate::db::pg_store::ContextQuery {
            workspace_id: pid,
            stack_ids: &stack_ids,
            tags: tags.as_deref(),
            limit: q.limit.unwrap_or(200),
            slot,
        })
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(blob))
}

// ============================================================================
// GET /api/knowledge/rules?folder=<abs_path>  — governance Tier-1 resolution
// ============================================================================

#[derive(Deserialize)]
pub(crate) struct RulesQuery {
    /// Absolute path of the repo whose governing rules to resolve.
    pub folder: Option<String>,
    /// Workspace name OR UUID — the shape the sensei MCP proxy knows (it resolves
    /// the caller to a workspace, not to the repo's abs_path). Resolved daemon-side
    /// to the workspace's root repo abs_path, so a caller that knows the workspace
    /// but not the folder still gets the right ruleset.
    pub workspace: Option<String>,
    /// `md` → return rendered Markdown (`markdown` field) instead of the raw
    /// `rules` array — the shape the SessionStart/PreCompact hooks inject
    /// directly (D-INJECT). Any other value / omitted → the JSON rules array.
    pub format: Option<String>,
    /// Comma-separated enforcement tiers to include when `format=md` (e.g.
    /// `mandatory,required`). Omitted → all tiers. Ignored for the JSON shape.
    pub tiers: Option<String>,
}

/// Resolve the rules governing a repo: gather its namespace memberships + the
/// always-on general/user scopes, ordered by enforcement then scope level,
/// deduped, with the mandatory (non-overridable) ones flagged.
///
/// Accepts EITHER `folder=<abs_path>` (the historical contract) OR
/// `workspace=<name|uuid>` → resolved to the workspace's root repo abs_path.
pub(crate) async fn get_rules(
    State(state): State<AppState>,
    Query(q): Query<RulesQuery>,
) -> Result<axum::response::Response, (StatusCode, Json<serde_json::Value>)> {
    use axum::response::IntoResponse;
    let (folder_path, folder_id) =
        resolve_folder(&state, q.folder.as_deref(), q.workspace.as_deref()).await?;
    let (ruleset, dojo_state) = resolve_repo_ruleset(&state, &folder_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    let rules_incomplete = dojo_state.rules_incomplete();

    // Markdown push shape (D-INJECT): the hooks fetch rendered, tier-filtered
    // Markdown as PLAIN TEXT (no client-side jq — macOS ships without it) and
    // inject it straight into additionalContext.
    if q.format.as_deref() == Some("md") {
        let tiers: Vec<&str> = match q.tiers.as_deref().filter(|s| !s.is_empty()) {
            Some(list) => list
                .split(',')
                .map(str::trim)
                .filter(|t| crate::governance::ALL_TIERS.contains(t))
                .collect(),
            None => crate::governance::ALL_TIERS.to_vec(),
        };
        let markdown = crate::governance::render_rules_tiers(&ruleset, &tiers);
        // The hooks skip a `{` body, so the unavailable state rides a leading
        // banner whatever `tiers` says — without it an outage silently drops
        // every adopted rule from the injection.
        let markdown = match &dojo_state {
            DojoRulesState::Unavailable { reason } => format!(
                "> ⚠ Dōjō rules unavailable ({reason}): adopted organization rules, including mandatory ones, are NOT included below.\n\n{markdown}"
            ),
            _ => markdown,
        };
        return Ok((
            [(axum::http::header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
            markdown,
        )
            .into_response());
    }

    Ok(Json(serde_json::json!({
        "folder": folder_path,
        "total": ruleset.total,
        "mandatory_count": ruleset.mandatory_count,
        "rules": ruleset.rules,
        "dojo_rules": dojo_state,
        "rules_incomplete": rules_incomplete,
    }))
    .into_response())
}

/// Resolve the global ruleset (user + general scope) and write it to
/// `<dir>/rules.md`, returning the path and rule count. `dir` is injected so the
/// daemon passes `~/.sensei` and tests can pass a temp dir.
pub(crate) async fn materialize_global_rules(
    pg: &crate::db::pg_store::PgStore,
    dir: &std::path::Path,
) -> Result<(std::path::PathBuf, usize), String> {
    // The always-on global set = general/user memories + the packs adopted at those
    // scopes (D-SEED: the bundled constitution + ponytail resolve into ~/.sensei/
    // rules.md, offline). `None` = no folder → only general/user pack adoptions.
    // Folded here, not in resolve_global_rules, so the LLM consolidation path
    // (rule_consolidation) keeps operating on learned memories, not curated packs.
    let mut raw = pg.resolve_global_rules().await?;
    // Fail closed: a pack-resolution DB error must NOT silently drop adopted
    // (possibly mandatory) pack rules from the governing set — propagate it.
    raw.extend(pg.resolve_local_pack_raws(None).await?);
    let ruleset = crate::governance::structure_ruleset(raw);
    // Prefer an approved Tier-2 (LLM-merged) ruleset; fall back to the Tier-1 render.
    let md = match pg.get_consolidated_ruleset("global", Some("approved")).await? {
        Some(row) => crate::governance::wrap_managed(row["content"].as_str().unwrap_or_default()),
        None => crate::governance::render_rules_md(&ruleset),
    };
    std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    let path = dir.join("rules.md");
    std::fs::write(&path, md).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok((path, ruleset.total))
}

/// POST /api/knowledge/rules/materialize — regenerate the global ~/.sensei/rules.md now.
pub(crate) async fn materialize_rules(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let dir = crate::paths::sensei_dir();
    let (path, count) = materialize_global_rules(&state.pg, &dir)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(serde_json::json!({ "path": path.display().to_string(), "rules": count })))
}

/// Managed-block marker used to bracket the sensei pointer inside the user's
/// global `~/.claude/CLAUDE.md`. Any content between the two lines is owned by
/// the daemon and safe to rewrite on every startup; content outside is
/// user-authored and preserved verbatim.
const CLAUDE_MD_BEGIN: &str = "<!-- sensei:global-rules-pointer BEGIN -->";
const CLAUDE_MD_END: &str = "<!-- sensei:global-rules-pointer END -->";

/// The one-line pointer body itself. Kept short so it costs almost nothing on
/// every message. References the file the daemon just materialized so any ACP
/// (Claude Code, non-Claude ACPs that also read CLAUDE.md, or a post-compact
/// Claude session) knows where the resolved global rules live.
fn render_pointer_block(rules_path: &std::path::Path) -> String {
    format!(
        "{begin}\n\
         Global governance rules resolved by sensei live at `{path}`. \
         Rules flagged **mandatory** are non-negotiable and cannot be \
         overridden by more-specific scopes.\n\
         {end}\n",
        begin = CLAUDE_MD_BEGIN,
        end = CLAUDE_MD_END,
        path = rules_path.display(),
    )
}

/// Splice `new_block` into `existing`, replacing any prior sensei-managed block
/// (between `CLAUDE_MD_BEGIN` and `CLAUDE_MD_END`). If no prior block exists,
/// appends the new block after one blank line so it sits at the end of the
/// file without smashing into pre-existing user content. Pure — returns the
/// new file contents.
pub(crate) fn splice_pointer_block(existing: &str, new_block: &str) -> String {
    if let Some(begin_idx) = existing.find(CLAUDE_MD_BEGIN)
        && let Some(end_rel) = existing[begin_idx..].find(CLAUDE_MD_END)
    {
        let end_idx = begin_idx + end_rel + CLAUDE_MD_END.len();
        // Also swallow one trailing newline so we don't accumulate blank
        // lines across re-runs.
        let after = existing[end_idx..].strip_prefix('\n').unwrap_or(&existing[end_idx..]);
        let mut out = String::with_capacity(existing.len() + new_block.len());
        out.push_str(&existing[..begin_idx]);
        out.push_str(new_block);
        out.push_str(after);
        return out;
    }
    let mut out = existing.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(new_block);
    out
}

/// Whether THIS daemon may write the pointer into the user's `~/.claude/CLAUDE.md`.
///
/// Only the default instance. An isolated one (the e2e instance, a dev
/// instance) has its own data dir, but `~/.claude/CLAUDE.md` is the USER's,
/// shared by every Claude session on the machine: an e2e daemon rewrote it to
/// point at `~/.sensei-e2e/rules.md` for the length of a run, and an
/// interrupted run left it there (#248). Same decision, and same shape, as
/// `transcript_scheduler::ingests_transcripts`.
pub(crate) fn writes_user_claude_md(isolated_instance: bool) -> bool {
    !isolated_instance
}

/// Upsert the sensei pointer block into the user's global `~/.claude/CLAUDE.md`.
/// Only touches an existing file (no-op if the file is missing) — sensei never
/// creates a global CLAUDE.md on behalf of the user; if they haven't set up
/// Claude Code globally, the session-start hook at
/// `marketplace/plugins/sensei/hooks/session-start` covers rules injection
/// on its own. Idempotent: rerun replaces the managed block, preserves
/// everything else. Returns the path written and whether it changed.
pub(crate) fn upsert_pointer_in_claude_md(
    claude_md: &std::path::Path,
    rules_path: &std::path::Path,
) -> Result<Option<(std::path::PathBuf, bool)>, String> {
    if !claude_md.exists() {
        return Ok(None);
    }
    let existing = std::fs::read_to_string(claude_md)
        .map_err(|e| format!("read {}: {e}", claude_md.display()))?;
    let new_block = render_pointer_block(rules_path);
    let out = splice_pointer_block(&existing, &new_block);
    if out == existing {
        return Ok(Some((claude_md.to_path_buf(), false)));
    }
    std::fs::write(claude_md, out).map_err(|e| format!("write {}: {e}", claude_md.display()))?;
    Ok(Some((claude_md.to_path_buf(), true)))
}

// ============================================================================
// POST /api/knowledge/proposals  — propose_memory
// POST /api/knowledge/memories   — save_memory (explicit)
// ============================================================================

#[derive(Deserialize)]
pub(crate) struct MemoryBody {
    pub workspace_id: Option<String>,
    pub scope: String,
    pub scope_filter: Option<String>,
    #[serde(rename = "type")]
    pub mtype: String,
    pub title: String,
    pub content: String,
    pub impact: Option<String>,
    /// Optional save-time source evidence (a file:line, test name, run id) — stored
    /// as a session-less `memory_evidence` row so the memory carries its provenance.
    pub evidence: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub triage_signal: Option<String>,
    // ── Governance plane (optional) ──────────────────────────────────────
    /// Explicit namespace this rule applies to (wins over gov_scope/folder).
    pub namespace_id: Option<String>,
    /// Governance scope key (general/user/organization/workspace/repository);
    /// resolved against `folder`'s namespace memberships.
    pub gov_scope: Option<String>,
    /// Repo abs_path used to resolve `gov_scope` to a namespace.
    pub folder: Option<String>,
    /// Authority: advisory|recommended|required|mandatory (default recommended).
    pub enforcement: Option<String>,
    // ── Spine anchoring (optional) ────────────────────────────────────────
    /// Doc-slot this memory anchors to (`sensei.spine_slot`); scope-validated
    /// against `feature` via `memory_slot::validate_scope`.
    pub spine_slot: Option<String>,
    /// Feature name for feature-scoped slots (brief/plan/tests); must be
    /// absent for workspace-only slots (vision/personas/journeys/roadmap/mockups).
    pub feature: Option<String>,
}

async fn insert_with_status(
    state: AppState,
    body: MemoryBody,
    status: &str,
    require_triage_signal: bool,
    origin: &str,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if body.title.trim().is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "title must not be empty"));
    }
    if body.content.trim().is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "content must not be empty"));
    }
    // C4: never persist a secret into the shared memory / governance store. Fail
    // closed — reject the write, surfacing only the secret KIND, never the value.
    let hits = crate::secret_scan::scan(&format!("{}\n{}", body.title, body.content));
    if !hits.is_empty() {
        let kinds: Vec<&str> = hits.iter().map(|h| h.kind).collect();
        tracing::warn!(kinds = ?kinds, "rejected a memory write carrying a secret");
        return Err(err(
            StatusCode::BAD_REQUEST,
            format!(
                "content appears to contain a secret ({}) — not saved; remove it and retry",
                kinds.join(", ")
            ),
        ));
    }
    if body.scope == "stack" && body.scope_filter.as_deref().unwrap_or("").is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "scope_filter required for scope='stack'"));
    }
    if require_triage_signal && body.triage_signal.as_deref().unwrap_or("").is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "triage_signal required for proposals"));
    }
    // Spine anchoring: an explicit slot must be a known `sensei.spine_slot`
    // value, and (slot, feature) must satisfy the workspace-vs-feature scope
    // rule (crate::memory_slot::validate_scope) before it reaches the DB.
    let spine_slot = body.spine_slot.as_deref().filter(|s| !s.is_empty());
    if let Some(slot_str) = spine_slot {
        let slot = crate::memory_slot::SpineSlot::parse(slot_str).ok_or_else(|| {
            err(StatusCode::BAD_REQUEST, format!("unknown spine_slot: {slot_str}"))
        })?;
        crate::memory_slot::validate_scope(slot, body.feature.as_deref())
            .map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    }
    let pid = match &body.workspace_id {
        Some(s) => Some(
            uuid::Uuid::parse_str(s)
                .map_err(|_| err(StatusCode::BAD_REQUEST, "bad workspace_id"))?,
        ),
        None => None,
    };
    // Governance namespace: explicit namespace_id wins; else resolve gov_scope
    // against the repo's namespace memberships.
    let namespace_id = resolve_target_namespace(
        &state,
        body.namespace_id.as_deref(),
        body.gov_scope.as_deref(),
        body.folder.as_deref(),
        body.workspace_id.as_deref(),
    )
    .await?;
    let id = state
        .pg
        .insert_memory(&InsertMemory {
            workspace_id: pid,
            scope: body.scope,
            scope_filter: body.scope_filter,
            mtype: body.mtype,
            title: body.title,
            content: body.content,
            impact: body.impact,
            tags: body.tags,
            triage_signal: body.triage_signal,
            status: status.into(),
            namespace_id,
            enforcement: body.enforcement.filter(|s| !s.is_empty()),
            origin: Some(origin.to_string()),
            source_id: None,
            spine_slot: body.spine_slot.filter(|s| !s.is_empty()),
            feature: body.feature.filter(|s| !s.is_empty()),
        })
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    // Record save-time source evidence (session-less) so the memory carries its
    // provenance. Non-fatal: the memory is saved even if the evidence note fails.
    if let Some(note) = body.evidence.as_deref().map(str::trim).filter(|s| !s.is_empty())
        && let Err(e) = state.pg.add_memory_evidence(&id, None, Some(note)).await
    {
        tracing::warn!(memory_id = %id, error = %e, "failed to record save-time evidence note");
    }
    Ok(Json(serde_json::json!({ "id": id, "status": status })))
}

pub(crate) async fn propose_memory(
    State(state): State<AppState>,
    Json(body): Json<MemoryBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    insert_with_status(state, body, "proposed", true, "learned").await
}

pub(crate) async fn save_memory(
    State(state): State<AppState>,
    Json(body): Json<MemoryBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    insert_with_status(state, body, "active", false, "authored").await
}

// ============================================================================
// POST /api/knowledge/memories/{id}/promote  — elevate to a broader scope
// GET  /api/knowledge/promotion-candidates    — battle_tested, not yet promoted
// ============================================================================

#[derive(Deserialize)]
pub(crate) struct PromoteBody {
    pub namespace_id: Option<String>,
    pub gov_scope: Option<String>,
    pub folder: Option<String>,
    /// #109: resolve the gov_scope's repo from a workspace when the MCP can't send a
    /// valid folder (its cwd mis-resolves to the container).
    pub workspace: Option<String>,
    pub enforcement: Option<String>,
}

/// Promote a proven memory to a broader scope. Creates a `proposed` copy on the
/// target namespace (origin=promoted, source_id=original); accepting it through
/// the normal proposal flow is the approval gate, so it never auto-applies.
pub(crate) async fn promote_memory(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PromoteBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    promote_memory_by_id(
        &state,
        &id,
        body.namespace_id.as_deref(),
        body.gov_scope.as_deref(),
        body.folder.as_deref(),
        body.workspace.as_deref(),
        body.enforcement.as_deref(),
    )
    .await
}

async fn promote_memory_by_id(
    state: &AppState,
    id: &str,
    namespace_id: Option<&str>,
    gov_scope: Option<&str>,
    folder: Option<&str>,
    workspace: Option<&str>,
    enforcement: Option<&str>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let sid =
        uuid::Uuid::parse_str(id).map_err(|_| err(StatusCode::BAD_REQUEST, "bad memory id"))?;
    let target =
        resolve_target_namespace(state, namespace_id, gov_scope, folder, workspace).await?;
    let new_id = state
        .pg
        .promote_memory(sid, target, enforcement.filter(|s| !s.is_empty()))
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?
        .ok_or_else(|| {
            err(
                StatusCode::CONFLICT,
                "memory not found or not promotable (must be active/reinforced/battle_tested)",
            )
        })?;
    Ok(Json(serde_json::json!({ "id": new_id, "status": "proposed", "origin": "promoted" })))
}

// ============================================================================
// POST /api/knowledge/memories/share — one verb, Share (D65, #569), along the
// D56 promotion path. Without an id it proposes (triage); with an id it
// promotes (a proposal at the broader scope, never auto-applied). Both or
// neither is a 400 — share never guesses which leg was meant.
// ============================================================================

/// Share request: exactly one leg. `id` set (and no memory fields) promotes;
/// memory fields set (and no id) proposes.
#[derive(Deserialize)]
pub(crate) struct ShareBody {
    pub id: Option<String>,
    pub workspace_id: Option<String>,
    pub scope: Option<String>,
    pub scope_filter: Option<String>,
    #[serde(rename = "type")]
    pub mtype: Option<String>,
    pub title: Option<String>,
    pub content: Option<String>,
    pub impact: Option<String>,
    pub evidence: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub triage_signal: Option<String>,
    pub namespace_id: Option<String>,
    pub gov_scope: Option<String>,
    pub folder: Option<String>,
    pub workspace: Option<String>,
    pub enforcement: Option<String>,
    pub spine_slot: Option<String>,
    pub feature: Option<String>,
}

pub(crate) async fn share_memory(
    State(state): State<AppState>,
    Json(body): Json<ShareBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let has_id = body.id.as_deref().is_some_and(|s| !s.is_empty());
    let has_content = body.title.as_deref().is_some_and(|s| !s.is_empty())
        || body.content.as_deref().is_some_and(|s| !s.is_empty());
    match (has_id, has_content) {
        (true, false) => {
            promote_memory_by_id(
                &state,
                body.id.as_deref().unwrap_or(""),
                body.namespace_id.as_deref(),
                body.gov_scope.as_deref(),
                body.folder.as_deref(),
                body.workspace.as_deref(),
                body.enforcement.as_deref(),
            )
            .await
        }
        (false, true) => {
            insert_with_status(
                state,
                MemoryBody {
                    workspace_id: body.workspace_id,
                    scope: body.scope.unwrap_or_default(),
                    scope_filter: body.scope_filter,
                    mtype: body.mtype.unwrap_or_default(),
                    title: body.title.unwrap_or_default(),
                    content: body.content.unwrap_or_default(),
                    impact: body.impact,
                    evidence: body.evidence,
                    tags: body.tags,
                    triage_signal: body.triage_signal,
                    namespace_id: body.namespace_id,
                    gov_scope: body.gov_scope,
                    folder: body.folder,
                    enforcement: body.enforcement,
                    spine_slot: body.spine_slot,
                    feature: body.feature,
                },
                "proposed",
                true,
                "learned",
            )
            .await
        }
        _ => Err(err(
            StatusCode::BAD_REQUEST,
            "share takes either an id (promote) or memory fields (propose), never both or neither",
        )),
    }
}

// ============================================================================
// Memory lifecycle actions — the triage / active / archive curation surface
// (see [[screen/observatory-memories]]). Thin bridges over existing PgStore
// writers; results are deterministic action outcomes, NOT generated prose, so
// they never route through narration-cache.
//   POST /api/knowledge/memories/{id}/archive    → status = archived
//   POST /api/knowledge/memories/{id}/reinforce  → strength += REINFORCE_AMOUNT
//   POST /api/knowledge/memories/{id}/challenge  → status = challenged
//   POST /api/knowledge/memories/{id}/dismiss    → status = rejected
//   POST /api/knowledge/memories/{id}/merge      → link under {into} + archive
// ============================================================================

/// Live (non-terminal) memory states a curator can still challenge / dismiss
/// from the triage + active surface. `archived` and `rejected` are terminal, so
/// the status guard won't match them → CONFLICT (can't re-terminate a memory).
const CURATABLE_STATES: &[&str] =
    &["proposed", "active", "reinforced", "challenged", "battle_tested"];

/// Strength increment applied by one reinforce action — the standard per-event
/// bump (`reinforce_memory` caps the running total). Lives one layer down;
/// the verdict-driven reinforce shares it.
use crate::db::pg_store::REINFORCE_AMOUNT;

/// Parse an `{id}` path segment into a memory `Uuid`, or 400.
fn parse_memory_id(id: &str) -> Result<uuid::Uuid, (StatusCode, Json<serde_json::Value>)> {
    uuid::Uuid::parse_str(id).map_err(|_| err(StatusCode::BAD_REQUEST, "bad memory id"))
}

/// Archive a memory — hides it from LLM retrieval while keeping it visible in
/// the anatomy view under the Archived filter.
pub(crate) async fn archive_memory(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let mid = parse_memory_id(&id)?;
    state.pg.archive_memory(&mid).await.map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(serde_json::json!({ "id": mid, "status": "archived" })))
}

/// Reinforce a memory — bump its strength (capped in the writer). Status
/// promotion to `reinforced` / `battle_tested` is derived by the analyzer, not
/// this action, so only strength moves here.
pub(crate) async fn reinforce_memory(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let mid = parse_memory_id(&id)?;
    state
        .pg
        .reinforce_memory(&mid, REINFORCE_AMOUNT)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(serde_json::json!({ "id": mid, "reinforced": true })))
}

/// Challenge a memory — flag it contested. Only applies to a live state
/// ([`CURATABLE_STATES`]); a terminal memory returns CONFLICT.
pub(crate) async fn challenge_memory(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let mid = parse_memory_id(&id)?;
    match state
        .pg
        .set_memory_status(mid, "challenged", CURATABLE_STATES)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?
    {
        Some(s) => Ok(Json(serde_json::json!({ "id": mid, "status": s }))),
        None => Err(err(StatusCode::CONFLICT, "memory is not in a challengeable state")),
    }
}

/// Dismiss a memory — reject it (the enum's terminal `rejected` value; there is
/// no separate `dismissed` variant). Only applies to a live state.
pub(crate) async fn dismiss_memory(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let mid = parse_memory_id(&id)?;
    match state
        .pg
        .set_memory_status(mid, "rejected", CURATABLE_STATES)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?
    {
        Some(s) => Ok(Json(serde_json::json!({ "id": mid, "status": s }))),
        None => Err(err(StatusCode::CONFLICT, "memory is not in a dismissable state")),
    }
}

#[derive(Deserialize)]
pub(crate) struct MergeBody {
    /// The surviving representative memory this one is folded into.
    pub into: Option<String>,
}

/// Merge a memory into a surviving representative: the member (`{id}`) is linked
/// under the representative (`into`) and archived, so it leaves the active set
/// while staying visible in the anatomy view. Matches the consolidation
/// invariant — "members archive with `merged_into: representative_id`" (see
/// [[pipeline/memory]]). Absorbing the survivor's strength / reinforcement
/// counts is the consolidation flow's job; this is the thin manual-merge bridge.
pub(crate) async fn merge_memory(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<MergeBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let mid = parse_memory_id(&id)?;
    let into = body
        .into
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "into (surviving memory id) required"))?;
    let into =
        uuid::Uuid::parse_str(into).map_err(|_| err(StatusCode::BAD_REQUEST, "bad into id"))?;
    if into == mid {
        return Err(err(StatusCode::BAD_REQUEST, "cannot merge a memory into itself"));
    }
    // The survivor must exist — otherwise the link FK would surface as a 500.
    state
        .pg
        .get_memory(&into)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "merge target (into) not found"))?;
    // parent = surviving representative; child = merged-in member (DDL semantics).
    state
        .pg
        .link_memories(&into, &mid)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    state.pg.archive_memory(&mid).await.map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(serde_json::json!({ "id": mid, "into": into, "status": "archived" })))
}

// ============================================================================
// POST /api/knowledge/memories/{id}/generalise  — rewrite workspace-agnostic
// ============================================================================

/// Stage-1 preamble for the generalise rewrite: turn a workspace-specific memory
/// into a portable rule. Mirrors `corrections_llm::SYSTEM` — a strict
/// JSON-only instruction the `reasoning` chain can honour deterministically.
/// Composed with [`GENERALISE_REPLY_CONTRACT`] via [`generalise_system_prompt`];
/// it deliberately stops before the reply format.
pub(crate) const GENERALISE_PREAMBLE: &str = "You rewrite a developer's workspace-specific memory into a portable, workspace-agnostic rule. \
Strip every workspace-specific identifier — workspace names, repository names, file paths, service names, person names, ticket ids — \
and restate the learning as a general principle that would apply across workspaces. \
Stay faithful: do not invent scope, do not add advice the original did not contain, do not reproduce the identifiers you removed.";

/// The reply contract shared by BOTH generalisation stages: the stage-1 rewrite
/// of a raw memory ([`GENERALISE_PREAMBLE`]) and the pre-publish polish of
/// already-dereferenced text (`collective::anonymize::GLOBAL_ANONYMISE_PREAMBLE`).
///
/// Shared rather than copy-pasted, and the two are NOT interchangeable elsewhere:
/// the stages differ in what they are GIVEN (a raw workspace memory vs. text whose
/// identifiers are already placeholders), which is why each keeps its own
/// preamble. But both replies are read by one function
/// ([`parse_generalise_response`]), so the JSON shape and the definition of a
/// safe example must be identical — stating them once is what makes that true.
/// A second copy could drift and silently teach one stage to leak.
pub(crate) const GENERALISE_REPLY_CONTRACT: &str = "Also invent ONE short illustrative example of the rule in action. \
The example must be SYNTHETIC: similar in SHAPE to the situation the rule came from, but made up — \
never a real name, path, identifier, ticket, or fragment of the input's code, and never a verbatim quote of the input. \
Use obviously generic stand-ins instead. If you cannot invent one faithfully, omit the field rather than copying from the input. \
Reply with ONLY a JSON object: {\"generalised\": <the rule as one or two plain sentences>, \"example\": <the synthetic example as one or two plain sentences, omitted if you have none>}. \
No prose, no code fences.";

/// Compose a stage preamble with the shared reply contract into the system
/// prompt actually sent.
pub(crate) fn generalise_system_prompt(stage_preamble: &str) -> String {
    format!("{stage_preamble} {GENERALISE_REPLY_CONTRACT}")
}

/// Build the whole stage-1 inference request. Extracted from the handler and
/// pure so a test can assert on the prompt that is genuinely SENT — asserting on
/// a prompt the test composed itself would pass even if the call site stopped
/// using the shared contract.
pub(crate) fn build_generalise_request(
    title: &str,
    content: &str,
) -> gateway::types::request::InferenceRequest {
    use gateway::types::capability::Capability;
    use gateway::types::request::{InferenceRequest, Message, MessageRole, Payload};
    InferenceRequest {
        capability: Capability::TextChat,
        model: None,
        router: None,
        // Faithful rewrite is synthesis — pin the seed `reasoning` chain
        // (embedded → ollama → cloud), same as the corrections summariser.
        chain: Some("reasoning".into()),
        payload: Payload::Chat {
            messages: vec![Message::text(
                MessageRole::User,
                build_generalise_message(title, content),
            )],
            system: Some(generalise_system_prompt(GENERALISE_PREAMBLE)),
            max_tokens: Some(GENERALISE_MAX_TOKENS),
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
    }
}

/// The system prompt an [`gateway::types::request::InferenceRequest`] will send,
/// for tests that need to inspect it.
#[cfg(test)]
pub(crate) fn system_prompt_of(req: &gateway::types::request::InferenceRequest) -> String {
    match &req.payload {
        gateway::types::request::Payload::Chat { system, .. } => {
            system.clone().expect("a system prompt is always sent")
        }
        _ => panic!("the generalise stages send a chat payload"),
    }
}

/// Token budget for the rewrite (one short JSON object; reasoning headroom).
const GENERALISE_MAX_TOKENS: u32 = 512;
/// Cap the memory body shown to the model so a runaway `content` can't blow the
/// request budget.
const GENERALISE_MAX_CONTENT: usize = 4000;
/// Wall-clock cap on the user-triggered rewrite so a hung model can't wedge the
/// request forever (the UI waits on this with a loading state).
const GENERALISE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Build the user message: the memory's title + (bounded) content, asking the
/// model to restate it workspace-agnostic. Pure — mirrors
/// `corrections_llm::build_user_message`.
pub(crate) fn build_generalise_message(title: &str, content: &str) -> String {
    let body: String = content.chars().take(GENERALISE_MAX_CONTENT).collect();
    format!(
        "Memory title: {}\n\nMemory content:\n{}\n\nRewrite this as a workspace-agnostic rule.",
        title.replace('\n', " "),
        body,
    )
}

/// What a generalisation stage produces: the portable rule, plus an optional
/// SYNTHETIC illustration of it.
///
/// The example is deliberately `Option`: it is an illustration, not the payload.
/// A row generalised before examples existed, or a model that ignored the field,
/// yields `None` — never a minted stand-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generalisation {
    /// The workspace-agnostic rule. Always non-empty (a reply without it is not a
    /// generalisation at all).
    pub generalised: String,
    /// An invented example illustrating the rule — shaped like the original
    /// situation but containing none of it. `None` when the model gave none.
    pub example: Option<String>,
}

/// Parse the model's `{ "generalised": "...", "example": "..." }` object.
/// Tolerates surrounding prose / code fences by extracting the first `{ … }`.
/// Returns `None` when there is no usable RULE — the caller then degrades (503)
/// rather than fabricating a generalisation. Mirrors
/// `corrections_llm::parse_response`.
///
/// A missing, blank, or wrongly-typed `example` is NOT an error: the rule is the
/// payload and stands on its own, so an unusable illustration is dropped to
/// `None` rather than sinking a good rewrite — and nothing is substituted for it.
pub(crate) fn parse_generalise_response(content: &str) -> Option<Generalisation> {
    let start = content.find('{')?;
    let end = content.rfind('}')?;
    if end <= start {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&content[start..=end]).ok()?;
    let usable = |key: &str| -> Option<String> {
        v.get(key)
            .and_then(|t| t.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from)
    };
    Some(Generalisation { generalised: usable("generalised")?, example: usable("example") })
}

/// Rewrite a workspace-scoped memory into a workspace-agnostic rule that is ready to
/// widen up the scope ladder (see [[pipeline/memory]]). User-triggered (the UI
/// shows a loading state), so this is a request-time gateway call bounded by
/// `GENERALISE_TIMEOUT`. Graceful and honest: if the model is unavailable,
/// times out, or returns nothing usable, the `generalised` flag stays unset and
/// the request returns 503 — it never fabricates a rewrite or silently succeeds.
/// Widening itself reuses the existing `promote_memory` path; this only produces
/// the portable text + flag.
pub(crate) async fn generalise_memory(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let mid =
        uuid::Uuid::parse_str(&id).map_err(|_| err(StatusCode::BAD_REQUEST, "bad memory id"))?;
    let memory = state
        .pg
        .get_memory(&mid)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "memory not found"))?;
    let title = memory["title"].as_str().unwrap_or_default();
    let content = memory["content"].as_str().unwrap_or_default();
    if content.trim().is_empty() {
        return Err(err(StatusCode::UNPROCESSABLE_ENTITY, "memory has no content to generalise"));
    }

    let request = build_generalise_request(title, content);

    // Timeout / gateway error / empty-or-unparseable output all degrade the SAME
    // way: surface it (503 + tracing), leave the flag unset, never fabricate.
    let generalised =
        match tokio::time::timeout(GENERALISE_TIMEOUT, state.gateway.execute(&request)).await {
            Ok(Ok(resp)) if resp.success => {
                resp.content.as_deref().and_then(parse_generalise_response)
            }
            Ok(Ok(_)) => None,
            Ok(Err(e)) => {
                tracing::warn!(memory_id = %mid, error = %e, "generalise: gateway call failed");
                None
            }
            Err(_) => {
                tracing::warn!(memory_id = %mid, "generalise: gateway call timed out");
                None
            }
        };
    let Some(Generalisation { generalised: text, example }) = generalised else {
        tracing::warn!(memory_id = %mid, "generalise: no usable rewrite — flag left unset");
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "could not generalise this memory right now — the model was unavailable or returned nothing usable; try again",
        ));
    };

    state
        .pg
        .set_memory_generalisation(mid, &text, example.as_deref())
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "memory not found"))?;

    Ok(Json(serde_json::json!({
        "id": mid,
        // The raw memory, echoed back to the caller that already owns it — this
        // is the LOCAL reference and goes no further than this response.
        "original": content,
        "generalised": text,
        "example": example,
    })))
}

/// List battle_tested memories that have not yet been promoted — the candidates
/// a UI surfaces for "elevate to a broader scope".
pub(crate) async fn promotion_candidates(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let rows = state
        .pg
        .list_promotion_candidates()
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(serde_json::json!({ "candidates": rows })))
}

// ============================================================================
// Governance Tier-2 — LLM consolidation merge of the global ruleset
// POST /api/knowledge/rules/consolidate            — run the merge → proposed
// GET  /api/knowledge/rules/consolidated           — current merged ruleset
// POST /api/knowledge/rules/consolidate/{id}/approve — approve → feeds rules.md
// ============================================================================

/// Run the Tier-2 consolidation for the global ruleset: gather the Tier-1
/// rules, ask the chat model (gemma4) to merge them into one coherent markdown
/// ruleset, and store it as a new `proposed` version. Skips when there are no
/// rules or the input is unchanged since the last consolidation.
pub(crate) async fn consolidate_rules(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    use crate::analysis::rule_consolidation::{ConsolidationOutcome, consolidate_global_rules};
    // Shared with the scheduled `ConsolidateGovernance` task — identical pipeline.
    match consolidate_global_rules(&state.pg, &state.gateway).await {
        Ok(ConsolidationOutcome::Skipped(reason)) => {
            Ok(Json(serde_json::json!({ "skipped": true, "reason": reason })))
        }
        Ok(ConsolidationOutcome::Created { id, version, model, content }) => {
            Ok(Json(serde_json::json!({
                "id": id, "version": version, "status": "proposed", "model": model, "content": content,
            })))
        }
        // A model/gateway failure is a 502; anything else (DB) a 500.
        Err(e) => {
            let code = if e.contains("merge model") {
                StatusCode::BAD_GATEWAY
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            Err(err(code, &e))
        }
    }
}

/// Fetch the global consolidated ruleset — the approved one if present, else the
/// latest proposed.
pub(crate) async fn get_consolidated(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let approved = state
        .pg
        .get_consolidated_ruleset("global", Some("approved"))
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    let row = match approved {
        Some(r) => Some(r),
        None => state
            .pg
            .get_consolidated_ruleset("global", None)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?,
    };
    Ok(Json(row.unwrap_or(serde_json::Value::Null)))
}

/// Approve a consolidated ruleset version (the approval gate). Supersedes the
/// prior approved version and re-materializes ~/.sensei/rules.md from the
/// approved merge.
pub(crate) async fn approve_consolidated(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let rid =
        uuid::Uuid::parse_str(&id).map_err(|_| err(StatusCode::BAD_REQUEST, "bad ruleset id"))?;
    let (scope, _content) = state
        .pg
        .approve_consolidated_ruleset(&rid)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "ruleset not found"))?;
    // The approved global merge now feeds ~/.sensei/rules.md.
    if scope == "global" {
        materialize_global_rules(&state.pg, &crate::paths::sensei_dir())
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    }
    Ok(Json(serde_json::json!({ "id": rid, "status": "approved", "scope": scope })))
}

// ============================================================================
// POST /api/knowledge/proposals/:id/accept
// POST /api/knowledge/proposals/:id/reject
// ============================================================================

pub(crate) async fn accept_proposal(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(_body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let mid = uuid::Uuid::parse_str(&id).map_err(|_| err(StatusCode::BAD_REQUEST, "bad id"))?;
    let new_status = state
        .pg
        .set_memory_status(mid, "active", &["proposed"])
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    match new_status {
        Some(s) => {
            // Federation: if this was a promoted rule at a shareable scope, push it.
            // Fire-and-forget — federation must not block or fail the approval.
            let pg = state.pg.clone();
            tokio::spawn(async move {
                crate::federation::push_promoted(&pg, mid).await;
            });
            Ok(Json(serde_json::json!({ "id": mid, "status": s })))
        }
        None => Err(err(StatusCode::CONFLICT, "proposal not in 'proposed' state")),
    }
}

#[derive(Deserialize)]
pub(crate) struct RejectBody {
    pub reason: Option<String>,
}

pub(crate) async fn reject_proposal(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<RejectBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let mid = uuid::Uuid::parse_str(&id).map_err(|_| err(StatusCode::BAD_REQUEST, "bad id"))?;
    if let Some(reason) = body.reason.as_deref().filter(|s| !s.trim().is_empty()) {
        tracing::info!(memory_id = %mid, reason, "proposal rejected");
    }
    let new_status = state
        .pg
        .set_memory_status(mid, "rejected", &["proposed"])
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    match new_status {
        Some(s) => Ok(Json(serde_json::json!({ "id": mid, "status": s }))),
        None => Err(err(StatusCode::CONFLICT, "proposal not in 'proposed' state")),
    }
}

// ============================================================================
// POST /api/knowledge/outcomes
// ============================================================================

#[derive(Deserialize)]
pub(crate) struct OutcomeBody {
    pub memory_id: String,
    pub outcome: String,
    pub session_id: Option<String>,
    pub context: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct OutcomesBatch {
    pub outcomes: Vec<OutcomeBody>,
}

pub(crate) async fn record_outcomes(
    State(state): State<AppState>,
    Json(body): Json<OutcomesBatch>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let valid_outcomes = ["applied", "consulted", "violated", "ignored"];
    let mut rows: Vec<OutcomeRow> = Vec::with_capacity(body.outcomes.len());
    for o in body.outcomes {
        if !valid_outcomes.contains(&o.outcome.as_str()) {
            return Err(err(StatusCode::BAD_REQUEST, format!("invalid outcome: {}", o.outcome)));
        }
        let mid = uuid::Uuid::parse_str(&o.memory_id)
            .map_err(|_| err(StatusCode::BAD_REQUEST, "bad memory_id"))?;
        let sess = match o.session_id {
            Some(s) => Some(
                uuid::Uuid::parse_str(&s)
                    .map_err(|_| err(StatusCode::BAD_REQUEST, "bad session_id"))?,
            ),
            None => None,
        };
        rows.push(OutcomeRow {
            memory_id: mid,
            session_id: sess,
            client_session_id: None,
            outcome: o.outcome,
            context: o.context,
        });
    }
    let total = rows.len();
    let skipped = state
        .pg
        .record_outcomes_batch(&rows)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(serde_json::json!({
        "recorded": total - skipped.len(),
        "skipped":  skipped,
    })))
}

// ============================================================================
// Failure → lesson loop (#569 slice 3): the assistant's session-end
// self-report and its flagged learnings.
//   POST /api/knowledge/memories/use-reports — {session_id, followed[], skipped[],
//     violated[]} mapped onto outcome rows (applied/ignored/violated); the
//     memory_outcome_apply trigger applies counts and transitions.
//   POST /api/knowledge/learnings — {session, observation, evidence} proposed
//     to triage (origin=reported) for human review.
// ============================================================================

#[derive(Deserialize)]
pub(crate) struct UseReportItem {
    pub id: String,
    pub note: Option<String>,
    pub reason: Option<String>,
    pub how: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct UseReportBody {
    pub session_id: String,
    #[serde(default)]
    pub followed: Vec<UseReportItem>,
    #[serde(default)]
    pub skipped: Vec<UseReportItem>,
    #[serde(default)]
    pub violated: Vec<UseReportItem>,
}

pub(crate) async fn report_memory_use(
    State(state): State<AppState>,
    Json(body): Json<UseReportBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let session = body.session_id.trim();
    if session.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "session_id required"));
    }
    // Agent session ids are usually strings, not DB UUIDs: link when the id
    // parses, always keep the verbatim client id for streak correlation.
    let session_uuid = uuid::Uuid::parse_str(session).ok();
    let mut rows = Vec::new();
    for (items, outcome, field) in [
        (&body.followed, "applied", "note"),
        (&body.skipped, "ignored", "reason"),
        (&body.violated, "violated", "how"),
    ] {
        for it in items {
            let mid = uuid::Uuid::parse_str(&it.id)
                .map_err(|_| err(StatusCode::BAD_REQUEST, format!("bad memory id: {}", it.id)))?;
            let context = match field {
                "note" => it.note.clone(),
                "reason" => it.reason.clone(),
                _ => it.how.clone(),
            };
            rows.push(OutcomeRow {
                memory_id: mid,
                session_id: session_uuid,
                client_session_id: Some(session.to_string()),
                outcome: outcome.to_string(),
                context,
            });
        }
    }
    let total = rows.len();
    let skipped = state
        .pg
        .record_outcomes_batch(&rows)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    let unknown: Vec<serde_json::Value> = skipped
        .iter()
        .filter(|s| s.get("reason").and_then(|r| r.as_str()) == Some("not_found"))
        .cloned()
        .collect();
    Ok(Json(serde_json::json!({
        "recorded": total - skipped.len(),
        "unknown": unknown,
        "skipped": skipped,
    })))
}

#[derive(Deserialize)]
pub(crate) struct LearningBody {
    pub session: String,
    pub observation: String,
    pub evidence: Option<String>,
}

pub(crate) async fn report_learning(
    State(state): State<AppState>,
    Json(body): Json<LearningBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let session = body.session.trim();
    if session.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "session required"));
    }
    let observation = body.observation.trim();
    if observation.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "observation must not be empty"));
    }
    // The session rides in the evidence note: rule content stays clean for
    // materialization while provenance keeps the origin session.
    let evidence = match body.evidence.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(e) => format!("reported from session {session} — {e}"),
        None => format!("reported from session {session}"),
    };
    insert_with_status(
        state,
        MemoryBody {
            workspace_id: None,
            scope: "global".to_string(),
            scope_filter: None,
            mtype: "convention".to_string(),
            title: observation.to_string(),
            content: observation.to_string(),
            impact: None,
            evidence: Some(evidence),
            tags: vec![],
            triage_signal: Some("assistant-report".to_string()),
            namespace_id: None,
            gov_scope: None,
            folder: None,
            enforcement: None,
            spine_slot: None,
            feature: None,
        },
        "proposed",
        false,
        "reported",
    )
    .await
}

// ============================================================================
// Federation sources — /api/knowledge/sources*
// GET    /api/knowledge/sources             — list registered Dōjō rules sources
// POST   /api/knowledge/sources             — register a source
// DELETE /api/knowledge/sources/{id}         — deregister
// POST   /api/knowledge/sources/{id}/sync    — pull this source now
// GET    /api/knowledge/sources/{id}/status  — current cursor / enabled state
//
// D1: a rules source `url` is the Worker tenant base `{registry}/v1/t/{origin}/{org}`
// (the daemon appends `/rules`). It holds no key: its calls present the session
// of the persona whose membership owns that tenant (#236 step 4e).
// ============================================================================

#[derive(serde::Deserialize)]
pub(crate) struct NewSourceBody {
    pub kind: Option<String>,
    pub name: String,
    pub url: String,
    pub namespace_id: Option<String>,
    pub direction: Option<String>,
}

pub(crate) async fn create_source(
    State(state): State<AppState>,
    Json(b): Json<NewSourceBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let name = b.name.trim().to_string();
    if name.is_empty() {
        return Err(err(StatusCode::BAD_REQUEST, "name required"));
    }
    let url = b.url.trim().to_string();
    // Require https unless the host is exactly a loopback — see
    // `api::util::require_secure_url` (shared with the Dōjō registration path).
    crate::api::util::require_secure_url(&url, "source url")
        .map_err(|e| err(StatusCode::BAD_REQUEST, &e))?;
    let namespace_id = match b.namespace_id.as_deref() {
        Some(s) => Some(
            uuid::Uuid::parse_str(s)
                .map_err(|_| err(StatusCode::BAD_REQUEST, "bad namespace_id"))?,
        ),
        None => None,
    };
    let id = state
        .pg
        .create_knowledge_source(&crate::db::pg_store::NewKnowledgeSource {
            kind: b.kind.unwrap_or_else(|| "hive_mind".into()),
            name,
            url,
            namespace_id,
            direction: b.direction.unwrap_or_else(|| "both".into()),
        })
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(serde_json::json!({ "id": id.to_string() })))
}

pub(crate) async fn list_sources(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let rows = state
        .pg
        .list_knowledge_sources()
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    let out: Vec<_> = rows
        .into_iter()
        .map(|s| {
            serde_json::json!({
        "id": s.id, "kind": s.kind, "name": s.name, "url": s.url,
        "namespace_id": s.namespace_id, "direction": s.direction,
        "last_seq": s.last_seq, "enabled": s.enabled })
        })
        .collect();
    Ok(Json(serde_json::json!({ "sources": out })))
}

pub(crate) async fn delete_source(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let sid = uuid::Uuid::parse_str(&id).map_err(|_| err(StatusCode::BAD_REQUEST, "bad id"))?;
    let removed = state
        .pg
        .delete_knowledge_source(&sid)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    if removed {
        Ok(Json(serde_json::json!({ "deleted": true })))
    } else {
        Err(err(StatusCode::NOT_FOUND, "no such source"))
    }
}

pub(crate) async fn sync_source(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let sid = uuid::Uuid::parse_str(&id).map_err(|_| err(StatusCode::BAD_REQUEST, "bad id"))?;
    let src = state
        .pg
        .get_knowledge_source(&sid)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such source"))?;
    let client = crate::federation::http_client();
    let stats = crate::federation::pull_source(&state.pg, &client, &src)
        .await
        .map_err(|e| err(StatusCode::BAD_GATEWAY, &e))?;
    Ok(Json(serde_json::to_value(stats).unwrap()))
}

pub(crate) async fn source_status(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let sid = uuid::Uuid::parse_str(&id).map_err(|_| err(StatusCode::BAD_REQUEST, "bad id"))?;
    let src = state
        .pg
        .get_knowledge_source(&sid)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no such source"))?;
    Ok(Json(serde_json::json!({ "id": src.id, "name": src.name, "url": src.url,
        "direction": src.direction, "last_seq": src.last_seq, "enabled": src.enabled })))
}

/// Map a Dōjō resolved pack rule to the daemon's `RawRule`: the pack's `area` is
/// the display/grouping scope label and `source` the authority namespace. Pure.
fn pack_rule_to_raw(w: crate::dojo::client::PackRuleWire) -> crate::governance::RawRule {
    crate::governance::RawRule {
        id: w.rule_id,
        title: w.statement,
        content: w.body,
        impact: w.rationale,
        enforcement: w.enforcement,
        // The GOVERNANCE scope the pack was adopted at, NOT the pack's own
        // area/category — so a remote pack rule lands on the same ladder rung a
        // memory would (parity with the LOCAL `resolve_local_pack_raws` fix). A
        // stale Worker sends no `scope_key` → fall back to the broad `general`
        // scope (mirrors that resolver's `COALESCE(n.scope_key, 'general')`).
        scope: if w.scope_key.trim().is_empty() { "general".to_string() } else { w.scope_key },
        namespace: if w.source.is_empty() { None } else { Some(w.source) },
    }
}

/// The remote Dōjō leg's outcome for one ruleset resolution (D83): the caller
/// always sees it alongside the local rules, so a failed pull can never read
/// as "no remote rules". Serde-tagged `status` for the JSON `dojo_rules` marker.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum DojoRulesState {
    /// No binding / membership / adopted namespaces: no remote leg exists.
    NotBound,
    /// The pull succeeded (possibly with zero rules — the honest empty).
    Ok { count: usize },
    /// The pull failed: the local rules served alongside are incomplete.
    Unavailable { reason: String },
}

impl DojoRulesState {
    /// Counts and lists on the wire must not read as complete.
    pub(crate) fn rules_incomplete(&self) -> bool {
        matches!(self, DojoRulesState::Unavailable { .. })
    }
}

/// Resolve the rules of packs adopted at a folder's namespaces, via the folder's
/// workspace → bound Dōjō membership → the Worker `rules/resolved` leg. Never
/// silent: no binding / membership is `NotBound`, a fault in the local lookups
/// propagates (`?`, fail closed like the local plane), and a failed pull returns
/// `Unavailable` with the reason — alongside whatever the local planes resolved.
/// The daemon can't query the Dōjō DB directly (Fork 1).
async fn resolve_adopted_pack_raws(
    state: &AppState,
    folder_id: &uuid::Uuid,
) -> Result<(Vec<crate::governance::RawRule>, DojoRulesState), String> {
    let not_bound = || Ok((Vec::new(), DojoRulesState::NotBound));
    let workspace_id = match state.pg.folder_workspace_id(folder_id).await? {
        Some(id) => id,
        None => return not_bound(),
    };
    let membership_id = match state.pg.workspace_bound_membership(&workspace_id).await? {
        Some(id) => id,
        None => return not_bound(),
    };
    let membership = match state.pg.get_dojo_membership(&membership_id).await? {
        Some(m) => m,
        None => return not_bound(),
    };
    let pairs = state.pg.folder_namespace_pairs(folder_id).await?;
    if pairs.is_empty() {
        // Bound, but nothing adopted: the honest empty is `ok`, not a fault
        // and not "not bound".
        return Ok((Vec::new(), DojoRulesState::Ok { count: 0 }));
    }
    let client = crate::dojo::client::DojoClient::for_membership(&membership);
    match client.resolved_pack_rules(&pairs).await {
        Ok(wires) => {
            let raws: Vec<crate::governance::RawRule> =
                wires.into_iter().map(pack_rule_to_raw).collect();
            let count = raws.len();
            Ok((raws, DojoRulesState::Ok { count }))
        }
        Err(e) => {
            // Logged AND marked: a remote hiccup can't fail local governance
            // (no 500 — the hooks skip error bodies and would drop the local
            // mandatory rules too), but it must never read as "no remote rules".
            tracing::warn!(error = %e, "get_rules: adopted-pack resolve failed");
            let reason = match &e {
                crate::dojo::client::DojoClientError::SignedOut => "signed_out".to_string(),
                _ => format!("{e} [{}]", membership.registry_url),
            };
            Ok((Vec::new(), DojoRulesState::Unavailable { reason }))
        }
    }
}

/// Resolve `folder=<abs_path>` OR `workspace=<name|uuid>` → `(folder_path,
/// folder_id)`. Shared by the rules + constitution endpoints.
///
/// A name spanning more than one DISTINCT repository is ambiguous → 409 with
/// one candidate per repository, never an arbitrary pick's rules (#541). One
/// repository in several checkouts resolves (identical rules either way), as
/// does a single top-level anchor (a nested subtree follows its root).
pub(crate) async fn resolve_folder(
    state: &AppState,
    folder: Option<&str>,
    workspace: Option<&str>,
) -> Result<(String, uuid::Uuid), (StatusCode, Json<serde_json::Value>)> {
    let folder_path = match folder.filter(|s| !s.is_empty()) {
        Some(f) => f.to_string(),
        None => {
            let workspace = workspace
                .filter(|s| !s.is_empty())
                .ok_or_else(|| err(StatusCode::BAD_REQUEST, "folder or workspace required"))?;
            let pid = crate::api::util::resolve_workspace_uuid(state, workspace)
                .await
                .map_err(|_| err(StatusCode::INTERNAL_SERVER_ERROR, "workspace lookup failed"))?
                .ok_or_else(|| err(StatusCode::NOT_FOUND, "unknown workspace"))?;
            let repos = state
                .pg
                .get_workspace_top_level_repos(&pid)
                .await
                .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
            let mut seen: Vec<&str> = Vec::new();
            let mut candidates: Vec<serde_json::Value> = Vec::new();
            for r in &repos {
                if let Some(rid) = r["repository_id"].as_str()
                    && !seen.contains(&rid)
                {
                    seen.push(rid);
                    candidates.push(serde_json::json!({ "name": r["name"], "path": r["path"] }));
                }
            }
            if seen.len() > 1 {
                return Err((
                    StatusCode::CONFLICT,
                    Json(serde_json::json!({
                        "error": format!(
                            "workspace '{workspace}' spans {} repositories — pass folder=<abs_path> of one",
                            seen.len()
                        ),
                        "candidates": candidates,
                    })),
                ));
            }
            repos
                .first()
                .and_then(|r| r["path"].as_str())
                .map(str::to_string)
                .ok_or_else(|| err(StatusCode::NOT_FOUND, "workspace has no indexed repo"))?
        }
    };
    let folder = state
        .pg
        .get_repo_by_path(&folder_path)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "folder not indexed"))?;
    let folder_id = crate::api::util::json_uuid(&folder["id"])
        .ok_or_else(|| err(StatusCode::INTERNAL_SERVER_ERROR, "folder has no id"))?;
    Ok((folder_path, folder_id))
}

/// A repo's full governing ruleset: local memories + every adopted pack's rules
/// (P2 fold-in), structured strongest-first, plus the remote Dōjō leg's state.
/// Shared by get_rules + constitution.
pub(crate) async fn resolve_repo_ruleset(
    state: &AppState,
    folder_id: &uuid::Uuid,
) -> Result<(crate::governance::ResolvedRuleset, DojoRulesState), String> {
    let mut raw = state.pg.resolve_rules_raw(folder_id).await?;
    // Rule packs resolve from TWO planes, in tandem (D-LOCAL-PACKS): the LOCAL
    // sensei.rule_packs replica (offline — bundled/adopted/synced packs) and the
    // remote Dōjō fold-in (a member's live org packs). structure_ruleset dedups by
    // content, so a pack present in both planes surfaces once.
    // Fail closed on the LOCAL plane (offline DB): a read error must not silently
    // weaken governance by dropping adopted pack rules. (The remote Dōjō fold-in
    // returns its own state instead: a remote hiccup marks the ruleset incomplete
    // rather than failing local governance.)
    raw.extend(state.pg.resolve_local_pack_raws(Some(folder_id)).await?);
    let (remote, dojo_state) = resolve_adopted_pack_raws(state, folder_id).await?;
    raw.extend(remote);
    Ok((crate::governance::structure_ruleset(raw), dojo_state))
}

/// Group a resolved ruleset into the CONSTITUTION LADDER: one rung per scope,
/// ordered ascending scope level (most-general first, most-specific last — the
/// ladder's reading order), each rung's rules kept strongest-first. `general` /
/// unknown scopes sort first (level -1). Pure.
fn group_into_ladder(
    set: &crate::governance::ResolvedRuleset,
    scopes: &[(String, String, i32)],
) -> Vec<serde_json::Value> {
    use std::collections::BTreeMap;
    let meta = |key: &str| scopes.iter().find(|(k, _, _)| k == key).cloned();
    // (level, scope_key) → rules in resolved (strongest-first) order.
    let mut by_scope: BTreeMap<(i32, String), Vec<&crate::governance::ResolvedRule>> =
        BTreeMap::new();
    for r in &set.rules {
        let key = if r.scope.is_empty() { "general".to_string() } else { r.scope.clone() };
        let level = meta(&key).map(|(_, _, l)| l).unwrap_or(-1);
        by_scope.entry((level, key)).or_default().push(r);
    }
    by_scope
        .into_iter()
        .map(|((level, key), rules)| {
            let mandatory = rules.iter().filter(|r| r.mandatory).count();
            let name = meta(&key).map(|(_, n, _)| n).unwrap_or_else(|| key.clone());
            serde_json::json!({
                "scope_key": key,
                "scope_name": name,
                "level": level,
                "mandatory_count": mandatory,
                "rules": rules,
            })
        })
        .collect()
}

/// GET /api/knowledge/constitution?folder=X|workspace=Y → the repo's resolved
/// ruleset grouped into the constitution ladder (one rung per scope, general →
/// specific). What the console renders as "the rules in force here."
pub(crate) async fn get_constitution(
    State(state): State<AppState>,
    Query(q): Query<RulesQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let (folder_path, folder_id) =
        resolve_folder(&state, q.folder.as_deref(), q.workspace.as_deref()).await?;
    let (ruleset, dojo_state) = resolve_repo_ruleset(&state, &folder_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    let rules_incomplete = dojo_state.rules_incomplete();
    let scopes =
        state.pg.list_scopes().await.map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    Ok(Json(serde_json::json!({
        "folder": folder_path,
        "total": ruleset.total,
        "mandatory_count": ruleset.mandatory_count,
        "rungs": group_into_ladder(&ruleset, &scopes),
        "dojo_rules": dojo_state,
        "rules_incomplete": rules_incomplete,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `?status=` allowlist is the `sensei.memory_status` enum, exactly —
    /// adding a status without updating the filter (or vice versa) fails here.
    #[tokio::test]
    async fn memory_status_filter_matches_enum() {
        let pg = crate::db::pg_store::PgStore::connect_test().await.unwrap();
        let rows: Vec<(String,)> = sqlx_core::query_as::query_as(
            "SELECT enumlabel FROM pg_enum e JOIN pg_type t ON t.oid = e.enumtypid
              WHERE t.typname = 'memory_status' ORDER BY e.enumsortorder",
        )
        .fetch_all(pg.pool())
        .await
        .unwrap();
        let labels: Vec<&str> = rows.iter().map(|(l,)| l.as_str()).collect();
        assert_eq!(labels, MEMORY_STATUSES);
    }

    #[test]
    fn group_into_ladder_orders_rungs_by_scope_level() {
        use crate::governance::{ResolvedRule, ResolvedRuleset};
        let mk = |title: &str, scope: &str, enf: &str| ResolvedRule {
            id: title.into(),
            title: title.into(),
            content: String::new(),
            impact: None,
            enforcement: enf.into(),
            scope: scope.into(),
            namespace: None,
            mandatory: enf == "mandatory",
        };
        // strongest-first input across two scopes (org level 20, workspace level 60)
        let set = ResolvedRuleset {
            rules: vec![
                mk("no secrets", "organization", "mandatory"),
                mk("idempotency key", "workspace", "mandatory"),
                mk("small commits", "workspace", "advisory"),
            ],
            total: 3,
            mandatory_count: 2,
        };
        let scopes = vec![
            ("organization".into(), "Organization".into(), 20),
            ("workspace".into(), "Workspace".into(), 60),
        ];
        let rungs = group_into_ladder(&set, &scopes);
        assert_eq!(rungs.len(), 2);
        // most-general first
        assert_eq!(rungs[0]["scope_key"], "organization");
        assert_eq!(rungs[0]["level"], 20);
        assert_eq!(rungs[1]["scope_key"], "workspace");
        assert_eq!(rungs[1]["mandatory_count"], 1);
        assert_eq!(rungs[1]["rules"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn pack_rule_to_raw_maps_fields() {
        let w = crate::dojo::client::PackRuleWire {
            rule_id: "r1".into(),
            statement: "Never log tokens".into(),
            body: "Applies at any log level.".into(),
            rationale: Some("leaks are a top breach vector".into()),
            enforcement: "mandatory".into(),
            source: "OWASP".into(),
            scope_key: "organization".into(),
        };
        let r = pack_rule_to_raw(w);
        assert_eq!(r.title, "Never log tokens");
        assert_eq!(r.content, "Applies at any log level.");
        assert_eq!(r.impact.as_deref(), Some("leaks are a top breach vector"));
        assert_eq!(r.enforcement, "mandatory");
        // scope = the ADOPTION scope (a governance scope), NOT the pack area 'security'.
        assert_eq!(r.scope, "organization", "adoption scope_key → scope (not pack area)");
        assert_eq!(r.namespace.as_deref(), Some("OWASP"));
    }

    #[test]
    fn pack_rule_to_raw_empty_source_is_no_namespace() {
        let w = crate::dojo::client::PackRuleWire {
            rule_id: "r2".into(),
            statement: "s".into(),
            body: String::new(),
            rationale: None,
            enforcement: "advisory".into(),
            source: String::new(),
            scope_key: String::new(),
        };
        let r = pack_rule_to_raw(w);
        assert!(r.namespace.is_none());
        // A stale Worker that sends no scope_key falls back to the broad 'general'
        // scope (never the pack area) — mirrors resolve_local_pack_raws' COALESCE.
        assert_eq!(r.scope, "general", "empty wire scope_key → general fallback");
    }

    // ── generalise (workspace-agnostic rewrite) pure helpers ──────────────────

    #[test]
    fn build_generalise_message_includes_title_and_bounds_content() {
        let long = "z".repeat(GENERALISE_MAX_CONTENT + 500);
        let msg = build_generalise_message("Use dbd for migrations", &long);
        assert!(msg.contains("Memory title: Use dbd for migrations"), "title carried");
        assert!(msg.contains("workspace-agnostic rule"), "instruction carried");
        // Content bounded to GENERALISE_MAX_CONTENT chars (title has no 'z').
        assert_eq!(msg.matches('z').count(), GENERALISE_MAX_CONTENT, "content bounded");
    }

    #[test]
    fn build_generalise_message_flattens_title_newlines() {
        let msg = build_generalise_message("line1\nline2", "body");
        assert!(msg.contains("Memory title: line1 line2"), "title newlines flattened");
        assert!(msg.contains("body"));
    }

    #[test]
    fn parse_generalise_extracts_text() {
        let c = r#"{"generalised":"Prefer a dedicated migration tool over hand-rolled SQL."}"#;
        assert_eq!(
            parse_generalise_response(c).map(|g| g.generalised).as_deref(),
            Some("Prefer a dedicated migration tool over hand-rolled SQL."),
        );
    }

    #[test]
    fn parse_generalise_tolerates_fences_and_surrounding_prose() {
        let c =
            "Here you go:\n```json\n{\"generalised\":\"Run pre-commit before opening a PR.\"}\n```";
        assert_eq!(
            parse_generalise_response(c).map(|g| g.generalised).as_deref(),
            Some("Run pre-commit before opening a PR."),
        );
    }

    #[test]
    fn parse_generalise_none_on_empty_or_missing() {
        assert!(
            parse_generalise_response(r#"{"generalised":""}"#).is_none(),
            "empty string → None"
        );
        assert!(
            parse_generalise_response(r#"{"generalised":"   "}"#).is_none(),
            "whitespace → None"
        );
        assert!(parse_generalise_response(r#"{"other":"x"}"#).is_none(), "missing key → None");
        assert!(parse_generalise_response("not json").is_none(), "no object → None");
        assert!(parse_generalise_response("").is_none(), "empty input → None");
    }

    // ── the synthetic example rides alongside the rule ──────────────────────

    #[test]
    fn parse_generalise_extracts_the_synthetic_example() {
        let c = r#"{"generalised":"Gate merges on a green pipeline.",
                    "example":"A team lets a red build merge on Friday and spends Monday bisecting."}"#;
        let g = parse_generalise_response(c).expect("a well-formed reply parses");
        assert_eq!(g.generalised, "Gate merges on a green pipeline.");
        assert_eq!(
            g.example.as_deref(),
            Some("A team lets a red build merge on Friday and spends Monday bisecting."),
        );
    }

    #[test]
    fn parse_generalise_missing_example_is_not_an_error() {
        // An older cached reply, or a model that ignored the new field. The rule
        // is still usable; the illustration is simply absent. NOTHING is minted
        // to fill the gap.
        let g = parse_generalise_response(r#"{"generalised":"Write the test first."}"#)
            .expect("a reply without an example is still a usable generalisation");
        assert_eq!(g.generalised, "Write the test first.");
        assert_eq!(g.example, None);
    }

    #[test]
    fn parse_generalise_blank_or_mistyped_example_is_absent_not_fabricated() {
        for reply in [
            r#"{"generalised":"g","example":""}"#,
            r#"{"generalised":"g","example":"   "}"#,
            r#"{"generalised":"g","example":null}"#,
            // Wrong type: the illustration is dropped, the rule survives — the
            // rule is the payload, so a junk example must not sink it.
            r#"{"generalised":"g","example":42}"#,
            r#"{"generalised":"g","example":{"text":"x"}}"#,
        ] {
            let g = parse_generalise_response(reply).expect("the rule still parses");
            assert_eq!(g.generalised, "g");
            assert_eq!(g.example, None, "unusable example → None, never fabricated: {reply}");
        }
    }

    #[test]
    fn parse_generalise_malformed_reply_is_still_an_error() {
        // An example alone is NOT a generalisation — no rule, no result.
        assert!(
            parse_generalise_response(r#"{"example":"a team ships on red"}"#).is_none(),
            "an example without a rule is not a usable generalisation",
        );
        assert!(parse_generalise_response("{ not json ").is_none(), "malformed JSON → None");
    }

    // ── the two stages share ONE reply contract ─────────────────────────────

    #[test]
    fn both_generalise_stages_send_the_one_shared_example_contract() {
        // Asserted on the prompts the two stages actually SEND, not on prompts
        // this test composed for itself — otherwise a call site could quietly
        // stop using the shared contract and nothing would notice.
        let initial = system_prompt_of(&build_generalise_request("a title", "a body"));
        let polish = system_prompt_of(&crate::collective::anonymize::build_polish_request("text"));
        assert!(initial.contains(GENERALISE_REPLY_CONTRACT), "stage 1 sends the contract");
        assert!(polish.contains(GENERALISE_REPLY_CONTRACT), "stage 2 sends the same contract");
        // ...while each keeps the framing its own stage needs.
        assert!(initial.contains("workspace-specific memory"), "stage 1 keeps its preamble");
        assert!(polish.contains("ALREADY had every workspace name"), "stage 2 keeps its preamble");
        assert_ne!(initial, polish, "the preambles are stage-specific");
    }

    #[test]
    fn the_shared_contract_demands_a_synthetic_example() {
        let c = GENERALISE_REPLY_CONTRACT;
        assert!(c.contains("\"example\""), "names the JSON key the parser reads");
        assert!(c.contains("\"generalised\""), "names the rule key too");
        assert!(c.contains("SYNTHETIC"), "the example must be invented, not copied");
        assert!(
            c.contains("never a real name, path, identifier"),
            "spells out what must not appear",
        );
        assert!(c.contains("omit"), "omission beats copying the source");
    }

    #[tokio::test]
    async fn materialize_writes_managed_global_rules_file() {
        let pg = crate::db::pg_store::PgStore::connect_test().await.unwrap();
        let tmp = tempfile::tempdir().unwrap();
        // Writes to the injected temp dir, never the real ~/.sensei.
        let (path, _count) = materialize_global_rules(&pg, tmp.path()).await.unwrap();
        assert_eq!(path, tmp.path().join("rules.md"));
        let body = std::fs::read_to_string(&path).unwrap();
        assert!(body.contains("Managed by sensei"), "managed header present");
        assert!(body.contains("# Sensei Rules"), "title present");
    }

    #[tokio::test]
    async fn materialize_folds_general_adopted_packs_into_global_rules() {
        // D-SEED: a pack adopted at the always-on general scope must land in the
        // global ~/.sensei/rules.md (via resolve_local_pack_raws(None)), not just
        // in the per-repo get_rules path. Unique slug/namespace so this never
        // races the constitution seed test on the shared sensei_test DB.
        let pg = crate::db::pg_store::PgStore::connect_test().await.unwrap();
        let pool = pg.pool();
        sqlx_core::query::query(
            "DELETE FROM sensei.rule_packs WHERE slug = 'global-materialize-test'",
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx_core::query::query(
            "INSERT INTO sensei.scopes(key, name, level, shareable)
             VALUES ('general', 'General', 0, false) ON CONFLICT (key) DO NOTHING",
        )
        .execute(pool)
        .await
        .unwrap();
        let (pack,): (uuid::Uuid,) = sqlx_core::query_as::query_as(
            "INSERT INTO sensei.rule_packs
                (slug, name, area, attribution, summary, enforcement, owner_namespace_id, status, published_by)
             VALUES ('global-materialize-test', 'GM', 'principles', 'GMSource', 's',
                     'mandatory', NULL, 'active', 'test')
             RETURNING id")
            .fetch_one(pool).await.unwrap();
        sqlx_core::query::query(
            "INSERT INTO sensei.rule_pack_rules(pack_id, ordinal, statement, body, enforcement)
             VALUES ($1, 1, 'Global materialize marker rule', 'B', 'mandatory')",
        )
        .bind(pack)
        .execute(pool)
        .await
        .unwrap();
        let (ns,): (uuid::Uuid,) = sqlx_core::query_as::query_as(
            "INSERT INTO sensei.namespaces(scope_key, slug, name)
             VALUES ('general', 'global-mat-test', 'GM') ON CONFLICT (scope_key, slug) DO UPDATE SET name=excluded.name
             RETURNING id")
            .fetch_one(pool).await.unwrap();
        sqlx_core::query::query(
            "INSERT INTO sensei.rule_pack_adoptions(pack_id, namespace_id, pinned_version, adopted_by)
             VALUES ($1, $2, 1, 'test') ON CONFLICT (pack_id, namespace_id) DO NOTHING")
            .bind(pack).bind(ns).execute(pool).await.unwrap();

        let tmp = tempfile::tempdir().unwrap();
        let (path, _count) = materialize_global_rules(&pg, tmp.path()).await.unwrap();
        let body = std::fs::read_to_string(&path).unwrap();
        assert!(
            body.contains("Global materialize marker rule"),
            "a general-adopted pack rule is folded into the global rules file"
        );

        sqlx_core::query::query(
            "DELETE FROM sensei.rule_packs WHERE slug = 'global-materialize-test'",
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx_core::query::query("DELETE FROM sensei.namespaces WHERE id = $1")
            .bind(ns)
            .execute(pool)
            .await
            .unwrap();
    }

    // #13 — Global rules pointer in ~/.claude/CLAUDE.md
    // -------------------------------------------------------------------

    #[test]
    fn splice_appends_when_no_managed_block_present() {
        let rules_path = std::path::PathBuf::from("/home/u/.sensei/rules.md");
        let existing = "# My CLAUDE.md\n\nUser content here.\n";
        let out = splice_pointer_block(existing, &render_pointer_block(&rules_path));
        assert!(
            out.starts_with("# My CLAUDE.md\n\nUser content here.\n"),
            "prior user content preserved verbatim"
        );
        assert!(out.contains(CLAUDE_MD_BEGIN));
        assert!(out.contains(CLAUDE_MD_END));
        assert!(out.contains("/home/u/.sensei/rules.md"));
        assert!(out.contains("**mandatory**"));
    }

    #[test]
    fn splice_replaces_prior_block_and_does_not_accumulate() {
        let rules_path = std::path::PathBuf::from("/home/u/.sensei/rules.md");
        let existing_block = render_pointer_block(&std::path::PathBuf::from("/OLD/path/rules.md"));
        let user_before = "# User CLAUDE.md\n\nFirst paragraph.\n\n";
        let user_after = "\n## Later section\n\nMore user content.\n";
        let existing = format!("{user_before}{existing_block}{user_after}");

        let out = splice_pointer_block(&existing, &render_pointer_block(&rules_path));

        // New block present, old one gone.
        assert!(out.contains("/home/u/.sensei/rules.md"), "new path landed");
        assert!(!out.contains("/OLD/path/rules.md"), "old path swept");

        // Only one begin marker (idempotent — never doubles).
        assert_eq!(out.matches(CLAUDE_MD_BEGIN).count(), 1, "no marker accumulation");
        assert_eq!(out.matches(CLAUDE_MD_END).count(), 1);

        // Surrounding user content intact.
        assert!(out.contains("# User CLAUDE.md"));
        assert!(out.contains("First paragraph."));
        assert!(out.contains("## Later section"));
        assert!(out.contains("More user content."));
    }

    #[test]
    fn splice_is_a_fixed_point_on_second_run() {
        // A pointer block written once and re-spliced with the same path must
        // produce a byte-identical output — the daemon's startup upsert fires
        // on every boot and mustn't churn the file.
        let rules_path = std::path::PathBuf::from("/home/u/.sensei/rules.md");
        let block = render_pointer_block(&rules_path);
        let first = splice_pointer_block("# CLAUDE.md\n\nHello.\n", &block);
        let second = splice_pointer_block(&first, &block);
        assert_eq!(first, second, "idempotent: second run leaves the file unchanged");
    }

    /// An isolated instance never writes the user's CLAUDE.md (#248).
    /// Mutation that must break this: return `true` unconditionally.
    #[test]
    fn only_the_default_instance_writes_the_users_claude_md() {
        assert!(writes_user_claude_md(false), "the default instance keeps the pointer current");
        assert!(!writes_user_claude_md(true), "an e2e or dev instance leaves it alone");
    }

    #[test]
    fn upsert_is_noop_when_file_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let claude_md = tmp.path().join("CLAUDE.md"); // does not exist
        let rules_path = tmp.path().join("rules.md");
        let result = upsert_pointer_in_claude_md(&claude_md, &rules_path).unwrap();
        assert!(result.is_none(), "must not create CLAUDE.md that isn't there");
    }

    #[test]
    fn upsert_writes_pointer_into_existing_file() {
        let tmp = tempfile::tempdir().unwrap();
        let claude_md = tmp.path().join("CLAUDE.md");
        std::fs::write(&claude_md, "# CLAUDE.md\n\nUser content.\n").unwrap();
        let rules_path = tmp.path().join("rules.md");

        let (path, changed) =
            upsert_pointer_in_claude_md(&claude_md, &rules_path).unwrap().unwrap();
        assert_eq!(path, claude_md);
        assert!(changed, "first upsert reports change=true");

        let after = std::fs::read_to_string(&claude_md).unwrap();
        assert!(after.contains(CLAUDE_MD_BEGIN));
        assert!(after.contains(rules_path.to_string_lossy().as_ref()));
        assert!(after.contains("# CLAUDE.md"), "user content preserved");

        // Rerun with same path → no change (byte-identical), reported as unchanged.
        let (_, changed2) = upsert_pointer_in_claude_md(&claude_md, &rules_path).unwrap().unwrap();
        assert!(!changed2, "second upsert reports change=false");
    }

    // ── adopted-pack remote fold-in (D83: a failed pull is an error) ────────

    /// Minimal [`AppState`] for the DB-backed ruleset tests (the util.rs
    /// `make_state` shape). Built on [`PgStore::test_store`](crate::db::pg_store::PgStore::test_store),
    /// which panics when the test database is unreachable — a connect fault
    /// is a fault to report, never a reason to pass having run nothing (#204).
    async fn pack_state() -> AppState {
        let pg = crate::db::pg_store::PgStore::test_store().await;
        std::sync::Arc::new(crate::api::state::SharedState {
            task_queue: std::sync::Arc::new(crate::tasks::queue::TaskQueue::new()),
            pg,
            gateway: crate::api::gateway_init::init_gateway_test().await,
            event_tx: {
                let (tx, _) = tokio::sync::broadcast::channel(16);
                tx
            },
            breaker: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            toggles: std::sync::Arc::new(crate::toggles::ToggleState::all_on_for_tests()),
            provisioning: None,
            diagrams: std::sync::Arc::new(crate::api::diagram_cache::DiagramCache::new(
                crate::api::diagram_cache::DIAGRAM_CACHE_ENTRIES,
            )),
            trackers: Default::default(),
            streams: crate::api::stream::StreamHub::new(),
        })
    }

    /// A pack-rule fixture folder: the shared metric workspace/folder/repo
    /// seeding plus the workspace-scope namespace it resolves.
    struct PackFolder {
        abs_path: String,
        pid: uuid::Uuid,
        fid: uuid::Uuid,
    }

    /// Seed via the shared metric fixture at a locally owned path, then the
    /// `workspace`-scope namespace OF THE WORKSPACE'S NAME (the
    /// `namespaces_for_folder` workspace axis). The name is read back, never
    /// re-derived from the helper's format (F11).
    async fn seed_pack_folder(pg: &crate::db::pg_store::PgStore, uniq: &uuid::Uuid) -> PackFolder {
        let abs = format!("/_test/pack-{uniq}");
        let (pid, fid) = crate::tasks::test_support::seed_workspace_folder_at(pg, uniq, &abs).await;
        let (name,): (String,) =
            sqlx_core::query_as::query_as("SELECT name FROM sensei.workspaces WHERE id = $1")
                .bind(pid)
                .fetch_one(pg.pool())
                .await
                .unwrap();
        pg.upsert_namespace("workspace", &name, &format!("pack-{uniq}")).await.unwrap();
        PackFolder { abs_path: abs, pid, fid }
    }

    /// Bind the workspace to a membership whose Worker lives at
    /// `registry_url`, and register this test's fixed bearer for it (no
    /// Keychain). Returns the membership id.
    async fn bind_pack_membership(
        pg: &crate::db::pg_store::PgStore,
        workspace_id: &uuid::Uuid,
        registry_url: &str,
        with_bearer: bool,
    ) -> uuid::Uuid {
        use crate::db::pg_store::NewDojoMembership;
        let mid = uuid::Uuid::new_v4();
        pg.create_dojo_membership(&NewDojoMembership {
            id: mid,
            registry_url: registry_url.to_string(),
            tenant_key: "github/acme".to_string(),
            dojo_url: "http://localhost:7755/github/acme".to_string(),
            kind: "client".to_string(),
            org_slugs: vec!["acme".to_string()],
            role: "contributor".to_string(),
            authenticated_via: "device_code".to_string(),
            attribution_default: "anonymous".to_string(),
            sync_status: "healthy".to_string(),
        })
        .await
        .unwrap();
        sqlx_core::query::query("UPDATE sensei.workspaces SET dojo_id = $2 WHERE id = $1")
            .bind(workspace_id)
            .bind(mid)
            .execute(pg.pool())
            .await
            .unwrap();
        if with_bearer {
            crate::dojo::client::test_bearers::set(mid, "pack-test-bearer");
        }
        mid
    }

    /// A stub Worker answering `rules/resolved` with `status` + `body`.
    /// Returns the base URL to bind the membership to. No sleep: the
    /// listener is bound before `serve`, so connects queue.
    async fn stub_worker(status: u16, body: serde_json::Value) -> String {
        use axum::{Router, routing::get};
        async fn resolved(
            axum::extract::State((status, body)): axum::extract::State<(u16, serde_json::Value)>,
        ) -> (axum::http::StatusCode, axum::Json<serde_json::Value>) {
            (axum::http::StatusCode::from_u16(status).unwrap(), axum::Json(body))
        }
        let app = Router::new()
            .route("/v1/t/{origin}/{org}/rules/resolved", get(resolved))
            .with_state((status, body));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://{addr}")
    }

    /// Call `get_rules` in-process and read `(status, JSON body)`.
    async fn rules_json(
        state: &AppState,
        abs_path: &str,
    ) -> (axum::http::StatusCode, serde_json::Value) {
        let q = RulesQuery {
            folder: Some(abs_path.to_string()),
            workspace: None,
            format: None,
            tiers: None,
        };
        match get_rules(State(state.clone()), Query(q)).await {
            Ok(resp) => {
                let status = resp.status();
                let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
                let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                (status, json)
            }
            Err((status, body)) => (status, body.0),
        }
    }

    /// Call `get_rules?format=md` in-process and read `(status, text body)`.
    async fn rules_md(
        state: &AppState,
        abs_path: &str,
        tiers: Option<&str>,
    ) -> (axum::http::StatusCode, String) {
        let q = RulesQuery {
            folder: Some(abs_path.to_string()),
            workspace: None,
            format: Some("md".to_string()),
            tiers: tiers.map(str::to_string),
        };
        match get_rules(State(state.clone()), Query(q)).await {
            Ok(resp) => {
                let status = resp.status();
                let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
                (status, String::from_utf8(bytes.to_vec()).unwrap())
            }
            Err((status, body)) => (status, body.0.to_string()),
        }
    }

    /// A seeded local mandatory rule all handler assertions look for — the
    /// template's constitution carries it, so its presence proves the local
    /// tier survived.
    const LOCAL_MANDATORY: &str = "Measure, then keep what helps";

    fn has_title(rules: &serde_json::Value, title: &str) -> bool {
        rules.as_array().map(|rs| rs.iter().any(|r| r["title"] == title)).unwrap_or(false)
    }

    /// No binding, no membership → no remote leg: the honest empty stays `Ok`
    /// with the local tier intact. Green today and after the fix.
    #[tokio::test]
    async fn resolve_repo_ruleset_ok_without_a_bound_dojo() {
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4();
        let folder = seed_pack_folder(&state.pg, &uniq).await;
        let (ruleset, _) = resolve_repo_ruleset(&state, &folder.fid).await.unwrap();
        assert!(
            ruleset.rules.iter().any(|r| r.title == LOCAL_MANDATORY && r.mandatory),
            "the local mandatory tier survives with no remote leg"
        );
        assert!(ruleset.mandatory_count >= 4, "template constitution intact");
    }

    /// A reachable Worker folds its adopted-pack rules into the ruleset,
    /// mandatory staying mandatory (D57). Green today; phase B keeps it.
    #[tokio::test]
    async fn resolve_repo_ruleset_folds_in_remote_pack_rules() {
        let stub = stub_worker(
            200,
            serde_json::json!({"rules": [{
                "rule_id": "remote-1",
                "statement": "Never log tokens",
                "body": "Applies at any log level.",
                "rationale": "leaks",
                "enforcement": "mandatory",
                "source": "OWASP",
                "scope_key": "organization",
            }]}),
        )
        .await;
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4();
        let folder = seed_pack_folder(&state.pg, &uniq).await;
        bind_pack_membership(&state.pg, &folder.pid, &stub, true).await;
        let (ruleset, _) = resolve_repo_ruleset(&state, &folder.fid).await.unwrap();
        let remote = ruleset.rules.iter().find(|r| r.title == "Never log tokens");
        assert!(remote.is_some(), "the Worker's rule lands in the ruleset");
        assert!(remote.unwrap().mandatory, "mandatory on the wire stays mandatory");
    }

    /// D83 + L0 marker ruling: an unreachable Dōjō still serves the local
    /// rules, with the remote leg marked unavailable — never a 500 (the
    /// hooks would skip it and drop the local mandatory rules too) and
    /// never a silent `[]`. Red today: no marker fields exist.
    #[tokio::test]
    async fn rules_json_marks_unreachable_dojo_unavailable() {
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4();
        let folder = seed_pack_folder(&state.pg, &uniq).await;
        // Port 1 is never bound: the pull faults on connect, fast.
        bind_pack_membership(&state.pg, &folder.pid, "http://127.0.0.1:1", true).await;
        let (status, json) = rules_json(&state, &folder.abs_path).await;
        assert_eq!(status, StatusCode::OK, "local rules still served, not a 500");
        assert_eq!(json["dojo_rules"]["status"], "unavailable");
        assert!(
            json["dojo_rules"]["reason"].as_str().unwrap_or("").contains("127.0.0.1"),
            "the reason names the registry a broken local plane could not: {json}"
        );
        assert_eq!(json["rules_incomplete"], true, "counts must not read as complete");
        assert!(has_title(&json["rules"], LOCAL_MANDATORY), "local mandatory tier served");
    }

    /// A 503 Worker is unavailable, not empty. Red today (M3).
    #[tokio::test]
    async fn rules_json_marks_503_dojo_unavailable() {
        let stub = stub_worker(503, serde_json::json!({"error": "down"})).await;
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4();
        let folder = seed_pack_folder(&state.pg, &uniq).await;
        bind_pack_membership(&state.pg, &folder.pid, &stub, true).await;
        let (status, json) = rules_json(&state, &folder.abs_path).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json["dojo_rules"]["status"], "unavailable");
        assert_eq!(json["rules_incomplete"], true);
        assert!(has_title(&json["rules"], LOCAL_MANDATORY));
    }

    /// A 401 (expired login) is unavailable, not empty. Red today (M4).
    #[tokio::test]
    async fn rules_json_marks_401_dojo_unavailable() {
        let stub = stub_worker(401, serde_json::json!({"error": "expired"})).await;
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4();
        let folder = seed_pack_folder(&state.pg, &uniq).await;
        bind_pack_membership(&state.pg, &folder.pid, &stub, true).await;
        let (status, json) = rules_json(&state, &folder.abs_path).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json["dojo_rules"]["status"], "unavailable");
        assert_eq!(json["rules_incomplete"], true);
        assert!(has_title(&json["rules"], LOCAL_MANDATORY));
    }

    /// A 200 with an undecodable body is unavailable, not empty. Red today (M4).
    #[tokio::test]
    async fn rules_json_marks_undecodable_dojo_body_unavailable() {
        let stub = stub_worker(200, serde_json::json!({"rules": 7})).await;
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4();
        let folder = seed_pack_folder(&state.pg, &uniq).await;
        bind_pack_membership(&state.pg, &folder.pid, &stub, true).await;
        let (status, json) = rules_json(&state, &folder.abs_path).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json["dojo_rules"]["status"], "unavailable");
        assert_eq!(json["rules_incomplete"], true);
        assert!(has_title(&json["rules"], LOCAL_MANDATORY));
    }

    /// A bound membership we cannot authenticate to (no persona, no Bearer) has
    /// adopted rules we cannot read: unavailable with reason `signed_out`
    /// (L0 ruling), never honest-empty. Red today (M4).
    #[tokio::test]
    async fn rules_json_marks_signed_out_dojo_unavailable() {
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4();
        let folder = seed_pack_folder(&state.pg, &uniq).await;
        bind_pack_membership(&state.pg, &folder.pid, "http://127.0.0.1:1", false).await;
        let (status, json) = rules_json(&state, &folder.abs_path).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json["dojo_rules"]["status"], "unavailable");
        assert_eq!(json["dojo_rules"]["reason"], "signed_out");
        assert_eq!(json["rules_incomplete"], true);
        assert!(has_title(&json["rules"], LOCAL_MANDATORY));
    }

    /// Bound, reachable, and the Worker answers zero rules: the honest-empty
    /// stays `ok`, distinct from `unavailable`. The state half is red today (M5).
    #[tokio::test]
    async fn rules_json_marks_empty_pull_ok() {
        let stub = stub_worker(200, serde_json::json!({"rules": []})).await;
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4();
        let folder = seed_pack_folder(&state.pg, &uniq).await;
        bind_pack_membership(&state.pg, &folder.pid, &stub, true).await;
        let (status, json) = rules_json(&state, &folder.abs_path).await;
        assert_eq!(status, StatusCode::OK);
        assert!(has_title(&json["rules"], LOCAL_MANDATORY));
        assert_eq!(json["dojo_rules"]["status"], "ok");
        assert_ne!(json["rules_incomplete"], true);
    }

    /// No binding at all reads `not_bound` — distinct from `ok, zero` and
    /// from `unavailable`. Red today: no marker fields exist.
    #[tokio::test]
    async fn rules_json_marks_unbound_dojo_not_bound() {
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4();
        let folder = seed_pack_folder(&state.pg, &uniq).await;
        let (status, json) = rules_json(&state, &folder.abs_path).await;
        assert_eq!(status, StatusCode::OK);
        assert!(has_title(&json["rules"], LOCAL_MANDATORY));
        assert_eq!(json["dojo_rules"]["status"], "not_bound");
        assert_ne!(json["rules_incomplete"], true);
    }

    /// `format=md` carries the unavailable state as a banner whatever `tiers`
    /// says — the hooks skip a `{` body, so without it an outage silently
    /// drops every pushed rule. Red today.
    #[tokio::test]
    async fn rules_md_banners_unavailable_dojo() {
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4();
        let folder = seed_pack_folder(&state.pg, &uniq).await;
        bind_pack_membership(&state.pg, &folder.pid, "http://127.0.0.1:1", true).await;
        let (status, md) = rules_md(&state, &folder.abs_path, Some("mandatory")).await;
        assert_eq!(status, StatusCode::OK);
        assert!(md.contains("unavailable"), "banner names the state:\n{md}");
        assert!(md.contains("NOT included"), "banner says the rules are missing:\n{md}");
        assert!(md.contains(LOCAL_MANDATORY), "local rules still reach the hook:\n{md}");
        assert!(
            md.find("NOT included") < md.find(LOCAL_MANDATORY),
            "the banner leads, the rules follow"
        );
    }

    /// The constitution carries the same dōjō state as `get_rules`. Red today.
    #[tokio::test]
    async fn constitution_carries_dojo_unavailable_state() {
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4();
        let folder = seed_pack_folder(&state.pg, &uniq).await;
        bind_pack_membership(&state.pg, &folder.pid, "http://127.0.0.1:1", true).await;
        let q = RulesQuery {
            folder: Some(folder.abs_path.clone()),
            workspace: None,
            format: None,
            tiers: None,
        };
        let json = get_constitution(State(state.clone()), Query(q)).await.unwrap().0;
        assert_eq!(json["dojo_rules"]["status"], "unavailable");
        assert_eq!(json["rules_incomplete"], true);
        let carries = json["rungs"].as_array().map(|rungs| {
            rungs.iter().any(|r| {
                r["rules"]
                    .as_array()
                    .map(|rs| rs.iter().any(|r| r["title"] == LOCAL_MANDATORY))
                    .unwrap_or(false)
            })
        });
        assert_eq!(carries, Some(true), "a rung carries the local mandatory rule");
    }

    /// A bound, reachable Worker answering one rule: `ok` with the count,
    /// complete, remote and local rules both present. Red today (F10).
    #[tokio::test]
    async fn rules_json_marks_folded_pull_ok() {
        let stub = stub_worker(
            200,
            serde_json::json!({"rules": [{
                "rule_id": "remote-1",
                "statement": "Never log tokens",
                "body": "Applies at any log level.",
                "rationale": "leaks",
                "enforcement": "mandatory",
                "source": "OWASP",
                "scope_key": "organization",
            }]}),
        )
        .await;
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4();
        let folder = seed_pack_folder(&state.pg, &uniq).await;
        bind_pack_membership(&state.pg, &folder.pid, &stub, true).await;
        let (status, json) = rules_json(&state, &folder.abs_path).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json["dojo_rules"], serde_json::json!({"status": "ok", "count": 1}));
        assert_ne!(json["rules_incomplete"], true);
        assert!(has_title(&json["rules"], "Never log tokens"));
        assert!(has_title(&json["rules"], LOCAL_MANDATORY));
    }

    // ── #541 fix 2: ambiguous workspace resolution ─────────────────────────

    /// Seed a git folder with explicit identity into a workspace. Returns
    /// (folder_id, abs_path). Same-name/different-path and shared-repository
    /// shapes are both expressible (the pack fixture is not).
    async fn seed_merged_folder(
        pg: &crate::db::pg_store::PgStore,
        ws: &uuid::Uuid,
        name: &str,
        abs_path: &str,
        repo_key: &str,
    ) -> (uuid::Uuid, String) {
        let (fid, _) = crate::db::pg_store::tests::create_test_repo_folder(
            pg, name, abs_path, repo_key, "git",
        )
        .await;
        pg.set_folder_workspace(&fid, ws, "root", None).await.unwrap();
        (fid, abs_path.to_string())
    }

    async fn drop_merged_folder(pg: &crate::db::pg_store::PgStore, fid: &uuid::Uuid) {
        sqlx_core::query::query("DELETE FROM sensei.folders WHERE id = $1")
            .bind(fid)
            .execute(pg.pool())
            .await
            .unwrap();
    }

    /// A workspace spanning two REPOSITORIES is ambiguous: 409 listing the
    /// candidates — never the first repo's rules served as the workspace's.
    #[tokio::test]
    async fn resolve_folder_ambiguous_workspace_returns_409_with_candidates() {
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4().to_string();
        let ws_name = format!("_test:merge409:{uniq}");
        let ws = state.pg.create_workspace(&ws_name, None, None).await.unwrap();
        let abs_a = format!("/_test/merge409-{uniq}/a/site");
        let abs_b = format!("/_test/merge409-{uniq}/b/site");
        let (f1, _) =
            seed_merged_folder(&state.pg, &ws, "site", &abs_a, &format!("test/m409-{uniq}/a"))
                .await;
        let (f2, _) =
            seed_merged_folder(&state.pg, &ws, "site", &abs_b, &format!("test/m409-{uniq}/b"))
                .await;

        let err = resolve_folder(&state, None, Some(&ws_name)).await.unwrap_err();
        assert_eq!(err.0, StatusCode::CONFLICT);
        let body = err.1.0;
        let candidates = body["candidates"].as_array().unwrap();
        assert_eq!(candidates.len(), 2, "both repos listed as candidates");
        let paths: Vec<&str> = candidates.iter().filter_map(|c| c["path"].as_str()).collect();
        assert!(paths.contains(&abs_a.as_str()) && paths.contains(&abs_b.as_str()));
        assert!(
            body["error"].as_str().unwrap_or("").contains("folder="),
            "the error tells the caller how to disambiguate: {}",
            body["error"]
        );

        drop_merged_folder(&state.pg, &f1).await;
        drop_merged_folder(&state.pg, &f2).await;
        state.pg.delete_workspace(&ws).await.ok();
    }

    /// Two checkouts of ONE repository are one repo, not ambiguity: every
    /// folder resolves identical rules, so resolution succeeds.
    #[tokio::test]
    async fn resolve_folder_same_repository_checkouts_resolve_without_conflict() {
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4().to_string();
        let ws_name = format!("_test:onerepo:{uniq}");
        let ws = state.pg.create_workspace(&ws_name, None, None).await.unwrap();
        let repo = format!("test/onerepo-{uniq}");
        let abs_a = format!("/_test/onerepo-{uniq}/a/site");
        let abs_b = format!("/_test/onerepo-{uniq}/b/site");
        let (f1, _) = seed_merged_folder(&state.pg, &ws, "site", &abs_a, &repo).await;
        let (f2, _) = seed_merged_folder(&state.pg, &ws, "site", &abs_b, &repo).await;

        let (path, _) = resolve_folder(&state, None, Some(&ws_name)).await.unwrap();
        assert!(
            path == abs_a || path == abs_b,
            "resolves to one of the same-repo checkouts: {path}"
        );

        drop_merged_folder(&state.pg, &f1).await;
        drop_merged_folder(&state.pg, &f2).await;
        state.pg.delete_workspace(&ws).await.ok();
    }

    /// An empty workspace keeps its 404 (the 409 is for ambiguity, not absence).
    #[tokio::test]
    async fn resolve_folder_empty_workspace_stays_not_found() {
        let state = pack_state().await;
        let uniq = uuid::Uuid::new_v4();
        let ws_name = format!("_test:empty409:{uniq}");
        let ws = state.pg.create_workspace(&ws_name, None, None).await.unwrap();

        let err = resolve_folder(&state, None, Some(&ws_name)).await.unwrap_err();
        assert_eq!(err.0, StatusCode::NOT_FOUND);

        state.pg.delete_workspace(&ws).await.ok();
    }
}
