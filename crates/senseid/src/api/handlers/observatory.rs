use crate::api::state::AppState;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::Json,
};
use chrono::Timelike;
use serde::Deserialize;

// Re-use TagBody from workspace
use super::workspace::TagBody;
// One canonical name-or-uuid resolver (was duplicated here — see the #109 audit).
// It returns Err(500) on a DB error and Ok(None) on a genuine miss, so callers
// distinguish an outage from an unknown workspace instead of masking both as 404.
use crate::api::util::{resolve_existing_workspace, resolve_workspace_uuid};

// ── Solutions CRUD ──────────────────────────────────────────────────────────

/// Query params for [`list_solutions`]. `under` scopes the list to workspaces
/// whose folders live under an absolute path (the sensei MCP `find_workspaces`
/// tool sends it); omitted → every workspace (unchanged).
#[derive(Deserialize)]
pub(crate) struct ListSolutionsQuery {
    #[serde(default)]
    under: Option<String>,
    /// `roots`: each workspace with its repo-root folders only — what a
    /// name or current-folder lookup needs (the sensei MCP sends it).
    #[serde(default)]
    folders: Option<String>,
    /// `true`: only the workspaces with a folder under a watched root — the
    /// ones a tool can run in.
    #[serde(default)]
    watched: Option<bool>,
}

pub(crate) async fn list_solutions(
    State(state): State<AppState>,
    Query(q): Query<ListSolutionsQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let under = q.under.as_deref().filter(|s| !s.is_empty());
    let mut workspaces = state
        .pg
        .list_workspaces_under(under)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if q.watched == Some(true) {
        let watched = state
            .pg
            .watched_workspace_ids()
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        workspaces.retain(|w| {
            w["id"]
                .as_str()
                .and_then(|s| uuid::Uuid::parse_str(s).ok())
                .is_some_and(|id| watched.contains(&id))
        });
    }

    let compact = under.is_some() || q.folders.as_deref() == Some("roots");
    let mut enriched = Vec::with_capacity(workspaces.len());
    for workspace in workspaces {
        enriched.push(with_folders(&state, workspace, compact).await?);
    }
    // An image icon is offered only when it can be served (the app would
    // otherwise ask for it and get a 404): its repository root may be gone from
    // disk, or the logo removed since it was inferred.
    let enriched = tokio::task::spawn_blocking(move || {
        enriched.into_iter().map(mark_icon_available).collect::<Vec<_>>()
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!(enriched)))
}

/// GET /api/workspaces/{id} — one workspace exactly as the list gives it (folders
/// and icon included), by uuid or name; 404 when there is no such workspace. The
/// workspace window reads this rather than the whole list (every workspace and a
/// folder tree each, 4–11 s, to show one).
pub(crate) async fn get_solution(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace_id = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;
    let workspace = state
        .pg
        .workspace_listing(&workspace_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let workspace = with_folders(&state, workspace, false).await?;
    let workspace = tokio::task::spawn_blocking(move || mark_icon_available(workspace))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(workspace))
}

/// A listed workspace with its folder membership, so the app can render folder
/// names, paths and roles without a round trip per workspace — the compact repo
/// roots only when `compact` (the MCP's `?under=` / `folders=roots` lookups: the
/// full tree blew past the MCP client's token cap, ~72K chars for sensei).
async fn with_folders(
    state: &AppState,
    mut workspace: serde_json::Value,
    compact: bool,
) -> Result<serde_json::Value, StatusCode> {
    // A uuid read back out of a DB row, NOT the `{id}` of a route. Named `row_*`
    // to say so: a route `{id}` is name-or-uuid and must go through
    // `resolve_workspace_uuid`, and the #100 guard keys on that distinction.
    let row_workspace_id = workspace["id"].as_str().and_then(|s| uuid::Uuid::parse_str(s).ok());
    let folders = match row_workspace_id {
        // Fail closed: a folder-enrichment read error is a 500, not a silently
        // folder-less workspace (which reads as "this workspace has no repos"). A
        // genuinely empty result stays an empty array.
        Some(pid) if compact => state.pg.list_root_folders_by_workspace(&pid).await,
        Some(pid) => state.pg.list_folders_by_workspace(&pid).await,
        None => Ok(vec![]),
    }
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    workspace["folders"] = serde_json::Value::Array(folders);
    Ok(workspace)
}

/// Mark a listed workspace's image icon `available` (or not), from its folders'
/// paths. Blocking disk I/O.
fn mark_icon_available(mut workspace: serde_json::Value) -> serde_json::Value {
    let rel = match workspace["icon"].get("kind").and_then(|k| k.as_str()) {
        Some("image") => workspace["icon"]["value"].as_str().map(str::to_string),
        _ => None,
    };
    if let Some(rel) = rel {
        let roots: Vec<String> = workspace["folders"]
            .as_array()
            .map(|fs| {
                fs.iter().filter_map(|f| f["abs_path"].as_str().map(str::to_string)).collect()
            })
            .unwrap_or_default();
        workspace["icon"]["available"] = serde_json::json!(
            sensei_engine::analysis::workspace_icon::icon_available(&roots, &rel)
        );
    }
    workspace
}

#[derive(Deserialize)]
pub(crate) struct CreateSolutionBody {
    name: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    client: Option<String>,
    // TODO: category and repos unused until maturity + repo membership is modeled
    #[serde(default = "default_category")]
    #[allow(dead_code)]
    category: String,
    #[serde(default)]
    #[allow(dead_code)]
    repos: Vec<CreateWorkspaceRepo>,
}

#[derive(Deserialize)]
pub(crate) struct CreateWorkspaceRepo {
    repo_id: String,
    #[serde(default = "default_role")]
    role: String,
    label: Option<String>,
}

fn default_category() -> String {
    "active".to_string()
}
fn default_role() -> String {
    "unknown".to_string()
}

pub(crate) async fn create_solution(
    State(state): State<AppState>,
    Json(body): Json<CreateSolutionBody>,
) -> Result<(StatusCode, Json<serde_json::Value>), StatusCode> {
    let id = state
        .pg
        .create_workspace(&body.name, body.description.as_deref(), body.client.as_deref())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    // TODO: repo-to-workspace membership not yet modeled.

    Ok((StatusCode::CREATED, Json(serde_json::json!({"ok": true, "id": id}))))
}

/// A jsonb workspace field from the request body: present as an object or array
/// (icon/stack are objects, links an array). A scalar or `null` is treated as
/// "not provided" so a malformed value can't clobber a good column.
fn jsonb_field<'a>(body: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
    body.get(key).filter(|v| v.is_object() || v.is_array())
}

/// PUT /api/workspaces/{id} — update a workspace's editable identity. Persists the
/// full About-form field set (name/description/maturity/client/goal/
/// preferred_acp + icon/stack/links jsonb); omitted fields are left unchanged
/// (partial-update). An unknown `maturity` is rejected with 400 before the DB
/// write rather than surfacing the Postgres enum cast as a 500.
pub(crate) async fn update_solution(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    use sensei_store::pg_store::{WORKSPACE_MATURITIES, WorkspacePatch};

    // Name-or-uuid: resolve so `PUT /api/workspaces/sensei` works, not only a uuid
    // (#100). 404 when no such workspace.
    let workspace_id = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;

    // Validate the only enum-backed field (maturity) up front → 400, not 500.
    // client/goal/preferred_acp are free text; icon/stack/links are jsonb.
    let maturity = body.get("maturity").and_then(|v| v.as_str());
    if let Some(m) = maturity
        && !WORKSPACE_MATURITIES.contains(&m)
    {
        tracing::warn!(maturity = m, "update_solution rejected unknown maturity");
        return Err(StatusCode::BAD_REQUEST);
    }

    let patch = WorkspacePatch {
        name: body.get("name").and_then(|v| v.as_str()),
        description: body.get("description").and_then(|v| v.as_str()),
        maturity,
        client: body.get("client").and_then(|v| v.as_str()),
        goal: body.get("goal").and_then(|v| v.as_str()),
        preferred_acp: body.get("preferred_acp").and_then(|v| v.as_str()),
        icon: jsonb_field(&body, "icon"),
        stack: jsonb_field(&body, "stack"),
        links: jsonb_field(&body, "links"),
    };

    state.pg.update_workspace(&workspace_id, &patch).await.map_err(|e| {
        tracing::error!(error = %e, "update_solution failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(serde_json::json!({"ok": true})))
}

pub(crate) async fn delete_solution(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace_id = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;
    state
        .pg
        .delete_workspace(&workspace_id)
        .await
        .map(|_| Json(serde_json::json!({"ok": true})))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[derive(serde::Deserialize)]
pub(crate) struct MergeWorkspacesBody {
    /// Workspace(s) whose folders + sessions + memories fold into `target`.
    /// Empty is an error. Deduped by the handler before running the merge.
    pub sources: Vec<String>,
    /// Destination workspace id. Must not appear in `sources`.
    pub target: String,
}

/// POST /api/workspaces/merge — merge one or more source workspaces into a
/// target workspace (#41). Derived signals (patterns / recommendations /
/// reasoning_traces / impact_verdicts) on the source workspaces are dropped
/// via ON DELETE CASCADE and regenerated by the analyzer on the next tick
/// over the merged corpus.
///
/// Returns `{ok: true, merged: <count>}` on success; per-source failures
/// short-circuit and roll back that source's transaction only (previously
/// merged sources stay merged).
pub(crate) async fn merge_workspaces(
    State(state): State<AppState>,
    Json(body): Json<MergeWorkspacesBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let target = uuid::Uuid::parse_str(&body.target).map_err(|_| {
        (StatusCode::BAD_REQUEST, Json(serde_json::json!({"error": "target is not a valid uuid"})))
    })?;

    // Parse + dedupe + reject self-references up front so the DB layer only
    // sees clean input.
    let mut sources: Vec<uuid::Uuid> = Vec::with_capacity(body.sources.len());
    for s in &body.sources {
        let uuid = uuid::Uuid::parse_str(s).map_err(|_| {
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": format!("source '{}' is not a valid uuid", s)})),
            )
        })?;
        if uuid == target {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error": "target must not appear in sources"})),
            ));
        }
        if !sources.contains(&uuid) {
            sources.push(uuid);
        }
    }
    if sources.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "sources must not be empty"})),
        ));
    }

    let mut merged = 0u32;
    for src in &sources {
        state.pg.merge_workspaces(src, &target).await.map_err(|e| {
            tracing::error!(error = %e, source = %src, target = %target, "merge_workspaces failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "error": e,
                    "merged_before_failure": merged,
                })),
            )
        })?;
        merged += 1;
    }

    Ok(Json(serde_json::json!({ "ok": true, "merged": merged })))
}

