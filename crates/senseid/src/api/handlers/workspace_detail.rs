use crate::api::state::AppState;
use axum::{
    body::Body,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Json, Response},
};
use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct RecoQuery {
    status: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct SessionsQuery {
    limit: Option<i64>,
}

#[derive(Deserialize)]
pub(crate) struct CommandsQuery {
    /// Optional canonical verb (`test` / `build` / `lint` / `e2e` / …).
    /// Absent → return every category.
    pub category: Option<String>,
}

/// GET /api/workspaces/{id}/commands — #83 T1 commands surface. Returns every
/// discoverable command across the workspace's folders, or a category subset
/// when `?category=<verb>` is set. Populated by
/// `ManifestAdapter::parse_commands` during `extract_deps` — a re-scan
/// refreshes each folder's rows atomically.
///
/// Accepts `{id}` as a workspace name OR UUID, matching the read-side pattern
/// the MCP tool `get_commands` uses (repo_id from `resolve_workspace` is a
/// name).
pub(crate) async fn get_folder_commands(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<CommandsQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // Resolve name → uuid, or accept a raw UUID.
    let uuid = if let Some(row) =
        state.pg.get_workspace_by_name(&id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        sensei_model::util::json_uuid(&row["id"]).ok_or(StatusCode::INTERNAL_SERVER_ERROR)?
    } else if let Ok(uid) = uuid::Uuid::parse_str(&id) {
        state
            .pg
            .get_workspace(&uid)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .ok_or(StatusCode::NOT_FOUND)?;
        uid
    } else {
        return Err(StatusCode::NOT_FOUND);
    };

    let rows = state
        .pg
        .get_folder_commands(&uuid, q.category.as_deref())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({"commands": rows, "count": rows.len()})))
}

/// Body for `PUT /api/preferences/commands` — a capability→preferred-tool bias.
#[derive(serde::Deserialize)]
pub(crate) struct CommandPreferenceBody {
    /// Canonical verb (test / build / lint / …).
    capability: String,
    /// Match token for the preferred command (e.g. `nextest`).
    preferred: String,
    note: Option<String>,
}

/// `PUT /api/preferences/commands` — set the user-scope capability→preferred-tool
/// bias that `get_commands` uses to rank the preferred command first (G10).
pub(crate) async fn set_command_preference(
    State(state): State<AppState>,
    Json(body): Json<CommandPreferenceBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let (cap, pref) = (body.capability.trim(), body.preferred.trim());
    if cap.is_empty() || pref.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    state
        .pg
        .upsert_command_preference("user", cap, pref, body.note.as_deref())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "scope": "user", "capability": cap, "preferred": pref })))
}

/// `GET /api/preferences/commands` — the user-scope command preferences.
pub(crate) async fn get_command_preferences(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let preferences = state
        .pg
        .command_preferences("user")
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "scope": "user", "preferences": preferences })))
}

pub(crate) async fn get_workspace_ftr(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let data =
        state.pg.get_workspace_ftr(&uuid).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(data))
}

