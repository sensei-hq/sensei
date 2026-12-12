use super::query::{resolve_folder_id, resolve_scope_ids};

/// How many communities `get_communities` returns unless asked for more.
const COMMUNITIES_LIMIT: usize = 50;
use crate::api::state::AppState;
use axum::{extract::State, http::StatusCode, response::Json};
use sensei_model::util::json_uuid;
use sensei_store::pg_store::CallDirection;
use sensei_store::pg_store::SessionOutcomeRow;

// ── MCP Tool Proxy ──────────────────────────────────────────────────────────

/// Wrap a caller/callee list in an envelope that answers "does this symbol even
/// exist" and "is this list complete" alongside the list itself.
///
/// A bare `{"callers": []}` is three different answers wearing one shape, and an
/// assistant must act differently on each: the symbol is absent from the graph
/// (recheck the name/scope, or grep); the symbol exists and truly has no callers
/// (safe to delete); or the symbol exists and the graph holds `calls` edges it
/// could not resolve, so the list is INCOMPLETE and a grep is still owed. Only
/// `symbol.found` plus `coverage.unresolved` can distinguish them — a list
/// length cannot, which is why an empty list alone was never a usable answer.
///
/// `symbol.found = false` is a genuine not-found, never a masked failure: a DB
/// error on either read propagates as a 500 instead of degrading to "not found".
/// Split a call list into first-party targets and library targets.
///
/// `get_callees` answers "what does this depend on", and a call into a library
/// is not a dependency in the sense that question means. Interleaved, the
/// plumbing crowds out the answer: `scan_root`'s list carried `Ok`, `Err`,
/// `from`, `new`, `map_err`, `filter`, `and_then`, `unwrap_or_else` and `count`
/// alongside the real in-crate calls, in a list a reader scans by eye.
///
/// The split is read from `locality`, which `sensei.graph_nodes` already owns —
/// no new hardcoded name list, and none would work anyway: `new` is plumbing on
/// `Vec::new()` and meaningful on `PgStore::new()`, and a denylist keyed on the
/// bare name cannot tell those apart.
///
/// `unknown` stays with the first-party side deliberately. An unknown locality
/// means the edge had no target node to classify — a dependency that failed to
/// resolve, not a library call. Filing it under "library" would hide precisely
/// the gap `coverage.unresolved` exists to report.
fn partition_by_locality(
    list: Vec<serde_json::Value>,
) -> (Vec<serde_json::Value>, Vec<serde_json::Value>) {
    list.into_iter().partition(|h| h["locality"].as_str() != Some("external"))
}