/// `POST /api/workspaces/{id}/repositories` — link one canonical repository
/// into a workspace (#19 phase 2.1). Idempotent: `linked` is false when the
/// junction row already existed. (Distinct from the legacy folder-name
/// attach below: this takes the canonical `repositories.id`.)
#[derive(Deserialize)]
pub(crate) struct LinkRepositoryBody {
    repository_id: String,
}

pub(crate) async fn link_repository(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<LinkRepositoryBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let workspace_id = resolve_existing_workspace(&state, &id).await.map_err(|st| {
        (
            st,
            Json(serde_json::json!({
                "error": if st == StatusCode::NOT_FOUND {
                    "workspace not found"
                } else {
                    "workspace resolution failed"
                }
            })),
        )
    })?;
    let repository_id = uuid::Uuid::parse_str(&body.repository_id).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "repository_id is not a valid uuid"})),
        )
    })?;
    let linked = state
        .pg
        .link_repository_to_workspace(&workspace_id, &repository_id, "manual")
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "link_repository failed");
            (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": e})))
        })?;
    Ok(Json(serde_json::json!({
        "ok": true,
        "linked": linked,
        "workspace_id": workspace_id,
        "repository_id": repository_id,
    })))
}

/// `DELETE /api/workspaces/{id}/repositories/{repository_id}` — remove one
/// repository from a workspace (#19 phase 2.1). Junction row only: the
/// repository and its folders survive. `removed` reports whether a row
/// existed; unlinking a non-member is a 200 no-op.
pub(crate) async fn unlink_repository(
    State(state): State<AppState>,
    Path((id, repository_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let workspace_id = resolve_existing_workspace(&state, &id).await.map_err(|st| {
        (
            st,
            Json(serde_json::json!({
                "error": if st == StatusCode::NOT_FOUND {
                    "workspace not found"
                } else {
                    "workspace resolution failed"
                }
            })),
        )
    })?;
    let repository_id = uuid::Uuid::parse_str(&repository_id).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "repository_id is not a valid uuid"})),
        )
    })?;
    let removed =
        state.pg.unlink_repository_from_workspace(&workspace_id, &repository_id).await.map_err(
            |e| {
                tracing::error!(error = %e, "unlink_repository failed");
                (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": e})))
            },
        )?;
    Ok(Json(serde_json::json!({
        "ok": true,
        "removed": removed,
        "workspace_id": workspace_id,
        "repository_id": repository_id,
    })))
}

/// `GET /api/workspaces/{id}/candidate-repositories` — canonical
/// repositories NOT linked to this workspace: the membership picker's
/// choices (#19 phase 2.1 UI).
pub(crate) async fn candidate_repositories(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let workspace_id = resolve_existing_workspace(&state, &id).await.map_err(|st| {
        (
            st,
            Json(serde_json::json!({
                "error": if st == StatusCode::NOT_FOUND {
                    "workspace not found"
                } else {
                    "workspace resolution failed"
                }
            })),
        )
    })?;
    let rows = state.pg.candidate_repositories_for_workspace(&workspace_id).await.map_err(|e| {
        tracing::error!(error = %e, "candidate_repositories failed");
        (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": e})))
    })?;
    let candidates: Vec<serde_json::Value> = rows
        .iter()
        .map(|(rid, repo_key, name)| {
            serde_json::json!({ "id": rid, "repo_key": repo_key, "name": name })
        })
        .collect();
    Ok(Json(serde_json::json!({
        "ok": true,
        "workspace_id": workspace_id,
        "candidates": candidates,
    })))
}

/// `GET /api/workspaces/{id}/issue-refs` — the workspace's live tracker
/// issues as dojo-protocol `IssueRef`s (#19 phase 2.1 production mapping).
pub(crate) async fn workspace_issue_refs(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let workspace_id = resolve_existing_workspace(&state, &id).await.map_err(|st| {
        (
            st,
            Json(serde_json::json!({
                "error": if st == StatusCode::NOT_FOUND {
                    "workspace not found"
                } else {
                    "workspace resolution failed"
                }
            })),
        )
    })?;
    let refs = sensei_engine::tracker::refs::issue_refs_for_workspace(&state.pg, workspace_id)
        .await
        .map_err(|e| {
            tracing::error!(error = %e, "workspace_issue_refs failed");
            (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": e})))
        })?;
    let refs = serde_json::to_value(&refs).map_err(|e| {
        tracing::error!(error = %e, "workspace_issue_refs serialize failed");
        (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({"error": e.to_string()})))
    })?;
    Ok(Json(serde_json::json!({
        "ok": true,
        "workspace_id": workspace_id,
        "refs": refs,
    })))
}

/// The folder segment for a workspace name in the group-together layout:
/// lowercase alphanumerics joined by single hyphens ("" = unusable).
fn workspace_slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_string()
}

#[derive(Deserialize)]
pub(crate) struct GroupTogetherBody {
    watch_root_id: String,
    #[serde(default)]
    clone_missing: bool,
}

/// `POST /api/workspaces/{id}/group-together` — physically gather the
/// workspace's repositories under `<watch_root>/<workspace>/<repo>`
/// (#19 phase 2.2). Already-cloned members are renamed and their folder
/// row follows; uncloned members clone when asked, else report
/// `missing_local`. Membership (the junction) is untouched — this moves
/// directories, not identity. Per-repository outcomes are listed, never
/// hidden behind an overall ok.
pub(crate) async fn group_workspace_together(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<GroupTogetherBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let err = |msg: String| {
        (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": msg })))
    };
    let workspace_id = resolve_existing_workspace(&state, &id).await.map_err(|st| {
        (
            st,
            Json(serde_json::json!({
                "error": if st == StatusCode::NOT_FOUND {
                    "workspace not found"
                } else {
                    "workspace resolution failed"
                }
            })),
        )
    })?;
    let watch_root_id = uuid::Uuid::parse_str(&body.watch_root_id).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error": "watch_root_id is not a valid uuid"})),
        )
    })?;
    let root_path = match state.pg.get_watch_root(&watch_root_id).await {
        Ok(Some((path, _))) => path,
        Ok(None) => {
            return Err((
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({"error": "watch root not found"})),
            ));
        }
        Err(e) => return Err(err(e)),
    };
    let members = state.pg.workspace_member_folders(&workspace_id).await.map_err(err)?;
    let slug: Option<String> = if members.len() > 1 {
        let listing = state.pg.workspace_listing(&workspace_id).await.map_err(err)?;
        let name = match listing {
            Some(value) => value["name"].as_str().map(str::to_string),
            None => None,
        };
        let name = match name {
            Some(n) => n,
            None => {
                return Err((
                    StatusCode::NOT_FOUND,
                    Json(serde_json::json!({"error": "workspace not found"})),
                ));
            }
        };
        let slug = workspace_slug(&name);
        if slug.is_empty() {
            return Err((
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({
                    "error": format!("workspace name {name:?} cannot form a folder segment")
                })),
            ));
        }
        Some(slug)
    } else {
        None
    };

    let mut results: Vec<serde_json::Value> = Vec::new();
    for (_rid, repo_key, name, remote_url, folder_id, abs_path) in members {
        let dest = sensei_engine::dojo::team_connect::clone_dest(
            std::path::Path::new(&root_path),
            slug.as_deref(),
            &name,
        );
        let dest_s = dest.to_string_lossy().into_owned();
        match (folder_id, abs_path) {
            (Some(fid), Some(cur)) => {
                if std::path::Path::new(&cur) == dest {
                    results.push(serde_json::json!({
                        "repo_key": repo_key, "name": name, "action": "already_grouped", "to": cur,
                    }));
                    continue;
                }
                let outcome =
                    move_member(&state, &repo_key, &name, fid, &cur, &dest, &dest_s).await;
                results.push(outcome);
            }
            _ => {
                if !body.clone_missing {
                    results.push(serde_json::json!({
                        "repo_key": repo_key, "name": name, "action": "missing_local",
                    }));
                    continue;
                }
                let url = match remote_url {
                    Some(u) if !u.is_empty() => Some(u),
                    _ => repo_key.as_ref().map(|key| format!("https://{key}.git")),
                };
                let Some(url) = url else {
                    results.push(serde_json::json!({
                        "repo_key": repo_key, "name": name, "action": "error",
                        "error": "cannot clone: repository has no remote_url and no repo_key",
                    }));
                    continue;
                };
                match sensei_engine::dojo::team_connect::clone_repository(&url, &dest).await {
                    Ok(()) => {
                        enqueue_rescan(&state, &dest_s).await;
                        results.push(serde_json::json!({
                            "repo_key": repo_key, "name": name, "action": "cloned", "to": dest_s,
                        }));
                    }
                    Err(e) => {
                        results.push(serde_json::json!({
                            "repo_key": repo_key, "name": name, "action": "error", "error": e,
                        }));
                    }
                }
            }
        }
    }
    Ok(Json(serde_json::json!({
        "ok": true,
        "workspace_id": workspace_id,
        "watch_root": root_path,
        "results": results,
    })))
}

