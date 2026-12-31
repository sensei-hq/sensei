use crate::api::state::AppState;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{Json, Sse, sse::Event},
};
use sensei_model::model::events::{Action, StateEvent};
use serde::Deserialize;

// ── Repos CRUD ──────────────────────────────────────────────────────────────

pub(crate) async fn list_repos(
    State(state): State<AppState>,
) -> Result<Json<Vec<serde_json::Value>>, StatusCode> {
    state.pg.list_repositories().await.map(Json).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[derive(Deserialize)]
pub(crate) struct CreateRepoBody {
    #[serde(rename = "repoId")]
    #[allow(dead_code)]
    repo_id: String,
    name: Option<String>,
    path: String,
}

pub(crate) async fn create_repo(
    State(state): State<AppState>,
    Json(body): Json<CreateRepoBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let name = body
        .name
        .unwrap_or_else(|| body.path.split('/').next_back().unwrap_or("unknown").to_string());

    // Look up or create a watch root for the parent directory
    let parent_path = std::path::Path::new(&body.path)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| body.path.clone());
    let (root_id, absorbed) = state
        .pg
        .add_watch_root_consolidated(&parent_path, "auto", &serde_json::json!([]))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    for a in &absorbed {
        unwatch_root(&state, &a.path);
    }

    let folder_id = state
        .pg
        .upsert_repo(&root_id, &name, &body.path)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(serde_json::json!({"ok": true, "folderId": folder_id})))
}