/// GET /api/workspaces/{id}/icon — serve a workspace's inferred image icon.
///
/// The workspace-icon pipeline can store `workspaces.icon = {kind:"image",
/// value:"<repo-relative path>"}` when a repo logo is detected. This streams
/// those bytes so the app can render `<img src=".../icon">` (it falls back to
/// the kanji glyph on any 404). A kanji-kind or absent icon → 404 by design.
///
/// Security: the stored `value` is a repo-relative path, so this is a
/// file-serving endpoint. Path safety is enforced in two layers by
/// `analysis::workspace_icon`: a pure lexical check (rejects `..`, absolute
/// paths, non-image extensions) and an on-disk canonicalize-inside-root
/// assertion (defeats symlink-out). Anything escaping the repo root → 404.
pub(crate) async fn get_workspace_icon(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    match serve_workspace_icon(&state, &id).await {
        Some((content_type, bytes)) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, content_type)
            // A repo logo is effectively immutable between re-scans; a short
            // private cache keeps the Workspaces list snappy without pinning a
            // stale asset across a re-scan that changes the icon.
            .header(header::CACHE_CONTROL, "private, max-age=300")
            .body(Body::from(bytes))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Resolve + read a workspace's image icon, or `None` (→ 404) when the icon is
/// not an image, the path is unsafe, or the file is missing. The repo-relative
/// `value` belongs to one of the workspace's repos, so each folder is tried in
/// turn; the disk work runs in `spawn_blocking`. The folder set is every folder,
/// not only repo roots — the same set the workspace list checks for
/// `available` (`mark_icon_available`), so available always means servable: a
/// logo inferred under a nested repo folder (kind `folder`) must serve, or the
/// app requests an image that answers 404 and logs a console error for it.
async fn serve_workspace_icon(state: &AppState, id: &str) -> Option<(&'static str, Vec<u8>)> {
    use sensei_engine::analysis::workspace_icon::{icon_content_type, serve_icon_from_roots};

    // This icon helper maps every failure (incl. a resolver DB error) to None →
    // 404, which is acceptable for a static asset; hence `.ok().flatten()`.
    let uuid = crate::api::util::resolve_workspace_uuid(state, id).await.ok().flatten()?;
    let workspace = state.pg.get_workspace(&uuid).await.ok().flatten()?;
    let icon = &workspace["icon"];
    if icon.get("kind").and_then(|v| v.as_str()) != Some("image") {
        return None;
    }
    let rel = icon.get("value").and_then(|v| v.as_str())?.to_string();
    // Fail fast on a non-image extension before hitting the DB for repo roots.
    let ext = std::path::Path::new(&rel).extension().and_then(|e| e.to_str())?;
    icon_content_type(ext)?;

    let roots: Vec<String> = state
        .pg
        .list_folders_by_workspace(&uuid)
        .await
        .ok()?
        .iter()
        .filter_map(|r| r.get("abs_path").and_then(|v| v.as_str()).map(String::from))
        .collect();
    if roots.is_empty() {
        return None;
    }
    tokio::task::spawn_blocking(move || serve_icon_from_roots(&roots, &rel)).await.ok()?
}

/// GET /api/workspaces/{id}/overview — the Workspace window · Overview pane
/// (Slot 4). A server-side assembler that composes the workspace header, top
/// recommendation, stat blocks, and recent sessions into one payload so the
/// pane stays a pure renderer.
pub(crate) async fn get_workspace_overview(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    use sensei_engine::analysis::narration_cache::{CopyLimits, copy_or_warm};
    use sensei_engine::workspace_overview as po;
    use sensei_model::model::analysis::narration::{FallbackCopy, InsightKind};

    let uuid = crate::api::util::resolve_workspace_uuid(&state, &id)
        .await?
        .ok_or(StatusCode::NOT_FOUND)?;
    let workspace = state
        .pg
        .get_workspace(&uuid)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;

    // Stats first — the assembler reads the authoritative 7-day session count
    // from here so the warn rule and the workspace header agree (one source).
    let stats = state
        .pg
        .get_workspace_overview_stats(&uuid)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let sessions_7d = stats["sessions7d"].as_i64().unwrap_or(0);

    let ftr = state.pg.get_workspace_ftr(&uuid).await.map_err(|e| {
        tracing::warn!(error = %e, workspace = %uuid, "get_workspace_overview: get_workspace_ftr failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    // Honest-null when the workspace has no analyzed sessions in the window — the
    // header renders "—", never a fabricated 0% (`ftr14d` is already null-or-number).
    let ftr_14d: Option<f64> = ftr["ftr14d"].as_f64();

    // The warn rule reads the SAME drift count the stat block displays
    // (`stats.docDrift.open`, status IN drifted/broken) so the warning dot can
    // never disagree with the number the user sees. `get_quality_signals`
    // (a different `status != 'current'` predicate) supplies only the 7-day FTR.
    let open_drift = stats["docDrift"]["open"].as_i64().unwrap_or(0);
    let signals = state.pg.get_quality_signals(&uuid).await
        .map_err(|e| { tracing::warn!(error = %e, workspace = %uuid, "get_workspace_overview: get_quality_signals failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
    let ftr_7d = signals["ftr_7d"].as_f64().unwrap_or(0.0);
    let warn = po::is_warn(sessions_7d, open_drift, ftr_7d);

    let kanji = po::kanji_from_icon(&workspace["icon"]);

    // Multi-repo membership: the workspace's repo folders (git/standalone), not
    // the thousands of nested dirs. The first repo is flagged primary.
    let mut folders: Vec<serde_json::Value> = state.pg.list_folders_by_workspace(&uuid).await
        .map_err(|e| { tracing::warn!(error = %e, workspace = %uuid, "get_workspace_overview: list_folders_by_workspace failed"); StatusCode::INTERNAL_SERVER_ERROR })?
        .into_iter()
        .filter(|f| matches!(f["kind"].as_str(), Some("git") | Some("standalone")))
        .map(|f| serde_json::json!({ "id": f["id"], "name": f["name"], "role": f["role"] }))
        .collect();
    if let Some(first) = folders.first_mut() {
        first["primary"] = serde_json::json!(true);
    }

    // Hero headline + body come through narration-cache when a top recommendation
    // exists — the model owns the sentence; the code owns the evidence /
    // defaultAcp / action fields (left untouched). All-quiet (top == None) stays
    // static: the pane renders the "Sensei is observing…" copy client-side, and
    // routing a teaching where there is no signal is the spec's wrong-gate.
    // `copy_or_warm` is a wire-path cache read (+ a detached background warm on a
    // miss) — this await never blocks on inference. Mirrors `observatory_today`.
    let top = match state.pg.get_top_recommendation(&uuid).await
        .map_err(|e| { tracing::warn!(error = %e, workspace = %uuid, "get_workspace_overview: get_top_recommendation failed"); StatusCode::INTERNAL_SERVER_ERROR })? {
        Some(mut rec) => {
            let facts = serde_json::json!({
                "title":   rec["title"],
                "why":     rec["why"],
                "impact":  rec["impact"],
                "workspace": workspace["name"],
            });
            let fallback = FallbackCopy {
                title:  rec["title"].as_str().unwrap_or_default().to_string(),
                detail: rec["why"].as_str().unwrap_or_default().to_string(),
            };
            let copy = copy_or_warm(
                &state.pg, &state.gateway, InsightKind::HeroKoanMature,
                &facts, CopyLimits::default(), fallback,
            ).await;
            rec["title"] = copy.title.into();
            rec["why"] = copy.detail.into();
            Some(rec)
        }
        None => None,
    };
    let recent = state.pg.list_recent_workspace_sessions_with_role(&uuid, 4).await
        .map_err(|e| { tracing::warn!(error = %e, workspace = %uuid, "get_workspace_overview: list_recent_workspace_sessions_with_role failed"); StatusCode::INTERNAL_SERVER_ERROR })?;

    Ok(Json(serde_json::json!({
        "workspace": {
            "id":         workspace["id"],
            "name":       workspace["name"],
            "kanji":      kanji,
            "client":     workspace["client"],
            "goal":       workspace["goal"],
            "ftr":        ftr_14d,
            "warn":       warn,
            "sessions7d": sessions_7d,
            "folders":    folders,
        },
        "top_recommendation": top,
        "stats":             stats,
        "recentSessions":    recent,
    })))
}

pub(crate) async fn get_workspace_repos(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let repos =
        state.pg.get_workspace_repos(&uuid).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "repos": repos })))
}

pub(crate) async fn get_workspace_drift(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let data =
        state.pg.get_workspace_drift(&uuid).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(data))
}

pub(crate) async fn get_workspace_patterns(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let data = state.pg.get_workspace_patterns(&uuid).await.map_err(|e| {
        tracing::error!(error = %e, workspace = %uuid, "get_workspace_patterns failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(data))
}

pub(crate) async fn get_library_enablement(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let libs = state
        .pg
        .get_library_enablement(&uuid)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "libraries": libs })))
}

pub(crate) async fn get_workspace_instruments(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let tools = state
        .pg
        .get_workspace_extensions(&uuid, Some(&["skill", "command", "agent"]))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "tools": tools })))
}