async fn symbol_relation_envelope(
    state: &AppState,
    folder_ids: &[uuid::Uuid],
    name: &str,
    list_key: &str,
    list: Vec<serde_json::Value>,
) -> Result<serde_json::Value, StatusCode> {
    let direction =
        if list_key == "callers" { CallDirection::Incoming } else { CallDirection::Outgoing };

    let definitions = state.pg.symbol_definitions(folder_ids, name).await.map_err(|e| {
        tracing::warn!(error = %e, name, "mcp symbol_relation_envelope: symbol_definitions failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let (resolved, unresolved) =
        state.pg.call_coverage(folder_ids, name, direction).await.map_err(|e| {
            tracing::warn!(error = %e, name, "mcp symbol_relation_envelope: call_coverage failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    // Two integers say the list is incomplete; they cannot say what to do, so
    // the only next step they leave is "grep everything". The reason narrows
    // it — and it has been recorded on every unplaced edge all along.
    let why = state.pg.call_coverage_reasons(folder_ids, name, direction).await.map_err(|e| {
        tracing::warn!(error = %e, name, "mcp symbol_relation_envelope: call_coverage_reasons failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;

    // Library calls are reported in full, just not interleaved with the answer.
    // Nothing is dropped: `library_calls.count` is exact and the symbols are
    // listed, so a reader who wants them still has them.
    let (first_party, library) = partition_by_locality(list);

    Ok(serde_json::json!({
        "symbol": {
            "name":        name,
            "found":       !definitions.is_empty(),
            "defined_at":  definitions,
        },
        list_key: first_party,
        "library_calls": {
            "count":   library.len(),
            "symbols": library,
        },
        "coverage": {
            "resolved":   resolved,
            "unresolved": unresolved,
            // Spelled out so a reader does not have to infer the rule from two
            // integers: `complete` means every recorded edge was placed.
            "complete":   unresolved == 0,
            // WHY the missing ones are missing, most actionable first, each
            // with the prose from sensei.reason_codes. A `reason` of null is a
            // site recorded with no reason at all — reported as null rather
            // than guessed at.
            "why":        why,
        },
    }))
}

/// The scope a code read from `cwd` (or `branch`) would be served from,
/// without the read: what `use_checkout` resolves and pins.
pub(crate) async fn code_scope(
    State(state): State<AppState>,
    Json(params): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace = params["repoId"].as_str().unwrap_or("");
    let scope = code_scope_for_call(&state, "use_checkout", workspace, &params).await?;
    Ok(Json(serde_json::json!({ "scope": sensei_engine::code_read::envelope::scope_json(&scope) })))
}

pub(crate) async fn mcp_call_tool(
    State(state): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let tool = body["tool"].as_str().unwrap_or("");
    let params = &body["params"];
    let workspace = params["repoId"].as_str().unwrap_or("");
    // A code-graph read is served from the caller's checkout when the index
    // has it, and says so when it does not (`add-code-read-provenance`).
    // The scope, its checkout roots, and how long the read waited for a small
    // pending set (an edit just saved) to be indexed first.
    let code_scope = if sensei_bootstrap::tools::CODE_GRAPH_TOOLS.contains(&tool) {
        let scope = code_scope_for_call(&state, tool, workspace, params).await?;
        let roots = state.pg.checkout_roots(&scope.folder_ids).await.map_err(|e| {
            tracing::warn!(error = %e, tool, "mcp: checkout_roots failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        let waited = sensei_engine::tasks::index_report::await_pending(
            &state.task_queue,
            &roots,
            params["wait_ms"].as_u64(),
        )
        .await;
        Some((scope, roots, waited))
    } else {
        None
    };
    let repo_id = code_scope.as_ref().map_or(workspace, |(s, _, _)| s.served.as_str());
    let query =
        params["query"].as_str().or(params["q"].as_str()).or(params["name"].as_str()).unwrap_or("");

    let result = match tool {
        "search" => {
            // Delegate to the hybrid query path (lexical ILIKE + semantic
            // embedding NN, fused by RRF) so the MCP `search` tool ranks by BOTH
            // keyword AND concept relevance — not substring only. Fail-open: with
            // no query embedding it degrades to the lexical order. Previously this
            // arm was lexical-only, so a concept query that didn't share a
            // substring with any symbol name returned nothing (G4).
            let general = super::query::query_general(&state, query, repo_id).await?;
            serde_json::json!({
                "functions": general.get("functions").cloned().unwrap_or_else(|| serde_json::json!([])),
                "types":     general.get("types").cloned().unwrap_or_else(|| serde_json::json!([])),
            })
        }
        "context_pack" => {
            // Concept-level retrieval in one call: top hybrid hits + their code
            // snippets, so an assistant doesn't need a search then N file reads.
            super::query::context_pack(&state, query, repo_id).await?
        }
        "get_symbol" => {
            let ids = resolve_scope_ids(&state, repo_id).await?;
            let fns = if !ids.is_empty() {
                state.pg.search_functions_scoped(&ids, query).await.map_err(|e| { tracing::warn!(error = %e, tool, query, "mcp get_symbol: search_functions_scoped failed"); StatusCode::INTERNAL_SERVER_ERROR })?
            } else {
                vec![]
            };
            serde_json::json!({"results": fns})
        }
        // `get_callers` / `get_callees` report WHETHER THE SYMBOL EXISTS
        // alongside the list, because a bare `[]` conflates three different
        // answers an assistant must act on differently: the symbol is not in
        // the graph (check the spelling, or the scope, or fall back to grep);
        // the symbol exists and nothing calls it (safe to delete); the symbol
        // exists and the graph holds calls it could not resolve (the list is
        // INCOMPLETE — grep before concluding anything). `coverage.unresolved`
        // is the only honest way to say that third case; a list length cannot.
        "get_callers" => {
            let name = params["name"].as_str().unwrap_or(query);
            let ids = resolve_scope_ids(&state, repo_id).await?;
            let callers = state.pg.get_callers_by_name(repo_id, name).await.map_err(|e| { tracing::warn!(error = %e, repo_id, name, "mcp get_callers: get_callers_by_name failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
            symbol_relation_envelope(&state, &ids, name, "callers", callers).await?
        }
        "get_callees" => {
            let name = params["name"].as_str().unwrap_or(query);
            let ids = resolve_scope_ids(&state, repo_id).await?;
            let callees = state.pg.get_callees_by_name(repo_id, name).await.map_err(|e| { tracing::warn!(error = %e, repo_id, name, "mcp get_callees: get_callees_by_name failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
            symbol_relation_envelope(&state, &ids, name, "callees", callees).await?
        }
        // The blast radius, n hops out. `get_callers` answers one hop; a
        // refactor needs the transitive set, and needs to know where it stops
        // — `truncated` for the query's limit, `coverage.why` for the graph's.
        "get_impact" => {
            let name = params["name"].as_str().unwrap_or(query);
            let depth = params["depth"].as_i64().unwrap_or(2) as i32;
            let ids = resolve_scope_ids(&state, repo_id).await?;
            let radius = state.pg.impact_of_symbol(&ids, name, depth).await.map_err(|e| {
                tracing::warn!(error = %e, repo_id, name, "mcp get_impact: impact_of_symbol failed");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
            let definitions = state.pg.symbol_definitions(&ids, name).await.map_err(|e| {
                tracing::warn!(error = %e, name, "mcp get_impact: symbol_definitions failed");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
            let why = state
                .pg
                .call_coverage_reasons(&ids, name, CallDirection::Incoming)
                .await
                .map_err(|e| {
                    tracing::warn!(error = %e, name, "mcp get_impact: call_coverage_reasons failed");
                    StatusCode::INTERNAL_SERVER_ERROR
                })?;
            serde_json::json!({
                "symbol": { "name": name, "found": !definitions.is_empty(), "defined_at": definitions },
                "reached":   radius["reached"],
                "depth":     radius["depth"],
                "truncated": radius["truncated"],
                // The second half of the answer. A radius printed without it
                // reads as exact, and a reader refactors on a number that is
                // short by however many sites the ladder could not place.
                "boundary":  why,
            })
        }
        "get_file_tags" => {
            let tag = params["tag"].as_str().unwrap_or(query);
            let (files, total) = state.pg.get_files_by_tag(repo_id, tag).await.map_err(|e| { tracing::warn!(error = %e, repo_id, tag, "mcp get_file_tags: get_files_by_tag failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
            serde_json::json!({"files": files, "total": total})
        }
        "get_communities" => {
            // Communities are stored per-folder; aggregate across ALL scope folders
            // (#G5a — the single-folder resolve_folder_id missed the repo root's).
            let ids = resolve_scope_ids(&state, repo_id).await?;
            let mut communities = state.pg.list_communities_scoped(&ids).await.map_err(|e| { tracing::warn!(error = %e, repo_id, "mcp get_communities: list_communities_scoped failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
            // Largest first (the store's order); `limit` of them, with the total
            // beside them so the cut is visible.
            let total = communities.len();
            let limit = params["limit"]
                .as_str()
                .and_then(|l| l.parse::<usize>().ok())
                .or_else(|| params["limit"].as_u64().map(|l| l as usize))
                .unwrap_or(COMMUNITIES_LIMIT);
            communities.truncate(limit);
            serde_json::json!({"communities": communities, "total": total})
        }
        "get_doc_drift" => {
            let drift = state.pg.get_doc_drift(repo_id).await.map_err(|e| {
                tracing::warn!(error = %e, repo_id, "mcp get_doc_drift: get_doc_drift failed");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
            serde_json::json!({"drift": drift})
        }
        "search_lib_docs" => {
            let results = state.pg.search_library_pages(query).await.map_err(|e| { tracing::warn!(error = %e, query, "mcp search_lib_docs: search_library_pages failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
            serde_json::json!({ "query": query, "results": results })
        }
        "get_lib_docs" => {
            let name = params["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(query);
            let component = params["component"].as_str().filter(|s| !s.is_empty());
            // The asking folder, so the answer can be matched to the version
            // this workspace actually pins (02b S9). Absent, the latest is served
            // and no caveat is invented — there is no pin to miss.
            let folder = params["folder"].as_str().filter(|s| !s.is_empty());
            let docs = match state.pg.get_library_docs(name, component, folder).await {
                Ok(docs) => docs,
                Err(e) => {
                    tracing::warn!(error = %e, name, "mcp get_lib_docs: get_library_docs failed");
                    // In-band (#44): the tool channel agents read carries the
                    // remedy (ambiguity names its ecosystems) instead of a bare 500.
                    return Ok(Json(serde_json::json!({
                        "library": name,
                        "component": component,
                        "error": e.to_string(),
                    })));
                }
            };
            let pages = docs.pages;
            if pages.is_empty() {
                serde_json::json!({
                    "library": name,
                    "component": component,
                    "error": format!(
                        "No docs indexed for '{}'{}. Index it with add_library, or check the name/component.",
                        name,
                        component.map(|c| format!(" (component '{}')", c)).unwrap_or_default(),
                    ),
                })
            } else if component.is_some() {
                // Specific component → return its page content.
                serde_json::json!({
                    "library": name, "component": component, "pages": pages,
                    "version": docs.served_version, "pinned": docs.pinned_version,
                    // The S9 label. Present ONLY when the served docs describe
                    // a version this folder does not pin — an unlabelled
                    // wrong-version answer is the R4 failure.
                    "version_note": docs.version_note,
                })
            } else {
                // No component → the overview (null-component pages) + the list of
                // available components so the caller can drill in.
                let overview: Vec<_> =
                    pages.iter().filter(|p| p["component"].is_null()).cloned().collect();
                let components: Vec<_> = pages
                    .iter()
                    .filter_map(|p| p["component"].as_str().map(str::to_string))
                    .collect();
                serde_json::json!({
                    "library": name, "overview": overview, "components": components,
                    "version": docs.served_version, "pinned": docs.pinned_version,
                    "version_note": docs.version_note,
                })
            }
        }
        "list_workspaces" => {
            // Every workspace — the names the other tools' `workspace=` accepts.
            let workspaces = state.pg.list_workspaces_under(None).await.map_err(|e| {
                tracing::warn!(error = %e, "mcp list_workspaces: list_workspaces_under failed");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
            serde_json::json!({"workspaces": workspaces})
        }
        "create_session" => {
            let repo_id_str = params["repoId"].as_str().unwrap_or(query);
            let task = params["task"].as_str().unwrap_or("untitled");
            // Look up folder UUID from repo name
            let folder = state.pg.get_repo_by_name(repo_id_str).await.map_err(|e| { tracing::warn!(error = %e, repo_id = repo_id_str, "mcp create_session: get_repo_by_name failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
            if let Some(folder) = folder {
                if let Some(folder_id) = json_uuid(&folder["id"]) {
                    match state.pg.create_session(&folder_id, task, None).await {
                        Ok(session_id) => {
                            serde_json::json!({"ok": true, "sessionId": session_id.to_string()})
                        }
                        Err(e) => serde_json::json!({"error": e}),
                    }
                } else {
                    serde_json::json!({"error": "invalid folder id"})
                }
            } else {
                serde_json::json!({"error": "repo not found"})
            }
        }
        "update_session" => {
            let session_id_str = params["sessionId"].as_str().unwrap_or("");
            if let Ok(session_id) = uuid::Uuid::parse_str(session_id_str) {
                let outcome = params["outcome"].as_str().unwrap_or("completed");
                let ftr = outcome == "completed";
                let turns = params["turns"].as_i64().unwrap_or(0) as i32;
                let corrections = params["corrections"].as_i64().unwrap_or(0) as i32;
                // A failed write is a 500, not a fabricated `{"ok": true}`. summary +
                // tokensIn/tokensOut are persisted (were previously advertised but dropped).
                let summary = params["summary"].as_str().filter(|s| !s.is_empty());
                let tokens_in =
                    params["tokensIn"].as_str().and_then(|s| s.trim().parse::<i64>().ok());
                let tokens_out =
                    params["tokensOut"].as_str().and_then(|s| s.trim().parse::<i64>().ok());
                let found = state.pg.complete_session(&SessionOutcomeRow {
                    id: &session_id,
                    outcome,
                    ftr,
                    turns,
                    corrections,
                    summary,
                    tokens_in,
                    tokens_out,
                }).await.map_err(|e| { tracing::warn!(error = %e, %session_id, outcome, "mcp update_session: complete_session failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
                // A miss is said, never `ok` over an UPDATE of zero rows (#238).
                if found {
                    serde_json::json!({"ok": true})
                } else {
                    serde_json::json!({"error": "no such session — pass the session id your SessionStart context gave you"})
                }
            } else {
                serde_json::json!({"error": "invalid sessionId"})
            }
        }
        "add_library" => {
            let name = params["name"].as_str().unwrap_or("");
            let explicit_url = params["url"].as_str().unwrap_or("");
            let version = params["version"].as_str();
            if name.is_empty() {
                serde_json::json!({"error": "name required"})
            } else {
                // Resolve the ingestion target. An explicit `url` may be a local
                // directory path, a github.com tree URL, or a website llms URL —
                // classify it and store the matching source_type. If no url is
                // given, fall back to the auto-discovery probes.
                let (target, source_type): (Option<String>, &str) = if !explicit_url.is_empty() {
                    use sensei_indexer::lib_indexer::{LibSource, detect_lib_source};
                    let st = match detect_lib_source(explicit_url) {
                        LibSource::LocalDir(_) => "local",
                        LibSource::GitHubTree { .. } => "http",
                        LibSource::Website(_) => "llms.txt",
                    };
                    (Some(explicit_url.to_string()), st)
                } else {
                    (discover_lib_url(name, "").await, "llms.txt")
                };

                match target {
                    Some(url) => {
                        // Upsert the library record with the resolved source_type.
                        match state
                            .pg
                            .upsert_library(&sensei_store::pg_store::LibraryRow {
                                name,
                                ecosystem: "npm",
                                version,
                                description: None,
                                source_type: Some(source_type),
                                base_url: Some(&url),
                            })
                            .await
                        {
                            Ok(lib_id) => {
                                // Enqueue IndexLibrary task for async ingestion.
                                let task = sensei_engine::tasks::Task::new(
                                    sensei_engine::tasks::TaskKind::IndexLibrary,
                                    &lib_id.to_string(),
                                    name,
                                )
                                .with_url(&url);
                                let task_id = state.task_queue.enqueue(task).await;

                                serde_json::json!({
                                    "ok": true,
                                    "libName": name,
                                    "libId": lib_id.to_string(),
                                    "taskId": task_id,
                                    "url": url,
                                    "sourceType": source_type,
                                    "status": "indexing",
                                })
                            }
                            Err(e) => {
                                serde_json::json!({"error": format!("Failed to create library: {}", e)})
                            }
                        }
                    }
                    None => {
                        let clean = name.trim_start_matches('@').replace('/', "-");
                        serde_json::json!({
                            "error": format!(
                                "Could not find docs for '{}'. Tried common patterns ({}.com, .dev, .io, GitHub). Provide an explicit url (local dir, github tree URL, or website llms URL).",
                                name, clean
                            ),
                        })
                    }
                }
            }
        }
        "query" => {
            // Reuse unified query logic — delegate to POST /api/query handler
            serde_json::json!({"hint": "Use POST /api/query directly"})
        }
        "get_workspace_summary" => {
            let ids = resolve_scope_ids(&state, repo_id).await?;
            let (fns, types) = if !ids.is_empty() {
                let counts = state.pg.count_nodes_by_kind_scoped(&ids).await.map_err(|e| { tracing::warn!(error = %e, repo_id, "mcp get_workspace_summary: count_nodes_by_kind_scoped failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
                let f = counts.get("function").copied().unwrap_or(0)
                    + counts.get("method").copied().unwrap_or(0);
                let t = counts.get("class").copied().unwrap_or(0)
                    + counts.get("struct").copied().unwrap_or(0)
                    + counts.get("interface").copied().unwrap_or(0);
                (f, t)
            } else {
                (0, 0)
            };
            // Prefer workspace row for name/metadata; fall back to folder row.
            let workspace = match state.pg.get_workspace_by_name(repo_id).await
                .map_err(|e| { tracing::warn!(error = %e, repo_id, "mcp get_workspace_summary: get_workspace_by_name failed"); StatusCode::INTERNAL_SERVER_ERROR })?
            {
                Some(proj) => Some(proj),
                None => state.pg.get_repo_by_name(repo_id).await
                    .map_err(|e| { tracing::warn!(error = %e, repo_id, "mcp get_workspace_summary: get_repo_by_name fallback failed"); StatusCode::INTERNAL_SERVER_ERROR })?,
            };
            // How far to trust the graph tools, stated rather than inferred. A
            // symbol count says nothing about whether `get_callers` can answer:
            // an edge kind at 0% resolved means every lookup over it comes back
            // empty for reasons that have nothing to do with the code.
            let graph_health = if ids.is_empty() {
                serde_json::json!([])
            } else {
                let by_kind = state.pg.edge_resolution_by_kind(&ids).await.map_err(|e| { tracing::warn!(error = %e, repo_id, "mcp get_workspace_summary: edge_resolution_by_kind failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
                serde_json::Value::Array(
                    by_kind
                        .into_iter()
                        .map(|(kind, resolved, total)| {
                            serde_json::json!({
                                "kind":     kind,
                                "edges":    total,
                                "resolved": resolved,
                                // Integer percent — enough to decide "trust it"
                                // vs "grep first", without implying precision.
                                "resolved_pct": if total > 0 { resolved * 100 / total } else { 0 },
                            })
                        })
                        .collect(),
                )
            };
            serde_json::json!({
                "workspace": workspace,
                "functions": fns,
                "types": types,
                "graphHealth": graph_health,
                // What each language CAN do, derived from the adapter impls. Pairs
                // with graphHealth: that says how much of the graph resolved, this
                // says which languages are even capable of resolving. A repo that
                // is mostly Kotlin and a Kotlin adapter with no FQN support explain
                // a disappointing number far better than the number alone.
                "languageCapabilities": sensei_indexer::lang::capability_matrix(),
            })
        }
        "get_metrics" => {
            let folder = state.pg.get_repo_by_name(repo_id).await.map_err(|e| {
                tracing::warn!(error = %e, repo_id, "mcp get_metrics: get_repo_by_name failed");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
            if let Some(folder) = folder {
                if let Some(folder_id) = json_uuid(&folder["id"]) {
                    let sessions = state.pg.list_sessions_by_folder(&folder_id, 100).await.map_err(|e| { tracing::warn!(error = %e, %folder_id, "mcp get_metrics: list_sessions_by_folder failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
                    let session_count = sessions.len();
                    let completed = sessions
                        .iter()
                        .filter(|s| s["outcome"].as_str() == Some("completed"))
                        .count();
                    // FTR is store-backed (workspace_metrics, metric='ftr') — the SAME
                    // number the Phase-7 endpoints serve. Honest-absent (null) when
                    // the folder has no workspace or no ftr rows; NEVER a fabricated 0.
                    let ftr: Option<f64> = match json_uuid(&folder["workspace_id"]) {
                        Some(pid) => state.pg.get_workspace_ftr_rate(&pid).await.map_err(|e| { tracing::warn!(error = %e, repo_id, "mcp get_metrics: get_workspace_ftr_rate failed"); StatusCode::INTERNAL_SERVER_ERROR })?,
                        None => None,
                    };
                    serde_json::json!({
                        "workspace": repo_id,
                        "sessions": session_count,
                        "completed": completed,
                        "ftr": ftr,
                    })
                } else {
                    serde_json::json!({"error": "invalid folder id"})
                }
            } else {
                serde_json::json!({"error": "workspace not found"})
            }
        }
        "get_ftr_daily" => {
            let days = params["days"].as_i64().unwrap_or(14) as i32;
            let workspace_id = resolve_folder_id(&state, repo_id).await?;
            let data = state.pg.get_ftr_daily(workspace_id.as_ref(), days).await.map_err(|e| { tracing::warn!(error = %e, repo_id, days, "mcp get_ftr_daily: get_ftr_daily failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
            serde_json::json!({"ftr_daily": data})
        }
        "get_hotspots" => {
            let days = params["days"].as_i64().unwrap_or(7) as i32;
            if let Some(fid) = resolve_folder_id(&state, repo_id).await? {
                let data = state.pg.get_hotspots(&fid, days).await.map_err(|e| { tracing::warn!(error = %e, repo_id, days, "mcp get_hotspots: get_hotspots failed"); StatusCode::INTERNAL_SERVER_ERROR })?;
                serde_json::json!({"hotspots": data})
            } else {
                serde_json::json!({"hotspots": []})
            }
        }
        "get_quality_signals" => {
            if let Some(fid) = resolve_folder_id(&state, repo_id).await? {
                state.pg.get_quality_signals(&fid).await.map_err(|e| { tracing::warn!(error = %e, repo_id, "mcp get_quality_signals: get_quality_signals failed"); StatusCode::INTERNAL_SERVER_ERROR })?
            } else {
                serde_json::json!({"error": "workspace not found"})
            }
        }
        _ => serde_json::json!({"error": format!("Unknown tool: {}", tool)}),
    };

    let mut result = result;
    if let Some((scope, roots, waited)) = &code_scope {
        let found = read_found(tool, &result);
        if matches!(tool, "search" | "context_pack" | "get_symbol") {
            result["found"] = serde_json::json!(found);
        }
        let index = sensei_engine::tasks::index_report::index_report(
            &state.pg,
            &state.task_queue,
            scope,
            roots,
            &mut result,
            found,
        )
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, tool, "mcp: index_report failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        result["index"] = index;
        result["index"]["waited_ms"] = serde_json::json!(waited.as_millis() as u64);
    }
    Ok(Json(result))
}

/// The scope a code-graph call is served from. The caller's checkout is the
/// git root of its `cwd` when sent, else its `checkout`; `named` marks a
/// workspace the caller chose. An undiscovered checkout gets a scan queued.
async fn code_scope_for_call(
    state: &AppState,
    tool: &str,
    workspace: &str,
    params: &serde_json::Value,
) -> Result<sensei_engine::code_read::scope::CodeScope, StatusCode> {
    use sensei_engine::code_read::scope::{
        BranchPick, ScopeReason, checkout_for_branch, resolve_code_scope,
    };
    let cwd = params["cwd"].as_str().unwrap_or("");
    // A cwd that cannot be resolved is reported, not refused: the read is
    // served from the workspace and labelled with the reason.
    let (checkout, unreadable, in_no_checkout) = if cwd.is_empty() {
        (std::path::PathBuf::from(params["checkout"].as_str().unwrap_or("")), false, false)
    } else {
        match sensei_indexer::scan_logic::checkout_root(std::path::Path::new(cwd)) {
            Ok(Some(root)) => (root, false, false),
            Ok(None) => (std::path::PathBuf::new(), false, true),
            Err(e) => {
                tracing::warn!(error = %e, tool, cwd, "mcp: the caller's cwd cannot be resolved");
                (std::path::PathBuf::new(), true, false)
            }
        }
    };
    let fail = |what: &str, e: String| {
        tracing::warn!(error = %e, tool, "mcp: {what} failed");
        StatusCode::INTERNAL_SERVER_ERROR
    };
    // A branch is read through the checkout that has it checked out; when none
    // or several do, the read is served as the cwd says and labelled.
    let branch = params["branch"].as_str().filter(|b| !b.is_empty());
    let pick = match branch {
        Some(b) => Some(
            checkout_for_branch(&state.pg, workspace, &checkout, b)
                .await
                .map_err(|e| fail("checkout_for_branch", e))?,
        ),
        None => None,
    };
    let (checkout, from_branch) = match &pick {
        Some(BranchPick::One(path)) => (std::path::PathBuf::from(path), true),
        _ => (checkout, false),
    };
    // An explicit branch is asked for over a named workspace.
    let named = params["named"].as_bool().unwrap_or(false) && branch.is_none();
    let mut scope = resolve_code_scope(&state.pg, workspace, &checkout, named)
        .await
        .map_err(|e| fail("resolve_code_scope", e))?;
    scope.asked_branch = branch.map(str::to_string);
    match pick {
        Some(BranchPick::NotCheckedOut(all)) => {
            scope.matched = false;
            scope.reason = Some(ScopeReason::BranchNotCheckedOut);
            scope.checkouts = all;
        }
        Some(BranchPick::Ambiguous(several)) => {
            scope.matched = false;
            scope.reason = Some(ScopeReason::BranchAmbiguous);
            scope.checkouts = several;
        }
        _ => {}
    }
    if unreadable && !from_branch {
        scope.asked = cwd.to_string();
        scope.matched = false;
        scope.reason = Some(ScopeReason::CwdUnreadable);
    }
    // No checkout and no workspace: nothing is served, and the label says why
    // rather than calling a blank scope "unindexed".
    if in_no_checkout && workspace.is_empty() && !from_branch && scope.reason.is_none() {
        scope.asked = cwd.to_string();
        scope.matched = false;
        scope.reason = Some(ScopeReason::NoCheckout);
    }
    if scope.reason == Some(ScopeReason::CheckoutNotDiscovered) {
        let q = &state.task_queue;
        if !q.has_pending_kind_path(sensei_engine::tasks::TaskKind::ScanRoot, &scope.asked).await {
            q.enqueue(sensei_engine::tasks::Task::new(
                sensei_engine::tasks::TaskKind::ScanRoot,
                "",
                &scope.asked,
            ))
            .await;
        }
    }
    Ok(scope)
}

/// Whether a code-graph read found anything: the symbol for the relation
/// tools, any row for the searches.
fn read_found(tool: &str, result: &serde_json::Value) -> bool {
    let nonempty = |key: &str| result[key].as_array().is_some_and(|a| !a.is_empty());
    match tool {
        "search" => nonempty("functions") || nonempty("types"),
        "context_pack" => nonempty("items"),
        "get_symbol" => nonempty("results"),
        _ => result["symbol"]["found"].as_bool() == Some(true),
    }
}

/// Probe common URL patterns to find library documentation.
/// Returns the first URL that responds with content > 50 bytes.
async fn discover_lib_url(name: &str, explicit_url: &str) -> Option<String> {
    let urls: Vec<String> = if !explicit_url.is_empty() {
        vec![explicit_url.to_string()]
    } else {
        let clean = name.trim_start_matches('@').replace('/', "-");
        vec![
            format!("https://{}.com/llms.txt", clean),
            format!("https://{}.dev/llms.txt", clean),
            format!("https://{}.com/llms-full.txt", clean),
            format!("https://{}.io/llms.txt", clean),
            format!("https://www.{}.com/llms.txt", clean),
            format!("https://raw.githubusercontent.com/{name}/main/llms.txt"),
            format!("https://raw.githubusercontent.com/{name}/master/README.md"),
        ]
    };

    let timeout = if explicit_url.is_empty() { 5 } else { 15 };

    for url in &urls {
        if let Ok(content) =
            sensei_indexer::lib_indexer::fetch_lib_url_with_timeout(url, timeout).await
            && content.len() > 50
        {
            return Some(url.clone());
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `get_callees` answers "what does this depend on", and a library call is
    /// not a dependency in the sense the question means. Measured live on
    /// `scan_root`, the list interleaved real in-crate calls with `Ok`, `Err`,
    /// `from`, `new`, `map_err`, `filter`, `and_then`, `unwrap_or_else`,
    /// `count`, `to_string_lossy` and `as_secs_f64` — plumbing that crowds out
    /// the answer in a list a reader has to scan by eye.
    ///
    /// The graph already knows the difference: `locality` comes from
    /// `sensei.graph_nodes` and says `internal` for a first-party target and
    /// `external` for a library symbol. Partitioning on it needs no new
    /// hardcoded name list — and a denylist could not do this job anyway,
    /// because `new` is plumbing on `Vec::new()` and meaningful on
    /// `PgStore::new()`, which share a bare name.
    /// **MCP AMBIGUITY IS IN-BAND (#44).** `get_lib_docs` on a name two `get_lib_docs` on a name two
    /// ecosystems share answers `{"error": …}` naming both — the tool
    /// result channel agents read — not a bare 500.
    #[tokio::test]
    async fn mcp_get_lib_docs_names_ambiguous_ecosystems() {
        use std::sync::Arc;
        let pg = match sensei_store::pg_store::PgStore::connect_test().await {
            Ok(pg) => pg,
            Err(_) => return,
        };
        let state: crate::api::state::AppState = Arc::new(crate::api::state::SharedState {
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
        });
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
        let res = mcp_call_tool(
            State(state.clone()),
            Json(serde_json::json!({
                "tool": "get_lib_docs",
                "params": { "name": name },
            })),
        )
        .await;
        for id in ids {
            let _ = sqlx_core::query::query("DELETE FROM sensei.libraries WHERE id = $1")
                .bind(id)
                .execute(state.pg.pool())
                .await;
        }
        let Json(body) = res.expect("in-band answer, not Err(500)");
        let msg = body["error"].as_str().expect("in-band error names the remedy");
        assert!(msg.contains("cargo") && msg.contains("npm"), "{msg}");
    }

    #[test]
    fn library_calls_are_partitioned_out_of_the_dependency_list() {
        let hit = |name: &str, loc: &str| serde_json::json!({ "name": name, "locality": loc });
        let list = vec![
            hit("Ok", "external"),
            hit("folder_ids_for_root", "internal"),
            hit("map_err", "external"),
            hit("assign_repositories", "internal"),
            hit("some_unplaced_call", "unknown"),
        ];

        let (first_party, library) = partition_by_locality(list);

        assert_eq!(
            first_party.iter().filter_map(|h| h["name"].as_str()).collect::<Vec<_>>(),
            vec!["folder_ids_for_root", "assign_repositories", "some_unplaced_call"],
            "internal AND unknown stay in the dependency list — an unresolved call is a \
             dependency we failed to place, not a library call, and dropping it would hide \
             exactly the gap `coverage.unresolved` exists to report"
        );
        assert_eq!(
            library.iter().filter_map(|h| h["name"].as_str()).collect::<Vec<_>>(),
            vec!["Ok", "map_err"],
            "library calls are reported in full, just not interleaved"
        );
    }
}