/// Rename one member's directory into the layout and point its folder row
/// at the new path, then enqueue the rescan that re-registers children.
/// A rename that lands but whose row update fails still enqueues the
/// rescan and reports the row problem — the directory is already moved.
async fn move_member(
    state: &AppState,
    repo_key: &Option<String>,
    name: &str,
    folder_id: uuid::Uuid,
    cur: &str,
    dest: &std::path::Path,
    dest_s: &str,
) -> serde_json::Value {
    if let Some(parent) = dest.parent()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        return serde_json::json!({
            "repo_key": repo_key, "name": name,
            "action": "error",
            "error": format!("create {}: {e}", parent.display()),
            "from": cur,
        });
    }
    match std::fs::rename(cur, dest) {
        Ok(()) => match state.pg.set_folder_path(&folder_id, dest_s).await {
            Ok(1) => {
                enqueue_rescan(state, dest_s).await;
                serde_json::json!({ "repo_key": repo_key, "name": name, "action": "moved", "from": cur, "to": dest_s })
            }
            Ok(n) => {
                enqueue_rescan(state, dest_s).await;
                serde_json::json!({
                    "repo_key": repo_key, "name": name,
                    "action": "error",
                    "error": format!("moved on disk but folder row updated {n} times; rescan enqueued"),
                    "from": cur, "to": dest_s,
                })
            }
            Err(e) => {
                enqueue_rescan(state, dest_s).await;
                serde_json::json!({
                    "repo_key": repo_key, "name": name,
                    "action": "error",
                    "error": format!("moved on disk but folder row update failed ({e}); rescan enqueued"),
                    "from": cur, "to": dest_s,
                })
            }
        },
        Err(e) => serde_json::json!({
            "repo_key": repo_key, "name": name,
            "action": "error",
            "error": format!("move {cur} -> {dest_s}: {e}"),
            "from": cur,
        }),
    }
}

async fn enqueue_rescan(state: &AppState, path: &str) {
    let task = sensei_engine::tasks::Task::for_folder(
        sensei_engine::tasks::TaskKind::ProcessGitFolder,
        path,
    );
    state.task_queue.enqueue(task).await;
}

/// `GET /api/workspace-proposals?status=open|accepted|dismissed` — the
/// dōjō-suggested workspace groups held locally (#19 phase 2.3),
/// newest first. Default status is `open`.
#[derive(Deserialize)]
pub(crate) struct ListProposalsQuery {
    status: Option<String>,
}

fn proposal_json(row: &sensei_store::pg_store::sync::WorkspaceProposalRow) -> serde_json::Value {
    serde_json::json!({
        "id": row.id,
        "owner": row.owner,
        "provider": row.provider,
        "repo_keys": row.repo_keys,
        "active_repos": row.active_repos,
        "last_activity_at": row.last_activity_at.map(|t| t.to_rfc3339()),
        "status": row.status,
        "workspace_id": row.workspace_id,
        "created_at": row.created_at.to_rfc3339(),
    })
}

async fn proposal_by_id(
    pg: &sensei_store::pg_store::PgStore,
    proposal_id: uuid::Uuid,
) -> Result<Option<sensei_store::pg_store::sync::WorkspaceProposalRow>, String> {
    for status in ["open", "accepted", "dismissed"] {
        for row in pg.list_workspace_proposals(status).await? {
            if row.id == proposal_id {
                return Ok(Some(row));
            }
        }
    }
    Ok(None)
}

pub(crate) async fn list_workspace_proposals(
    State(state): State<AppState>,
    Query(q): Query<ListProposalsQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let err = |st: StatusCode, msg: String| (st, Json(serde_json::json!({ "error": msg })));
    let status = q.status.as_deref().unwrap_or("open");
    if !matches!(status, "open" | "accepted" | "dismissed") {
        return Err(err(
            StatusCode::BAD_REQUEST,
            format!("unknown proposal status {status:?} — expected open, accepted, or dismissed"),
        ));
    }
    let rows = state
        .pg
        .list_workspace_proposals(status)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let proposals: Vec<serde_json::Value> = rows.iter().map(proposal_json).collect();
    Ok(Json(serde_json::json!({
        "ok": true,
        "status": status,
        "proposals": proposals,
    })))
}

#[derive(Deserialize)]
pub(crate) struct AcceptProposalBody {
    #[serde(default)]
    name: Option<String>,
}

/// `POST /api/workspace-proposals/{id}/accept` — create (or reuse) the
/// workspace named by the body or the proposal's owner, link every
/// proposed repository that exists locally (`manual` source), and mark
/// the proposal accepted. Repositories the dojo knows but this machine
/// has not cloned are reported in `not_local`, never fabricated. The
/// response carries a GitHub team suggestion (deep link only — nothing
/// is created on the forge) when the group is a GitHub one.
pub(crate) async fn accept_workspace_proposal(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<AcceptProposalBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let err = |st: StatusCode, msg: String| (st, Json(serde_json::json!({ "error": msg })));
    let proposal_id = uuid::Uuid::parse_str(&id)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "proposal id is not a valid uuid".into()))?;
    let proposal = proposal_by_id(&state.pg, proposal_id)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "workspace proposal not found".into()))?;
    if proposal.status != "open" {
        return Err(err(
            StatusCode::CONFLICT,
            format!("proposal already decided: {}", proposal.status),
        ));
    }
    let name = match body.name.as_deref().map(str::trim) {
        Some(n) if !n.is_empty() => n.to_string(),
        _ => proposal.owner.clone(),
    };
    let (workspace_id, workspace_created) =
        state
            .pg
            .get_or_create_workspace_by_name(&name)
            .await
            .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let decided = state
        .pg
        .decide_workspace_proposal(&proposal_id, "accepted", Some(&workspace_id))
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    if !decided {
        return Err(err(StatusCode::CONFLICT, "proposal was already decided".into()));
    }
    let mut linked: Vec<String> = Vec::new();
    let mut not_local: Vec<String> = Vec::new();
    let mut link_errors: Vec<serde_json::Value> = Vec::new();
    for key in &proposal.repo_keys {
        match state.pg.repository_id_for_key(key).await {
            Ok(Some(repository_id)) => {
                match state
                    .pg
                    .link_repository_to_workspace(&workspace_id, &repository_id, "manual")
                    .await
                {
                    Ok(_) => linked.push(key.clone()),
                    Err(e) => link_errors.push(serde_json::json!({ "repo_key": key, "error": e })),
                }
            }
            Ok(None) => not_local.push(key.clone()),
            Err(e) => link_errors.push(serde_json::json!({ "repo_key": key, "error": e })),
        }
    }
    let team_suggestion = if proposal.provider == "github" {
        let slug = workspace_slug(&name);
        if slug.is_empty() {
            None
        } else {
            Some(serde_json::json!({
                "org": proposal.owner,
                "suggested_slug": slug,
                "url": format!("https://github.com/orgs/{}/teams/new", proposal.owner),
            }))
        }
    } else {
        None
    };
    Ok(Json(serde_json::json!({
        "ok": true,
        "proposal_id": proposal_id,
        "workspace_id": workspace_id,
        "workspace_created": workspace_created,
        "workspace_name": name,
        "linked": linked,
        "not_local": not_local,
        "link_errors": link_errors,
        "team_suggestion": team_suggestion,
    })))
}

/// `POST /api/workspace-proposals/{id}/dismiss` — terminally dismiss an
/// open proposal. It will not be offered again by a later sync fetch.
pub(crate) async fn dismiss_workspace_proposal(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let err = |st: StatusCode, msg: String| (st, Json(serde_json::json!({ "error": msg })));
    let proposal_id = uuid::Uuid::parse_str(&id)
        .map_err(|_| err(StatusCode::BAD_REQUEST, "proposal id is not a valid uuid".into()))?;
    let decided = state
        .pg
        .decide_workspace_proposal(&proposal_id, "dismissed", None)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    if decided {
        return Ok(Json(serde_json::json!({
            "ok": true,
            "proposal_id": proposal_id,
            "status": "dismissed",
        })));
    }
    match proposal_by_id(&state.pg, proposal_id).await {
        Ok(Some(row)) => {
            Err(err(StatusCode::CONFLICT, format!("proposal already decided: {}", row.status)))
        }
        Ok(None) => Err(err(StatusCode::NOT_FOUND, "workspace proposal not found".into())),
        Err(e) => Err(err(StatusCode::INTERNAL_SERVER_ERROR, e)),
    }
}