pub(crate) async fn update_repo(
    State(state): State<AppState>,
    Path(repo_id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // Look up folder by name (old string repo_id)
    let folder = state
        .pg
        .get_repo_by_name(&repo_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let folder_id = folder["id"]
        .as_str()
        .and_then(|s| uuid::Uuid::parse_str(s).ok())
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;

    // Build props from the update body
    let mut props = serde_json::Map::new();
    if let Some(name) = body.get("name").and_then(|v| v.as_str()) {
        props.insert("name".into(), serde_json::json!(name));
    }
    if let Some(status) = body.get("status").and_then(|v| v.as_str()) {
        props.insert("status".into(), serde_json::json!(status));
    }

    state
        .pg
        .set_folder_props(&folder_id, &serde_json::Value::Object(props))
        .await
        .map(|_| Json(serde_json::json!({"ok": true})))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

pub(crate) async fn delete_repo(
    State(state): State<AppState>,
    Path(repo_id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    state
        .pg
        .delete_repo_by_name(&repo_id)
        .await
        .map(|_| Json(serde_json::json!({"ok": true})))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

// ── Folders ─────────────────────────────────────────────────────────────────

/// The role a `PUT /api/folders/{id}` body sets: `Some(role)`, or `None` to clear
/// it (`null` or `""`). `role` is the only editable field, so a body without it,
/// with another key, or with a non-string role is refused rather than answered
/// with a 200 that changed nothing.
fn parse_folder_patch(body: &serde_json::Value) -> Result<Option<String>, String> {
    let obj = body.as_object().ok_or("body must be a JSON object")?;
    if let Some(unknown) = obj.keys().find(|k| k.as_str() != "role") {
        return Err(format!("unknown field {unknown:?} (editable: role)"));
    }
    match obj.get("role") {
        None => Err("nothing to change (editable: role)".into()),
        Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(r)) if r.is_empty() => Ok(None),
        Some(serde_json::Value::String(r)) => Ok(Some(r.clone())),
        Some(_) => Err("role must be a string, or null to clear it".into()),
    }
}

/// PUT /api/folders/{id} — set or clear a folder's role. Settings → Workspaces
/// uses this to persist the per-repository role picker without going through
/// set_folder_workspace (which would also touch workspace membership).
pub(crate) async fn update_folder(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let folder_id = uuid::Uuid::parse_str(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let role = parse_folder_patch(&body).map_err(|_| StatusCode::BAD_REQUEST)?;
    state
        .pg
        .update_folder_role(&folder_id, role.as_deref())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({"ok": true})))
}

#[derive(Deserialize)]
pub(crate) struct RemapFolderBody {
    pub old: String,
    pub new: String,
}

/// Manual repair for a repo rename/move the auto-detect (git-remote match) couldn't
/// catch — `POST /api/folders/remap { old, new }`, backing `sensei folder remap`.
/// `new` must be an indexed folder (the rename's destination); `old` is the vanished
/// path. If `old` still has a stale folder row it is re-pointed onto `new` (history
/// moved, old path aliased forward, husk dropped); if it's already gone we just
/// record the forward alias. Either way orphaned sessions captured under `old` are
/// re-attached. 404 if `new` isn't indexed (scan it first); 400 on empty/identical.
pub(crate) async fn remap_folder_endpoint(
    State(state): State<AppState>,
    Json(body): Json<RemapFolderBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let old = body.old.trim();
    let new = body.new.trim();
    if old.is_empty() || new.is_empty() || old == new {
        return Err(StatusCode::BAD_REQUEST);
    }
    // `new` must be a real, indexed folder — the destination we attribute history to.
    let new_id = state
        .pg
        .folder_id_by_abs_path(new)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    // `old` may still carry a stale husk row (re-point it) or be already gone (alias only).
    let old_id =
        state.pg.folder_id_by_abs_path(old).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if old_id == Some(new_id) {
        return Err(StatusCode::BAD_REQUEST); // old and new are the same folder
    }
    let remapped = match old_id {
        Some(oid) => {
            state
                .pg
                .remap_folder(&oid, old, &new_id)
                .await
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            true
        }
        None => {
            state
                .pg
                .add_folder_path_alias(old, &new_id, "manual")
                .await
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            false
        }
    };
    // BOTH repairs, via the shared definition. A remap is precisely the event that
    // makes a previously unresolvable cwd resolvable, so running only the
    // events-based half here left exactly the sessions this endpoint exists to
    // recover unattached. Cheap and bounded (two idempotent statements), so it
    // stays inline — the caller is asking "what did my remap recover?" and a task
    // id would not answer that.
    let sessions_repaired = sensei_engine::transcript::repair_sessions(&state.pg).await;
    Ok(Json(serde_json::json!({
        "ok": true,
        "old": old,
        "new": new,
        "remapped": remapped,
        "aliased": true,
        "sessions_repaired": sessions_repaired,
    })))
}

// ── Exclude / Exclusions ────────────────────────────────────────────────────

pub(crate) async fn exclude_repo(
    State(state): State<AppState>,
    Path(repo_id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // A PRUNE, through the same path as `POST /api/scan/prune` (#247). This used
    // to delete the folder's nodes and its row and add no exclusion, so the next
    // scan brought the repository straight back.
    let folder =
        state.pg.get_repo_by_name(&repo_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let path = folder
        .as_ref()
        .and_then(|f| f["abs_path"].as_str())
        .map(str::to_string)
        .ok_or(StatusCode::NOT_FOUND)?;
    prune_and_exclude(&state, &path).await.map(Json)
}

// Exclusions are per watch root (`folders_to_watch.excluded`) — managed via
// `update_watch_root` (PUT /api/scan/roots/{id}), which prunes added subtrees
// and re-scans removed ones. There is no standalone exclusions endpoint.

// ── Workspace Tags ────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub(crate) struct TagBody {
    pub tag: String,
}

pub(crate) async fn add_repo_tag(
    State(state): State<AppState>,
    Path(_repo_id): Path<String>,
    Json(body): Json<TagBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // PgStore tags are a controlled vocabulary (tag, category).
    // Register the tag in the vocabulary; per-entity tagging uses folder props.
    state
        .pg
        .add_tag(&body.tag, Some("repo"))
        .await
        .map(|_| Json(serde_json::json!({"ok": true})))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

pub(crate) async fn remove_repo_tag(
    State(state): State<AppState>,
    Path((_repo_id, tag)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // PgStore tags are a controlled vocabulary. Remove from vocabulary.
    state
        .pg
        .remove_tag(&tag)
        .await
        .map(|_| Json(serde_json::json!({"ok": true})))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

// ── README frontmatter write-back (opt-in) ──────────────────────────────────

#[derive(Deserialize)]
pub(crate) struct FrontmatterSyncBody {
    /// Absolute path of the repo whose README to update.
    pub folder: String,
    pub organization: Option<String>,
    pub client: Option<String>,
    pub workspace: Option<String>,
    pub role: Option<String>,
    #[serde(default)]
    pub stack: Vec<String>,
    pub summary: Option<String>,
    pub tagline: Option<String>,
    pub icon: Option<String>,
    pub icon_dark: Option<String>,
}

/// POST /api/repos/sync-frontmatter — write sensei's managed identity fields
/// into a repo's README frontmatter (preserving the body + unmanaged keys).
///
/// This is the ONLY path that writes a user's README; scanning stays read-only.
/// It is opt-in: refuses with 409 unless the `sync_readme_frontmatter`
/// preference is enabled (the UI hides the action when it is off). Triggered
/// explicitly from the UI, never by the scanner.
pub(crate) async fn sync_readme_frontmatter(
    State(state): State<AppState>,
    Json(body): Json<FrontmatterSyncBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    // Opt-in gate.
    let enabled = state
        .pg
        .get_config("sync_readme_frontmatter")
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
        .as_deref()
        == Some("true");
    if !enabled {
        return Err((StatusCode::CONFLICT, "sync_readme_frontmatter is not enabled".to_string()));
    }

    let folder = state
        .pg
        .get_repo_by_path(&body.folder)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?
        .ok_or((StatusCode::NOT_FOUND, "folder not indexed".to_string()))?;
    let folder_id = sensei_model::util::json_uuid(&folder["id"])
        .ok_or((StatusCode::INTERNAL_SERVER_ERROR, "folder has no id".to_string()))?;

    let fm = sensei_indexer::adapters::metadata::Frontmatter {
        organization: body.organization,
        client: body.client,
        workspace: body.workspace,
        role: body.role,
        stack: body.stack,
        summary: body.summary,
        tagline: body.tagline,
        icon: body.icon,
        icon_dark: body.icon_dark,
    };

    // Merge into the existing README (or create README.md if none exists).
    let repo = std::path::Path::new(&body.folder);
    let readme = sensei_indexer::adapters::metadata::find_readme(repo)
        .unwrap_or_else(|| repo.join("README.md"));
    sensei_indexer::adapters::metadata::write_frontmatter(&readme, &fm)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    // Echo-loop guard: update the stored frontmatter snapshot so the watcher's
    // reconcile_repo_metadata (DB-only — it never writes the README) sees no change
    // and skips the redundant re-reconcile our own write would otherwise trigger.
    let snapshot = serde_json::json!({
        "frontmatter": serde_json::to_value(&fm).unwrap_or(serde_json::Value::Null),
    });
    state
        .pg
        .set_folder_props(&folder_id, &snapshot)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;

    Ok(Json(serde_json::json!({ "ok": true, "readme": readme.display().to_string() })))
}

// ── Scan ────────────────────────────────────────────────────────────────────

fn expand_tilde(path: &str) -> String {
    if let Some(stripped) = path.strip_prefix("~/") {
        sensei_foundation::home_dir().join(stripped).to_string_lossy().to_string()
    } else {
        path.to_string()
    }
}

#[derive(Deserialize)]
pub(crate) struct AddRootBody {
    pub path: String,
    /// Optional exclusion globs applied to the watcher and stored on the
    /// folders_to_watch row (#41). Missing / null / [] all mean "no
    /// exclusions".
    #[serde(default)]
    pub excluded: Vec<String>,
}

/// One exclusion entry, resolved against its root and checked against disk.
#[derive(Debug, Clone, serde::Serialize)]
pub(crate) struct ExclusionCheck {
    pub entry: String,
    pub resolved: String,
    pub exists: bool,
}

/// Resolve each exclusion against `root` and report whether it names a real
/// directory.
///
/// Exists because an exclusion that resolves nowhere is otherwise a SILENT
/// NO-OP: `root_exclusion_prefixes` joins `root + entry`, the join points at
/// nothing, and the scanner indexes the very content the user excluded. Live
/// cost of that silence: 329,087 nodes of a vendored Node/OpenSSL tree — 45% of
/// the graph — indexed from a path that HAD an exclusion entry, which was simply
/// missing one path segment.
///
/// Resolution goes through [`sensei_store::pg_store::folders::resolve_exclusion`],
/// the same function the scanner and watcher resolve with, so this check cannot
/// disagree with what will actually be matched.
///
/// A non-existent path is REPORTED, not rejected: excluding a directory before
/// creating it is legitimate, and a hard failure would block it. The point is
/// that the caller can see it.
pub(crate) fn check_exclusions(root: &str, excluded: &[String]) -> Vec<ExclusionCheck> {
    excluded
        .iter()
        .filter(|e| !e.trim().is_empty())
        .map(|entry| {
            let resolved = sensei_store::pg_store::folders::resolve_exclusion(root, entry);
            let exists = std::path::Path::new(&resolved).is_dir();
            ExclusionCheck { entry: entry.clone(), resolved, exists }
        })
        .collect()
}

/// Add a watch root to the DB immediately (synchronous) — does not start scanning.
/// The Scan page is responsible for calling POST /api/scan to trigger the actual scan.
///
/// After the row lands, the handler also registers the path with the global
/// RootWatcher and — if the watcher goes live — flips the row's status from the
/// DB default (`scanning`) to `watching`. Without this the UI's Roots list
/// would keep showing the "recursive" fallback badge indefinitely until the
/// next daemon restart when `spawn_root_watchers` finally ran (#6).
pub(crate) async fn add_watch_root(
    State(state): State<AppState>,
    Json(body): Json<AddRootBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let expanded = expand_tilde(&body.path);
    if expanded.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let name = std::path::Path::new(&expanded)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("root")
        .to_string();
    // Resolve every exclusion and check it names a real directory. A miss is
    // NOT fatal (excluding a not-yet-created path is legitimate) but it is
    // logged and returned, because the alternative — silent acceptance — is how
    // an entry missing one path segment let 329,087 vendored nodes into the
    // graph with nothing reporting it.
    let checks = check_exclusions(&expanded, &body.excluded);
    for c in checks.iter().filter(|c| !c.exists) {
        tracing::warn!(
            entry = %c.entry, resolved = %c.resolved,
            "add_watch_root: exclusion resolves to a path that does not exist — it will match \
             NOTHING and the content will be indexed"
        );
    }

    let excluded_json = serde_json::Value::Array(
        body.excluded.iter().map(|s| serde_json::Value::String(s.clone())).collect(),
    );
    let (id, absorbed) =
        state.pg.add_watch_root_consolidated(&expanded, &name, &excluded_json).await.map_err(
            |e| {
                tracing::error!("add_watch_root: {}", e);
                StatusCode::INTERNAL_SERVER_ERROR
            },
        )?;
    if !absorbed.is_empty() {
        tracing::info!(
            parent = %expanded,
            absorbed = ?absorbed.iter().map(|a| &a.path).collect::<Vec<_>>(),
            "add_watch_root: consolidated enclosed roots into the new parent"
        );
    }
    for a in &absorbed {
        unwatch_root(&state, &a.path);
    }

    // Register the new root with the live watcher singleton and (re)start it.
    // The mutex is std, so the lock scope must not span an await.
    //
    // The prefixes come from the DATABASE, read AFTER consolidation — a re-POST
    // passes `[]` while the row keeps its exclusions, and consolidation may
    // just have migrated inner roots' entries here. Registering the request's
    // list instead would watch content the user excluded. Fail closed.
    let prefixes = state.pg.root_exclusion_prefixes(&expanded).await.map_err(|e| {
        tracing::error!(error = %e, %id, "add_watch_root: exclusion prefixes unreadable");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let watching = {
        let queue = state.task_queue.clone();
        let w_mutex = sensei_engine::watcher::root_watcher::RootWatcher::instance(queue);
        match w_mutex.lock() {
            Ok(mut w) => {
                // RESOLVED prefixes, not the raw entries. `scan.rs` registers
                // the watcher with `root_exclusion_prefixes` output; passing the
                // raw relative form here meant the watcher saw a different shape
                // depending on which path registered it — the reason it had
                // grown its own two-form matcher.
                w.register(std::path::PathBuf::from(&expanded), prefixes);
                w.start().is_ok()
                    && *w.status() == sensei_engine::watcher::root_watcher::WatcherStatus::Watching
            }
            Err(e) => {
                tracing::warn!(error = %e, "add_watch_root: RootWatcher mutex poisoned; leaving status at default");
                false
            }
        }
    };
    if watching && let Err(e) = state.pg.update_watch_status(&id, "watching").await {
        tracing::warn!(error = %e, %id, "add_watch_root: update_watch_status watching failed");
    }

    // AND SCAN IT (#215). Registering a root used to write the row, register the
    // watcher and stop — so the folder stayed unindexed until the 5-minute
    // reconcile happened past. Measured on a from-scratch database: 150s of
    // `folders=0 repos=0 files=0 nodes=0` after a successful POST.
    //
    // `enqueue_unique`, not `enqueue`: `add_watch_root` is an upsert on the
    // path, so re-POSTing the same root would otherwise stack a second full walk.
    //
    // Gated on the directory EXISTING. `scan_root` hard-errors on a missing path
    // and `ScanRoot` is not retryable, so enqueueing one for a path that is not
    // there yet mints a permanently-failed task. Accepting the row while
    // declining to scan is legitimate — a root may be created later — so the
    // decision is REPORTED in the response rather than made silently.
    let scanning = if std::path::Path::new(&expanded).exists() {
        state
            .task_queue
            .enqueue_unique(sensei_engine::tasks::Task::new(
                sensei_engine::tasks::TaskKind::ScanRoot,
                "",
                &expanded,
            ))
            .await;
        true
    } else {
        tracing::warn!(
            path = %expanded,
            "add_watch_root: path does not exist — root registered, scan NOT enqueued"
        );
        false
    };

    Ok(Json(serde_json::json!({
        "ok": true, "id": id, "path": expanded, "excluded": body.excluded,
        // Whether a scan was started, so a caller can tell "registered and
        // scanning" from "registered, nothing to scan yet".
        "scanning": scanning,
        // What the exclusions actually RESOLVE to, and whether each names a real
        // directory — so a typo is visible at the moment it is made rather than
        // discovered later as unexpectedly-indexed content.
        "exclusionChecks": checks,
        // Inner roots this add absorbed (rows gone, data moved here) — so the
        // caller can say what happened instead of discovering it on reload.
        "absorbed": absorbed,
    })))
}

#[derive(Deserialize)]
pub(crate) struct UpdateRootBody {
    /// New name for the root (optional).
    #[serde(default)]
    pub name: Option<String>,
    /// Full replacement exclusion set (optional). Semantics are "set to this
    /// list" rather than "merge with existing" — the UI holds the canonical
    /// list; server-side merging invites drift.
    #[serde(default)]
    pub excluded: Option<Vec<String>>,
}

/// PUT /api/scan/roots/:id — update a watch root's name / exclusions (#41).
///
/// Path is immutable (a rename would need to remove + re-add for correctness).
/// Body fields are all optional; omitted fields leave the DB row alone.
pub(crate) async fn update_watch_root(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<UpdateRootBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = uuid::Uuid::parse_str(&id).map_err(|_| StatusCode::BAD_REQUEST)?;

    // Snapshot the root's path + current exclusions so we can diff (added prune,
    // removed re-scan) per the DDL semantics.
    let Some((root_path, old_excluded)) = state.pg.get_watch_root(&uuid).await.map_err(|e| {
        tracing::error!(error = %e, %uuid, "update_watch_root: get_watch_root failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    else {
        return Err(StatusCode::NOT_FOUND);
    };

    let excluded_json = body.excluded.as_ref().map(|list| {
        serde_json::Value::Array(
            list.iter().map(|s| serde_json::Value::String(s.clone())).collect(),
        )
    });
    state.pg.update_watch_root(&uuid, body.name.as_deref(), excluded_json.as_ref()).await.map_err(
        |e| {
            tracing::error!(error = %e, %uuid, "update_watch_root: DB write failed");
            StatusCode::INTERNAL_SERVER_ERROR
        },
    )?;

    let mut pruned = sensei_store::pg_store::PruneReport::default();
    if let Some(new_list) = body.excluded.as_ref() {
        pruned = set_root_exclusions(&state, &uuid, &root_path, &old_excluded, new_list)
            .await
            .map_err(|(code, _)| code)?;
    }

    // `prunedFolders` stays for the existing reader; `pruned` is the whole report.
    Ok(Json(serde_json::json!({
        "ok": true, "id": uuid, "prunedFolders": pruned.folders, "pruned": pruned,
    })))
}

/// Apply a root's NEW exclusion list against its OLD one (#247).
///
/// Added entries are PRUNED through the one pruner, so a repository excluded
/// here loses its folders, its repository row and any workspace it emptied — not
/// just its folders, which is what this did before. Removed entries re-scan the
/// root so the un-excluded subtree comes back. Then the live watcher is
/// re-registered with the resolved prefixes.
///
/// A FAILED PRUNE IS A 500. This used to `unwrap_or_else(|_| 0)`, so a delete
/// that failed answered `prunedFolders: 0` and the screen said it worked.
///
/// The DB list must already be written by the caller — this owns the effects of
/// a change, not the change itself.
async fn set_root_exclusions(
    state: &AppState,
    uuid: &uuid::Uuid,
    root_path: &str,
    old_excluded: &[String],
    new_list: &[String],
) -> Result<sensei_store::pg_store::PruneReport, (StatusCode, String)> {
    let mut pruned = sensei_store::pg_store::PruneReport::default();
    for entry in new_list.iter().filter(|e| !old_excluded.contains(*e)) {
        // The SAME resolver the live watcher is registered with, so a stored
        // exclusion cannot gate the watcher while pruning nothing. A second
        // copy of this formula is exactly how that happens.
        let prefix = sensei_store::pg_store::folders::resolve_exclusion(root_path, entry);
        let r = state.pg.prune_repository_root(&prefix).await.map_err(|e| {
            tracing::error!(error = %e, entry, "set_root_exclusions: prune failed");
            (StatusCode::INTERNAL_SERVER_ERROR, e)
        })?;
        pruned.folders += r.folders;
        pruned.repositories += r.repositories;
        pruned.workspaces += r.workspaces;
    }
    // Removed entries → re-scan the root so the un-excluded subtree re-indexes.
    if old_excluded.iter().any(|e| !new_list.contains(e)) {
        let task = sensei_engine::tasks::Task::new(
            sensei_engine::tasks::TaskKind::ScanRoot,
            "",
            root_path,
        );
        state.task_queue.enqueue(task).await;
    }

    // Push the resolved absolute prefixes into the live watcher so the change
    // takes effect immediately, not on next daemon restart.
    // Fail closed: never register the live watcher with an empty exclusion
    // set on a read error (it would then watch/index the excluded subtree).
    let prefixes = state
        .pg
        .root_exclusion_prefixes(root_path)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let w_mutex =
        sensei_engine::watcher::root_watcher::RootWatcher::instance(state.task_queue.clone());
    match w_mutex.lock() {
        Ok(mut w) => {
            w.register(std::path::PathBuf::from(root_path), prefixes);
            let _ = w.start();
        }
        Err(e) => {
            tracing::warn!(error = %e, %uuid, "set_root_exclusions: RootWatcher mutex poisoned; DB updated, live state stale")
        }
    }
    Ok(pruned)
}

#[derive(Deserialize)]
pub(crate) struct PruneBody {
    pub path: String,
}

/// POST /api/scan/prune `{ path }` — remove a repository (or any folder) and
/// everything associated with it, and keep it out (#247).
///
/// Under a live root the path is ADDED TO THAT ROOT'S EXCLUSIONS, which prunes
/// it — so a rescan cannot bring back what the user just removed. Pruning a
/// root's own path is a 409: that is a root removal, and it asks keep-or-remove
/// first. A path no root encloses holds nothing indexed — every folder belongs
/// to a root — so it is a 404, not a report of zeros that reads as success.
pub(crate) async fn prune_path(
    State(state): State<AppState>,
    Json(body): Json<PruneBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let path = expand_tilde(&body.path).trim_end_matches('/').to_string();
    if path.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    prune_and_exclude(&state, &path).await.map(Json)
}

/// Bracket the one prune transaction with progress frames (#45): started
/// before it, a terminal frame after — done with the counts, or failed with
/// the error. The HTTP response stays the authority on the outcome; a lost
/// frame changes nothing. Send failures are ignored: a broadcast with no
/// receivers is not an error.
fn emit_prune_started(state: &AppState, root_id: &uuid::Uuid, path: &str) {
    let _ = state.event_tx.send(StateEvent::new(
        Action::Update,
        "watch_root",
        root_id.to_string(),
        serde_json::json!({ "phase": "pruning", "path": path }),
    ));
}

fn emit_prune_done(
    state: &AppState,
    root_id: &uuid::Uuid,
    pruned: &sensei_store::pg_store::PruneReport,
) {
    let _ = state.event_tx.send(
        StateEvent::new(
            Action::Update,
            "watch_root",
            root_id.to_string(),
            serde_json::json!({
                "phase": "pruned",
                "pruned": serde_json::to_value(pruned).unwrap_or(serde_json::Value::Null),
            }),
        )
        .done(),
    );
}

fn emit_prune_failed(state: &AppState, root_id: &uuid::Uuid, error: &str) {
    let _ = state.event_tx.send(
        StateEvent::new(
            Action::Update,
            "watch_root",
            root_id.to_string(),
            serde_json::json!({ "phase": "prune-failed" }),
        )
        .failed("prune-failed", error),
    );
}

/// The prune behind both `POST /api/scan/prune` and the per-repository
/// exclude. One path, so the two cannot disagree about what removing means.
async fn prune_and_exclude(state: &AppState, path: &str) -> Result<serde_json::Value, StatusCode> {
    let (root_id, root_path) = state
        .pg
        .enclosing_watch_root(path)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let root_path = root_path.trim_end_matches('/').to_string();
    let Some(entry) = path.strip_prefix(&format!("{root_path}/")).map(str::to_string) else {
        return Err(StatusCode::CONFLICT);
    };
    let (_, old) = state
        .pg
        .get_watch_root(&root_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;

    // Events bracket the prune itself (#45): the refusal checks above and
    // the exclusion write below are pre-prune and emit nothing, so a screen
    // never shows "Removing…" for a request refused outright.
    let result: Result<sensei_store::pg_store::PruneReport, (StatusCode, String)> =
        if old.contains(&entry) {
            // Already excluded: nothing to add, but whatever is still indexed
            // under it is pruned all the same — an exclusion added before the
            // pruner existed left its repositories behind.
            emit_prune_started(state, &root_id, path);
            state.pg.prune_repository_root(path).await.map_err(|e| {
                tracing::error!(error = %e, path, "prune_and_exclude: prune failed");
                (StatusCode::INTERNAL_SERVER_ERROR, e)
            })
        } else {
            let mut new = old.clone();
            new.push(entry.clone());
            let new_json = serde_json::Value::Array(
                new.iter().map(|s| serde_json::Value::String(s.clone())).collect(),
            );
            // The exclusion write precedes the prune: failing here refuses
            // BEFORE anything prunes, so it emits no frame.
            if let Err(e) = state.pg.update_watch_root(&root_id, None, Some(&new_json)).await {
                tracing::error!(error = %e, %root_id, "prune_and_exclude: exclusion write failed");
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
            emit_prune_started(state, &root_id, path);
            set_root_exclusions(state, &root_id, &root_path, &old, &new).await
        };
    match result {
        Ok(pruned) => {
            emit_prune_done(state, &root_id, &pruned);
            Ok(
                serde_json::json!({ "ok": true, "rootId": root_id, "excluded": entry, "pruned": pruned }),
            )
        }
        Err((code, e)) => {
            emit_prune_failed(state, &root_id, &e);
            Err(code)
        }
    }
}

/// GET /api/scan/roots/{id}/repositories — what stops syncing if this root is
/// removed, so the screen can ask about each by name before it happens.
pub(crate) async fn root_repositories(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = uuid::Uuid::parse_str(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    state
        .pg
        .get_watch_root(&uuid)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let rows = state.pg.repositories_under_root(&uuid).await.map_err(|e| {
        tracing::error!(error = %e, %uuid, "root_repositories failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(Json(serde_json::json!(
        rows.into_iter()
            .map(
                |(name, path, kind)| serde_json::json!({ "name": name, "path": path, "kind": kind })
            )
            .collect::<Vec<_>>()
    )))
}

#[derive(Deserialize)]
pub(crate) struct RemoveRootQuery {
    repositories: Option<String>,
}

/// DELETE /api/scan/roots/{id}?repositories=keep|remove (#247).
///
/// THE DECISION IS REQUIRED. Removing a root used to cascade its folders away
/// whatever the user wanted, and left their repository rows behind. Now:
///
/// - `keep` PAUSES the root: its watcher is unregistered and nothing syncs it,
///   but its folders and graph stay readable. The row stays because the folder
///   cascade would otherwise take the data with it.
/// - `remove` PRUNES everything under the root — folders, repositories no other
///   checkout uses, workspaces left empty — then deletes the row.
/// - `detach` (#19 1.6) HANDS its folders to the covering parent root (the
///   longest registered ancestor) and deletes only the row — for a sub-root
///   the parent already watches. No covering parent → 400.
///
/// Anything else, including nothing, is a 400: a default would be a guess about
/// the user's data.
pub(crate) async fn delete_watch_root(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<RemoveRootQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let uuid = uuid::Uuid::parse_str(&id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let keep = match q.repositories.as_deref() {
        Some("keep") => true,
        Some("remove") => false,
        // Detach is decided on the path below; the value is unused there.
        Some("detach") => false,
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    // Read the path BEFORE changing anything — afterwards there is nothing left
    // to tell the watcher which registration to drop.
    let (path, _) = state
        .pg
        .get_watch_root(&uuid)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;

    let body = if q.repositories.as_deref() == Some("detach") {
        let Some(parent_id) = state
            .pg
            .covering_watch_root(&path)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        else {
            return Err(StatusCode::BAD_REQUEST);
        };
        let moved = state.pg.detach_watch_root(&uuid, &parent_id).await.map_err(|e| {
            tracing::error!(error = %e, %uuid, "delete_watch_root: detach failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        serde_json::json!({
            "ok": true,
            "detached": true,
            "folders_moved": moved,
            "parent_root_id": parent_id,
        })
    } else if keep {
        state.pg.update_watch_status(&uuid, "paused").await.map_err(|e| {
            tracing::error!(error = %e, %uuid, "delete_watch_root: pause failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        serde_json::json!({ "ok": true, "kept": true })
    } else {
        // Done only after BOTH the prune and the row removal succeed; a
        // failure in either step fails the bracket (#45).
        emit_prune_started(&state, &uuid, &path);
        let result = async {
            let pruned = state.pg.prune_repository_root(&path).await.map_err(|e| {
                tracing::error!(error = %e, %uuid, "delete_watch_root: prune failed");
                e
            })?;
            state.pg.remove_watch_root(&uuid).await.map_err(|e| {
                tracing::error!("delete_watch_root: {}", e);
                e
            })?;
            Ok::<sensei_store::pg_store::PruneReport, String>(pruned)
        }
        .await;
        match result {
            Ok(pruned) => {
                emit_prune_done(&state, &uuid, &pruned);
                serde_json::json!({ "ok": true, "kept": false, "pruned": pruned })
            }
            Err(e) => {
                emit_prune_failed(&state, &uuid, &e);
                return Err(StatusCode::INTERNAL_SERVER_ERROR);
            }
        }
    };

    unwatch_root(&state, &path);
    Ok(Json(body))
}

/// Drop a root from the live watcher — on removal AND on pause. The routes
/// that change a root's membership all do it this one way.
fn unwatch_root(state: &AppState, path: &str) {
    sensei_engine::watcher::root_watcher::unregister_root(&state.task_queue, path);
}

#[derive(Deserialize)]
pub(crate) struct ScanBody {
    pub root: String,
    /// Re-index every file, ignoring the mtime/hash gate. Off unless asked for:
    /// a scan that re-parses an unchanged repository is the expensive path, and
    /// the gate exists because it is almost always right.
    #[serde(default)]
    pub force: bool,
    #[serde(default = "default_depth")]
    pub _max_depth: u32,
}

fn default_depth() -> u32 {
    4
}

pub(crate) async fn scan_folder(
    State(state): State<AppState>,
    Json(body): Json<ScanBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    if body.root.is_empty() {
        tracing::warn!("scan_folder: empty root path rejected");
        return Err(StatusCode::BAD_REQUEST);
    }
    let root_path = expand_tilde(&body.root);
    let root = std::path::Path::new(&root_path);
    if !root.exists() {
        return Ok(Json(serde_json::json!({"ok": false, "error": "path not found"})));
    }

    // WHAT WAS ASKED FOR DECIDES THE TASK, rather than everything becoming a
    // ScanRoot. A path that IS an indexed repository gets `ProcessGitFolder` —
    // one repo, no `.git` walk of the subtree, no fan-out to its siblings. That
    // matters most with `--force`: a forced ScanRoot over a path inside
    // `~/Developer` fans out to every repository beneath it, so scoping by task
    // kind is what makes "force this one repo" mean it.
    //
    // The two lookups are the ones that already exist — `enclosing_watch_root`
    // and `repo_root_for_path` — and the decision between them is pure and
    // tested in `scan_logic::classify_scan_target`.
    let enclosing = state.pg.enclosing_watch_root(&root_path).await.ok().flatten();
    let indexed_repo = state.pg.repo_root_for_path(&root_path).await.ok().flatten();
    let target = sensei_indexer::scan_logic::classify_scan_target(
        Some(&root_path),
        indexed_repo.as_ref().map(|(p, _)| p.as_str()),
        enclosing.as_ref().map(|(_, p)| p.as_str()),
    );

    use sensei_indexer::scan_logic::ScanTarget;
    let (kind, task_path) = match &target {
        // A repository is the indexable unit: a manifest and its resolution are
        // repo-wide, so half a repo cannot be re-indexed coherently.
        ScanTarget::Repo(repo) => (sensei_engine::tasks::TaskKind::ProcessGitFolder, repo.clone()),
        ScanTarget::Root(p) | ScanTarget::Subtree { path: p, .. } | ScanTarget::NewRoot(p) => {
            (sensei_engine::tasks::TaskKind::ScanRoot, p.clone())
        }
        // Unreachable here — `requested` is non-empty, checked above.
        ScanTarget::AllRoots => (sensei_engine::tasks::TaskKind::ScanRoot, root_path.clone()),
    };

    let mut task = match kind {
        sensei_engine::tasks::TaskKind::ProcessGitFolder => {
            sensei_engine::tasks::Task::for_folder(kind, &task_path)
        }
        _ => sensei_engine::tasks::Task::new(kind, "", &task_path),
    };
    task.force = body.force;
    let task_id = state.task_queue.enqueue(task).await;

    // `forced` is echoed so a caller can SEE which kind of scan it got. A force
    // flag that is silently ignored — by an old daemon, say — is the worst
    // outcome: the caller waits for a rebuild that never happens. `scope` is
    // echoed for the same reason: "I asked for one repo and it scanned the
    // world" should be visible in the response, not inferred from the logs.
    let scope = match &target {
        ScanTarget::Repo(_) => "repository",
        ScanTarget::Root(_) => "watch-root",
        ScanTarget::Subtree { .. } => "subtree",
        ScanTarget::NewRoot(_) => "new-watch-root",
        ScanTarget::AllRoots => "all-roots",
    };
    if target.creates_a_watch_root() {
        tracing::info!(path = %task_path, "scan: registering a NEW watch root");
    }
    Ok(Json(serde_json::json!({
        "ok": true, "scanning": true, "taskId": task_id,
        "forced": body.force, "scope": scope
    })))
}

#[derive(Deserialize)]
pub(crate) struct BackfillBody {
    /// Optional repo abs_path to backfill. If omitted, every folder with
    /// nodes missing embeddings is backfilled.
    pub folder: Option<String>,
}

/// Enqueue `EmbedNodes` tasks to backfill embeddings for already-indexed nodes.
/// `EmbedNodes` otherwise only runs during a fresh (re)index, so existing or
/// unchanged folders never get embedded. Idempotent — `EmbedNodes` embeds only
/// nodes whose embedding is still NULL.
pub(crate) async fn backfill_embeddings(
    State(state): State<AppState>,
    Json(body): Json<BackfillBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let paths: Vec<String> = match body.folder {
        Some(f) if !f.trim().is_empty() => vec![expand_tilde(&f)],
        _ => state
            .pg
            .folders_with_pending_embeddings()
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
    };
    for abs_path in &paths {
        let task = sensei_engine::tasks::Task::new(
            sensei_engine::tasks::TaskKind::EmbedNodes,
            abs_path,
            "",
        );
        state.task_queue.enqueue(task).await;
    }
    Ok(Json(serde_json::json!({"ok": true, "folders": paths.len()})))
}

/// Return workspace grouping suggestions from the last scan.
pub(crate) async fn scan_suggestions(State(state): State<AppState>) -> Json<serde_json::Value> {
    let suggestions = match state.pg.get_config("solution_suggestions").await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(error = %e, "scan_suggestions: get_config failed");
            None
        }
    }
    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
    .unwrap_or(serde_json::json!([]));
    Json(suggestions)
}

/// List configured scan roots with their scan status.
pub(crate) async fn scan_roots(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // A DB error is a 500 — never masked as an empty root list (which reads as
    // "no scan roots configured" and hides the failure).
    let mut roots = state.pg.list_watch_roots().await.map_err(|e| {
        tracing::warn!(error = %e, "scan_roots: list_watch_roots failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    // Enrich with repo count per root
    let repos = state.pg.list_repositories().await.map_err(|e| {
        tracing::warn!(error = %e, "scan_roots: list_repositories failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    for root in &mut roots {
        let root_path = root["path"].as_str().unwrap_or("");
        let count = repos
            .iter()
            .filter(|r| r["abs_path"].as_str().unwrap_or("").starts_with(root_path))
            .count();
        root["repos_found"] = serde_json::json!(count);
        root["scanned"] = serde_json::json!(count > 0);
    }

    Ok(Json(serde_json::json!(roots)))
}

// ── Indexing ────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub(crate) struct IndexBody {
    #[serde(rename = "repoId")]
    repo_id: String,
    #[serde(rename = "repoPath")]
    repo_path: String,
    #[serde(default)]
    _force: bool,
}

pub(crate) async fn index_repo(
    State(state): State<AppState>,
    Json(body): Json<IndexBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // Clear errors for this repo (PgStore expects UUID)
    if let Ok(folder_id) = uuid::Uuid::parse_str(&body.repo_id)
        && let Err(e) = state.pg.clear_index_errors(&folder_id).await
    {
        tracing::warn!(error = %e, %folder_id, "index_repo: failed to clear index errors");
    }

    let task = sensei_engine::tasks::Task::new(
        sensei_engine::tasks::TaskKind::ProcessGitFolder,
        &body.repo_id,
        &body.repo_path,
    );
    let task_id = state.task_queue.enqueue(task).await;

    Ok(Json(serde_json::json!({
        "ok": true,
        "queued": true,
        "taskId": task_id,
        "repoId": body.repo_id,
    })))
}

pub(crate) async fn task_status(State(state): State<AppState>) -> Json<serde_json::Value> {
    let status = state.task_queue.status().await;
    let progress = state.task_queue.progress().await;
    Json(serde_json::json!({ "queue": status, "repos": progress }))
}

/// Read-only index integrity report (P2 — `GET /api/index/doctor`). Runs the
/// invariant self-audit in READ-ONLY mode and returns per-class drift counts +
/// samples. Never mutates — the periodic repair pass owns fixing. Backs
/// `sensei index doctor`.
pub(crate) async fn index_doctor(State(state): State<AppState>) -> Json<serde_json::Value> {
    let report = sensei_engine::tasks::index_audit::run_doctor(&state.pg).await;
    Json(serde_json::to_value(&report).unwrap_or_else(|_| serde_json::json!({})))
}

/// Every task event, for every task — the firehose behind both
/// `/api/tasks/progress` and `/api/index/progress`.
///
/// Live-only: a subscriber sees what happens from the moment it attaches and
/// nothing before, so it cannot answer "what happened to task N". Use
/// `/api/tasks/{id}/events` for that — it opens with a snapshot from the durable
/// log first.
///
/// This was two byte-identical functions serving the two routes. They never
/// diverged, but nothing prevented it — a filter added to one would silently not
/// apply to the other.
pub(crate) async fn task_progress_sse(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Sse<impl tokio_stream::Stream<Item = Result<Event, std::convert::Infallible>>> {
    let rx = state.streams.task_tx.subscribe();
    let cursor = crate::api::stream::parse_cursor(&headers);
    let stream =
        crate::api::stream::framed_stream(rx, state.streams.task_log.clone(), cursor, |f| {
            crate::api::stream::allows_entity(crate::api::stream::StreamKind::Tasks, f.entity())
        });
    crate::api::stream::heartbeat(stream)
}

// ── Index Errors ────────────────────────────────────────────────────────────

pub(crate) async fn list_index_errors(
    State(state): State<AppState>,
) -> Result<Json<Vec<serde_json::Value>>, StatusCode> {
    state.pg.get_index_errors(None).await.map(Json).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

pub(crate) async fn list_repo_index_errors(
    State(state): State<AppState>,
    Path(repo_id): Path<String>,
) -> Result<Json<Vec<serde_json::Value>>, StatusCode> {
    let folder_id = uuid::Uuid::parse_str(&repo_id).map_err(|_| StatusCode::BAD_REQUEST)?;
    state
        .pg
        .get_index_errors(Some(&folder_id))
        .await
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

// ── Stop ────────────────────────────────────────────────────────────────────

pub(crate) async fn stop() -> Json<serde_json::Value> {
    tokio::spawn(async {
        tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
        std::process::exit(0);
    });
    Json(serde_json::json!({"ok": true}))
}

#[cfg(test)]
mod exclusion_tests {
    use super::*;

    /// An exclusion that resolves to a path which does not exist is a SILENT
    /// NO-OP today: `root_exclusion_prefixes` joins `root + entry`, the join
    /// points nowhere, and the scanner happily indexes the content the user
    /// meant to exclude. That is how 329,087 nodes of a vendored Node/OpenSSL
    /// tree — 45% of the graph — got indexed from a path that HAD an exclusion
    /// entry: the entry read `sample-board/…` when the real path was
    /// `group-a/sample-board/…`, so the resolved prefix matched nothing and
    /// nothing said so.
    ///
    /// Reporting `resolved` + `exists` back to the caller turns a typo into
    /// something visible at the moment it is made.
    ///
    /// Breaking mutation: make `exists` always true — the typo case stops being
    /// distinguishable from the real one.
    #[test]
    fn an_exclusion_that_resolves_nowhere_is_reported_not_silently_accepted() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_string_lossy().to_string();
        std::fs::create_dir_all(tmp.path().join("group-a/vendored")).unwrap();

        let checks =
            check_exclusions(&root, &["group-a/vendored".to_string(), "vendored".to_string()]);
        assert_eq!(checks.len(), 2);

        assert_eq!(checks[0].resolved, format!("{root}/group-a/vendored"));
        assert!(checks[0].exists, "the correct entry resolves to a real directory");

        assert_eq!(checks[1].resolved, format!("{root}/vendored"));
        assert!(
            !checks[1].exists,
            "the entry missing its `group-a/` segment resolves nowhere — exactly the live \
             typo, and it must be REPORTED rather than stored silently"
        );

        // Leading/trailing slashes are normalised by the shared resolver, so a
        // second copy of that rule cannot drift from it.
        let checks = check_exclusions(&root, &["/group-a/vendored/".to_string()]);
        assert_eq!(checks[0].resolved, format!("{root}/group-a/vendored"));
        assert!(checks[0].exists);
    }
}

#[cfg(test)]
mod folder_patch_tests {
    use super::*;
    use serde_json::json;

    /// Settings → Workspaces clears a role by sending `{"role": null}`. The handler
    /// read `null` as "field absent", skipped the update and answered 200, so the
    /// screen showed the role cleared and a reload brought it back.
    #[test]
    fn a_null_role_clears_it() {
        assert_eq!(parse_folder_patch(&json!({"role": null})), Ok(None));
        assert_eq!(parse_folder_patch(&json!({"role": ""})), Ok(None), "\"\" still clears");
    }

    #[test]
    fn a_named_role_is_set() {
        assert_eq!(parse_folder_patch(&json!({"role": "quality"})), Ok(Some("quality".into())));
    }

    /// Each of these was a 200 that changed nothing — a no-op the user reads as a save.
    #[test]
    fn a_patch_that_would_change_nothing_is_refused() {
        for body in [json!({}), json!({"rol": "backend"}), json!({"role": 3}), json!([])] {
            assert!(parse_folder_patch(&body).is_err(), "{body} must be refused");
        }
    }
}

/// Root-removal progress (#45): a prune BRACKETS one store transaction with
/// broadcast frames — started before it, a terminal frame after — so the
/// settings screen can show live "Removing…" state instead of a frozen panel.
/// The events name the root (`watch_root`, key = root id); the terminal
/// success frame carries the prune counts. Both entry points stream:
/// `prune_path` (per-repository) and `delete_watch_root` (remove).
/// DB-backed like the other handler tests: `make_state` panics without the
/// test database.
#[cfg(test)]
mod prune_event_tests {
    use super::*;
    use axum::Json;
    use axum::extract::{Path, Query, State};
    use sensei_model::model::events::StateEvent;
    use tokio::sync::broadcast;
    use tokio::time::{Duration, timeout};

    /// A watch root with one seeded repository folder under it, at a unique
    /// throwaway path. Returns (root id, root path, repo path).
    async fn seed_root_with_repo(
        state: &crate::api::state::AppState,
    ) -> (uuid::Uuid, String, String) {
        let uid = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
        let base = format!("/_test/prune/{uid}");
        let watch = state
            .pg
            .add_watch_root(&base, &format!("prune-{uid}"), &serde_json::json!([]))
            .await
            .expect("seed watch root");
        let repo = format!("{base}/repo");
        sensei_store::pg_store::test_support::seed_repo_folder(
            &state.pg,
            &watch,
            &format!("repo-{uid}"),
            &repo,
        )
        .await
        .expect("seed repo folder");
        (watch, base, repo)
    }

    /// The `watch_root` frames for `root_id`, from a receiver subscribed
    /// BEFORE the handler ran (broadcast has no replay), until the terminal
    /// frame or a quiet channel. Other entities' frames are skipped.
    async fn collect_prune_frames(
        rx: &mut broadcast::Receiver<StateEvent>,
        root_id: uuid::Uuid,
    ) -> Vec<StateEvent> {
        let mut frames = Vec::new();
        for _ in 0..200 {
            match timeout(Duration::from_secs(5), rx.recv()).await {
                Ok(Ok(frame))
                    if frame.entity == "watch_root" && frame.key == root_id.to_string() =>
                {
                    let terminal = frame.done;
                    frames.push(frame);
                    if terminal {
                        break;
                    }
                }
                Ok(Ok(_)) => continue,
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => continue,
                Ok(Err(_)) | Err(_) => break,
            }
        }
        frames
    }

    fn assert_prune_bracket(frames: &[StateEvent], root_id: uuid::Uuid) {
        assert_eq!(frames.len(), 2, "started + terminal frames, got {frames:?}");
        let (started, finished) = (&frames[0], &frames[1]);
        assert_eq!(started.data["phase"], "pruning", "first frame announces the prune");
        assert!(!started.done, "the started frame is not terminal");
        assert_eq!(finished.data["phase"], "pruned");
        assert!(finished.done, "the terminal frame carries done");
        assert!(finished.error.is_none(), "a success frame carries no error");
        let folders = finished.data["pruned"]["folders"].as_u64().unwrap_or(0);
        assert!(folders >= 1, "the terminal frame carries the prune counts: {finished:?}");
        assert_eq!(started.key, root_id.to_string());
        assert_eq!(finished.key, root_id.to_string());
    }

    #[tokio::test]
    async fn pruning_a_repository_broadcasts_started_then_done() {
        let state = crate::api::test_support::make_state().await;
        let (watch, _base, repo) = seed_root_with_repo(&state).await;
        let mut rx = state.event_tx.subscribe();

        let res = prune_path(State(state.clone()), Json(PruneBody { path: repo }))
            .await
            .expect("prune succeeds");
        assert_eq!(res.0["ok"], true);

        let frames = collect_prune_frames(&mut rx, watch).await;
        assert_prune_bracket(&frames, watch);
        let _ = state.pg.remove_watch_root(&watch).await;
    }

    #[tokio::test]
    async fn removing_a_root_broadcasts_started_then_done_after_the_row_goes() {
        let state = crate::api::test_support::make_state().await;
        let (watch, base, _repo) = seed_root_with_repo(&state).await;
        let mut rx = state.event_tx.subscribe();

        let res = delete_watch_root(
            State(state.clone()),
            Path(watch.to_string()),
            Query(RemoveRootQuery { repositories: Some("remove".to_string()) }),
        )
        .await
        .expect("root removal succeeds");
        assert_eq!(res.0["kept"], false);

        let frames = collect_prune_frames(&mut rx, watch).await;
        assert_prune_bracket(&frames, watch);
        assert_eq!(frames[0].data["path"], base, "the started frame names the root path");
        // Done fires only after BOTH the prune and the row removal succeed.
        assert!(
            state.pg.get_watch_root(&watch).await.expect("read root").is_none(),
            "the root row is gone by the time the done frame lands"
        );
    }
}
