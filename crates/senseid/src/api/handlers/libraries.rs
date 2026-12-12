use crate::api::handlers::err;
use crate::api::state::AppState;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::Json,
};
use sensei_store::pg_store::LibraryLookupError;
use serde::Deserialize;

/// Map a library lookup failure to its HTTP shape (#44): ambiguity is a
/// client error with a remedy (409, ecosystems named); a lookup failure
/// is ours (500). One mapping — four call sites must not drift apart.
fn lookup_error(e: LibraryLookupError) -> (StatusCode, Json<serde_json::Value>) {
    let status = match &e {
        LibraryLookupError::Ambiguous { .. } => StatusCode::CONFLICT,
        LibraryLookupError::Db(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    err(status, e.to_string())
}

#[derive(Deserialize)]
pub(crate) struct LibsQuery {
    /// Scope to a single repo
    #[serde(rename = "repoId")]
    repo_id: Option<String>,
    /// Scope to repos in this solution
    #[serde(rename = "solutionId")]
    solution_id: Option<String>,
    /// Only return libs used by 2+ repos
    #[serde(default)]
    shared: Option<bool>,
}

/// GET /api/libs — query detected libraries.
///   ?repoId=X      — libs for a single repo (monorepo use case)
///   ?solutionId=X  — scope to repos in a solution
///   ?shared=true   — only libs used by 2+ repos
pub(crate) async fn list_libs(
    State(state): State<AppState>,
    Query(q): Query<LibsQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let scope_workspace = q.solution_id.as_deref().and_then(|s| uuid::Uuid::parse_str(s).ok());
    let min_repos: i64 = if q.shared.unwrap_or(false) { 2 } else { 1 };

    let libs = state
        .pg
        .list_libraries_with_usage(q.repo_id.as_deref(), scope_workspace.as_ref(), min_repos)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(serde_json::json!({
        "total": libs.len(),
        "libs": libs,
    })))
}

#[derive(Deserialize)]
pub(crate) struct ScanManifestsBody {
    /// Directory to look under — typically the dev root holding sibling library
    /// checkouts. `~` is NOT expanded here; the caller sends an absolute path.
    root: String,
}

/// `POST /api/libs/manifests/scan` — register every `sensei.library.json` under a
/// root: its skills, its agents, its declared packages, and where it was read from.
///
/// Decoupled from doc indexing on purpose. Manifest ingestion used to run only
/// inside `index_library`, and only when that task happened to carry a local-dir
/// source, so a library with a manifest but no local docs never got its skills —
/// and because nothing recorded `local_path`, nothing could ever re-read one.
/// MEASURED before this existed: rokkit 4 of 5 skills and 2 of 3 agents (both
/// missing files present on disk), dbd and kavach nothing at all, and
/// `libraries.local_path` empty on all 1,121 rows.
///
/// The library is keyed on the manifest's OWN `library` name, which is the name its
/// capabilities are addressed by. Its published packages become links so a workspace
/// depending on `@rokkit/ui` resolves to them.
///
/// A malformed or unreadable manifest is skipped and counted, never fatal: one bad
/// sibling must not stop the rest being registered. A DB failure IS fatal — a
/// partial success reported as a success is how this went unnoticed before.
pub(crate) async fn scan_manifests(
    State(state): State<AppState>,
    Json(body): Json<ScanManifestsBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let root = body.root.trim();
    if root.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let root_path = std::path::Path::new(root);
    if !root_path.is_dir() {
        return Err(StatusCode::NOT_FOUND);
    }

    let roots = sensei_indexer::libraries::find_manifests(
        root_path,
        sensei_indexer::libraries::MANIFEST_SCAN_DEPTH,
    );
    let mut registered = Vec::new();
    let mut skipped = 0u32;

    for lib_root in roots {
        // One read, which now carries the library name too — there is no second
        // reader to fall out of step with.
        let Some(m) = sensei_indexer::libraries::read_manifest(&lib_root) else {
            skipped += 1;
            continue;
        };

        // The local route's base_url IS the library root (LibSource::LocalDir).
        // Passing None here is what left kavach with local_path set, base_url
        // NULL, and no way for anything to find its docs.
        let root_str = lib_root.to_string_lossy().to_string();
        let lib_id = state
            .pg
            .upsert_library(&sensei_store::pg_store::LibraryRow {
                name: &m.library,
                ecosystem: "npm",
                version: None,
                description: None,
                source_type: Some("local"),
                base_url: Some(&root_str),
            })
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

        match sensei_engine::tasks::code_index::libraries::ingest_manifest_at(
            &state.pg, &lib_id, &lib_root,
        )
        .await
        {
            Some((ns, na, np)) => registered.push(serde_json::json!({
                "library": m.library,
                "path": root_str,
                "skills": ns,
                "agents": na,
                "packages": np,
            })),
            None => skipped += 1,
        }
    }

    Ok(Json(serde_json::json!({
        "root": root,
        "registered": registered.len(),
        "skipped": skipped,
        "libraries": registered,
    })))
}

#[derive(Deserialize)]
pub(crate) struct IndexLibBody {
    #[serde(rename = "libName")]
    lib_name: String,
    url: String,
    version: Option<String>,
}

pub(crate) async fn index_lib(
    State(state): State<AppState>,
    Json(body): Json<IndexLibBody>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    // Fetch content (async)
    let content = sensei_indexer::lib_indexer::fetch_lib_url(&body.url)
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;

    // Upsert library into PgStore
    let lib_id = state
        .pg
        .upsert_library(&sensei_store::pg_store::LibraryRow {
            name: &body.lib_name,
            ecosystem: "npm",
            version: body.version.as_deref(),
            description: Some(&content),
            source_type: Some("url"),
            base_url: Some(&body.url),
        })
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    Ok(Json(serde_json::json!({
        "ok": true,
        "libName": body.lib_name,
        "libId": lib_id.to_string(),
        "docsIndexed": 1,
        "sourceType": "url",
        "version": body.version,
    })))
}

#[derive(Deserialize)]
pub(crate) struct LibDocsQuery {
    q: Option<String>,
    component: Option<String>,
}

pub(crate) async fn search_lib_docs(
    State(state): State<AppState>,
    Query(q): Query<LibDocsQuery>,
) -> Result<Json<Vec<serde_json::Value>>, StatusCode> {
    // Search library DOC PAGES (what the app's Libraries screen expects), mirroring
    // the MCP search_lib_docs — was returning the LIBRARY LIST (all libraries) which
    // is a different shape. Empty query → empty, never a fabricated all-libraries dump.
    let query = q.q.unwrap_or_default();
    if query.trim().is_empty() {
        return Ok(Json(Vec::new()));
    }
    state
        .pg
        .search_library_pages(&query)
        .await
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

pub(crate) async fn get_lib_docs(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(q): Query<LibDocsQuery>,
) -> Result<Json<Vec<serde_json::Value>>, (StatusCode, Json<serde_json::Value>)> {
    // Return the library's DOC PAGES (optionally one component), mirroring the MCP
    // get_lib_docs — was returning bare library metadata and ignoring `component`.
    state
        .pg
        .get_library_pages(&name, q.component.as_deref().filter(|s| !s.is_empty()))
        .await
        .map(Json)
        .map_err(lookup_error)
}

// ── Library capabilities (workstream D) — skills/agents a library provides ──

/// GET /api/libs/{name}/skills — skills the library declares/generates.
pub(crate) async fn list_library_skills(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<Vec<serde_json::Value>>, (StatusCode, Json<serde_json::Value>)> {
    state.pg.list_library_skills(&name).await.map(Json).map_err(lookup_error)
}

/// GET /api/libs/{name}/skills/{focus} — one skill by topic. 404 on genuine miss.
pub(crate) async fn get_library_skill(
    State(state): State<AppState>,
    Path((name, focus)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    state.pg.get_library_skill(&name, &focus).await.map_err(lookup_error)?.map(Json).ok_or_else(
        || err(StatusCode::NOT_FOUND, format!("no skill '{focus}' in library '{name}'")),
    )
}

/// GET /api/libs/{name}/agents — review agents the library provides.
pub(crate) async fn list_library_agents(
    State(state): State<AppState>,
    Path(name): Path<String>,
) -> Result<Json<Vec<serde_json::Value>>, (StatusCode, Json<serde_json::Value>)> {
    state.pg.list_library_agents(&name).await.map(Json).map_err(lookup_error)
}

#[derive(Deserialize)]
pub(crate) struct DepVersionsQuery {
    #[serde(rename = "repoId")]
    repo_id: String,
}

pub(crate) async fn get_dep_versions(
    State(state): State<AppState>,
    Query(q): Query<DepVersionsQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let folder = state
        .pg
        .get_repo_by_name(&q.repo_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;

    let abs_path = folder["abs_path"].as_str().unwrap_or("");
    // Extract dependency versions from filesystem (no Store needed)
    let repo_path = std::path::Path::new(abs_path);
    if !repo_path.exists() {
        return Ok(Json(serde_json::json!([])));
    }

    // Read package.json / Cargo.toml for version info
    let mut deps = Vec::new();
    let pkg_json = repo_path.join("package.json");
    if pkg_json.exists()
        && let Ok(content) = std::fs::read_to_string(&pkg_json)
        && let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&content)
    {
        for section in &["dependencies", "devDependencies"] {
            if let Some(obj) = parsed.get(section).and_then(|v| v.as_object()) {
                for (name, ver) in obj {
                    deps.push(serde_json::json!({"name": name, "version": ver, "source": section}));
                }
            }
        }
    }
    Ok(Json(serde_json::json!(deps)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    async fn make_state() -> Option<AppState> {
        let pg = sensei_store::pg_store::PgStore::connect_test().await.ok()?;
        Some(Arc::new(crate::api::state::SharedState {
            task_queue: Arc::new(sensei_engine::tasks::queue::TaskQueue::new()),
            pg,
            gateway: sensei_engine::gateway_setup::init::init_gateway_test().await,
            event_tx: {
                let (tx, _) = tokio::sync::broadcast::channel(16);
                tx
            },
            breaker: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            toggles: Arc::new(sensei_engine::toggles::ToggleState::all_on_for_tests()),
            provisioning: None,
            diagrams: Arc::new(crate::api::diagram_cache::DiagramCache::new(
                crate::api::diagram_cache::DIAGRAM_CACHE_ENTRIES,
            )),
            trackers: Default::default(),
            streams: crate::api::stream::StreamHub::new(),
        }))
    }

    /// Two libraries sharing one bare name in two ecosystems (core
    /// libraries_tests.rs:654 template): returns (name, ids).
    async fn seed_ambiguous(state: &AppState) -> (String, Vec<uuid::Uuid>) {
        let name = format!("_test:shared-{}", uuid::Uuid::new_v4().simple());
        let mut ids = Vec::new();
        for ecosystem in ["cargo", "npm"] {
            ids.push(
                state
                    .pg
                    .upsert_library(&sensei_store::pg_store::LibraryRow {
                        name: &name,
                        ecosystem,
                        version: Some("1.0"),
                        description: None,
                        source_type: None,
                        base_url: None,
                    })
                    .await
                    .unwrap(),
            );
        }
        (name, ids)
    }

    async fn cleanup_ambiguous(state: &AppState, ids: Vec<uuid::Uuid>) {
        for id in ids {
            let _ = sqlx_core::query::query("DELETE FROM sensei.libraries WHERE id = $1")
                .bind(id)
                .execute(state.pg.pool())
                .await;
        }
    }

    /// **AN AMBIGUOUS NAME IS A 409 WITH THE REMEDY (#44).** Two
    /// ecosystems hold the name; the answer names both and the
    /// qualified form — never a bare 500.
    #[tokio::test]
    async fn an_ambiguous_bare_name_is_409_with_ecosystems() {
        let Some(state) = make_state().await else { return };
        let (name, ids) = seed_ambiguous(&state).await;
        let res = get_lib_docs(
            State(state.clone()),
            Path(name.clone()),
            Query(LibDocsQuery { q: None, component: None }),
        )
        .await;
        cleanup_ambiguous(&state, ids).await;
        let (status, Json(body)) = res.unwrap_err();
        assert_eq!(status, StatusCode::CONFLICT);
        let msg = body["error"].as_str().expect("error body");
        assert!(msg.contains("cargo") && msg.contains("npm") && msg.contains("cargo:"), "{msg}");
    }

    #[tokio::test]
    async fn a_qualified_name_resolves() {
        let Some(state) = make_state().await else { return };
        let (name, ids) = seed_ambiguous(&state).await;
        let res = get_lib_docs(
            State(state.clone()),
            Path(format!("cargo:{name}")),
            Query(LibDocsQuery { q: None, component: None }),
        )
        .await;
        cleanup_ambiguous(&state, ids).await;
        assert!(res.is_ok(), "qualified form resolves: {res:?}");
    }

    #[tokio::test]
    async fn a_genuine_miss_skill_still_404s() {
        let Some(state) = make_state().await else { return };
        let missing = format!("_test:no-such-{}", uuid::Uuid::new_v4().simple());
        let res =
            get_library_skill(State(state.clone()), Path((missing, "no-such-focus".into()))).await;
        let (status, _) = res.unwrap_err();
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