/// GET /api/workspaces/{id}/mcp-tool-stats — per-tool call/error/duration/FTR
/// aggregation scoped to a workspace. Joins the daemon's tool manifests (the
/// full known catalogue) with per-workspace usage rows so tools with zero
/// calls still appear in the response (with count=0). T2 Slice F.
pub(crate) async fn get_workspace_mcp_tool_stats(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;

    let stats = state.pg.get_workspace_mcp_tool_stats(&uuid).await.map_err(|e| {
        tracing::error!(error = %e, workspace = %uuid, "get_workspace_mcp_tool_stats failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    // Merge with the tool manifest so the response covers every tool the
    // daemon dispatches (not just the ones this workspace called). Manifest
    // fields (kind, summary) let the UI render a full catalogue with usage
    // overlays without a second daemon round-trip.
    let manifests = crate::api::handlers::mcp_manifests::manifests();
    let mut by_name: std::collections::HashMap<String, &serde_json::Value> =
        std::collections::HashMap::new();
    for stat in &stats {
        if let Some(name) = stat.get("toolName").and_then(|v| v.as_str()) {
            by_name.insert(name.to_string(), stat);
        }
    }
    let tools: Vec<serde_json::Value> = manifests.iter().map(|m| {
        let empty = serde_json::json!({});
        let usage = by_name.get(m.name).copied().unwrap_or(&empty);
        serde_json::json!({
            "id":            m.id,
            "name":          m.name,
            "mcp":           m.mcp,
            "kind":          m.kind,
            "summary":       m.summary,
            "calls":         usage.get("calls").cloned().unwrap_or(serde_json::json!(0)),
            "errors":        usage.get("errors").cloned().unwrap_or(serde_json::json!(0)),
            "avgDurationMs": usage.get("avgDurationMs").cloned().unwrap_or(serde_json::Value::Null),
            "ftr":           usage.get("ftr").cloned().unwrap_or(serde_json::Value::Null),
            "lastUsedAt":    usage.get("lastUsedAt").cloned().unwrap_or(serde_json::Value::Null),
        })
    }).collect();

    Ok(Json(serde_json::json!({ "tools": tools })))
}

pub(crate) async fn get_workspace_memories(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let data = state
        .pg
        .get_workspace_memories(&uuid)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(data))
}

pub(crate) async fn get_workspace_recommendations(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<RecoQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    use sensei_engine::analysis::narration_cache::{CopyLimits, copy_or_warm};
    use sensei_engine::insights;

    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let mut recs = state
        .pg
        .get_workspace_recommendations(&uuid, q.status.as_deref())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    // Mentor-voice copy (narration-cache) — route each rec's user-facing title +
    // why through the shared pipeline, exactly as `observatory::get_insights`
    // does. Wire path only: a `sensei.narration_cache` cache read plus a detached
    // background warm on a miss — never a blocking model call, so the endpoint
    // never stalls or errors on the gateway (a miss ships the raw DB prose).
    // `insights::rec_copy_inputs` builds the SAME facts the Learnings board
    // uses, so both screens share one `(kind, facts_hash)` cache entry — one
    // warm serves both. Capped at the top COPY_CAP recs (ordered focal/score)
    // to bound the first-load warm burst; the remainder ship their raw prose.
    const COPY_CAP: usize = 8;
    for r in recs.iter_mut().take(COPY_CAP) {
        let (kind, facts, fallback) = insights::rec_copy_inputs(r);
        let copy =
            copy_or_warm(&state.pg, &state.gateway, kind, &facts, CopyLimits::default(), fallback)
                .await;
        insights::apply_rec_copy(r, copy);
    }

    Ok(Json(serde_json::json!(recs)))
}

/// GET /api/workspaces/{id}/impact — acted-on / consolidation recommendations
/// joined to their reasoning trace (before/after FTR + MOE reasoning). Powers
/// the Observatory Impact view (#70 read-path).
pub(crate) async fn get_workspace_impact(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_workspace_uuid(&state, &id)
        .await?
        .ok_or(StatusCode::NOT_FOUND)?;
    let data = state.pg.get_workspace_impact(&uuid).await.map_err(|e| {
        tracing::error!(error = %e, workspace = %uuid, "get_workspace_impact failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(serde_json::json!(data)))
}

/// GET /api/workspaces/{id}/library-version-conflicts — per-library version drift
/// across the workspace's folders (excluding local-protocol deps). Powers the
/// Track 3 Libraries screen "version conflicts" signal.
pub(crate) async fn get_workspace_library_version_conflicts(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let conflicts = state.pg.list_workspace_library_version_conflicts(&uuid).await
        .map_err(|e| { tracing::error!(error = %e, workspace = %uuid, "list_workspace_library_version_conflicts failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
    Ok(Json(serde_json::json!({ "conflicts": conflicts })))
}

/// GET /api/workspaces/{id}/workspace-deps — outgoing workspace → workspace edges
/// detected from local-path protocols (npm link:/workspace:/file:,
/// Cargo path=). Powers the Track 3 Libraries screen "depends on other
/// workspace" section.
pub(crate) async fn get_workspace_workspace_deps(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let deps = state.pg.list_workspace_dependencies(&uuid).await.map_err(|e| {
        tracing::error!(error = %e, workspace = %uuid, "list_workspace_dependencies failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(serde_json::json!({ "dependencies": deps })))
}

pub(crate) async fn get_workspace_sessions(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<SessionsQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let limit = q.limit.unwrap_or(50);
    let sessions = state
        .pg
        .list_sessions_by_workspace(&uuid, limit)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "sessions": sessions })))
}

// ── A recommendation, through its own workspace only ────────────────────────

/// The recommendation `rec_id`, as one of the workspace named in the path:
/// `(workspace, rec)`. 400 for a malformed rec id; 404 when the workspace is
/// unknown, or the rec is not this workspace's (another workspace's, or none at
/// all — a 404 either way, so the answer never says which). Every handler that
/// acts on a recommendation calls this BEFORE it reads or writes anything else.
async fn own_recommendation(
    state: &AppState,
    workspace: &str,
    rec_id: &str,
) -> Result<(uuid::Uuid, uuid::Uuid), StatusCode> {
    let rec = uuid::Uuid::parse_str(rec_id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let ws = crate::api::util::resolve_existing_workspace(state, workspace).await?;
    let owner = state.pg.recommendation_workspace(&rec).await.map_err(|e| {
        tracing::error!(error = %e, rec = %rec, "recommendation_workspace failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    if owner != Some(ws) {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok((ws, rec))
}

/// [`own_recommendation`] for a handler whose refusals carry `{ "error" }`.
async fn own_recommendation_json(
    state: &AppState,
    workspace: &str,
    rec_id: &str,
) -> Result<(uuid::Uuid, uuid::Uuid), (StatusCode, Json<serde_json::Value>)> {
    own_recommendation(state, workspace, rec_id).await.map_err(|code| {
        let why = match code {
            StatusCode::BAD_REQUEST => "bad recommendation id",
            StatusCode::NOT_FOUND => "no such recommendation in this workspace",
            _ => "recommendation lookup failed",
        };
        (code, Json(serde_json::json!({ "error": why })))
    })
}

// ── Recommendation accept / reject (Gap 1 fix) ──────────────────────────────
//
// The analyzer writes recommendations in `pending` state, and `MeasureVerdicts`
// only computes an FTR delta for recs that reached `accepted`. Without a UI
// affordance to accept, every rec sits at `pending` forever and the verdict
// column stays empty. These two endpoints close the loop.

/// POST /api/workspaces/{id}/recommendations/{rec_id}/accept
pub(crate) async fn accept_workspace_recommendation(
    State(state): State<AppState>,
    Path((workspace_id, rec_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let (_, rec_uuid) = own_recommendation(&state, &workspace_id, &rec_id).await?;
    state.pg.accept_recommendation(&rec_uuid).await.map_err(|e| {
        if e.contains("not found") || e.contains("already decided") {
            StatusCode::CONFLICT
        } else {
            tracing::error!(error = %e, rec = %rec_uuid, "accept_recommendation failed");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    })?;
    // Close the FTR feedback loop on-demand: accepting a recommendation schedules
    // a MeasureVerdicts follow-up so the before/after impact is captured now, not
    // only on the next periodic analyzer cycle. Verdicts re-measure globally, so
    // the task carries no target args (matches the scheduler's enqueue).
    state
        .task_queue
        .enqueue(sensei_engine::tasks::Task::new(
            sensei_engine::tasks::TaskKind::MeasureVerdicts,
            "",
            "",
        ))
        .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// Body for materializing a rule-class recommendation (spec 2026-08-20 P-A). All
/// fields optional: `gov_scope` defaults to `workspace`; `enforcement` to the DB
/// default (`recommended`); `title`/`body` override the rec's `title`/`why`.
#[derive(serde::Deserialize, Default)]
pub(crate) struct MaterializeBody {
    pub gov_scope: Option<String>,
    pub namespace_id: Option<String>,
    pub enforcement: Option<String>,
    pub title: Option<String>,
    pub body: Option<String>,
}

/// The enforcement tiers a rule may be authored at (advisory < recommended <
/// required < mandatory). Guarded so a typo can't reach the enum cast.
const ENFORCEMENT_TIERS: [&str; 4] = ["advisory", "recommended", "required", "mandatory"];

/// Resolve the governance namespace for a workspace + scope: `general`/`user` →
/// always-on rung (NULL); an explicit `namespace_id` wins; otherwise the workspace's
/// repo folder's namespace of that scope. Fail-closed: a specific scope with no
/// bound namespace errors (never silently lands the rule at the broad general rung).
async fn resolve_workspace_namespace(
    state: &AppState,
    workspace_id: &uuid::Uuid,
    gov_scope: &str,
    namespace_id: Option<&str>,
) -> Result<Option<uuid::Uuid>, (StatusCode, Json<serde_json::Value>)> {
    let merr = |c: StatusCode, m: &str| (c, Json(serde_json::json!({ "error": m })));
    if let Some(ns) = namespace_id.filter(|s| !s.is_empty()) {
        return Ok(Some(
            uuid::Uuid::parse_str(ns)
                .map_err(|_| merr(StatusCode::BAD_REQUEST, "bad namespace_id"))?,
        ));
    }
    if matches!(gov_scope, "general" | "user") {
        return Ok(None);
    }
    let Some(root) = state
        .pg
        .workspace_root_path(workspace_id)
        .await
        .map_err(|e| merr(StatusCode::INTERNAL_SERVER_ERROR, &e))?
    else {
        return Err(merr(
            StatusCode::BAD_REQUEST,
            "workspace has no repo folder to resolve a scope against; pass namespace_id or gov_scope=general",
        ));
    };
    let fid = match state
        .pg
        .get_folder_ids_by_path(&root)
        .await
        .map_err(|e| merr(StatusCode::INTERNAL_SERVER_ERROR, &e))?
    {
        Some((fid, _)) => fid,
        None => {
            return Err(merr(
                StatusCode::BAD_REQUEST,
                "workspace repo folder not found; pass namespace_id or gov_scope=general",
            ));
        }
    };
    match state
        .pg
        .namespace_for_folder_scope(&fid, gov_scope)
        .await
        .map_err(|e| merr(StatusCode::INTERNAL_SERVER_ERROR, &e))?
    {
        Some(ns) => Ok(Some(ns)),
        None => Err(merr(
            StatusCode::BAD_REQUEST,
            &format!(
                "no '{gov_scope}'-scoped namespace bound to this workspace — pass an explicit namespace_id, or use gov_scope=general"
            ),
        )),
    }
}

/// GET /api/workspaces/{id}/recommendations/{rec_id}/preview — render WHAT accepting
/// would materialize (rule text + scope/tier, or the full SKILL.md/agent .md +
/// target path) WITHOUT writing anything. The review-before-apply surface for the
/// consent-first accept flow.
pub(crate) async fn preview_recommendation_materialization(
    State(state): State<AppState>,
    Path((workspace_id, rec_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    use sensei_engine::materialize::{
        ArtifactKind, artifact_path, render_agent_md, render_skill_md, slugify,
    };
    let (_, rec_uuid) = own_recommendation(&state, &workspace_id, &rec_id).await?;
    let Some((action_type, title, why, _impact, workspace_id, _based_on)) = state
        .pg
        .recommendation_for_materialize(&rec_uuid)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    else {
        return Err(StatusCode::CONFLICT); // absent or already decided
    };

    // Rule-class (P-A): a governance rule preview.
    if sensei_store::pg_store::PgStore::is_rule_class_action(&action_type) {
        return Ok(Json(serde_json::json!({
            "materializable": true, "kind": "rule", "action_type": action_type,
            "title": title, "body": why, "gov_scope": "workspace", "enforcement": "recommended",
        })));
    }
    // File-class (P-B): render the exact SKILL.md / agent .md + target path.
    if let Some(kind) = ArtifactKind::from_action(&action_type) {
        let prompt = state
            .pg
            .recommendation_prompt(&rec_uuid)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let body = prompt.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(why.trim());
        let slug = slugify(&title, kind.as_str());
        let content = match kind {
            ArtifactKind::Skill => render_skill_md(&slug, &why, body),
            ArtifactKind::Agent => render_agent_md(&slug, &why, body),
        };
        let rel = artifact_path(std::path::Path::new(""), kind, &slug);
        return Ok(Json(serde_json::json!({
            "materializable": true, "kind": kind.as_str(), "action_type": action_type,
            "name": slug, "path": rel.to_string_lossy(), "content": content,
            // A file write is consent-sensitive — the UI confirms before Apply.
            "consent_required": true, "workspace_id": workspace_id,
        })));
    }
    Ok(Json(serde_json::json!({
        "materializable": false, "action_type": action_type,
        "reason": "not a materializable action (rule: revise_rule/promote_pattern/enrich_memory; file: write_skill/create_agent)",
    })))
}

/// POST /api/workspaces/{id}/recommendations/{rec_id}/materialize — accept a
/// recommendation AND produce its durable artifact: a rule-class rec → a governance
/// rule (`sensei.memories`, P-A); a `write_skill`/`create_agent` rec → a workspace
/// file (`.claude/skills|agents/…`, P-B). Then schedule the before/after FTR
/// measurement. Fail-closed on scope resolution, non-materializable action, and file
/// collision (never clobbers a hand-authored file).
pub(crate) async fn materialize_recommendation(
    State(state): State<AppState>,
    Path((workspace_id, rec_id)): Path<(String, String)>,
    body: Option<Json<MaterializeBody>>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    use sensei_engine::materialize::{
        ArtifactKind, artifact_path, render_agent_md, render_skill_md, slugify, write_artifact,
    };
    let merr = |c: StatusCode, m: &str| (c, Json(serde_json::json!({ "error": m })));
    // Ownership first: nothing — not the namespace, not the file — is resolved
    // for a rec acted on through another workspace's URL.
    let (pid, rec_uuid) = own_recommendation_json(&state, &workspace_id, &rec_id).await?;
    let b = body.map(|Json(b)| b).unwrap_or_default();

    // Peek the action WITHOUT deciding, so a file collision is caught while the rec
    // is still pending (re-triable) rather than after the accept flip.
    let Some((action_type, title, _why, _impact, _pid, _based_on)) = state
        .pg
        .recommendation_for_materialize(&rec_uuid)
        .await
        .map_err(|e| merr(StatusCode::INTERNAL_SERVER_ERROR, &e))?
    else {
        return Err(merr(StatusCode::CONFLICT, "recommendation not found or already decided"));
    };

    // ── Rule-class (P-A) ──────────────────────────────────────────────────
    if sensei_store::pg_store::PgStore::is_rule_class_action(&action_type) {
        let gov_scope =
            b.gov_scope.as_deref().filter(|s| !s.is_empty()).unwrap_or("workspace").to_string();
        let enforcement = b.enforcement.as_deref().map(str::trim).filter(|s| !s.is_empty());
        if let Some(e) = enforcement
            && !ENFORCEMENT_TIERS.contains(&e)
        {
            return Err(merr(
                StatusCode::BAD_REQUEST,
                "enforcement must be advisory|recommended|required|mandatory",
            ));
        }
        let namespace_id =
            resolve_workspace_namespace(&state, &pid, &gov_scope, b.namespace_id.as_deref())
                .await?;
        let materialized = state
            .pg
            .accept_recommendation_as_rule(
                &rec_uuid,
                &sensei_store::pg_store::RuleAcceptance {
                    namespace_id: namespace_id.as_ref(),
                    enforcement,
                    gov_scope: &gov_scope,
                    title_override: b.title.as_deref(),
                    body_override: b.body.as_deref(),
                },
            )
            .await
            .map_err(|e| {
                if e.contains("not found") || e.contains("already decided") {
                    merr(StatusCode::CONFLICT, &e)
                } else {
                    tracing::error!(error = %e, rec = %rec_uuid, "materialize rule failed");
                    merr(StatusCode::INTERNAL_SERVER_ERROR, "materialization failed")
                }
            })?;
        state
            .task_queue
            .enqueue(sensei_engine::tasks::Task::new(
                sensei_engine::tasks::TaskKind::MeasureVerdicts,
                "",
                "",
            ))
            .await;
        return Ok(Json(serde_json::json!({ "ok": true, "materialized": materialized })));
    }

    // ── File-class (P-B): write a workspace skill/agent ─────────────────────
    let Some(kind) = ArtifactKind::from_action(&action_type) else {
        return Err(merr(
            StatusCode::BAD_REQUEST,
            "recommendation is not materializable (not rule/skill/agent)",
        ));
    };
    // The write target is the workspace's repo root.
    let Some(repo_root) = state
        .pg
        .workspace_root_path(&pid)
        .await
        .map_err(|e| merr(StatusCode::INTERNAL_SERVER_ERROR, &e))?
    else {
        return Err(merr(
            StatusCode::BAD_REQUEST,
            "workspace has no repo folder to write the file into",
        ));
    };
    let root = std::path::Path::new(&repo_root);
    let slug = slugify(b.title.as_deref().unwrap_or(&title), kind.as_str());
    // Collision check while still pending → the user can rename before accepting.
    if artifact_path(root, kind, &slug).exists() {
        return Err(merr(
            StatusCode::CONFLICT,
            &format!(
                "a {} named '{slug}' already exists in this repo; edit the title",
                kind.as_str()
            ),
        ));
    }

    // Flip to accepted (guarded) + get the prompt seed, then write the file.
    let seed = state
        .pg
        .begin_file_materialization(&rec_uuid)
        .await
        .map_err(|e| merr(StatusCode::INTERNAL_SERVER_ERROR, &e))?;
    let Some((_at, _title, seed_why, prompt)) = seed else {
        return Err(merr(StatusCode::CONFLICT, "recommendation not found or already decided"));
    };
    let description = b
        .body
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or(seed_why.clone());
    // Body: the rec's prompt (a create_agent prompt IS an agent spec) else the why.
    let body_text =
        prompt.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(seed_why.trim());
    let content = match kind {
        ArtifactKind::Skill => render_skill_md(&slug, &description, body_text),
        ArtifactKind::Agent => render_agent_md(&slug, &description, body_text),
    };
    let rel = match write_artifact(root, kind, &slug, &content) {
        Ok(p) => p,
        Err(e) => {
            // Rec is already accepted (flip committed); the file write failed. Surface
            // it (never a silent swallow) — the ref stays NULL, recoverable by a repair.
            tracing::error!(error = %e, rec = %rec_uuid, "materialize file failed after accept flip");
            let code = if e.contains("already exists") {
                StatusCode::CONFLICT
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            return Err(merr(code, &e));
        }
    };
    let materialized = serde_json::json!({
        "kind": kind.as_str(), "file_path": rel.to_string_lossy(), "repo_root": repo_root, "name": slug,
    });
    if let Err(e) = state.pg.set_recommendation_materialized(&rec_uuid, &materialized).await {
        tracing::error!(error = %e, rec = %rec_uuid, "set materialized_ref failed (file already written)");
    }
    state
        .task_queue
        .enqueue(sensei_engine::tasks::Task::new(
            sensei_engine::tasks::TaskKind::MeasureVerdicts,
            "",
            "",
        ))
        .await;
    Ok(Json(serde_json::json!({ "ok": true, "materialized": materialized })))
}

/// POST /api/workspaces/{id}/recommendations/{rec_id}/reject
pub(crate) async fn reject_workspace_recommendation(
    State(state): State<AppState>,
    Path((workspace_id, rec_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let (_, rec_uuid) = own_recommendation(&state, &workspace_id, &rec_id).await?;
    state.pg.reject_recommendation(&rec_uuid).await.map_err(|e| {
        if e.contains("not found") || e.contains("already decided") {
            StatusCode::CONFLICT
        } else {
            tracing::error!(error = %e, rec = %rec_uuid, "reject_recommendation failed");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    })?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// Body for snoozing a recommendation.
#[derive(serde::Deserialize)]
pub(crate) struct SnoozeBody {
    pub days: i64,
}

/// The longest a snooze may hide a recommendation.
const MAX_SNOOZE_DAYS: i64 = 90;

/// POST /api/workspaces/{id}/recommendations/{rec_id}/snooze `{ days }` — hide a
/// pending recommendation from the pending read (and the focal pick) for 1–90
/// days; `{ ok, snoozed_until }`. A re-snooze replaces the wake time. 404 when the
/// rec is not this workspace's; 409 when it is no longer pending.
pub(crate) async fn snooze_workspace_recommendation(
    State(state): State<AppState>,
    Path((workspace_id, rec_id)): Path<(String, String)>,
    Json(body): Json<SnoozeBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let merr = |c: StatusCode, m: &str| (c, Json(serde_json::json!({ "error": m })));
    if !(1..=MAX_SNOOZE_DAYS).contains(&body.days) {
        return Err(merr(StatusCode::BAD_REQUEST, "days must be 1 to 90"));
    }
    let (ws, rec) = own_recommendation_json(&state, &workspace_id, &rec_id).await?;
    // `days` is within 1..=90, so the narrowing cannot truncate.
    let until = state.pg.snooze_recommendation(&ws, &rec, body.days as i32).await.map_err(|e| {
        tracing::error!(error = %e, rec = %rec, "snooze_recommendation failed");
        merr(StatusCode::INTERNAL_SERVER_ERROR, "snooze failed")
    })?;
    match until {
        Some(t) => Ok(Json(serde_json::json!({ "ok": true, "snoozed_until": t.to_rfc3339() }))),
        None => Err(merr(StatusCode::CONFLICT, "recommendation already decided")),
    }
}

// ── Doc drift scan (T3 Slice 2.3) ───────────────────────────────────────────

/// POST /api/workspaces/{id}/drift/scan — run the doc-drift detector on the
/// workspace. Returns `{ scannedDocs, newBroken, resolved }` so the UI can
/// flash a "found N drift signals" notice after triggering.
pub(crate) async fn scan_workspace_doc_drift(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let summary = state.pg.scan_workspace_doc_drift(&uuid).await.map_err(|e| {
        tracing::error!(error = %e, workspace = %uuid, "scan_workspace_doc_drift failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(summary))
}

/// GET /api/workspaces/{id}/health — the weighted 0–100 health score + per-metric 0–5
/// ratings (radar spokes) + the components map, from the rating views. Honest-empty
/// score (null) when nothing is rated yet.
pub(crate) async fn get_workspace_health(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let mut health = state.pg.get_workspace_health(&uuid).await.map_err(|e| {
        tracing::error!(error = %e, workspace = %uuid, "get_workspace_health failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    // Builds-volume section (issue #30): this workspace's linked state,
    // discovered from disk. Diagnostic only — merged when the health
    // payload is an object, never allowed to fail the response.
    let builds = crate::api::handlers::builds::workspace_builds_section(&state, &uuid).await;
    if let Some(obj) = health.as_object_mut() {
        obj.insert("builds".to_string(), builds);
    }
    Ok(Json(health))
}

/// GET /api/metrics/correlations — the PORTFOLIO view, across every workspace.
///
/// Usually the more useful of the two: a correlation needs both metrics on the
/// same day repeatedly, and per workspace that rarely accumulates. Pooling workspaces
/// buys sample size, so this describes how the SIGNALS relate rather than how one
/// codebase behaves.
pub(crate) async fn get_portfolio_correlations(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let out = state.pg.get_metric_correlations(None).await.map_err(|e| {
        tracing::error!(error = %e, "get_portfolio_correlations failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(out))
}

/// GET /api/workspaces/{id}/correlations — which metrics move together.
///
/// Pairs related BY CONSTRUCTION (the registry's `derives_from`) are omitted, not
/// ranked lower: `tokens_in_per_day` vs `tokens_per_day` correlates 1.00 because
/// the second contains the first, which is arithmetic rather than a finding. Each
/// result carries its sample size so a caller can weight the claim.
pub(crate) async fn get_metric_correlations(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let out = state.pg.get_metric_correlations(Some(&uuid)).await.map_err(|e| {
        tracing::error!(error = %e, workspace = %uuid, "get_metric_correlations failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(out))
}

#[derive(Deserialize)]
pub(crate) struct CoverageBackfillQuery {
    /// How many of the most-recent sampled ISO-week anchors to walk (omit = all).
    weeks: Option<u32>,
}

/// POST /api/workspaces/{id}/coverage/backfill — the EXPLICIT opt-in coverage backfill
/// (spec: "backfilling can be configured or explicitly requested"). Reconstructs
/// historical coverage by checking out sampled past commits, running the configured
/// `metrics.coverage_command`, and ingesting the produced lcov.
///
/// It RUNS the workspace's test suite per commit — the longest operation the daemon
/// performs — so this endpoint ENQUEUES `BackfillCoverage` and returns; the queue
/// owns the execution. It used to `tokio::spawn` the work detached, which put the
/// heaviest job in the system outside every guarantee the queue provides: no
/// dedup (two clicks ran two test suites over the same repo at once), no
/// visibility in task status, no retry, and silent loss on daemon restart.
///
/// Deduped per workspace, so a second request while one is in flight reports the
/// in-flight run instead of stacking another. A no-op when
/// `metrics.coverage_command` is unset (the daemon never runs tests unless configured).
pub(crate) async fn coverage_backfill(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<CoverageBackfillQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let workspace = uuid.to_string();
    let kind = sensei_engine::tasks::TaskKind::BackfillCoverage;
    if state.task_queue.has_pending_kind_path(kind.clone(), &workspace).await {
        return Ok(Json(
            serde_json::json!({ "queued": false, "running": true, "workspace": uuid }),
        ));
    }
    // Typed constructor: the week bound used to be stringified into
    // `folder_path` here, which is precisely the ad-hoc encoding the payload
    // contract exists to remove.
    let task_id = state
        .task_queue
        .enqueue(sensei_engine::tasks::Task::for_coverage_backfill(&uuid, q.weeks))
        .await;
    // The id is the whole point of returning early: the caller follows the work on
    // GET /api/tasks/progress (SSE) or polls GET /api/tasks/status. A request that
    // instead held the connection open for a test-suite-per-commit run would be
    // killed by any client/proxy timeout while the work carried on unobserved.
    Ok(Json(
        serde_json::json!({ "queued": true, "taskId": task_id, "workspace": uuid, "weeks": q.weeks }),
    ))
}

// ── Service scoping (T2 Slice B) ────────────────────────────────────────────

#[derive(Deserialize)]
pub(crate) struct ServiceScopeBody {
    enabled: bool,
}

/// GET /api/workspaces/{id}/services — installed services with per-workspace
/// scope resolved (scoped override wins, then global, then default true).
pub(crate) async fn list_workspace_services(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let services = state.pg.list_services_with_workspace_scope(&uuid).await.map_err(|e| {
        tracing::error!(error = %e, workspace = %uuid, "list_services_with_workspace_scope failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(serde_json::json!({ "services": services })))
}

/// PUT /api/workspaces/{id}/services/{service_id}/scope — toggle a service's
/// enabled state for this workspace. Body: `{ enabled: bool }`.
pub(crate) async fn set_workspace_service_scope(
    State(state): State<AppState>,
    Path((id, service_id)): Path<(String, String)>,
    Json(body): Json<ServiceScopeBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace_uuid = crate::api::util::resolve_workspace_uuid(&state, &id)
        .await?
        .ok_or(StatusCode::NOT_FOUND)?;
    let service_uuid = uuid::Uuid::parse_str(&service_id).map_err(|_| StatusCode::BAD_REQUEST)?;
    state
        .pg
        .get_workspace(&workspace_uuid)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    state.pg
        .set_service_workspace_scope(&service_uuid, Some(&workspace_uuid), body.enabled)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, workspace = %workspace_uuid, service = %service_uuid, "set_service_workspace_scope failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

// ── Memory share batches ────────────────────────────────────────────────────

#[derive(Deserialize)]
pub(crate) struct BatchListQuery {
    status: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct BatchCreateBody {
    memory_ids: Vec<uuid::Uuid>,
    note: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct BatchDecisionBody {
    status: String,
    note: Option<String>,
}

/// GET /api/workspaces/{id}/memory-batches?status=proposed
pub(crate) async fn list_memory_share_batches(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<BatchListQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let batches =
        state.pg.list_memory_share_batches(&uuid, q.status.as_deref()).await.map_err(|e| {
            tracing::error!(error = %e, workspace = %uuid, "list_memory_share_batches failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    Ok(Json(serde_json::json!({ "batches": batches })))
}

/// POST /api/workspaces/{id}/memory-batches
pub(crate) async fn create_memory_share_batch(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<BatchCreateBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    if body.memory_ids.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let batch_id = state
        .pg
        .create_memory_share_batch(&uuid, &body.memory_ids, body.note.as_deref())
        .await
        .map_err(|e| {
            tracing::error!(error = %e, workspace = %uuid, "create_memory_share_batch failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    Ok(Json(serde_json::json!({ "id": batch_id })))
}

// ── Impact verdicts (manual log) ────────────────────────────────────────────

#[derive(Deserialize)]
pub(crate) struct ImpactListQuery {
    verdict: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ImpactCreateBody {
    title: String,
    note: Option<String>,
    session_id: Option<uuid::Uuid>,
    memory_id: Option<uuid::Uuid>,
}

#[derive(Deserialize)]
pub(crate) struct ImpactDecisionBody {
    verdict: String,
    note: Option<String>,
}

/// GET /api/workspaces/{id}/impact-verdicts?verdict=success
pub(crate) async fn list_impact_verdicts(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ImpactListQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let verdicts =
        state.pg.list_impact_verdicts(&uuid, q.verdict.as_deref()).await.map_err(|e| {
            tracing::error!(error = %e, workspace = %uuid, "list_impact_verdicts failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    Ok(Json(serde_json::json!({ "verdicts": verdicts })))
}

/// POST /api/workspaces/{id}/impact-verdicts
pub(crate) async fn create_impact_verdict(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ImpactCreateBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = crate::api::util::resolve_existing_workspace(&state, &id).await?;
    let verdict_id = state
        .pg
        .create_impact_verdict(&sensei_store::pg_store::NewImpactVerdict {
            workspace_id: &uuid,
            title: &body.title,
            note: body.note.as_deref(),
            session_id: body.session_id.as_ref(),
            memory_id: body.memory_id.as_ref(),
        })
        .await
        .map_err(|e| {
            if e.contains("title required") {
                StatusCode::BAD_REQUEST
            } else {
                tracing::error!(error = %e, workspace = %uuid, "create_impact_verdict failed");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        })?;
    Ok(Json(serde_json::json!({ "id": verdict_id })))
}

/// PUT /api/workspaces/{id}/impact-verdicts/{verdict_id}
pub(crate) async fn decide_impact_verdict(
    State(state): State<AppState>,
    Path((id, verdict_id)): Path<(String, String)>,
    Json(body): Json<ImpactDecisionBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let _workspace_uuid = crate::api::util::resolve_workspace_uuid(&state, &id)
        .await?
        .ok_or(StatusCode::NOT_FOUND)?;
    let verdict_uuid = uuid::Uuid::parse_str(&verdict_id).map_err(|_| StatusCode::BAD_REQUEST)?;
    state.pg
        .set_impact_verdict_outcome(&verdict_uuid, &body.verdict, body.note.as_deref())
        .await
        .map_err(|e| {
            if e.contains("not found") || e.contains("already decided") {
                StatusCode::CONFLICT
            } else if e.contains("invalid verdict") {
                StatusCode::BAD_REQUEST
            } else {
                tracing::error!(error = %e, verdict = %verdict_uuid, "set_impact_verdict_outcome failed");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        })?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// PUT /api/workspaces/{id}/memory-batches/{batch_id}
pub(crate) async fn decide_memory_share_batch(
    State(state): State<AppState>,
    Path((id, batch_id)): Path<(String, String)>,
    Json(body): Json<BatchDecisionBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let _workspace_uuid = crate::api::util::resolve_workspace_uuid(&state, &id)
        .await?
        .ok_or(StatusCode::NOT_FOUND)?;
    let batch_uuid = uuid::Uuid::parse_str(&batch_id).map_err(|_| StatusCode::BAD_REQUEST)?;
    state.pg
        .set_memory_share_batch_status(&batch_uuid, &body.status, body.note.as_deref())
        .await
        .map_err(|e| {
            if e.contains("not found") || e.contains("already decided") {
                StatusCode::CONFLICT
            } else if e.contains("invalid status") {
                StatusCode::BAD_REQUEST
            } else {
                tracing::error!(error = %e, batch = %batch_uuid, "set_memory_share_batch_status failed");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        })?;
    Ok(Json(serde_json::json!({ "ok": true })))
}