pub(crate) async fn add_solution_repo(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<CreateWorkspaceRepo>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace_id = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;

    // Look up the folder by name (old string repo_id)
    let folder = state
        .pg
        .get_repo_by_name(&body.repo_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let folder_id =
        sensei_model::util::json_uuid(&folder["id"]).ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;

    state
        .pg
        .set_folder_workspace(&folder_id, &workspace_id, &body.role, body.label.as_deref())
        .await
        .map(|_| Json(serde_json::json!({"ok": true})))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

pub(crate) async fn remove_solution_repo(
    State(state): State<AppState>,
    Path((id, repo_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // Membership lives in `sensei.repositories_in_workspaces` since #211 —
    // `folders.workspace_id` no longer exists, so the props write this
    // handler used to make (`{"workspace_id": null}`) removed nothing while
    // returning ok (#36). Resolve the PATH workspace (never "the repo's
    // workspace, whichever it is"), then unlink exactly that pair.
    let workspace_id = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;

    let folder = state
        .pg
        .get_repo_by_name(&repo_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let folder_id =
        sensei_model::util::json_uuid(&folder["id"]).ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;

    let removed = state
        .pg
        .unlink_workspace_repository_for_folder(&folder_id, &workspace_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !removed {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(Json(serde_json::json!({"ok": true})))
}

pub(crate) async fn add_solution_tag(
    State(state): State<AppState>,
    Path(_id): Path<String>,
    Json(body): Json<TagBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // PgStore tags are a controlled vocabulary. Register in vocabulary.
    state
        .pg
        .add_tag(&body.tag, Some("solution"))
        .await
        .map(|_| Json(serde_json::json!({"ok": true})))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

pub(crate) async fn remove_solution_tag(
    State(state): State<AppState>,
    Path((_id, tag)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // PgStore tags are a controlled vocabulary. Remove from vocabulary.
    state
        .pg
        .remove_tag(&tag)
        .await
        .map(|_| Json(serde_json::json!({"ok": true})))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

// ── Solution Analysis ───────────────────────────────────────────────────────

pub(crate) async fn analyze_solution(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace_id = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;
    let workspace = state
        .pg
        .get_workspace(&workspace_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;

    // On-demand analyzer trigger (#67): enqueue session enrichment / analysis
    // for this workspace (the scheduler does this periodically). Task::new(kind,
    // folder_path, path) — the handler reads the workspace id from `path`.
    state
        .task_queue
        .enqueue(sensei_engine::tasks::Task::new(
            sensei_engine::tasks::TaskKind::AnalyzeWorkspace,
            "",
            &id,
        ))
        .await;

    // TODO: implement full cross-repo analysis
    Ok(Json(serde_json::json!({
        "workspace": workspace,
        "links": [],
        "shared_libs": [],
    })))
}

/// `POST /api/workspaces/{id}/process/analyze` — on-demand LLM process-quality pass
/// (spec 2026-08-20): enqueue `AnalyzeSessionProcess` for this workspace so its
/// un-scored sessions get spec-depth/deviation + refuted-findings +
/// incomplete-analysis judgments (the scheduler also runs this daily). The task is
/// watermark-gated + batch-capped, so repeated calls drain the backlog
/// incrementally. Fail-closed: 404 for an unknown workspace. Returns `{ queued }`.
pub(crate) async fn analyze_process(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace_id = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;
    state
        .task_queue
        .enqueue(sensei_engine::tasks::Task::new(
            sensei_engine::tasks::TaskKind::AnalyzeSessionProcess,
            "",
            &workspace_id.to_string(),
        ))
        .await;
    Ok(Json(serde_json::json!({ "ok": true, "queued": true })))
}

/// `POST /api/workspaces/{id}/backfill` — RE-DERIVE this workspace's session signals
/// from scratch: clear `analyzed_at` (so every captured session re-enriches with
/// the CURRENT transcript-ground-truth logic) and enqueue `AnalyzeWorkspace` (which
/// re-enriches them and chains a metrics recompute). Distinct from
/// [`backfill_metrics`] (day-history recovery) — this refreshes the SESSION
/// derivations, so it is the button to press after a metric-definition change.
/// Returns `{ reset, queued }`. Fail-closed: 404 for an unknown workspace, 500 on a
/// read/write error.
pub(crate) async fn backfill_workspace_sessions(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;
    state
        .pg
        .get_workspace(&uuid)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let reset = state
        .pg
        .reset_workspace_sessions_for_reenrichment(&uuid)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    state
        .task_queue
        .enqueue(sensei_engine::tasks::Task::for_workspace(
            sensei_engine::tasks::TaskKind::AnalyzeWorkspace,
            &uuid,
        ))
        .await;
    Ok(Json(serde_json::json!({ "reset": reset, "queued": true })))
}

/// Optional lower bound for a capture ingest.
#[derive(Deserialize)]
pub(crate) struct CaptureIngestQuery {
    /// Only ingest units changed on or after this day. Omitted = everything.
    from: Option<chrono::NaiveDate>,
}

/// Enqueue a transcript backfill (#73) — ingest assistant/user prose from the
/// agent transcript caches into activity.transcript_turns. Resumable, so this
/// is safe to call repeatedly; only changed transcripts do work.
///
/// ENQUEUES rather than running the backfill inline. The dispatcher walks every
/// transcript the adapters can see — ~2,700 files on this machine — and running
/// that on the request thread meant the caller held a connection open across a
/// filesystem sweep it could not observe, and any client timeout abandoned a
/// sweep that kept running. Follow the work on `GET /api/tasks/progress` (SSE)
/// or `GET /api/tasks/status`.
///
/// Deduped: a second request while one is in flight reports the in-flight run.
pub(crate) async fn ingest_captures(
    State(state): State<AppState>,
    Query(q): Query<CaptureIngestQuery>,
) -> Json<serde_json::Value> {
    let kind = sensei_engine::tasks::TaskKind::IngestCaptures;
    if state.task_queue.has_pending_kind(kind.clone()).await {
        return Json(serde_json::json!({ "ok": true, "queued": false, "running": true }));
    }
    // `?from=YYYY-MM-DD` bounds the walk; omitted ingests everything. Same kind,
    // same handler — the range is a parameter, which is why there is no separate
    // "backfill" task to keep in sync with the normal one.
    let mut task = sensei_engine::tasks::Task::new(kind, "", "");
    task.as_of = q.from;
    let task_id = state.task_queue.enqueue(task).await;
    Json(serde_json::json!({ "ok": true, "queued": true, "taskId": task_id, "from": q.from }))
}

/// GET /api/transcripts/consent — every source sensei can read history from,
/// what a person calls it, and whether they said yes (#218).
///
/// An unreadable consent is a 500. Reporting "off" for every source on a read
/// error would look like a choice the user made.
pub(crate) async fn transcript_consent(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    use sensei_engine::transcript::consent;
    let yes = consent::consented(&state.pg).await.map_err(|e| {
        tracing::error!(error = %e, "transcript_consent: read failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(serde_json::json!(
        consent::SOURCES
            .iter()
            .map(|(source, label)| serde_json::json!({
                "source": source,
                "label": label,
                "consented": yes.contains(*source),
            }))
            .collect::<Vec<_>>()
    )))
}

#[derive(Deserialize)]
pub(crate) struct ConsentBody {
    consented: bool,
}

/// PUT /api/transcripts/consent/{source} `{ consented }` — a yes or a no for one
/// source. An unknown source is a 404.
pub(crate) async fn set_transcript_consent(
    State(state): State<AppState>,
    Path(source): Path<String>,
    Json(body): Json<ConsentBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    use sensei_engine::transcript::consent;
    if !consent::is_known(&source) {
        return Err(StatusCode::NOT_FOUND);
    }
    consent::set(&state.pg, &source, body.consented).await.map_err(|e| {
        tracing::error!(error = %e, source, "set_transcript_consent: write failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    // Consent changed the watch set: re-register transcript watches now, so
    // granting starts ingesting on change and withdrawing stops watching.
    sensei_engine::tasks::handlers::transcript::sync_transcript_watches(
        &state.pg,
        &state.task_queue,
    )
    .await;
    Ok(Json(serde_json::json!({ "ok": true, "source": source, "consented": body.consented })))
}

/// GET /api/transcripts/export/{session} — the session's kept turns rebuilt as
/// lossy JSONL (`transcript::export`). 404 without kept turns, 422 for a source
/// the exporter doesn't know, 409 unless the file is proven gone: files that
/// exist are never touched, and no watermark means no export. Every line
/// carries the regeneration marker, so re-ingesting an export can never
/// overwrite rich rows with poor ones.
pub(crate) async fn transcript_export(
    State(state): State<AppState>,
    Path(session): Path<String>,
) -> Result<([(axum::http::header::HeaderName, &'static str); 1], String), StatusCode> {
    let bundle = state.pg.get_transcript_export(&session).await.map_err(|e| {
        tracing::error!(error = %e, session, "transcript_export: read failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let Some(b) = bundle else {
        return Err(StatusCode::NOT_FOUND);
    };
    let lines =
        sensei_transcript::export::export_turns(&b.source, &session, &b.turns, b.model.as_deref())
            .map_err(|e| {
                tracing::error!(error = %e, session, "transcript_export: unsupported source");
                StatusCode::UNPROCESSABLE_ENTITY
            })?;
    match state.pg.transcript_file_state(&session).await.map_err(|e| {
        tracing::error!(error = %e, session, "transcript_export: file check failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })? {
        sensei_store::pg_store::transcript::TranscriptFileState::Missing { .. } => Ok((
            [(axum::http::header::CONTENT_TYPE, "application/x-ndjson")],
            lines.join("\n") + "\n",
        )),
        sensei_store::pg_store::transcript::TranscriptFileState::Present { file_path } => {
            tracing::error!(session, file_path, "transcript_export: file exists, refusing");
            Err(StatusCode::CONFLICT)
        }
        sensei_store::pg_store::transcript::TranscriptFileState::Unknown => {
            tracing::error!(session, "transcript_export: no watermark, refusing");
            Err(StatusCode::CONFLICT)
        }
    }
}

/// GET /api/transcripts/missing — watermarked transcript files gone from disk
/// that still have kept turns: the sessions a lossy export can rebuild.
pub(crate) async fn transcripts_missing(
    State(state): State<AppState>,
) -> Result<Json<Vec<sensei_store::pg_store::transcript::MissingTranscriptFile>>, StatusCode> {
    state.pg.missing_transcript_files().await.map(Json).map_err(|e| {
        tracing::error!(error = %e, "transcripts_missing: read failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })
}

/// Enqueue a metrics backfill (Phase 5 — history recovery): one `ComputeWorkspaceMetrics` per
/// workspace. The planner then backfills every data day its sources reach and recomputes
/// today, so the metric charts render months of history. Overlap-guarded
/// (`has_pending_kind`), so this is safe to call repeatedly; a re-plan is idempotent
/// (per-day upserts). Mirrors [`ingest_captures`]. A workspace-list read failure is
/// a 500 — never masked into a fake `enqueued: 0` (which would read as "no workspaces").
pub(crate) async fn backfill_metrics(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let enqueued =
        sensei_engine::tasks::metrics_scheduler::enqueue_backfill_all(&state.task_queue, &state.pg)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "ok": true, "enqueued": enqueued })))
}

// ── Per-Repo Summary ────────────────────────────────────────────────────────

pub(crate) async fn workspace_summary(
    State(state): State<AppState>,
    Path(repo_id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // Resolve to workspace-scoped folder ids; fall back to NOT_FOUND only if
    // neither a workspace name/UUID nor a repo name matches.
    let ids =
        state.pg.scope_folder_ids(&repo_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if ids.is_empty() {
        return Err(StatusCode::NOT_FOUND);
    }

    // Derive counts across all folders in scope. A DB error is a 500 — never
    // masked as 0 counts (which would read as "this workspace has no code").
    let counts = state
        .pg
        .count_nodes_by_kind_scoped(&ids)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let fn_count =
        counts.get("function").copied().unwrap_or(0) + counts.get("method").copied().unwrap_or(0);
    let type_count = counts.get("class").copied().unwrap_or(0)
        + counts.get("struct").copied().unwrap_or(0)
        + counts.get("interface").copied().unwrap_or(0)
        + counts.get("enum").copied().unwrap_or(0)
        + counts.get("type").copied().unwrap_or(0);
    let edge_count =
        state.pg.count_edges_scoped(&ids).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let pkg_count = counts.get("package").copied().unwrap_or(0);
    let mod_count = counts.get("module").copied().unwrap_or(0);

    // Resolve name/path: prefer workspace row if repo_id is a workspace name/UUID,
    // else fall back to the first (root) folder row.
    // Resolve the REAL workspace/folder row. `repo_id` may be a workspace name, a
    // workspace UUID, or a repo name. When it's a UUID the two name lookups miss, so
    // look the workspace up by id. NEVER fabricate: no returning the UUID as the
    // name, no hardcoded status — if nothing resolves (the scope came from an
    // orphaned folder set), 404.
    let workspace = match state.pg.get_workspace_by_name(&repo_id).await {
        Ok(Some(p)) => Some(p),
        Ok(None) => match uuid::Uuid::parse_str(&repo_id) {
            Ok(uuid) => state
                .pg
                .get_workspace(&uuid)
                .await
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            Err(_) => None,
        },
        Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    };
    let (name, path, stack, libs, tags, status, indexed_at) = if let Some(proj) = workspace {
        (
            proj["name"].clone(),
            proj.get("path").cloned().unwrap_or(serde_json::Value::Null),
            proj.get("stack").cloned().unwrap_or(serde_json::json!([])),
            serde_json::json!([]),
            proj.get("tags").cloned().unwrap_or(serde_json::json!([])),
            // Real lifecycle (workspace_maturity), not a hardcoded "active".
            proj.get("maturity").cloned().unwrap_or(serde_json::Value::Null),
            serde_json::Value::Null,
        )
    } else if let Ok(Some(folder)) = state.pg.get_repo_by_name(&repo_id).await {
        (
            folder["name"].clone(),
            folder["abs_path"].clone(),
            folder.get("stack").cloned().unwrap_or(serde_json::json!([])),
            folder.get("libs").cloned().unwrap_or(serde_json::json!([])),
            folder.get("tags").cloned().unwrap_or(serde_json::json!([])),
            // Real folder status, honest-null if unset — not a fabricated "active".
            folder.get("status").cloned().unwrap_or(serde_json::Value::Null),
            folder.get("indexed_at").cloned().unwrap_or(serde_json::Value::Null),
        )
    } else {
        return Err(StatusCode::NOT_FOUND);
    };

    Ok(Json(serde_json::json!({
        "repoId": name,
        "name": name,
        "path": path,
        "stack": stack,
        "libs": libs,
        "tags": tags,
        "status": status,
        "indexedAt": indexed_at,
        "functions": fn_count,
        "types": type_count,
        "packages": pkg_count,
        "modules": mod_count,
        "edges": edge_count,
        "solutions": [],
    })))
}

// ── Solution Graph & Roles ──────────────────────────────────────────────────

pub(crate) async fn solution_roles(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace_id = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;
    // Verify workspace exists
    state
        .pg
        .get_workspace(&workspace_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;

    // Get repos belonging to this workspace. Fail closed on a read error (500) —
    // an empty list would render as "this solution has no repos / roles".
    let all_repos =
        state.pg.list_repositories().await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let workspace_repos: Vec<serde_json::Value> =
        all_repos.into_iter().filter(|r| r["workspace_id"].as_str() == Some(&id)).collect();

    // Build simple role list from folder data
    let roles: Vec<serde_json::Value> = workspace_repos
        .iter()
        .map(|r| {
            serde_json::json!({
                "repoId": r["name"],
                "role": r.get("role").and_then(|v| v.as_str()).unwrap_or("unknown"),
                "label": r.get("label").and_then(|v| v.as_str()),
            })
        })
        .collect();

    Ok(Json(serde_json::json!(roles)))
}

// ── Metrics ─────────────────────────────────────────────────────────────────

pub(crate) async fn get_metrics(
    State(state): State<AppState>,
    Path(workspace): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // Metrics are computed from session data in PgStore. Look up the folder to
    // get its UUID, then query sessions. Fail closed: a lookup error is a 500
    // (never masked as a miss); a genuine miss is a 404 — NOT a 200 carrying a
    // fabricated {"error":"workspace not found"} body a caller can't distinguish
    // from real metrics.
    let folder = state
        .pg
        .get_repo_by_name(&workspace)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let folder_id =
        sensei_model::util::json_uuid(&folder["id"]).ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    let sessions = state.pg.list_sessions_by_folder(&folder_id, 100).await
        .map_err(|e| { tracing::warn!(error = %e, workspace = %workspace, "get_metrics: list_sessions_by_folder failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
    let session_count = sessions.len();
    let completed = sessions.iter().filter(|s| s["outcome"].as_str() == Some("completed")).count();
    // FTR is store-backed (workspace_metrics, metric='ftr') — the SAME number the
    // Phase-7 endpoints serve. Honest-absent (null) when the folder isn't
    // attached to a workspace or the workspace has no ftr rows in the window; NEVER a
    // fabricated 0. A read error is a 500, never masked.
    let ftr: Option<f64> = match sensei_model::util::json_uuid(&folder["workspace_id"]) {
        Some(pid) => state.pg.get_workspace_ftr_rate(&pid).await
            .map_err(|e| { tracing::warn!(error = %e, workspace = %workspace, "get_metrics: get_workspace_ftr_rate failed"); StatusCode::INTERNAL_SERVER_ERROR })?,
        None => None,
    };
    Ok(Json(serde_json::json!({
        "workspace": workspace,
        "sessions": session_count,
        "completed": completed,
        "ftr": ftr,
    })))
}

// ── Observatory Chart Data ─────────────────────────────────────────────────

#[derive(Deserialize)]
pub(crate) struct DaysQuery {
    #[serde(default = "default_days")]
    days: i32,
}
fn default_days() -> i32 {
    14
}

#[derive(Deserialize)]
pub(crate) struct LimitQuery {
    #[serde(default = "default_limit")]
    limit: i64,
}
fn default_limit() -> i64 {
    10
}

/// GET /api/observatory/ftr-daily?days=14 — holistic FTR sparkline (all workspaces)
pub(crate) async fn holistic_ftr_daily(
    State(state): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<DaysQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let data = state.pg.get_ftr_daily(None, q.days).await.map_err(|e| {
        tracing::error!("ftr_daily error: {}", e);
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(serde_json::json!({ "ftr_daily": data })))
}

/// GET /api/workspaces/{id}/ftr-daily?days=14 — per-workspace FTR sparkline
pub(crate) async fn workspace_ftr_daily(
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<DaysQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace_id = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;
    let data = state
        .pg
        .get_ftr_daily(Some(&workspace_id), q.days)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "ftr_daily": data })))
}

/// GET /api/workspaces/{id}/hotspots?days=7 — files with highest rework
pub(crate) async fn workspace_hotspots(
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<DaysQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace_id = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;
    let data = state
        .pg
        .get_hotspots(&workspace_id, q.days)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "hotspots": data })))
}

/// GET /api/workspaces/{id}/quality-signals — 4 quality indicators
pub(crate) async fn workspace_quality_signals(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace_id = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;
    let data = state
        .pg
        .get_quality_signals(&workspace_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(data))
}

/// GET /api/workspaces/{id}/maturity — the derived early/mature signal (#71)
/// plus watched/target progress. Not the stored `workspaces.maturity` lifecycle
/// enum; computed on read from enriched-session count + insight presence.
pub(crate) async fn workspace_maturity(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace_id = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;
    let (watched, has_insights) = state
        .pg
        .get_workspace_maturity_inputs(&workspace_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let sig = sensei_engine::maturity::maturity_signal(
        watched,
        has_insights,
        sensei_engine::maturity::MATURITY_TARGET,
    );
    Ok(Json(serde_json::json!({
        "stage": sig.stage,
        "watched": sig.watched,
        "target": sig.target,
        "hasInsights": sig.has_insights,
    })))
}

/// GET /api/observatory/tool-usage — tool usage across all sessions
pub(crate) async fn tool_usage(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let data = state.pg.get_tool_usage_stats().await.map_err(|e| {
        tracing::error!("tool_usage error: {}", e);
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(serde_json::json!({ "tools": data })))
}

/// GET /api/observatory/tool-signals — curated insight cards for the
/// Health tab's Insights strip.
///
/// Derives on the fly from `sensei.tool_usage_stats` (small dataset —
/// no cache round-trip needed) and applies [`ts::curate_insights`] so a
/// registry with dozens of dormant tools collapses to a single summary
/// card rather than one per tool. Per-tool detail rows still come from
/// `/api/observatory/tool-insights`, which reads the cached snapshot.
pub(crate) async fn tool_signals(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    use sensei_engine::analysis::narration_cache::{CopyLimits, copy_or_warm};
    use sensei_model::model::tool_signals as ts;

    let rows = state.pg.get_tool_usage_stats().await.map_err(|e| {
        tracing::error!(error = %e, "tool_signals: get_tool_usage_stats failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let stats: Vec<ts::ToolUsageRow> =
        rows.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect();
    let raw = ts::derive_signals(&stats, chrono::Utc::now(), &ts::SignalThresholds::default());
    let mut signals = ts::curate_insights(raw);

    // ── Mentor-voice copy (narration-cache) ─────────────────────────────────────
    // Route each curated card's title + detail through the narration-cache pipeline.
    // `copy_or_warm` is a wire-path cache read (+ a detached background warm on a
    // miss), never a blocking model call — variant / action / tool_name stay
    // code-owned; only the sentence changes. The eager warm in
    // `tasks::tool_insights::aggregate_tool_insights` primes the per-tool cards so
    // this read is a pure cache hit in steady state; summary cards warm on first
    // miss. Cap at COPY_CAP as a belt-and-braces guard against a warm storm —
    // curation already collapses the list, so this rarely bites (same idiom as
    // `get_insights`).
    const COPY_CAP: usize = 8;
    for s in signals.iter_mut().take(COPY_CAP) {
        let (kind, facts, fb) = ts::signal_copy_inputs(s);
        let c =
            copy_or_warm(&state.pg, &state.gateway, kind, &facts, CopyLimits::default(), fb).await;
        s.title = c.title;
        s.detail = c.detail;
    }

    Ok(Json(serde_json::json!({ "signals": signals, "source": "derived" })))
}

/// GET /api/observatory/tool-insights — full cached snapshot per tool,
/// including metrics + signal (if any) + computed_at. Powers the Health
/// tab's per-tool detail pane and future trend charts.
pub(crate) async fn tool_insights(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let rows = state.pg.get_latest_tool_insights().await.map_err(|e| {
        tracing::error!(error = %e, "tool_insights: get_latest_tool_insights failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(serde_json::json!({ "insights": rows })))
}

/// GET /api/observatory/model-effectiveness — FTR / corrections / volume per
/// (provider, model) across the multi-model corpus (Zed + Claude). Powers the
/// "which models work best here" view.
pub(crate) async fn model_effectiveness(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let data = state.pg.get_model_effectiveness().await.map_err(|e| {
        tracing::error!("model_effectiveness error: {}", e);
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(serde_json::json!({ "models": data })))
}

/// GET /api/libraries/{id}/usage — per-library usage across folders
pub(crate) async fn library_usage(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let library_id = uuid::Uuid::parse_str(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let data = state
        .pg
        .get_library_usage(&library_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "usage": data })))
}

/// GET /api/workspaces/{id}/teachings?limit=10 — adopted rules
pub(crate) async fn workspace_teachings(
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<LimitQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace_id = resolve_workspace_uuid(&state, &id).await?.ok_or(StatusCode::NOT_FOUND)?;
    let data = state
        .pg
        .get_adopted_teachings(&workspace_id, q.limit)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "teachings": data })))
}

// ── Observatory · Today (Slot 1) ────────────────────────────────────────────

/// Compact relative-time label ("2d ago", "3h ago", "just now").
fn relative_when(
    then: chrono::DateTime<chrono::Utc>,
    now: chrono::DateTime<chrono::Utc>,
) -> String {
    let secs = (now - then).num_seconds().max(0);
    match secs {
        0..=59 => "just now".to_string(),
        60..=3_599 => format!("{}m ago", secs / 60),
        3_600..=86_399 => format!("{}h ago", secs / 3_600),
        86_400..=604_799 => format!("{}d ago", secs / 86_400),
        _ => format!("{}w ago", secs / 604_800),
    }
}

/// GET /api/observatory/today — the assembled Today payload. The daemon owns
/// every decision this screen renders (maturity, hero koan, insights, adopted
/// lane); the pure assembly lives in [`sensei_engine::observatory_home`]. The UI is a
/// dumb renderer of this payload plus `/api/observatory/ftr`.
pub(crate) async fn observatory_today(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    use sensei_engine::analysis::narration_cache::{CopyLimits, copy_or_warm};
    use sensei_engine::observatory_home as home;
    use sensei_model::model::analysis::narration::{FallbackCopy, InsightKind};

    let now_local = chrono::Local::now();
    let greeting = home::greeting(now_local.hour());
    let today = now_local.format("%a · %-d %b").to_string();

    // Maturity is a daemon decision (aggregate across active workspaces), reusing
    // the shared, already-tested maturity gate.
    let (watched, has_insights) = state.pg.get_global_maturity_inputs().await.map_err(|e| {
        tracing::error!(error = %e, "observatory_today: maturity inputs failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let sig = sensei_engine::maturity::maturity_signal(
        watched,
        has_insights,
        sensei_engine::maturity::MATURITY_TARGET,
    );

    // Recent sessions — reuse the raw shape `/api/sessions` returns so the app's
    // existing RecentSessions component + toRecentSessions() render them without
    // a second shaping path. Drop content-less ghost rows (#61), cap at 5.
    let all = state.pg.list_all_sessions(20, None, None).await.map_err(|e| {
        tracing::error!(error = %e, "observatory_today: sessions failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let recent: Vec<serde_json::Value> = all
        .into_iter()
        .filter(|s| {
            let has = |k: &str| s[k].as_str().map(|v| !v.trim().is_empty()).unwrap_or(false);
            has("workspace") || has("task") || has("summary")
        })
        .take(5)
        .collect();
    let recent_ids: Vec<String> =
        recent.iter().filter_map(|s| s["id"].as_str().map(str::to_string)).take(4).collect();

    let now = chrono::Utc::now();
    let (hero, insights, adopted) = if sig.stage == "mature" {
        let recs = state.pg.get_pending_recommendations_global(4).await
            .map_err(|e| { tracing::warn!(error = %e, "observatory_today: get_pending_recommendations_global failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
        let rec_lite: Vec<home::RecLite> = recs
            .iter()
            .map(|r| home::RecLite {
                urgency: r["urgency"].as_str().unwrap_or("low").to_string(),
                title: r["title"].as_str().unwrap_or("").to_string(),
                why: r["why"].as_str().unwrap_or("").to_string(),
                impact: r["impact"].as_str().map(str::to_string),
            })
            .collect();

        if let Some((top, rest)) = rec_lite.split_first() {
            // Honest provenance: session ids drawn from the top rec's own
            // evidence, not arbitrary recent sessions. Empty when it has none.
            let sources = recs
                .first()
                .map(|r| home::session_ids_from_evidence(&r["evidence"], 3))
                .unwrap_or_default();
            // Mature hero — route the koan title + body through narration-cache
            // (mature-only by design; see the early-branch note below). The
            // model owns the sentence; the code owns the action/impact/source/
            // noticed fields, which stay exactly as mature_hero set them.
            // `copy_or_warm` reads the persisted row on the wire and warms in
            // the background on a miss — this await never blocks on inference.
            let mut hero = home::mature_hero(top, &sources, "");
            let hero_facts = serde_json::json!({
                "title": top.title,
                "why": top.why,
                "impact": top.impact,
                "urgency": top.urgency,
                "sources": sources,
            });
            let hero_fallback = FallbackCopy {
                title: hero["koan"].as_str().unwrap_or_default().to_string(),
                detail: hero["body"].as_str().unwrap_or_default().to_string(),
            };
            let hero_copy = copy_or_warm(
                &state.pg,
                &state.gateway,
                InsightKind::HeroKoanMature,
                &hero_facts,
                CopyLimits::default(),
                hero_fallback,
            )
            .await;
            hero["koan"] = hero_copy.title.into();
            hero["body"] = hero_copy.detail.into();

            // Supporting insight cards — route each card's one-liner through
            // narration-cache. Each await is a cache read (+ a background warm on a
            // miss), not a model call, so the ≤4 per-screen loop stays cheap.
            let mut insights: Vec<serde_json::Value> = Vec::new();
            for rec in rest.iter().take(3) {
                let mut card = home::insight_card(rec);
                let card_facts = serde_json::json!({
                    "title": rec.title,
                    "why": rec.why,
                    "impact": rec.impact,
                });
                let card_fallback = FallbackCopy {
                    title: card["label"].as_str().unwrap_or_default().to_string(),
                    detail: card["text"].as_str().unwrap_or_default().to_string(),
                };
                let card_copy = copy_or_warm(
                    &state.pg,
                    &state.gateway,
                    InsightKind::InsightRecurringPattern,
                    &card_facts,
                    CopyLimits::default(),
                    card_fallback,
                )
                .await;
                card["text"] = card_copy.detail.into();
                insights.push(card);
            }

            let mems = state.pg.list_active_memories_global(5).await.map_err(|e| {
                tracing::warn!(error = %e, "observatory_today: list_active_memories_global failed");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
            let adopted: Vec<serde_json::Value> = mems
                .iter()
                .map(|m| {
                    let when = m["modified_at"]
                        .as_str()
                        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                        .map(|t| relative_when(t.with_timezone(&chrono::Utc), now))
                        .unwrap_or_default();
                    let scope = m["scope"].as_str().unwrap_or("workspace");
                    let source = m["impact"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or("adopted by sensei");
                    home::adopted_row(&when, m["title"].as_str().unwrap_or(""), scope, source)
                })
                .collect();
            (hero, insights, adopted)
        } else {
            (home::steady_hero(recent.len()), Vec::new(), Vec::new())
        }
    } else {
        // Early (and the steady-hero branch above) stay static by design:
        // narration-cache is mature-only. Early copy is purpose-built calibration
        // text; routing it through the model risks inventing a teaching where
        // there is no signal (spec wrong-gate: "Koan is generic → early state").
        (
            home::early_hero(watched, sensei_engine::maturity::MATURITY_TARGET, &recent_ids),
            home::early_insights(),
            Vec::new(),
        )
    };

    Ok(Json(serde_json::json!({
        "greeting": greeting,
        "today": today,
        "dataMaturity": sig.stage,
        "hero": hero,
        "insights": insights,
        "adopted": adopted,
        "recentSessions": recent,
    })))
}

/// GET /api/observatory/ftr — holistic First-Try-Right rollup for the Today
/// header: `{ ftr14d, ftr14dPrev, ftrTrend[14], sessions7d }`.
pub(crate) async fn observatory_ftr(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let data = state.pg.get_holistic_ftr().await.map_err(|e| {
        tracing::error!(error = %e, "observatory_ftr failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(data))
}

#[derive(Deserialize)]
pub(crate) struct InsightsQuery {
    #[serde(default)]
    workspace: Option<String>,
}

/// GET /api/insights?workspace=<name|uuid>? — the Learnings Triage aggregator.
/// Bundles pending recommendations, in-force/violated memories, suggested/rule
/// patterns, and top recurring corrections into Now / Soon / Settled columns
/// (each item carries a `column` label the UI trusts). Cross-workspace by default;
/// `?workspace=` scopes every column to one workspace. Read-only — the Apply/Dismiss
/// actions reuse the per-workspace accept/reject endpoints.
pub(crate) async fn get_insights(
    State(state): State<AppState>,
    axum::extract::Query(q): axum::extract::Query<InsightsQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    use sensei_engine::analysis::narration_cache::{CopyLimits, copy_or_warm};
    use sensei_engine::insights as ins;
    use sensei_model::model::analysis::narration::{FallbackCopy, InsightKind};

    let workspace: Option<uuid::Uuid> = match q.workspace.as_deref() {
        Some(p) if !p.trim().is_empty() => {
            Some(resolve_workspace_uuid(&state, p).await?.ok_or(StatusCode::NOT_FOUND)?)
        }
        _ => None,
    };
    let pref = workspace.as_ref();

    let err = |label: &'static str| {
        move |e: String| {
            tracing::error!(error = %e, "get_insights: {label} failed");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    };

    // Recommendations — always shown (bucketed by urgency), tagged with a column.
    let mut recs =
        state.pg.get_insights_recommendations(pref).await.map_err(err("recommendations"))?;
    for r in recs.iter_mut() {
        let col = ins::rec_column(r["urgency"].as_str().unwrap_or("low"));
        r["column"] = serde_json::json!(col);
    }

    // Memories — filtered + tagged; excluded when the bucket rule returns None.
    let mut memories: Vec<serde_json::Value> = state
        .pg
        .get_insights_memories(pref)
        .await
        .map_err(err("memories"))?
        .into_iter()
        .filter_map(|mut m| {
            let vc = m["violated_count"].as_i64().unwrap_or(0);
            ins::memory_column(m["status"].as_str().unwrap_or(""), vc).map(|col| {
                m["column"] = serde_json::json!(col);
                m
            })
        })
        .collect();

    // Patterns — suggested/rule only; tagged.
    let patterns: Vec<serde_json::Value> = state
        .pg
        .get_insights_patterns(pref)
        .await
        .map_err(err("patterns"))?
        .into_iter()
        .filter_map(|mut p| {
            ins::pattern_column(p["lifecycle"].as_str().unwrap_or("")).map(|col| {
                p["column"] = serde_json::json!(col);
                p
            })
        })
        .collect();

    // Corrections — top 3, always Now.
    let mut corrections =
        state.pg.get_insights_corrections(pref, 3).await.map_err(err("corrections"))?;
    for c in corrections.iter_mut() {
        c["column"] = serde_json::json!(ins::CORRECTION_COLUMN);
    }

    // ── Mentor-voice copy (narration-cache) ─────────────────────────────────────
    // Route each card's user-facing sentence through the narration-cache pipeline
    // in triage order (Now → Soon → Settled). `copy_or_warm` is a wire-path
    // cache read (+ a detached background warm on a miss), never a blocking model
    // call — column / tone / action stay code-owned; only the sentence changes.
    // Cap the model-routed items to the top 8 across the whole screen to avoid a
    // warm storm on first load: the spec ([[pipeline/narration-cache]]) budgets
    // "5 calls max per screen"; 8 is a safe ceiling here because warms are
    // backgrounded and deduped by facts_hash. Cards beyond the cap render their
    // static text (which is what they are until a warm caches them anyway).
    // Corrections stay static — short, count-driven labels, not a mentor sentence.
    // Corrections and patterns stay static: corrections are short, count-driven
    // labels; a pattern card's only free-text field (`name`) renders as a mono,
    // truncated identifier — a mentor sentence does not belong there (route
    // patterns only once the card grows a prose body — a frontend change).
    const COPY_CAP: usize = 8;
    let routable = recs.len() + memories.len();
    let mut budget = COPY_CAP;
    'cap: for col in [ins::NOW, ins::SOON, ins::SETTLED] {
        // Recommendations — title (headline) + why (impact sentence). Facts +
        // fallback come from the shared `ins::rec_copy_inputs` so this board and
        // the per-workspace recommendations endpoint hash to the SAME cache key
        // (one warm serves both screens).
        for r in recs.iter_mut().filter(|r| r["column"].as_str() == Some(col)) {
            if budget == 0 {
                break 'cap;
            }
            let (kind, facts, fallback) = ins::rec_copy_inputs(r);
            let copy = copy_or_warm(
                &state.pg,
                &state.gateway,
                kind,
                &facts,
                CopyLimits::default(),
                fallback,
            )
            .await;
            ins::apply_rec_copy(r, copy);
            budget -= 1;
        }
        // Memories — title + content. Adopt-worthy when in-force and unviolated;
        // otherwise it needs a human look (proposed, or violated regardless of
        // status — a live violation is never "adopt as-is").
        for m in memories.iter_mut().filter(|m| m["column"].as_str() == Some(col)) {
            if budget == 0 {
                break 'cap;
            }
            let status = m["status"].as_str().unwrap_or("");
            let violated = m["violated_count"].as_i64().unwrap_or(0) > 0;
            let kind = if !violated && matches!(status, "active" | "reinforced" | "battle_tested") {
                InsightKind::MemoryProposedAdopt
            } else {
                InsightKind::MemoryProposedReview
            };
            let facts =
                serde_json::json!({ "title": m["title"], "status": status, "what": m["content"] });
            let fallback = FallbackCopy {
                title: m["title"].as_str().unwrap_or_default().to_string(),
                detail: m["content"].as_str().unwrap_or_default().to_string(),
            };
            let copy = copy_or_warm(
                &state.pg,
                &state.gateway,
                kind,
                &facts,
                CopyLimits::default(),
                fallback,
            )
            .await;
            m["title"] = copy.title.into();
            m["content"] = copy.detail.into();
            budget -= 1;
        }
        // Patterns intentionally NOT routed — see the note above (mono/truncated
        // `name` field). They render their static identifier until the card gains
        // a prose body.
    }
    if routable > COPY_CAP {
        tracing::debug!(
            routable,
            cap = COPY_CAP,
            "get_insights: capped narration-cache routing to the top cards; remainder render static text"
        );
    }

    // Per-column totals across every source type.
    let count_in = |col: &str| -> i64 {
        let f = |v: &&serde_json::Value| v["column"].as_str() == Some(col);
        (recs.iter().filter(f).count()
            + memories.iter().filter(f).count()
            + patterns.iter().filter(f).count()
            + corrections.iter().filter(f).count()) as i64
    };
    let counts = serde_json::json!({
        "now": count_in(ins::NOW), "soon": count_in(ins::SOON), "settled": count_in(ins::SETTLED),
    });

    // Workspace filter chips — the distinct workspaces that actually appear in the
    // results, with their kanji from the workspace icon.
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for v in recs.iter().chain(memories.iter()).chain(patterns.iter()) {
        if let Some(pid) = v["workspace_id"].as_str() {
            seen.insert(pid.to_string());
        }
    }
    let all_workspaces = state.pg.list_workspaces().await.map_err(err("workspaces"))?;
    let workspaces: Vec<serde_json::Value> = all_workspaces
        .iter()
        .filter_map(|p| {
            let pid = p["id"].as_str()?;
            if !seen.contains(pid) {
                return None;
            }
            let kanji = if p["icon"].get("kind").and_then(|k| k.as_str()) == Some("kanji") {
                p["icon"].get("value").and_then(|v| v.as_str()).unwrap_or("場")
            } else {
                "場"
            };
            // last_session_at lets the Insights workspace filter show the 3 MOST-RECENT
            // workspaces as chips (the rest reachable by search) instead of one chip per
            // workspace. Already computed by list_workspaces; pass it through.
            Some(serde_json::json!({
                "id": pid, "name": p["name"], "kanji": kanji,
                "last_session_at": p["last_session_at"],
            }))
        })
        .collect();

    Ok(Json(serde_json::json!({
        "counts": counts,
        "workspaces": workspaces,
        "memories": memories,
        "recommendations": recs,
        "patterns": patterns,
        "corrections": corrections,
    })))
}

// ── remove_solution_repo tests (#36) ────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::remove_solution_repo;
    use crate::api::state::SharedState;
    use axum::extract::{Path, State};
    use axum::http::StatusCode;
    use std::sync::Arc;

    /// Same construction as sessions.rs tests: the remove path touches only
    /// `state.pg`, so this transfers verbatim.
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

    type Pg = sensei_store::pg_store::PgStore;

    /// (W, folder, folder_name, repository) — W and the folder come from
    /// `create_test_workspace_and_folder` (which pre-links W↔repo as manual);
    /// the caller adds any further memberships it needs.
    async fn seed(pg: &Pg, suffix: &str) -> (uuid::Uuid, uuid::Uuid, String, uuid::Uuid) {
        let (ws, folder) =
            sensei_store::pg_store::test_support::create_test_workspace_and_folder(pg, suffix)
                .await;
        let (repo,): (uuid::Uuid,) =
            sqlx_core::query_as::query_as("SELECT repository_id FROM sensei.folders WHERE id = $1")
                .bind(folder)
                .fetch_one(pg.pool())
                .await
                .unwrap();
        (ws, folder, suffix.to_string(), repo)
    }

    async fn membership_count(pg: &Pg, ws: &uuid::Uuid, repo: &uuid::Uuid) -> i64 {
        let (n,): (i64,) = sqlx_core::query_as::query_as(
            "SELECT count(*) FROM sensei.repositories_in_workspaces \
             WHERE workspace_id = $1 AND repository_id = $2",
        )
        .bind(ws)
        .bind(repo)
        .fetch_one(pg.pool())
        .await
        .unwrap();
        n
    }

    async fn cleanup(pg: &Pg, folder: uuid::Uuid, repo: Option<uuid::Uuid>, wss: &[uuid::Uuid]) {
        for w in wss {
            pg.delete_workspace(w).await.ok();
        }
        sqlx_core::query::query("DELETE FROM sensei.folders WHERE id = $1")
            .bind(folder)
            .execute(pg.pool())
            .await
            .ok();
        if let Some(r) = repo {
            sqlx_core::query::query("DELETE FROM sensei.repositories WHERE id = $1")
                .bind(r)
                .execute(pg.pool())
                .await
                .ok();
        }
    }

    #[tokio::test]
    async fn remove_solution_repo_removes_membership() {
        let Some(state) = make_state().await else { return };
        let uniq = uuid::Uuid::new_v4().simple().to_string();
        let (w, folder, name, repo) = seed(&state.pg, &format!("unlink{uniq}")).await;
        let w2 = state.pg.create_workspace(&format!("unlink2-{uniq}"), None, None).await.unwrap();
        state.pg.link_workspace_repository(&w2, &repo).await.unwrap();

        let res = remove_solution_repo(State(state.clone()), Path((w.to_string(), name))).await;
        assert!(res.is_ok(), "removal succeeds: {res:?}");
        assert_eq!(membership_count(&state.pg, &w, &repo).await, 0, "(W, repo) row deleted");
        assert_eq!(
            membership_count(&state.pg, &w2, &repo).await,
            1,
            "the other workspace's membership is untouched"
        );

        cleanup(&state.pg, folder, Some(repo), &[w, w2]).await;
    }

    #[tokio::test]
    async fn remove_solution_repo_second_delete_404s() {
        let Some(state) = make_state().await else { return };
        let uniq = uuid::Uuid::new_v4().simple().to_string();
        let (w, folder, name, repo) = seed(&state.pg, &format!("unlink{uniq}")).await;

        let first =
            remove_solution_repo(State(state.clone()), Path((w.to_string(), name.clone()))).await;
        assert!(first.is_ok(), "first delete removes: {first:?}");
        let second = remove_solution_repo(State(state.clone()), Path((w.to_string(), name))).await;
        assert_eq!(
            second.err(),
            Some(StatusCode::NOT_FOUND),
            "a repeat delete is a 404, not a 200"
        );

        cleanup(&state.pg, folder, Some(repo), &[w]).await;
    }

    #[tokio::test]
    async fn remove_solution_repo_wrong_workspace_404s_and_preserves() {
        let Some(state) = make_state().await else { return };
        let uniq = uuid::Uuid::new_v4().simple().to_string();
        let (w, folder, name, repo) = seed(&state.pg, &format!("unlink{uniq}")).await;
        let w3 = state.pg.create_workspace(&format!("unlink3-{uniq}"), None, None).await.unwrap();

        let res = remove_solution_repo(State(state.clone()), Path((w3.to_string(), name))).await;
        assert_eq!(res.err(), Some(StatusCode::NOT_FOUND), "repo is not a member of W3");
        assert_eq!(
            membership_count(&state.pg, &w, &repo).await,
            1,
            "the W membership survives a delete addressed to W3"
        );

        cleanup(&state.pg, folder, Some(repo), &[w, w3]).await;
    }

    #[tokio::test]
    async fn remove_solution_repo_unknowns_404() {
        let Some(state) = make_state().await else { return };
        let uniq = uuid::Uuid::new_v4().simple().to_string();
        let (w, folder, name, repo) = seed(&state.pg, &format!("unlink{uniq}")).await;

        // Unknown workspace (UUID form) with the REAL folder name.
        let res = remove_solution_repo(
            State(state.clone()),
            Path((uuid::Uuid::new_v4().to_string(), name.clone())),
        )
        .await;
        assert_eq!(res.err(), Some(StatusCode::NOT_FOUND), "unknown UUID workspace");

        // Unknown workspace (name form) with the real folder name.
        let res = remove_solution_repo(
            State(state.clone()),
            Path((format!("no-such-ws-{uniq}"), name.clone())),
        )
        .await;
        assert_eq!(res.err(), Some(StatusCode::NOT_FOUND), "unknown named workspace");

        // Real workspace, unknown repo name.
        let res = remove_solution_repo(
            State(state.clone()),
            Path((w.to_string(), format!("no-such-repo-{uniq}"))),
        )
        .await;
        assert_eq!(res.err(), Some(StatusCode::NOT_FOUND), "unknown repo name");

        assert_eq!(membership_count(&state.pg, &w, &repo).await, 1, "nothing was removed");
        cleanup(&state.pg, folder, Some(repo), &[w]).await;
    }

    #[tokio::test]
    async fn remove_solution_repo_writes_no_props() {
        let Some(state) = make_state().await else { return };
        let uniq = uuid::Uuid::new_v4().simple().to_string();
        let (w, folder, name, repo) = seed(&state.pg, &format!("unlink{uniq}")).await;
        // Distinctive props to snapshot (seed already wrote role via
        // create_test_workspace_and_folder; add a label).
        state.pg.set_folder_workspace(&folder, &w, "root", Some("lbl")).await.unwrap();
        let (before,): (serde_json::Value,) =
            sqlx_core::query_as::query_as("SELECT props FROM sensei.folders WHERE id = $1")
                .bind(folder)
                .fetch_one(state.pg.pool())
                .await
                .unwrap();

        let res = remove_solution_repo(State(state.clone()), Path((w.to_string(), name))).await;
        assert!(res.is_ok(), "removal succeeds: {res:?}");

        let (after,): (serde_json::Value,) =
            sqlx_core::query_as::query_as("SELECT props FROM sensei.folders WHERE id = $1")
                .bind(folder)
                .fetch_one(state.pg.pool())
                .await
                .unwrap();
        assert_eq!(after, before, "removal must not write folders.props");
        assert!(after.get("workspace_id").is_none(), "no workspace_id key may appear");

        cleanup(&state.pg, folder, Some(repo), &[w]).await;
    }

    #[tokio::test]
    async fn remove_solution_repo_unattributed_folder_404s() {
        let Some(state) = make_state().await else { return };
        let uniq = uuid::Uuid::new_v4().simple().to_string();
        let (w, folder, _name, repo) = seed(&state.pg, &format!("unlink{uniq}")).await;
        let stray_name = format!("unattr-{uniq}");
        let stray = sensei_store::pg_store::test_support::create_test_folder_unattributed(
            &state.pg,
            &stray_name,
        )
        .await;

        let res =
            remove_solution_repo(State(state.clone()), Path((w.to_string(), stray_name))).await;
        assert_eq!(
            res.err(),
            Some(StatusCode::NOT_FOUND),
            "a folder with no repository has no membership to remove"
        );
        assert_eq!(
            membership_count(&state.pg, &w, &repo).await,
            1,
            "the real membership is intact"
        );

        cleanup(&state.pg, stray, None, &[]).await;
        cleanup(&state.pg, folder, Some(repo), &[w]).await;
    }
}
