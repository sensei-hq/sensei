use axum::{
    Router,
    http::StatusCode,
    response::Json,
    routing::{delete, get, patch, post, put},
};

use crate::api::state::AppState;

use crate::api::handlers::builds;
use crate::api::handlers::checker;
use crate::api::handlers::codebase;
use crate::api::handlers::config;
use crate::api::handlers::corrections;
use crate::api::handlers::diagrams;
use crate::api::handlers::dojo;
use crate::api::handlers::gateway;
use crate::api::handlers::gateway_chains;
use crate::api::handlers::gateway_image;
use crate::api::handlers::gateway_routers;
use crate::api::handlers::health;
use crate::api::handlers::identity;
use crate::api::handlers::instruments;
use crate::api::handlers::knowledge;
use crate::api::handlers::libraries;
use crate::api::handlers::logs;
use crate::api::handlers::mcp;
use crate::api::handlers::mcp_servers as mcp_servers_handler;
use crate::api::handlers::metrics;
use crate::api::handlers::model_provisioning;
use crate::api::handlers::observatory;
use crate::api::handlers::planner;
use crate::api::handlers::playbook;
use crate::api::handlers::preferences;
use crate::api::handlers::query;
use crate::api::handlers::review;
use crate::api::handlers::runs;
use crate::api::handlers::scan_events;
use crate::api::handlers::sessions;
use crate::api::handlers::share_review;
use crate::api::handlers::stance;
use crate::api::handlers::upgrades;
use crate::api::handlers::verdicts;
use crate::api::handlers::workflow;
use crate::api::handlers::workspace;
use crate::api::handlers::workspace_detail;

/// Tracker connection routes, guarded as one group.
fn tracker_routes() -> Router<AppState> {
    use crate::api::handlers::trackers;
    Router::new()
        .route(
            "/api/workspaces/{id}/trackers",
            get(trackers::list_trackers).post(trackers::connect_tracker),
        )
        .route(
            "/api/workspaces/{id}/trackers/{tracker}",
            delete(trackers::disconnect_tracker).patch(trackers::patch_tracker),
        )
        .route("/api/workspaces/{id}/trackers/{tracker}/sync", post(trackers::sync_tracker))
        .route(
            "/api/workspaces/{id}/trackers/{tracker}/fields",
            get(trackers::get_tracker_fields).put(trackers::put_tracker_fields),
        )
        .route("/api/workspaces/{id}/trackers/{tracker}/sprints", get(trackers::list_sprints))
        .route("/api/workspaces/{id}/trackers/{tracker}/tasks", get(trackers::list_tracker_tasks))
        .route(
            "/api/workspaces/{id}/trackers/{tracker}/sessions/unlinked",
            get(trackers::list_unlinked_sessions),
        )
        .route("/api/workspaces/{id}/trackers/{tracker}/backlog", get(trackers::get_backlog))
        .route("/api/workspaces/{id}/tracker-tasks/{key}", get(trackers::get_tracker_task))
        .route_layer(axum::middleware::from_fn(crate::api::origin_guard::local_caller_guard))
}

/// A workspace's SDLC metric settings (spec tracker-sdlc-metrics S1), guarded like
/// the tracker routes: the hourly rate is not for other origins to read.
fn metric_settings_routes() -> Router<AppState> {
    use crate::api::handlers::metric_settings;
    Router::new()
        .route(
            "/api/workspaces/{id}/metric-settings",
            get(metric_settings::get_metric_settings).put(metric_settings::put_metric_settings),
        )
        .route_layer(axum::middleware::from_fn(crate::api::origin_guard::local_caller_guard))
}

pub fn create_router(state: AppState) -> Router {
    let toggles = state.toggles.clone();
    Router::new()
        // Toggle states for nav gating (ungated itself — see toggles.rs).
        .route("/api/toggles/effective", get(crate::api::handlers::toggles::effective))
        // The add-ons the nav shows (relay spec E3); ungated, entitlement is per entry.
        .route("/api/addons", get(crate::api::handlers::addons::list))
        // Health
        .route("/health", get(health::health))
        .route("/api/health", get(health::health))
        // Cheap liveness for status/CLI probes (#102) — no component check.
        .route("/live", get(health::live))
        .route("/api/watcher/status", get(health::watcher_status))
        .route("/api/watcher/unregister", axum::routing::post(health::watcher_unregister))
        // Scan events (SSE)
        .route("/api/scan/events", get(scan_events::scan_events_sse))
        // Gateway
        .route("/api/gateway/status", get(gateway::gateway_status))
        .route("/api/gateway/infer", post(gateway::infer))
        .route("/api/gateway/embed", post(gateway::embed))
        .route("/api/gateway/consensus", post(gateway::consensus))
        .route("/api/gateway/routers", get(gateway_routers::list_routers))
        .route("/api/gateway/routers/{id}/providers", get(gateway_routers::router_providers))
        .route("/api/gateway/routers/{id}/models", get(gateway_routers::router_models))
        .route(
            "/api/gateway/routers/{id}/key",
            post(gateway_routers::set_router_key).delete(gateway_routers::clear_router_key),
        )
        .route("/api/gateway/routers/{id}/auth-mode", post(gateway_routers::set_router_auth_mode))
        .route("/api/gateway/models", get(gateway_routers::list_all_models))
        .route("/api/gateway/chains", get(gateway_chains::list_chains))
        .route("/api/gateway/chains/{id}/role", put(gateway_chains::set_chain_role))
        .route(
            "/api/gateway/chains/{id}/available-models",
            get(gateway_chains::list_available_models),
        )
        .route("/api/gateway/chains/{id}/models", post(gateway_chains::add_chain_model))
        .route(
            "/api/gateway/chains/{id}/models/{member_id}",
            delete(gateway_chains::remove_chain_model),
        )
        .route(
            "/api/gateway/chains/{id}/models/{member_id}/move",
            put(gateway_chains::move_chain_model),
        )
        .route("/api/gateway/image/generate", post(gateway_image::image_generate))
        // On-demand model provisioning: pull + coldboot a local GGUF chat model
        // behind the embedded-llama router. POST starts (or joins) a pull; GET
        // snapshots every tracked model's phase. Both degrade cleanly when the
        // daemon lacks the embedded engine (501 / empty list).
        .route("/api/gateway/models/provision/status", get(model_provisioning::provision_status))
        .route("/api/gateway/models/{id}/provision", post(model_provisioning::provision_model))
        // Repos (individual git repos)
        .route("/api/repos", get(workspace::list_repos).post(workspace::create_repo))
        .route("/api/repos/sync-frontmatter", post(workspace::sync_readme_frontmatter))
        .route("/api/repos/{repo_id}", put(workspace::update_repo).delete(workspace::delete_repo))
        .route("/api/repos/{repo_id}/tags", post(workspace::add_repo_tag))
        .route("/api/repos/{repo_id}/tags/{tag}", delete(workspace::remove_repo_tag))
        .route("/api/repos/{repo_id}/summary", get(observatory::workspace_summary))
        .route("/api/repos/{repo_id}/exclude", post(workspace::exclude_repo))
        // Exclusions live per watch root in `folders_to_watch.excluded` — set them
        // via PUT /api/scan/roots/{id} { excluded:[...] } (prunes added subtrees,
        // re-scans removed ones). No standalone /api/exclusions endpoint.
        // Workspaces (groups of 1+ repos)
        .route(
            "/api/workspaces",
            get(observatory::list_solutions).post(observatory::create_solution),
        )
        .route("/api/workspaces/merge", post(observatory::merge_workspaces))
        .route("/api/workspaces/{id}/repositories", post(observatory::link_repository))
        .route(
            "/api/workspaces/{id}/repositories/{repository_id}",
            delete(observatory::unlink_repository),
        )
        .route("/api/workspaces/{id}/issue-refs", get(observatory::workspace_issue_refs))
        .route(
            "/api/workspaces/{id}/candidate-repositories",
            get(observatory::candidate_repositories),
        )
        .route("/api/workspaces/{id}/group-together", post(observatory::group_workspace_together))
        .route("/api/workspace-proposals", get(observatory::list_workspace_proposals))
        .route("/api/workspace-proposals/{id}/accept", post(observatory::accept_workspace_proposal))
        .route(
            "/api/workspace-proposals/{id}/dismiss",
            post(observatory::dismiss_workspace_proposal),
        )
        .route(
            "/api/workspaces/{id}",
            get(observatory::get_solution)
                .put(observatory::update_solution)
                .delete(observatory::delete_solution),
        )
        .route(
            "/api/workspaces/{id}/repos",
            get(workspace_detail::get_workspace_repos).post(observatory::add_solution_repo),
        )
        .route("/api/workspaces/{id}/repos/{repo_id}", delete(observatory::remove_solution_repo))
        .route("/api/workspaces/{id}/diagrams/structure", get(diagrams::structure))
        .route("/api/workspaces/{id}/diagrams/codemap", get(diagrams::codemap))
        .route("/api/workspaces/{id}/diagrams/codemap/module", get(diagrams::codemap_module))
        .route("/api/workspaces/{id}/diagrams/codemap/file", get(diagrams::codemap_file))
        .route("/api/workspaces/{id}/diagrams/codemap/cochange", get(diagrams::codemap_cochange))
        .route(
            "/api/workspaces/{id}/diagrams/codemap/complexity",
            get(diagrams::codemap_complexity),
        )
        .route("/api/workspaces/{id}/diagrams/layering", get(diagrams::layering))
        .route("/api/workspaces/{id}/diagrams/zones", get(diagrams::zones))
        .route("/api/workspaces/{id}/diagrams/neighbourhood", get(diagrams::neighbourhood))
        .route("/api/workspaces/{id}/diagrams/schema", get(diagrams::schema))
        .route("/api/workspaces/{id}/tags", post(observatory::add_solution_tag))
        .route("/api/workspaces/{id}/tags/{tag}", delete(observatory::remove_solution_tag))
        // Git author identity for a folder + its owning workspace (MCP
        // get_user_for_workspace) — who is doing the work, resolved local→global.
        .route("/api/user", get(identity::get_user))
        // Effective behavioural stance for a folder (autonomy · sharing · review)
        // — HOW a run behaves, resolved on the sensei.scopes ladder for the git
        // user. Complements /api/knowledge/rules (WHAT a run may do).
        .route("/api/stance", get(stance::get_stance).post(stance::set_stance))
        // Workspace detail endpoints (multi-window)
        .route("/api/workspaces/{id}/ftr", get(workspace_detail::get_workspace_ftr))
        .route("/api/workspaces/{id}/icon", get(workspace_detail::get_workspace_icon))
        .route("/api/workspaces/{id}/overview", get(workspace_detail::get_workspace_overview))
        .route("/api/workspaces/{id}/drift", get(workspace_detail::get_workspace_drift))
        .route("/api/workspaces/{id}/drift/scan", post(workspace_detail::scan_workspace_doc_drift))
        .route("/api/workspaces/{id}/coverage/backfill", post(workspace_detail::coverage_backfill))
        .route("/api/workspaces/{id}/health", get(workspace_detail::get_workspace_health))
        .route("/api/workspaces/{id}/correlations", get(workspace_detail::get_metric_correlations))
        .route("/api/metrics/correlations", get(workspace_detail::get_portfolio_correlations))
        .route("/api/workspaces/{id}/patterns", get(workspace_detail::get_workspace_patterns))
        .route("/api/workspaces/{id}/libraries", get(workspace_detail::get_library_enablement))
        .route("/api/workspaces/{id}/instruments", get(workspace_detail::get_workspace_instruments))
        .route(
            "/api/workspaces/{id}/mcp-tool-stats",
            get(workspace_detail::get_workspace_mcp_tool_stats),
        )
        .route("/api/workspaces/{id}/services", get(workspace_detail::list_workspace_services))
        .route(
            "/api/workspaces/{id}/services/{service_id}/scope",
            put(workspace_detail::set_workspace_service_scope),
        )
        .route("/api/workspaces/{id}/memories", get(workspace_detail::get_workspace_memories))
        .route(
            "/api/workspaces/{id}/memory-batches",
            get(workspace_detail::list_memory_share_batches)
                .post(workspace_detail::create_memory_share_batch),
        )
        .route(
            "/api/workspaces/{id}/memory-batches/{batch_id}",
            put(workspace_detail::decide_memory_share_batch),
        )
        .route(
            "/api/workspaces/{id}/recommendations",
            get(workspace_detail::get_workspace_recommendations),
        )
        .route(
            "/api/workspaces/{id}/recommendations/{rec_id}/accept",
            post(workspace_detail::accept_workspace_recommendation),
        )
        .route(
            "/api/workspaces/{id}/recommendations/{rec_id}/reject",
            post(workspace_detail::reject_workspace_recommendation),
        )
        // P-A: rule-class accept that MATERIALIZES a governance rule (+ preview).
        .route(
            "/api/workspaces/{id}/recommendations/{rec_id}/preview",
            get(workspace_detail::preview_recommendation_materialization),
        )
        .route(
            "/api/workspaces/{id}/recommendations/{rec_id}/materialize",
            post(workspace_detail::materialize_recommendation),
        )
        .route(
            "/api/workspaces/{id}/recommendations/{rec_id}/snooze",
            post(workspace_detail::snooze_workspace_recommendation),
        )
        // TG5 · MCP get_ticket: read a ticket live and start work on it (D63).
        .route("/api/tickets/{key}/fetch", post(crate::api::handlers::tickets::fetch_ticket))
        .route("/api/workspaces/{id}/impact", get(workspace_detail::get_workspace_impact))
        .route(
            "/api/workspaces/{id}/impact-verdicts",
            get(workspace_detail::list_impact_verdicts)
                .post(workspace_detail::create_impact_verdict),
        )
        .route(
            "/api/workspaces/{id}/impact-verdicts/{verdict_id}",
            put(workspace_detail::decide_impact_verdict),
        )
        .route("/api/workspaces/{id}/sessions", get(workspace_detail::get_workspace_sessions))
        .route(
            "/api/workspaces/{id}/workspace-deps",
            get(workspace_detail::get_workspace_workspace_deps),
        )
        .route("/api/workspaces/{id}/commands", get(workspace_detail::get_folder_commands))
        // Metrics (Phase 7): latest-per-metric + trend + health for a workspace, and
        // one metric's series at a grain (?grain=daily|weekly|monthly|quarterly).
        .route("/api/workspaces/{id}/metrics", get(metrics::get_workspace_metrics))
        .route("/api/workspaces/{id}/metrics/{key}", get(metrics::get_workspace_metric_series))
        // Datapoint→sessions drill-down: the measurable sessions behind one daily
        // metric point (?day=YYYY-MM-DD).
        .route(
            "/api/workspaces/{id}/metrics/{key}/sessions",
            get(metrics::get_workspace_metric_day_sessions),
        )
        .route("/api/workspaces/{id}/tools", get(metrics::get_workspace_tools))
        // G10: user-scope capability→preferred-tool bias for get_commands.
        .route(
            "/api/preferences/commands",
            get(workspace_detail::get_command_preferences)
                .put(workspace_detail::set_command_preference),
        )
        .route(
            "/api/workspaces/{id}/library-version-conflicts",
            get(workspace_detail::get_workspace_library_version_conflicts),
        )
        // Observatory chart data
        .route("/api/observatory/ftr-daily", get(observatory::holistic_ftr_daily))
        .route("/api/observatory/tool-usage", get(observatory::tool_usage))
        .route("/api/observatory/tool-signals", get(observatory::tool_signals))
        .route("/api/observatory/tool-insights", get(observatory::tool_insights))
        .route("/api/observatory/model-effectiveness", get(observatory::model_effectiveness))
        .route("/api/observatory/today", get(observatory::observatory_today))
        .route("/api/observatory/ftr", get(observatory::observatory_ftr))
        .route("/api/insights", get(observatory::get_insights))
        .route("/api/workspaces/{id}/ftr-daily", get(observatory::workspace_ftr_daily))
        .route("/api/workspaces/{id}/hotspots", get(observatory::workspace_hotspots))
        .route("/api/workspaces/{id}/quality-signals", get(observatory::workspace_quality_signals))
        .route("/api/workspaces/{id}/maturity", get(observatory::workspace_maturity))
        .route("/api/corrections", get(corrections::list_corrections))
        .route("/api/workspaces/{id}/corrections", get(corrections::workspace_corrections))
        .route("/api/workspaces/{id}/teachings", get(observatory::workspace_teachings))
        .route("/api/libs/{id}/usage", get(observatory::library_usage))
        // Indexing
        .route("/api/index", post(workspace::index_repo))
        .route("/api/index/status", get(workspace::task_status))
        .route("/api/index/doctor", get(workspace::index_doctor))
        // Builds volume (issue #30): linked-state report + dry-run reclaim
        // plan, plus the manual one-pass triggers behind `sensei builds`.
        .route("/api/builds", get(builds::builds_status))
        .route("/api/builds/link", post(builds::builds_link))
        .route("/api/builds/reclaim", post(builds::builds_reclaim))
        // Workflow transport (#41/#42): config resolution, gated command
        // runs, approval adjudication, atomic issue/branch/worktree actions.
        .route("/api/workflow/config", get(workflow::get_workflow_config))
        .route("/api/workflow/run-command", post(workflow::run_command))
        .route("/api/workflow/approvals", get(workflow::list_approvals))
        .route("/api/workflow/approvals/{id}/decide", post(workflow::decide_approval))
        .route("/api/workflow/issues", post(workflow::ensure_issue))
        .route("/api/workflow/branch", post(workflow::ensure_branch))
        .route("/api/workflow/worktree", post(workflow::ensure_worktree))
        // Same stream as /api/tasks/progress, under the older name the app still
        // uses. One handler, two routes — it was previously two byte-identical
        // handler functions, which is a drift waiting to happen.
        .route("/api/index/progress", get(workspace::task_progress_sse))
        // dirty_status removed — task queue handles incremental
        .route("/api/index/errors", get(workspace::list_index_errors))
        .route("/api/index/errors/{repo_id}", get(workspace::list_repo_index_errors))
        // Task queue: aggregate status + the firehose of every task event.
        .route("/api/tasks/status", get(workspace::task_status))
        .route("/api/tasks/progress", get(workspace::task_progress_sse))
        // Following ONE queued task. Any endpoint that returns a taskId is only
        // half a contract without these — the caller would hold an id it cannot
        // resolve. Both answer from the durable `activity.task_executions` log,
        // so they work after the run and across a daemon restart; the firehose
        // above is live-only and tells a late subscriber nothing.
        // Dōjō sign-in (PKCE + loopback). The callback path must stay in
        // Supabase's additional_redirect_urls — it compares exact strings.
        .route("/api/auth/signin", post(crate::api::handlers::auth::signin))
        .route("/api/auth/callback", get(crate::api::handlers::auth::callback))
        .route("/api/auth/signout", post(crate::api::handlers::auth::signout))
        .route("/api/auth/status", get(crate::api::handlers::auth::status))
        .route("/api/auth/personas", get(crate::api::handlers::auth::personas))
        .route("/api/auth/personas/{label}/default", post(crate::api::handlers::auth::make_default))
        .route("/api/auth/keychain/approve", post(crate::api::handlers::auth::approve_keychain))
        .route("/api/auth/orgs", get(crate::api::handlers::auth::orgs))
        .route("/api/auth/teams", get(crate::api::handlers::auth::teams))
        .route("/api/auth/team-repos/{org}/{team}", get(crate::api::handlers::auth::team_repos))
        .route("/api/auth/connect-team", post(crate::api::handlers::auth::connect_team))
        .route("/api/tasks/kinds", get(crate::api::handlers::tasks::list_kinds))
        .route("/api/tasks/queue", get(crate::api::handlers::tasks::queue_listing))
        .route("/api/tasks/abandoned", get(crate::api::handlers::tasks::abandoned))
        .route("/api/tasks/failed", get(crate::api::handlers::tasks::failed))
        .route("/api/tasks/{id}", get(crate::api::handlers::tasks::get_task))
        .route("/api/tasks/{id}/events", get(crate::api::handlers::tasks::task_events))
        .route("/api/tasks/{id}/retry", post(crate::api::handlers::tasks::retry_task))
        .route("/api/tasks/waves", get(crate::api::handlers::tasks::waves_listing))
        // Operations alert dispositions: ack state that survives reloads.
        .route(
            "/api/ops/alerts/acks",
            get(crate::api::handlers::ops::list_alert_acks)
                .put(crate::api::handlers::ops::put_alert_ack),
        )
        // Background-task visibility (#96): the sensei.schedules table — what each
        // worker is, when it runs, and how its last pass went — plus editing it.
        .route("/api/tasks/scheduled", get(crate::api::handlers::scheduled_tasks::scheduled))
        .route(
            "/api/tasks/scheduled/{name}",
            axum::routing::patch(crate::api::handlers::scheduled_tasks::patch_scheduled),
        )
        .route(
            "/api/tasks/scheduled/{name}/log",
            get(crate::api::handlers::scheduled_tasks::scheduled_log),
        )
        // Repository sync (WP8, D46) — the app's switch, carried to the dōjō's
        // election. `{*repo_key}` is a WILDCARD: a repo_key is `host/org/repo`,
        // which a single dynamic segment cannot match.
        .route(
            "/api/repositories/{*repo_key}",
            axum::routing::patch(crate::api::handlers::repositories::patch_repository),
        )
        // Graph
        .route("/api/graph/nodes", get(codebase::graph_nodes))
        .route("/api/graph/functions", get(codebase::search_functions))
        .route("/api/graph/types", get(codebase::search_types))
        // What import edges ARE, by class — 81% of them point outside the codebase
        // and were being reported as unresolved.
        .route("/api/graph/imports", get(codebase::graph_imports))
        .route("/api/graph/callers", get(codebase::fn_callers))
        .route("/api/graph/callees", get(codebase::fn_callees))
        .route("/api/graph/files", get(codebase::files_by_tag))
        .route("/api/graph/communities", post(codebase::community_counts))
        .route("/api/graph/communities/info", get(codebase::community_info))
        .route("/api/graph/{repoId}/tree", get(codebase::graph_tree))
        .route("/api/graph/doc-drift", get(codebase::doc_drift))
        .route("/api/graph/call-flow", get(codebase::call_flow))
        // Workspace analysis
        .route("/api/workspaces/{id}/analyze", post(observatory::analyze_solution))
        .route("/api/workspaces/{id}/process/analyze", post(observatory::analyze_process))
        .route("/api/workspaces/{id}/backfill", post(observatory::backfill_workspace_sessions))
        .route("/api/transcripts/backfill", post(observatory::ingest_captures))
        // #218: reading an assistant's history is its own consent, per source.
        .route("/api/transcripts/consent", get(observatory::transcript_consent))
        .route("/api/transcripts/consent/{source}", put(observatory::set_transcript_consent))
        // Lossy export: rebuild JSONL from kept turns for files gone from disk.
        .route("/api/transcripts/export/{session}", get(observatory::transcript_export))
        .route("/api/transcripts/missing", get(observatory::transcripts_missing))
        .route("/api/metrics/backfill", post(observatory::backfill_metrics))
        .route("/api/workspaces/{id}/roles", get(observatory::solution_roles))
        // Folder mutations (setup wizard — Workspaces stage)
        .route("/api/folders/{id}", put(workspace::update_folder))
        // Manual rename repair — `sensei folder remap <old> <new>`
        .route("/api/folders/remap", post(workspace::remap_folder_endpoint))
        // Review-depth gate (E1) — classify a change's required review depth
        .route("/api/review/risk-class", post(review::risk_class))
        .route("/api/review/subagent-model", post(review::subagent_model))
        // Libraries
        .route("/api/libs", get(libraries::list_libs))
        .route("/api/libs/index", post(libraries::index_lib))
        // Register every sensei.library.json under a root — skills, agents,
        // declared packages, and the path it was read from. Decoupled from doc
        // indexing, which is what made manifests un-re-readable.
        .route("/api/libs/manifests/scan", post(libraries::scan_manifests))
        .route("/api/libs/docs", get(libraries::search_lib_docs))
        .route("/api/libs/{name}/docs", get(libraries::get_lib_docs))
        // Library-provided capabilities (workstream D)
        .route("/api/libs/{name}/skills", get(libraries::list_library_skills))
        .route("/api/libs/{name}/skills/{focus}", get(libraries::get_library_skill))
        .route("/api/libs/{name}/agents", get(libraries::list_library_agents))
        .route("/api/libs/versions", get(libraries::get_dep_versions))
        // Instruments (MCP registry — setup wizard Instruments stage)
        .route("/api/instruments", get(instruments::list_instruments))
        // Instruments Replay — tool-call usage verdicts (#90)
        .route("/api/instruments/verdicts/classify", post(verdicts::classify))
        .route("/api/instruments/verdicts", get(verdicts::list))
        .route("/api/instruments/verdicts/summary", get(verdicts::summary))
        // Instruments — discovered MCP servers (#84 T2 Slice A)
        .route(
            "/api/instruments/mcp-servers",
            get(mcp_servers_handler::list).post(mcp_servers_handler::register),
        )
        .route("/api/instruments/mcp-servers/{id}", delete(mcp_servers_handler::remove))
        .route("/api/instruments/mcp-servers/{id}/enabled", put(mcp_servers_handler::set_enabled))
        .route("/api/instruments/mcp-servers/{id}/tools", get(mcp_servers_handler::get_tools))
        .route("/api/instruments/mcp-servers/{id}/call", post(mcp_servers_handler::call))
        .route("/api/instruments/mcp-servers/refresh", post(mcp_servers_handler::refresh))
        .route("/api/instruments/tools-health", get(crate::api::handlers::tools_health::grid))
        .route("/api/instruments/tools/refresh", post(crate::api::handlers::tools_health::refresh))
        // Unified query (desktop/MCP)
        .route("/api/query", post(query::unified_query))
        // MCP tool proxy
        .route("/api/mcp/call", post(mcp::mcp_call_tool))
        .route("/api/code-scope", post(mcp::code_scope))
        // Marketplace install (legacy — prefer /api/install endpoints)
        .route("/api/marketplace/install", post(config::marketplace_install))
        // Assistants detection & configuration
        .route(
            "/api/assistants/detect",
            get(config::assistant_detect).post(config::assistant_sync_installs),
        )
        .route("/api/assistants/installs", get(config::assistant_installs))
        .route("/api/assistants/families", get(config::assistant_detect_families))
        .route("/api/assistants/configure", post(config::assistant_configure))
        .route("/api/assistants/upgrade", post(config::assistant_upgrade))
        .route("/api/assistants/remove", post(config::assistant_remove))
        .route("/api/assistants/health", get(config::assistants_health))
        .route("/api/assistants/auth", get(config::assistants_auth))
        .route("/api/assistants/auth-mode", post(config::set_assistant_auth_mode))
        .route("/api/cost/report", get(config::cost_report))
        .route("/api/assistants/resolve", post(config::assistants_resolve))
        // Installer — hooks, skills, commands, install/remove
        .route("/api/install", post(config::install_all))
        .route("/api/install/hooks", post(config::install_hooks))
        .route("/api/install/item", post(config::install_single_item))
        .route("/api/install/item/remove", post(config::remove_single_item))
        .route("/api/install/catalog", get(config::get_catalog))
        .route("/api/install/installed", get(config::list_installed_items))
        .route("/api/install/installed/{name}/enabled", put(config::set_installed_enabled))
        .route("/api/remove", post(config::remove_all))
        // Config (user preferences)
        .route("/api/config", get(config::get_config).put(config::set_config_handler))
        .route("/api/config/{key}", get(config::get_config_key).delete(config::delete_config_key))
        // Sessions
        .route("/api/sessions", get(sessions::get_sessions_stub).post(sessions::create_session))
        .route(
            "/api/sessions/{id}",
            get(sessions::get_session).put(sessions::update_session_handler),
        )
        .route("/api/sessions/{id}/tool-timeline", get(sessions::get_session_tool_timeline))
        .route("/api/sessions/{id}/replay", get(sessions::get_session_replay))
        // Relay runs (P3.2 observability + P3.8 run-control create)
        .route("/api/runs", get(runs::list_runs).post(runs::create_run))
        // Static segments before the `{id}` route so they aren't swallowed as an id.
        .route("/api/runs/pause", post(runs::pause_run))
        .route("/api/runs/plan", post(runs::register_plan))
        .route("/api/runs/{id}", get(runs::get_run))
        // Automated-run coordinator contract (AR-3): flip a task's state, mark the
        // run terminal. More specific than `/api/runs/{id}`, so ordering is safe.
        .route("/api/runs/{id}/tasks/{task_id}", post(runs::update_task_status))
        .route("/api/runs/{id}/outcome", post(runs::report_run_outcome))
        .route("/api/runs/{id}/nudges", get(runs::get_pending_nudges))
        // Front-door intake: axes -> playbook recommendation
        .route("/api/playbook/guide", get(playbook::get_intake_guide))
        .route("/api/playbook/recommend", post(playbook::recommend_playbook))
        // §9 learning loop: accept path + model-stats read
        .route("/api/playbook/rule-proposals", get(playbook::list_rule_proposals))
        .route("/api/playbook/rule/{id}/accept", post(playbook::accept_rule))
        .route("/api/playbook/model-stats", get(playbook::model_stats))
        // Patterns
        .route("/api/patterns/{workspace}/detect", post(codebase::detect_patterns))
        .route("/api/patterns/{workspace}", get(codebase::list_patterns))
        .route("/api/patterns/{workspace}/match", get(codebase::match_pattern_handler))
        .route("/api/patterns/{workspace}/for/{symbol}", get(codebase::pattern_for_symbol))
        .route("/api/patterns/{workspace}/duplicates", get(codebase::find_duplicates_handler))
        .route(
            "/api/patterns/{workspace}/conventions",
            get(codebase::workspace_conventions_handler),
        )
        // Hook event ingestion (from sensei-hook.ts)
        .route("/hook/event", post(sessions::ingest_hook_event))
        // Hook gate: a PreToolUse hook asks whether a tool may proceed; the
        // installed add-ons that decide are asked (relay spec E6). Fail-open.
        .route("/hook/gate", post(sessions::hook_gate))
        // Intake nudge hook (front-door intake plan, T5): non-blocking, informs
        // whether a session has no confirmed playbook run yet. Not wired to any
        // registered plugin hook by default — see marketplace/plugins/sensei/hooks.
        .route("/hook/nudge", post(sessions::hook_nudge))
        // Structured logging: POST ingests (CLI, MCP, app); GET reads for the
        // Observatory · Logs screen.
        .route("/api/logs", post(logs::ingest_log).get(logs::get_logs))
        // Metrics
        // Phase 7 registry catalog — static `registry` wins over the `{workspace}`
        // param below (matchit precedence, same as /api/runs/plan vs /{id}).
        .route("/api/metrics/registry", get(metrics::get_metrics_registry))
        // Per-(repository × metric) computation state + the reason vocabulary that
        // explains it. `?repo=` is required — the view cross-joins the catalogue, so
        // the whole estate is unbounded; `/summary` is the aggregated shape.
        .route("/api/metrics/status", get(metrics::get_metric_status))
        .route("/api/metrics/status/summary", get(metrics::get_metric_status_summary))
        .route("/api/reason-codes/{domain}", get(metrics::get_reason_codes))
        .route("/api/metrics/{workspace}", get(observatory::get_metrics))
        // Workflow state
        .route(
            "/api/state/{workspace}",
            get(sessions::get_workflow_state).put(sessions::update_workflow_state),
        )
        // Scan
        .route("/api/scan", post(workspace::scan_folder))
        .route("/api/scan/suggestions", get(workspace::scan_suggestions))
        .route("/api/scan/roots", get(workspace::scan_roots).post(workspace::add_watch_root))
        .route(
            "/api/scan/roots/{id}",
            put(workspace::update_watch_root).delete(workspace::delete_watch_root),
        )
        // #247: what stops syncing if a root goes, and the one pruner.
        .route("/api/scan/roots/{id}/repositories", get(workspace::root_repositories))
        .route("/api/scan/prune", post(workspace::prune_path))
        // Backfill embeddings for already-indexed nodes (EmbedNodes per folder)
        .route("/api/embed/backfill", post(workspace::backfill_embeddings))
        // Knowledge plane
        .route(
            "/api/knowledge/memories",
            get(knowledge::list_memories).post(knowledge::save_memory),
        )
        .route("/api/knowledge/memories/{id}", get(knowledge::get_memory))
        .route("/api/knowledge/memories/share", post(knowledge::share_memory))
        .route("/api/knowledge/memories/{id}/promote", post(knowledge::promote_memory))
        .route("/api/knowledge/memories/{id}/generalise", post(knowledge::generalise_memory))
        .route("/api/knowledge/memories/{id}/archive", post(knowledge::archive_memory))
        .route("/api/knowledge/memories/{id}/reinforce", post(knowledge::reinforce_memory))
        .route("/api/knowledge/memories/{id}/challenge", post(knowledge::challenge_memory))
        .route("/api/knowledge/memories/{id}/dismiss", post(knowledge::dismiss_memory))
        .route("/api/knowledge/memories/{id}/merge", post(knowledge::merge_memory))
        .route("/api/knowledge/promotion-candidates", get(knowledge::promotion_candidates))
        .route("/api/knowledge/proposals", post(knowledge::propose_memory))
        .route("/api/knowledge/proposals/{id}/accept", post(knowledge::accept_proposal))
        .route("/api/knowledge/proposals/{id}/reject", post(knowledge::reject_proposal))
        .route("/api/knowledge/outcomes", post(knowledge::record_outcomes))
        .route("/api/knowledge/memories/use-reports", post(knowledge::report_memory_use))
        .route("/api/knowledge/learnings", post(knowledge::report_learning))
        .route("/api/knowledge/context", get(knowledge::get_context))
        .route("/api/planner/generate", post(planner::generate_plan))
        .route("/api/checkers/run", post(checker::run_checkers))
        .route("/api/knowledge/rules", get(knowledge::get_rules))
        .route("/api/knowledge/refocus", get(knowledge::get_refocus))
        .route("/api/knowledge/constitution", get(knowledge::get_constitution))
        .route("/api/knowledge/rules/materialize", post(knowledge::materialize_rules))
        .route("/api/knowledge/rules/consolidate", post(knowledge::consolidate_rules))
        .route("/api/knowledge/rules/consolidated", get(knowledge::get_consolidated))
        .route(
            "/api/knowledge/rules/consolidate/{id}/approve",
            post(knowledge::approve_consolidated),
        )
        // Federation sources (Dōjō rules tenant path /v1/t/{origin}/{org}/rules)
        .route(
            "/api/knowledge/sources",
            get(knowledge::list_sources).post(knowledge::create_source),
        )
        .route("/api/knowledge/sources/{id}", delete(knowledge::delete_source))
        .route("/api/knowledge/sources/{id}/sync", post(knowledge::sync_source))
        .route("/api/knowledge/sources/{id}/status", get(knowledge::source_status))
        // Collective sharing preferences (Preferences → Sharing, C9)
        .route(
            "/api/preferences/collective",
            get(preferences::get_collective).put(preferences::put_collective),
        )
        // Dōjō connections (memberships)
        .route("/api/dojo/memberships", get(dojo::list_memberships))
        .route("/api/dojo/memberships/{id}/orgs", put(dojo::set_membership_orgs))
        .route("/api/dojo/metric-activation", patch(dojo::set_metric_activation))
        // The person's repositories as the dōjō rules on them (who may change each
        // one's sync) — what shows or hides the app's switch (WP8).
        .route("/api/dojo/repositories", get(crate::api::handlers::repositories::dojo_repositories))
        // When each entity last AGREED with the dōjō, and what went wrong where it
        // has not. `sensei.sync_state` had three writers and no reader.
        .route("/api/dojo/sync-state", get(dojo::sync_state))
        // R3 infer-at-detect auto-bind: suggestion (read-only) + confirm-bind
        .route("/api/workspaces/{id}/dojo-suggestion", get(dojo::workspace_binding_suggestion))
        .route("/api/workspaces/{id}/dojo-binding", post(dojo::bind_workspace_to_membership))
        // Dōjō upstream share review (C6)
        .route("/api/share-review/next-batch", get(share_review::next_batch))
        .route("/api/share-review/{batch}/publish", post(share_review::publish_batch))
        // Dōjō downstream inbox / upgrades (C7)
        .route("/api/upgrades", get(upgrades::list))
        .route("/api/upgrades/{id}/apply", post(upgrades::apply))
        .route("/api/upgrades/{id}/mute", post(upgrades::mute))
        .route("/api/upgrades/{id}/pin", post(upgrades::pin))
        // Stop
        .route("/stop", post(workspace::stop))
        // Tracker integrations (spec docs/spec/daemon/tracker-jira-linkage.md R8):
        // a route group behind the local-caller guard (foreign Origin / rebound Host → 403).
        .merge(tracker_routes())
        .merge(metric_settings_routes())
        .with_state(state)
        .layer(axum::middleware::from_fn(crate::api::origin_guard::caller_guard))
        // Outermost: the cheapest fail-closed check runs first (#549). The
        // degraded router deliberately has no toggle layer — it serves only
        // the health probes, which are ungated by design.
        .layer(axum::middleware::from_fn({
            let toggles = toggles.clone();
            move |req, next| {
                let toggles = toggles.clone();
                sensei_engine::toggles::run_guard(toggles, req, next)
            }
        }))
}

/// Build the **degraded-mode** router used when the daemon can boot but
/// can't connect to PostgreSQL.
///
/// The full router requires `AppState` (which carries `PgStore`); if the
/// connect fails we still want to keep the port open so the frontend's
/// health page can surface the failure rather than seeing connection
/// refused. This router:
///
///   * Serves `/health` and `/api/health` via the same probe as full mode
///     (`sensei_bootstrap::check`) — the DB component will report its
///     real state (not_ok with detail) on every poll.
///   * Returns 503 with a structured payload on every other route so a
///     misguided client (e.g. a wizard mid-step) sees a clear "daemon
///     degraded" error instead of confusing partial responses.
///
/// The daemon exits this mode only on restart — once DB is fixed and the
/// daemon comes back up, `start_server` takes the full-mode path.
/// What every route but health answers while degraded. The error is the one
/// from startup; the self-heal keeps retrying behind it and swaps the full
/// router in by itself, so no restart is asked for.
fn degraded_route_message(db_url: &str, error: &str) -> String {
    format!(
        "Daemon is running in degraded mode — PostgreSQL was unreachable at startup. URL: {db_url}. Error: {error}. It retries in the background and switches to full mode by itself once the database answers; no restart is needed."
    )
}

pub fn create_degraded_router(db_url: String, error: String) -> Router {
    let fallback_msg = degraded_route_message(&db_url, &error);
    Router::new()
        .route("/health", get(health::health))
        .route("/api/health", get(health::health))
        .route("/live", get(health::live))
        .fallback(move || {
            let msg = fallback_msg.clone();
            async move {
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(serde_json::json!({
                        "ok": false,
                        "reason": "db_unavailable",
                        "message": msg,
                    })),
                )
            }
        })
        .layer(axum::middleware::from_fn(crate::api::origin_guard::caller_guard))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::state::SharedState;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use sensei_engine::tasks::queue::TaskQueue;
    use sensei_engine::tasks::{Task, TaskKind};
    use sensei_store::pg_store::MetricRow;

    #[test]
    fn the_degraded_answer_says_the_daemon_recovers_by_itself() {
        let m = degraded_route_message("postgresql://localhost:5432/sensei", "pool timed out");
        assert!(m.contains("URL: postgresql://localhost:5432/sensei"), "{m}");
        assert!(m.contains("Error: pool timed out"), "{m}");
        assert!(m.contains("switches to full mode by itself"), "{m}");
        assert!(!m.contains("restart the daemon"), "{m}");
    }
    use sensei_store::pg_store::graph_seed::SeedGraph;
    use sensei_store::pg_store::{HookEventRow, MemoryRow};
    use std::sync::Arc;
    use tower::ServiceExt;

    async fn test_app() -> (Router, AppState) {
        test_app_with_toggles(std::sync::Arc::new(
            sensei_engine::toggles::ToggleState::all_on_for_tests(),
        ))
        .await
    }

    async fn test_app_with_toggles(
        toggles: std::sync::Arc<sensei_engine::toggles::ToggleState>,
    ) -> (Router, AppState) {
        let gateway = sensei_engine::gateway_setup::init::init_gateway_test().await;
        let (event_tx, _) = tokio::sync::broadcast::channel(256);
        let state = Arc::new(SharedState {
            task_queue: Arc::new(TaskQueue::new()),
            pg: sensei_store::pg_store::PgStore::connect_test().await.unwrap(),
            gateway,
            event_tx,
            breaker: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            toggles,
            provisioning: None,
            diagrams: std::sync::Arc::new(crate::api::diagram_cache::DiagramCache::new(
                crate::api::diagram_cache::DIAGRAM_CACHE_ENTRIES,
            )),
            trackers: Default::default(),
            streams: crate::api::stream::StreamHub::new(),
        });
        let router = create_router(state.clone());
        (router, state)
    }

    /// Toggle enforcement end to end (#549): with delivery-trackers off in
    /// a signed manifest, a tickets route 404s with the feature_disabled
    /// code while an ungated route serves.
    #[tokio::test]
    async fn off_module_routes_404_with_code_through_the_router() {
        use sensei_foundation::toggles::{ModuleState, ToggleManifest, sign_manifest};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("toggles.json");
        let sk = ed25519_dalek::SigningKey::from_bytes(&[11u8; 32]);
        let manifest = ToggleManifest {
            release: "v1".to_string(),
            modules: [("delivery-trackers".to_string(), ModuleState { state: "off".to_string() })]
                .into_iter()
                .collect(),
        };
        let signed = sign_manifest(&manifest, &sk, "k1");
        std::fs::write(&path, serde_json::to_string(&signed).unwrap()).unwrap();
        let toggles = std::sync::Arc::new(sensei_engine::toggles::ToggleState::load(
            &path,
            &sk.verifying_key(),
        ));
        let (app, _) = test_app_with_toggles(toggles).await;
        let (status, body) = req(app.clone(), "GET", "/api/tickets/ABC-1/fetch", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert_eq!(body["code"], "feature_disabled");
        assert_eq!(body["module"], "delivery-trackers");
        assert_eq!(body["upgrade"], "pro");
    }

    /// Worktree overlay phase 2, end to end through `/api/mcp/call`: a symbol
    /// in the main checkout and in a linked worktree comes back ONCE — from the
    /// main checkout by default, from the worktree when the request's checkout
    /// is that worktree.
    ///
    /// Mutation that must break this test: ignore `params.checkout` in
    /// `mcp_call_tool` — the worktree session reads the main checkout's copy.
    #[tokio::test]
    async fn a_code_search_reads_one_checkout_and_follows_a_worktree_cwd() {
        use sensei_store::pg_store::test_support::{seed_node, seed_repo_folder};
        let (app, state) = test_app().await;
        let pg = &state.pg;
        let uid = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
        let workspace = format!("_test:wtsearch:{uid}");
        let wid = pg.create_workspace(&workspace, None, None).await.unwrap();
        let base = format!("/_test/wtsearch_{uid}");
        let watch = pg
            .add_watch_root(&base, &format!("wtsearch_{uid}"), &serde_json::json!([]))
            .await
            .unwrap();
        let store = format!("{base}/main/.git");
        let main = seed_repo_folder(pg, &watch, &format!("wsmain_{uid}"), &format!("{base}/main"))
            .await
            .unwrap();
        pg.set_folder_workspace(&main, &wid, "main", None).await.unwrap();
        pg.set_folder_git_common_dir(&main, &store).await.unwrap();
        let repository = pg.repository_id_for_folder(&main).await.unwrap().unwrap();
        let lane_abs = format!("{base}/lanes/lane");
        let lane = pg.upsert_repo(&watch, &format!("wslane_{uid}"), &lane_abs).await.unwrap();
        pg.link_folder_to_repository(&lane, &repository).await.unwrap();
        pg.set_folder_git_common_dir(&lane, &store).await.unwrap();

        let symbol = format!("wtprobe_{uid}");
        seed_node(pg, &main, "function", &symbol, "src/main_side.rs", None, None, Some(1), Some(2))
            .await
            .unwrap();
        seed_node(pg, &lane, "function", &symbol, "src/lane_side.rs", None, None, Some(1), Some(2))
            .await
            .unwrap();

        let call = |checkout: Option<&str>| {
            let mut params = serde_json::json!({"repoId": workspace, "query": symbol, "q": symbol});
            if let Some(c) = checkout {
                params["checkout"] = serde_json::json!(c);
            }
            serde_json::json!({"tool": "search", "params": params})
        };
        let (st, body) = req(app.clone(), "POST", "/api/mcp/call", Some(call(None))).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let text = body.to_string();
        assert!(
            text.contains("main_side.rs") && !text.contains("lane_side.rs"),
            "default reads the main checkout: {text}"
        );

        let (st, body) =
            req(app.clone(), "POST", "/api/mcp/call", Some(call(Some(&lane_abs)))).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let text = body.to_string();
        assert!(
            text.contains("lane_side.rs") && !text.contains("main_side.rs"),
            "worktree cwd reads the worktree: {text}"
        );

        sqlx_core::query::query("DELETE FROM sensei.folders WHERE root_id = $1")
            .bind(watch)
            .execute(pg.pool())
            .await
            .ok();
        pg.delete_workspace(&wid).await.ok();
    }

    /// `add-code-read-provenance`: every code-graph tool says which checkout and
    /// branch answered, what the index has not processed, and tags each row.
    ///
    /// Mutation that must break this test: drop the `index` block from any one
    /// tool arm, or skip `annotate` — that tool's rows go back to a bare path.
    #[tokio::test]
    async fn every_code_read_names_its_checkout_branch_and_pending_files() {
        use sensei_store::pg_store::test_support::{seed_file, seed_node, seed_repo_folder};
        let (app, state) = test_app().await;
        let pg = &state.pg;
        let uid = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
        let workspace = format!("_test:prov:{uid}");
        let wid = pg.create_workspace(&workspace, None, None).await.unwrap();
        let base = format!("/_test/prov_{uid}");
        let watch =
            pg.add_watch_root(&base, &format!("prov_{uid}"), &serde_json::json!([])).await.unwrap();
        let store = format!("{base}/main/.git");
        let main = seed_repo_folder(pg, &watch, &format!("pvmain_{uid}"), &format!("{base}/main"))
            .await
            .unwrap();
        pg.set_folder_workspace(&main, &wid, "main", None).await.unwrap();
        pg.set_folder_git_common_dir(&main, &store).await.unwrap();
        let repository = pg.repository_id_for_folder(&main).await.unwrap().unwrap();
        let lane_abs = format!("{base}/lanes/lane");
        let lane = pg.upsert_repo(&watch, &format!("pvlane_{uid}"), &lane_abs).await.unwrap();
        pg.link_folder_to_repository(&lane, &repository).await.unwrap();
        pg.set_folder_git_common_dir(&lane, &store).await.unwrap();
        pg.set_folder_branch(&lane, "fix/x").await.unwrap();

        let symbol = format!("provprobe_{uid}");
        seed_node(pg, &lane, "function", &symbol, "src/lane.rs", None, None, Some(1), Some(2))
            .await
            .unwrap();
        pg.mark_file_parsed(&lane, "src/lane.rs").await.unwrap();
        seed_file(pg, &lane, "src/waiting.rs").await.unwrap();

        let call = |tool: &str, query: &str, checkout: &str| {
            serde_json::json!({"tool": tool, "params": {
                "repoId": workspace, "query": query, "q": query, "name": query, "checkout": checkout,
                "wait_ms": 0,
            }})
        };
        for tool in sensei_bootstrap::tools::CODE_GRAPH_TOOLS {
            let (st, body) =
                req(app.clone(), "POST", "/api/mcp/call", Some(call(tool, &symbol, &lane_abs)))
                    .await;
            assert_eq!(st, StatusCode::OK, "{tool}: {body}");
            let index = &body["index"];
            assert_eq!(index["scope"]["checkout"], lane_abs.as_str(), "{tool}: {body}");
            assert_eq!(index["scope"]["branch"], "fix/x", "{tool}");
            assert_eq!(index["scope"]["match"], true, "{tool}");
            assert_eq!(index["state"], "indexing", "{tool}: one file awaits a parse");
            assert_eq!(index["pending"]["files"], serde_json::json!(["src/waiting.rs"]), "{tool}");
            assert!(index["waited_ms"].is_u64(), "{tool}: how long it waited is reported");
        }

        let (_, search) =
            req(app.clone(), "POST", "/api/mcp/call", Some(call("search", &symbol, &lane_abs)))
                .await;
        assert_eq!(search["found"], true);
        assert_eq!(search["functions"][0]["checkout"], lane_abs.as_str(), "{search}");
        assert_eq!(search["functions"][0]["branch"], "fix/x");
        let (_, impact) =
            req(app.clone(), "POST", "/api/mcp/call", Some(call("get_impact", &symbol, &lane_abs)))
                .await;
        assert_eq!(impact["symbol"]["defined_at"][0]["branch"], "fix/x", "{impact}");

        let (_, missing) = req(
            app.clone(),
            "POST",
            "/api/mcp/call",
            Some(call("search", &format!("nothing_{uid}"), &lane_abs)),
        )
        .await;
        assert_eq!(missing["found"], false);
        assert_eq!(missing["index"]["absent_is_unproven"], true, "{missing}");

        // A checkout under the watch root that no scan registered yet: labelled,
        // and a scan of it is queued.
        let fresh = format!("{base}/lanes/fresh");
        let (st, body) =
            req(app.clone(), "POST", "/api/mcp/call", Some(call("search", &symbol, &fresh))).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["index"]["scope"]["match"], false, "{body}");
        assert_eq!(body["index"]["scope"]["reason"], "checkout_not_discovered");
        assert!(
            state
                .task_queue
                .has_pending_kind_path(sensei_engine::tasks::TaskKind::ScanRoot, &fresh)
                .await,
            "a scan of the undiscovered checkout is queued"
        );

        // A cwd that is gone (a worktree removed mid-session) still reads,
        // labelled — never a 400 that takes every code read down with it.
        let gone = serde_json::json!({"tool": "search", "params": {
            "repoId": workspace, "query": symbol, "q": symbol, "wait_ms": 0,
            "cwd": format!("{base}/lanes/removed/src"),
        }});
        let (st, body) = req(app.clone(), "POST", "/api/mcp/call", Some(gone)).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["index"]["scope"]["match"], false, "{body}");
        assert_eq!(body["index"]["scope"]["reason"], "cwd_unreadable");
        assert_eq!(body["index"]["scope"]["asked"], format!("{base}/lanes/removed/src"));

        // A `branch` reads the checkout that has it, wherever the caller is.
        let on_branch = |branch: &str| {
            serde_json::json!({"tool": "search", "params": {
                "repoId": workspace, "query": symbol, "q": symbol, "wait_ms": 0, "branch": branch,
            }})
        };
        let (st, body) = req(app.clone(), "POST", "/api/mcp/call", Some(on_branch("fix/x"))).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["index"]["scope"]["checkout"], lane_abs.as_str(), "{body}");
        assert_eq!(body["index"]["scope"]["match"], true, "{body}");
        assert_eq!(body["found"], true, "the symbol only the worktree has");

        let (st, body) = req(app.clone(), "POST", "/api/mcp/call", Some(on_branch("nope"))).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let scope = &body["index"]["scope"];
        assert_eq!(scope["match"], false, "{body}");
        assert_eq!(scope["reason"], "branch_not_checked_out", "{body}");
        assert_eq!(scope["asked_branch"], "nope");
        let listed: Vec<&str> = scope["checkouts"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["path"].as_str())
            .collect();
        assert!(listed.contains(&lane_abs.as_str()), "{body}");

        // The scope alone, without a read: what `use_checkout` pins.
        let ask = serde_json::json!({ "repoId": workspace, "branch": "fix/x" });
        let (st, body) = req(app.clone(), "POST", "/api/code-scope", Some(ask)).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["scope"]["checkout"], lane_abs.as_str(), "{body}");
        assert_eq!(body["scope"]["branch"], "fix/x");
        assert_eq!(body["scope"]["match"], true);

        sqlx_core::query::query("DELETE FROM sensei.folders WHERE root_id = $1")
            .bind(watch)
            .execute(pg.pool())
            .await
            .ok();
        pg.remove_watch_root(&watch).await.ok();
        pg.delete_workspace(&wid).await.ok();
    }

    /// A session started in a folder that is no checkout (a parent of several
    /// repositories) with no workspace named: nothing is searched, and the
    /// answer says so and why, instead of calling a blank scope "unindexed".
    ///
    /// Mutation that must break this test: drop the `no_checkout` labelling —
    /// the block goes back to `asked: ""`, `match: true`, `state: unindexed`.
    #[tokio::test]
    async fn a_cwd_in_no_checkout_with_no_workspace_says_nothing_was_searched() {
        let (app, _state) = test_app().await;
        let tmp = tempfile::tempdir().unwrap();
        let cwd = std::fs::canonicalize(tmp.path()).unwrap().to_string_lossy().into_owned();
        let call = serde_json::json!({"tool": "search", "params": {
            "query": "anything", "q": "anything", "wait_ms": 0, "cwd": cwd,
        }});
        let (st, body) = req(app, "POST", "/api/mcp/call", Some(call)).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let scope = &body["index"]["scope"];
        assert_eq!(scope["asked"], cwd.as_str(), "{body}");
        assert_eq!(scope["match"], false, "{body}");
        assert_eq!(scope["reason"], "no_checkout", "{body}");
        assert!(scope["fix"].as_str().unwrap().contains("workspace"), "{body}");
        assert_eq!(body["index"]["absent_is_unproven"], true);
    }

    /// #188: the watchdog's abandonments are readable as a class — per day and
    /// kind, with the worst offenders named — and a window that is not a
    /// positive number of days is refused, not quietly read as some default.
    #[tokio::test]
    async fn the_watchdog_abandonments_are_served_per_day_with_the_worst_named() {
        let (app, state) = test_app().await;
        let kind = sensei_engine::tasks::TaskKind::ProcessFile;
        let message =
            sensei_engine::tasks::executor::watchdog_message(&kind, 3, kind.watchdog_timeout());
        let id = state
            .pg
            .start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
                task_id: 3,
                parent_task_id: None,
                task_kind: &kind.to_string(),
                folder_path: "/repo",
                path: "src/slow.rs",
                retry_number: 0,
                retried_from: None,
            })
            .await
            .unwrap();
        state.pg.fail_task_execution(&id, 180_000, &message).await.unwrap();

        let get = |uri: &str| {
            Request::builder()
                .uri(uri)
                .header("host", "127.0.0.1:7744")
                .body(Body::empty())
                .unwrap()
        };
        let resp = app.clone().oneshot(get("/api/tasks/abandoned?days=7")).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["days"], 7);
        assert_eq!(body["by_day"][0]["task_kind"], "process_file", "{body}");
        assert_eq!(body["by_day"][0]["count"], 1, "{body}");
        assert_eq!(body["worst"][0]["path"], "src/slow.rs", "{body}");

        for bad in ["/api/tasks/abandoned?days=0", "/api/tasks/abandoned?days=-3"] {
            let status = app.clone().oneshot(get(bad)).await.unwrap().status();
            assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
        }
    }

    /// #334: the router itself refuses a write from a foreign page: the exact
    /// request that once added a watch root from `http://127.0.0.1:5180`, and a
    /// write to a path no route serves (the guard covers every route).
    #[tokio::test]
    async fn the_router_refuses_writes_from_a_foreign_page() {
        let (app, state) = test_app().await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_string_lossy().to_string();
        for uri in ["/api/scan/roots", "/api/no-such-write"] {
            let request = Request::builder()
                .method("POST")
                .uri(uri)
                .header("host", "127.0.0.1:7744")
                .header("origin", "http://127.0.0.1:5180")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::json!({ "path": path }).to_string()))
                .unwrap();
            let status = app.clone().oneshot(request).await.unwrap().status();
            assert_eq!(status, StatusCode::FORBIDDEN, "{uri}");
        }
        let roots = state.pg.list_watch_roots().await.unwrap();
        assert!(roots.iter().all(|r| r["path"] != path.as_str()), "nothing was added");

        // A foreign page's preflight is not granted, so a browser never sends it.
        let preflight = Request::builder()
            .method("OPTIONS")
            .uri("/api/scan/roots")
            .header("host", "127.0.0.1:7744")
            .header("origin", "https://evil.example")
            .header("access-control-request-method", "POST")
            .body(Body::empty())
            .unwrap();
        let answer = crate::api::server::with_cors(create_router(state.clone()))
            .oneshot(preflight)
            .await
            .unwrap();
        assert!(answer.headers().get("access-control-allow-origin").is_none());
    }

    /// The Playground runs a tool through the server itself (stdio
    /// `tools/call`), so it shows what an assistant gets: the result, the
    /// tool's own `isError`, and how long it took. A server that cannot be
    /// started is an error the caller sees, not an empty result.
    #[tokio::test]
    async fn a_tool_runs_through_its_mcp_server() {
        let (app, state) = test_app().await;
        let (command, args) = sensei_engine::tool_discovery::mcp_probe::fake::server();
        let key = format!("fake-{}", uuid::Uuid::new_v4().simple());
        let server = |command: &'static str| sensei_store::pg_store::McpServerRow {
            acp_family: "claude",
            mcp_key: "",
            workspace_id: None,
            config_source: "/tmp/fake-mcp.json",
            command,
            args: &serde_json::Value::Null,
            env: &serde_json::Value::Null,
        };
        let args = serde_json::json!(args);
        let env = serde_json::json!({});
        let id = state
            .pg
            .upsert_mcp_server(&sensei_store::pg_store::McpServerRow {
                mcp_key: &key,
                command: &command,
                args: &args,
                env: &env,
                ..server("")
            })
            .await
            .unwrap();
        let uri = format!("/api/instruments/mcp-servers/{id}/call");

        let call = |x: i64| serde_json::json!({"tool": "echo", "arguments": {"x": x}});
        let (st, body) = req(app.clone(), "POST", &uri, Some(call(1))).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["result"]["content"][0]["text"], "echoed");
        assert_eq!(body["isError"], false);
        assert!(body["duration_ms"].is_u64(), "{body}");

        let (st, body) = req(app.clone(), "POST", &uri, Some(call(2))).await;
        assert_eq!(st, StatusCode::OK, "a tool error is the tool's answer");
        assert_eq!(body["isError"], true, "{body}");

        let gone_key = format!("gone-{}", uuid::Uuid::new_v4().simple());
        let gone = state
            .pg
            .upsert_mcp_server(&sensei_store::pg_store::McpServerRow {
                mcp_key: &gone_key,
                args: &env,
                env: &env,
                ..server("definitely_not_a_real_binary_xyz_88")
            })
            .await
            .unwrap();
        let (st, body) = req(
            app.clone(),
            "POST",
            &format!("/api/instruments/mcp-servers/{gone}/call"),
            Some(call(1)),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_GATEWAY, "{body}");
        assert!(body["error"].as_str().unwrap().contains("spawn failed"), "{body}");

        let (st, _) = req(
            app,
            "POST",
            &format!("/api/instruments/mcp-servers/{}/call", uuid::Uuid::new_v4()),
            Some(call(1)),
        )
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    /// A large workspace has thousands of communities, most of a node or two;
    /// all of them was half a megabyte no assistant could read. The largest
    /// come first, `limit` of them (50 unless asked), with the total beside
    /// them so the cut is visible.
    #[tokio::test]
    async fn communities_come_largest_first_with_the_total() {
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4();
        let (ws, fid) =
            sensei_store::pg_store::test_support::seed_metrics_workspace_folder(&state.pg, &uniq)
                .await;
        let name = state.pg.get_workspace(&ws).await.unwrap().unwrap()["name"]
            .as_str()
            .unwrap()
            .to_string();
        for i in 0..60 {
            sqlx_core::query::query(
                "INSERT INTO inference.communities(folder_id, community_id, label, node_count) VALUES($1, $2, $3, $2)",
            )
            .bind(fid)
            .bind(i)
            .bind(format!("c{i}"))
            .execute(state.pg.pool())
            .await
            .unwrap();
        }
        let call = |limit: Option<&str>| {
            let mut params = serde_json::json!({"repoId": name});
            if let Some(l) = limit {
                params["limit"] = serde_json::json!(l);
            }
            serde_json::json!({"tool": "get_communities", "params": params})
        };
        let (st, body) = req(app.clone(), "POST", "/api/mcp/call", Some(call(None))).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let sizes: Vec<i64> = body["communities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["node_count"].as_i64().unwrap())
            .collect();
        assert_eq!(sizes, (10..60).rev().collect::<Vec<_>>());
        assert_eq!(body["total"], 60);

        let (_, body) = req(app.clone(), "POST", "/api/mcp/call", Some(call(Some("3")))).await;
        assert_eq!(body["communities"].as_array().map(Vec::len), Some(3), "{body}");

        sensei_store::pg_store::test_support::cleanup_metrics_fixture(
            &state.pg,
            &ws,
            Some(&fid),
            &[],
        )
        .await;
    }

    /// Nudges for a run the daemon has no record of: a 404 that names the run,
    /// so an assistant reads why, not a bare status.
    #[tokio::test]
    async fn nudges_for_an_unknown_run_say_so() {
        let (app, _) = test_app().await;
        let run = uuid::Uuid::new_v4();
        let (st, body) = req(app.clone(), "GET", &format!("/api/runs/{run}/nudges"), None).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{body}");
        assert!(body["error"].as_str().unwrap_or_default().contains(&run.to_string()), "{body}");
        let (st, body) = req(app, "GET", "/api/runs/not-a-uuid/nudges", None).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{body}");
        assert!(body["error"].as_str().is_some(), "{body}");
    }

    /// The files under a tag are capped (an assistant reads the answer whole),
    /// and the total rides beside them so the cut is visible, not silent.
    #[tokio::test]
    async fn files_by_tag_say_how_many_there_are() {
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4();
        let (ws, fid) =
            sensei_store::pg_store::test_support::seed_metrics_workspace_folder(&state.pg, &uniq)
                .await;
        for i in 0..201 {
            sensei_store::pg_store::test_support::seed_file(
                &state.pg,
                &fid,
                &format!("src/routes/r{i:03}/+page.svelte"),
            )
            .await
            .unwrap();
        }
        sqlx_core::query::query("UPDATE sensei.files SET tags = '{route}' WHERE folder_id = $1")
            .bind(fid)
            .execute(state.pg.pool())
            .await
            .unwrap();
        let name = state.pg.get_workspace(&ws).await.unwrap().unwrap()["name"]
            .as_str()
            .unwrap()
            .to_string();
        let call = serde_json::json!({"tool": "get_file_tags", "params": {"repoId": name, "tag": "route"}});
        let (st, body) = req(app.clone(), "POST", "/api/mcp/call", Some(call)).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["files"].as_array().map(Vec::len), Some(200));
        assert_eq!(body["total"], 201, "{}", body["total"]);
        sensei_store::pg_store::test_support::cleanup_metrics_fixture(
            &state.pg,
            &ws,
            Some(&fid),
            &[],
        )
        .await;
    }

    /// `?watched=true` lists only the workspaces with a folder under a root
    /// that is being watched — what a tool can run in (user, 2026-10-27: the
    /// Playground offered 133, of which 4 are watched).
    #[tokio::test]
    async fn the_watched_workspaces_are_those_under_a_watched_root() {
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4();
        let (watched, fid) =
            sensei_store::pg_store::test_support::seed_metrics_workspace_folder(&state.pg, &uniq)
                .await;
        let orphan =
            state.pg.create_workspace(&format!("_test:orphan:{uniq}"), None, None).await.unwrap();
        let (st, body) = req(app.clone(), "GET", "/api/workspaces?watched=true", None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let ids: Vec<&str> =
            body.as_array().unwrap().iter().filter_map(|w| w["id"].as_str()).collect();
        assert!(ids.contains(&watched.to_string().as_str()), "the watched workspace is listed");
        assert!(
            !ids.contains(&orphan.to_string().as_str()),
            "a workspace with no watched root is not"
        );
        sensei_store::pg_store::test_support::cleanup_metrics_fixture(
            &state.pg,
            &watched,
            Some(&fid),
            &[],
        )
        .await;
        state.pg.delete_workspace(&orphan).await.unwrap();
    }

    /// Make default: the identity becomes the default the list reports; an
    /// identity this machine does not have is a 404 (user, 2026-10-27).
    #[tokio::test]
    async fn make_default_makes_the_identity_the_default() {
        let (app, state) = test_app().await;
        let label = format!("_test:mkdef-{}", uuid::Uuid::new_v4().simple());
        state.pg.upsert_persona(&label, true).await.unwrap();
        let (st, body) =
            req(app.clone(), "POST", &format!("/api/auth/personas/{label}/default"), None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let (_, list) = req(app.clone(), "GET", "/api/auth/personas", None).await;
        assert_eq!(list["default"], label.as_str(), "{list}");
        let (st, _) =
            req(app.clone(), "POST", "/api/auth/personas/_test:no-such/default", None).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        sqlx_core::query::query("DELETE FROM sensei.personas WHERE label = $1")
            .bind(&label)
            .execute(state.pg.pool())
            .await
            .unwrap();
    }

    /// get_duplicates answers what qlty's scan found, stored at HEAD — not a
    /// similarity search run per question (over 200s on sensei; the MCP gives
    /// up at 30s). Largest first, with the total and how many repositories
    /// were measured.
    #[tokio::test]
    async fn duplicates_are_the_scans_groups() {
        use sensei_model::qlty::{DuplicateGroup, FileComplexity, Span};
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4();
        let (ws, fid) =
            sensei_store::pg_store::test_support::seed_metrics_workspace_folder(&state.pg, &uniq)
                .await;
        let (repo,): (uuid::Uuid,) =
            sqlx_core::query_as::query_as("SELECT repository_id FROM sensei.folders WHERE id = $1")
                .bind(fid)
                .fetch_one(state.pg.pool())
                .await
                .unwrap();
        state
            .pg
            .replace_file_complexity(
                &repo,
                "s",
                &[("a.rs".to_string(), FileComplexity::default())].into(),
            )
            .await
            .unwrap();
        let copies = vec![
            Span { path: "src/a.rs".into(), start: 1, end: 9 },
            Span { path: "src/b.rs".into(), start: 3, end: 11 },
        ];
        state
            .pg
            .replace_duplicates(
                &repo,
                "s",
                &[DuplicateGroup {
                    hash: "h".into(),
                    identical: true,
                    mass: 70.0,
                    lines: 9,
                    copies,
                }],
            )
            .await
            .unwrap();
        let (st, body) =
            req(app.clone(), "GET", &format!("/api/patterns/{ws}/duplicates"), None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["total"], 1, "{body}");
        assert_eq!(body["repositories_measured"], 1, "{body}");
        assert_eq!(body["duplicates"][0]["copies"][1]["path"], "src/b.rs", "{body}");
        sensei_store::pg_store::test_support::cleanup_metrics_fixture(
            &state.pg,
            &ws,
            Some(&fid),
            &[],
        )
        .await;
    }

    /// A workspace's conventions count ITS files, by their repo-relative paths.
    #[tokio::test]
    async fn conventions_count_the_workspaces_files() {
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4();
        let (ws, fid) =
            sensei_store::pg_store::test_support::seed_metrics_workspace_folder(&state.pg, &uniq)
                .await;
        for path in ["src/a.rs", "src/b.rs", "ui/App.svelte"] {
            sensei_store::pg_store::test_support::seed_file(&state.pg, &fid, path).await.unwrap();
        }
        let (st, body) =
            req(app.clone(), "GET", &format!("/api/patterns/{ws}/conventions"), None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["structure"]["file_count"], 3, "{body}");
        assert_eq!(body["structure"]["languages"]["rust"], 2, "{body}");
        sensei_store::pg_store::test_support::cleanup_metrics_fixture(
            &state.pg,
            &ws,
            Some(&fid),
            &[],
        )
        .await;
    }

    /// A workspace the daemon does not know is a 404 on every pattern read —
    /// not an empty answer that reads as "this workspace has none".
    #[tokio::test]
    async fn the_pattern_reads_refuse_an_unknown_workspace() {
        let (app, _) = test_app().await;
        let ws = format!("no-such-{}", uuid::Uuid::new_v4().simple());
        for path in ["match?description=x", "for/codemap", "duplicates", "conventions"] {
            let (st, body) =
                req(app.clone(), "GET", &format!("/api/patterns/{ws}/{path}"), None).await;
            assert_eq!(st, StatusCode::NOT_FOUND, "{path}: {body}");
        }
    }

    /// A recommendation it cannot make is refused, saying why — never a 200
    /// whose body is an error a caller reads as a recommendation. An axis value
    /// the recommender does not know is named, with the values it does.
    #[tokio::test]
    async fn a_playbook_recommendation_it_cannot_make_is_refused() {
        let (app, _) = test_app().await;
        let ask = |body: serde_json::Value| {
            req(app.clone(), "POST", "/api/playbook/recommend", Some(body))
        };

        let (st, body) = ask(serde_json::json!({
            "lifecycle": "stable", "intent": "fix a bug", "risk": "low", "workspace": "sensei", "preview": true
        }))
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{body}");
        let said = body["error"].as_str().unwrap_or_default();
        assert!(
            said.contains("intent") && said.contains("fix a bug") && said.contains("enhancement"),
            "{body}"
        );

        let (st, body) = ask(serde_json::json!({"workspace": "sensei", "preview": true})).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{body}");

        let (st, body) =
            ask(serde_json::json!({"lifecycle": "stable", "intent": "bug", "risk": "low", "preview": true})).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "no workspace: {body}");

        let (st, body) = ask(serde_json::json!({
            "lifecycle": "stable", "intent": "bug", "risk": "low", "preview": true,
            "workspace": format!("no-such-{}", uuid::Uuid::new_v4().simple())
        }))
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{body}");
    }

    /// A tool that takes no workspace answers about the folder its server runs
    /// in, as it does for an assistant working in a repository. So a Playground
    /// call made for a workspace runs the server in that workspace's root; a
    /// workspace with no root on record is refused, not run from somewhere else.
    #[tokio::test]
    async fn a_tool_runs_in_the_workspace_it_is_called_for() {
        let (app, state) = test_app().await;
        let (command, args) = sensei_engine::tool_discovery::mcp_probe::fake::cwd_server();
        let key = format!("cwd-{}", uuid::Uuid::new_v4().simple());
        let args = serde_json::json!(args);
        let env = serde_json::json!({});
        let id = state
            .pg
            .upsert_mcp_server(&sensei_store::pg_store::McpServerRow {
                acp_family: "claude",
                mcp_key: &key,
                workspace_id: None,
                config_source: "/tmp/fake-mcp.json",
                command: &command,
                args: &args,
                env: &env,
            })
            .await
            .unwrap();
        let uri = format!("/api/instruments/mcp-servers/{id}/call");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().to_string_lossy().to_string();
        let uniq = uuid::Uuid::new_v4();
        let (ws, fid) =
            sensei_store::pg_store::test_support::seed_workspace_folder_at(&state.pg, &uniq, &root)
                .await;

        let call = |ws: uuid::Uuid| serde_json::json!({"tool": "where", "arguments": {}, "workspace_id": ws});
        let (st, body) = req(app.clone(), "POST", &uri, Some(call(ws))).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["result"]["content"][0]["text"], root.as_str());

        let rootless =
            state.pg.create_workspace(&format!("_test:rootless:{uniq}"), None, None).await.unwrap();
        let (st, body) = req(app.clone(), "POST", &uri, Some(call(rootless))).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{body}");

        sensei_store::pg_store::test_support::cleanup_metrics_fixture(
            &state.pg,
            &ws,
            Some(&fid),
            &[],
        )
        .await;
        state.pg.delete_workspace(&rootless).await.unwrap();
    }

    /// #343: a server registered by hand is listed, inspected and run like a
    /// discovered one; the discovery prune never removes it (no config file
    /// will ever name it); a second registration under its name is refused, not
    /// an overwrite; and only a hand-registered server can be removed here.
    #[tokio::test]
    async fn a_hand_registered_mcp_server_is_listed_run_and_kept() {
        let (app, state) = test_app().await;
        let (command, args) = sensei_engine::tool_discovery::mcp_probe::fake::server();
        let name = format!("manual-{}", uuid::Uuid::new_v4().simple());
        let body = serde_json::json!({"name": name, "command": command, "args": args, "env": {}});

        let (st, made) =
            req(app.clone(), "POST", "/api/instruments/mcp-servers", Some(body.clone())).await;
        assert_eq!(st, StatusCode::OK, "{made}");
        let id = made["id"].as_str().unwrap().to_string();
        let (st, _) = req(app.clone(), "POST", "/api/instruments/mcp-servers", Some(body)).await;
        assert_eq!(st, StatusCode::CONFLICT, "a name already registered is not overwritten");

        let (_, list) = req(app.clone(), "GET", "/api/instruments/mcp-servers", None).await;
        let row =
            list["servers"].as_array().unwrap().iter().find(|s| s["id"] == id.as_str()).cloned();
        assert_eq!(
            row.as_ref().map(|r| r["acp_family"].clone()),
            Some(serde_json::json!("manual"))
        );

        let call = serde_json::json!({"tool": "echo", "arguments": {"x": 1}});
        let (st, ran) = req(
            app.clone(),
            "POST",
            &format!("/api/instruments/mcp-servers/{id}/call"),
            Some(call),
        )
        .await;
        assert_eq!(
            (st, ran["result"]["content"][0]["text"].clone()),
            (StatusCode::OK, serde_json::json!("echoed"))
        );

        state
            .pg
            .prune_stale_mcp_servers(chrono::Utc::now() + chrono::Duration::days(1))
            .await
            .unwrap();
        let (_, list) = req(app.clone(), "GET", "/api/instruments/mcp-servers", None).await;
        assert!(
            list["servers"].as_array().unwrap().iter().any(|s| s["id"] == id.as_str()),
            "the discovery prune keeps a hand-registered server"
        );

        let found = state
            .pg
            .upsert_mcp_server(&sensei_store::pg_store::McpServerRow {
                acp_family: "claude",
                mcp_key: &format!("found-{}", uuid::Uuid::new_v4().simple()),
                workspace_id: None,
                config_source: "/tmp/found.json",
                command: "npx",
                args: &serde_json::json!([]),
                env: &serde_json::json!({}),
            })
            .await
            .unwrap();
        let (st, _) =
            req(app.clone(), "DELETE", &format!("/api/instruments/mcp-servers/{found}"), None)
                .await;
        assert_eq!(st, StatusCode::CONFLICT, "a discovered server is its config file's to remove");
        let (st, _) =
            req(app.clone(), "DELETE", &format!("/api/instruments/mcp-servers/{id}"), None).await;
        assert_eq!(st, StatusCode::OK);
        let (st, _) = req(app, "DELETE", &format!("/api/instruments/mcp-servers/{id}"), None).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    /// A workspace with two modules, `{pkg}/alpha` calling `{pkg}/beta`; alpha
    /// also has a test file.
    async fn seed_two_modules(state: &AppState) -> (uuid::Uuid, String, uuid::Uuid) {
        use sensei_store::pg_store::graph_seed::SeedGraph;
        let uniq = uuid::Uuid::new_v4();
        let (pid, fid) =
            sensei_store::pg_store::test_support::seed_metrics_workspace_folder(&state.pg, &uniq)
                .await;
        let pkg = format!("cm{}", uniq.simple());
        let def = |file: &'static str| sensei_store::pg_store::FqnDef {
            file_path: file,
            signature: None,
            line_start: Some(1),
            line_end: Some(2),
            is_exported: true,
            parent_id: None,
        };
        let node = |fqn: String, name: &'static str, file: &'static str| {
            let pg = &state.pg;
            async move {
                pg.seed_node_by_fqn(&fid, &fqn, "function", name, Some("rust"), Some(def(file)))
                    .await
                    .unwrap()
            }
        };
        let a = node(format!("rust·{pkg}·alpha·a"), "a", "alpha/a.rs").await;
        let b = node(format!("rust·{pkg}·beta·b"), "b", "beta/b.rs").await;
        node(format!("rust·{pkg}·alpha·t"), "t", "alpha/tests/a_test.rs").await;
        node(format!("rust·{pkg}·gamma·g"), "g", "gamma/g.rs").await;
        state
            .pg
            .insert_edge(&fid, &a, sensei_store::pg_store::EdgeTarget::Node(&b), "calls")
            .await
            .unwrap();
        (pid, pkg, fid)
    }

    /// The Code map's L1 (M17): one module's files in role columns, and the
    /// modules it depends on and is used by, with weight and direction.
    #[tokio::test]
    async fn the_code_map_opens_a_module_into_its_files_by_role() {
        let (app, state) = test_app().await;
        let (pid, pkg, _) = seed_two_modules(&state).await;
        let alpha = format!("{pkg}/alpha");
        let (st, body) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/codemap/module?id={alpha}"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let cols: Vec<(String, Vec<String>)> = body["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let files = c["files"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|f| f["path"].as_str().unwrap().to_string())
                    .collect();
                (c["role"].as_str().unwrap().to_string(), files)
            })
            .collect();
        assert_eq!(
            cols,
            vec![
                ("code".to_string(), vec!["alpha/a.rs".to_string()]),
                ("test".to_string(), vec!["alpha/tests/a_test.rs".to_string()]),
            ]
        );
        assert_eq!(body["dependsOn"][0]["module"], format!("{pkg}/beta"));
        assert_eq!(body["dependsOn"][0]["weight"], 1);
        assert_eq!(body["dependsOn"][0]["direction"], "down");
        assert_eq!(body["usedBy"].as_array().unwrap().len(), 0);

        let (st, _) = req(
            app,
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/codemap/module?id={pkg}/nowhere"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "a module this workspace does not have");
    }

    /// The Code map's L2 (M17): one file's symbols, and the symbols that call
    /// into it and that it calls, one hop out.
    #[tokio::test]
    async fn the_code_map_opens_a_file_into_its_symbols_and_their_neighbours() {
        let (app, state) = test_app().await;
        let (pid, pkg, _) = seed_two_modules(&state).await;
        let file_id = |module: String, path: &'static str| {
            let app = app.clone();
            async move {
                let (_, l1) = req(
                    app,
                    "GET",
                    &format!("/api/workspaces/{pid}/diagrams/codemap/module?id={module}"),
                    None,
                )
                .await;
                l1["columns"][0]["files"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|f| f["path"] == path)
                    .unwrap()["id"]
                    .as_str()
                    .unwrap()
                    .to_string()
            }
        };
        let a_rs = file_id(format!("{pkg}/alpha"), "alpha/a.rs").await;
        let b_rs = file_id(format!("{pkg}/beta"), "beta/b.rs").await;

        let (st, body) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/codemap/file?id={a_rs}"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["path"], "alpha/a.rs");
        assert_eq!(body["symbols"][0]["name"], "a");
        assert_eq!(body["callees"][0]["name"], "b");
        assert_eq!(body["callees"][0]["file"], "beta/b.rs");
        assert_eq!(body["callees"][0]["weight"], 1);
        assert_eq!(body["callers"].as_array().unwrap().len(), 0);

        let (_, body) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/codemap/file?id={b_rs}"),
            None,
        )
        .await;
        assert_eq!(body["callers"][0]["name"], "a");

        let (st, _) = req(
            app,
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/codemap/file?id={}", uuid::Uuid::new_v4()),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    /// Hidden coupling (M17): modules that change in the same commits with no
    /// static dependency either way. alpha calls beta, so their co-change is
    /// ordinary; beta and gamma change together and share no edge.
    #[tokio::test]
    async fn the_code_map_finds_modules_that_change_together_with_no_edge() {
        let (app, state) = test_app().await;
        let (pid, pkg, fid) = seed_two_modules(&state).await;
        let repo = state
            .pg
            .repository_id_for_folder(&fid)
            .await
            .unwrap()
            .expect("the fixture's repository");
        let at = chrono::DateTime::parse_from_rfc3339("2026-10-01T10:00:00+00:00").unwrap();
        let touch = |path: &str| sensei_model::git::history::FileTouch {
            path: sensei_model::git::history::GitBytes::from(path.as_bytes()),
            lines_changed: Some(1),
            renamed_from: None,
        };
        let commits: Vec<_> = (0..10)
            .map(|i| sensei_model::git::history::Commit {
                sha: format!("{i:040x}"),
                authored_at: at,
                committed_at: at,
                author_email: None,
                files: if i < 5 {
                    vec![touch("beta/b.rs"), touch("gamma/g.rs")]
                } else {
                    vec![touch("alpha/a.rs"), touch("beta/b.rs")]
                },
            })
            .collect();
        state.pg.insert_commits(&repo, &commits).await.unwrap();

        let (st, body) =
            req(app, "GET", &format!("/api/workspaces/{pid}/diagrams/codemap/cochange"), None)
                .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let pairs: Vec<(String, String, i64)> = body["hidden"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| {
                (
                    h["a"].as_str().unwrap().to_string(),
                    h["b"].as_str().unwrap().to_string(),
                    h["together"].as_i64().unwrap(),
                )
            })
            .collect();
        assert_eq!(pairs, vec![(format!("{pkg}/beta"), format!("{pkg}/gamma"), 5)], "{body}");
        assert_eq!(body["commits"], 10, "{body}");
    }

    /// The Complexity lens (M17): each module block carries its functions and
    /// how many are over cyclomatic 10, from local qlty's measurement; a module
    /// never measured carries null — not zero, which would read as simple.
    #[tokio::test]
    async fn the_code_map_carries_each_modules_complexity_or_says_it_was_not_measured() {
        let (app, state) = test_app().await;
        let (pid, pkg, fid) = seed_two_modules(&state).await;
        let repo = state
            .pg
            .repository_id_for_folder(&fid)
            .await
            .unwrap()
            .expect("the fixture's repository");
        let measured: std::collections::HashMap<String, sensei_model::qlty::FileComplexity> = [
            (
                "alpha/a.rs".to_string(),
                sensei_model::qlty::FileComplexity { functions: 4, complex: 1, max_cyclo: 14 },
            ),
            (
                "alpha/tests/a_test.rs".to_string(),
                sensei_model::qlty::FileComplexity { functions: 2, complex: 0, max_cyclo: 3 },
            ),
            (
                "beta/b.rs".to_string(),
                sensei_model::qlty::FileComplexity { functions: 1, complex: 0, max_cyclo: 2 },
            ),
        ]
        .into_iter()
        .collect();
        state.pg.replace_file_complexity(&repo, "abc123", &measured).await.unwrap();
        assert_eq!(state.pg.complexity_sha(&repo).await.unwrap().as_deref(), Some("abc123"));

        let (st, body) = req(
            app,
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/codemap?groupBy=folders"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let block = |m: &str| {
            body["blocks"]
                .as_array()
                .unwrap()
                .iter()
                .find(|b| b["id"] == format!("{pkg}/{m}"))
                .unwrap()
                .clone()
        };
        assert_eq!(
            block("alpha")["complexity"],
            serde_json::json!({"functions": 6, "complex": 1, "tier": "warning"})
        );
        assert_eq!(
            block("beta")["complexity"],
            serde_json::json!({"functions": 1, "complex": 0, "tier": "neutral"})
        );
        assert!(block("gamma")["complexity"].is_null(), "gamma was never measured");
    }

    /// The Complexity lens as a tree (user, 2026-11-02): each measured file under
    /// its module and folders, every level summed, most complex first, with the
    /// workspace's totals — and no maintainability figure where none is computed.
    #[tokio::test]
    async fn the_complexity_tree_rolls_measured_files_up_module_and_folder() {
        let (app, state) = test_app().await;
        let (pid, pkg, fid) = seed_two_modules(&state).await;
        let repo = state
            .pg
            .repository_id_for_folder(&fid)
            .await
            .unwrap()
            .expect("the fixture's repository");
        let measured: std::collections::HashMap<String, sensei_model::qlty::FileComplexity> = [
            (
                "alpha/a.rs".to_string(),
                sensei_model::qlty::FileComplexity { functions: 4, complex: 1, max_cyclo: 14 },
            ),
            (
                "alpha/tests/a_test.rs".to_string(),
                sensei_model::qlty::FileComplexity { functions: 2, complex: 0, max_cyclo: 3 },
            ),
            (
                "beta/b.rs".to_string(),
                sensei_model::qlty::FileComplexity { functions: 1, complex: 0, max_cyclo: 2 },
            ),
        ]
        .into_iter()
        .collect();
        state.pg.replace_file_complexity(&repo, "abc123", &measured).await.unwrap();

        let (st, body) =
            req(app, "GET", &format!("/api/workspaces/{pid}/diagrams/codemap/complexity"), None)
                .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(
            body["total"],
            serde_json::json!({"functions": 7, "complex": 1, "maxCyclo": 14, "files": 3, "tier": "warning"})
        );
        let alpha = &body["modules"][0];
        assert_eq!(alpha["id"], format!("{pkg}/alpha"), "{body}");
        assert_eq!(alpha["kind"], "module");
        assert_eq!((alpha["functions"].as_i64(), alpha["complex"].as_i64()), (Some(6), Some(1)));
        let labels: Vec<&str> = alpha["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["label"].as_str().unwrap())
            .collect();
        assert_eq!(labels, vec!["a.rs", "tests"], "{body}");
        assert!(
            body["maintainability"].is_null(),
            "no module_quality computed: no figure, not zero"
        );
    }

    /// The Code map's L0 (M17): modules as blocks grouped by layer or folder,
    /// one band per module pair, and a budget readout. An unknown grouping is
    /// refused rather than answered as some other one.
    #[tokio::test]
    async fn the_code_map_opens_on_modules_with_one_band_per_pair() {
        let (app, state) = test_app().await;
        let (pid, pkg, _) = seed_two_modules(&state).await;
        for group_by in ["layers", "folders"] {
            let (st, body) = req(
                app.clone(),
                "GET",
                &format!("/api/workspaces/{pid}/diagrams/codemap?groupBy={group_by}"),
                None,
            )
            .await;
            assert_eq!(st, StatusCode::OK, "{body}");
            let ids: Vec<&str> = body["blocks"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|b| b["id"].as_str())
                .collect();
            let (alpha, beta) = (format!("{pkg}/alpha"), format!("{pkg}/beta"));
            assert!(ids.contains(&alpha.as_str()) && ids.contains(&beta.as_str()), "{ids:?}");
            let bands = body["bands"].as_array().unwrap();
            assert_eq!(bands.len(), 1, "{body}");
            assert_eq!(
                (bands[0]["source"].as_str(), bands[0]["target"].as_str()),
                (Some(alpha.as_str()), Some(beta.as_str()))
            );
            assert_eq!(body["budget"]["drawn"], 3, "alpha, beta, gamma");
            assert_eq!(body["groupBy"], group_by);
        }
        let (_, by_layer) =
            req(app.clone(), "GET", &format!("/api/workspaces/{pid}/diagrams/codemap"), None).await;
        let layer_of = |id: String| {
            by_layer["blocks"].as_array().unwrap().iter().find(|b| b["id"] == id.as_str()).unwrap()
                ["group"]
                .clone()
        };
        assert_ne!(
            layer_of(format!("{pkg}/alpha")),
            layer_of(format!("{pkg}/beta")),
            "a caller and its callee sit in different layers"
        );
        assert_eq!(by_layer["bands"][0]["direction"], "down", "{by_layer}");

        let (st, _) = req(
            app,
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/codemap?groupBy=astrology"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }

    /// A focus (user, 2026-11-03) narrows L0 to the module and its direct
    /// neighbours before folding, and says what it focused on; a segment focuses
    /// a whole group. A focus that names nothing is not found — never an empty
    /// map — and one request asks for one focus, not two.
    #[tokio::test]
    async fn the_code_map_narrows_to_a_focus_and_its_neighbours() {
        let (app, state) = test_app().await;
        let (pid, pkg, _) = seed_two_modules(&state).await;
        let (alpha, beta) = (format!("{pkg}/alpha"), format!("{pkg}/beta"));
        let (st, body) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/codemap?focus={alpha}"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let mut ids: Vec<&str> =
            body["blocks"].as_array().unwrap().iter().filter_map(|b| b["id"].as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, [alpha.as_str(), beta.as_str()], "gamma is not a neighbour: {body}");
        assert_eq!(
            body["focus"],
            serde_json::json!({"kind": "module", "id": alpha, "members": [alpha], "neighbours": [beta]})
        );

        let (_, whole) =
            req(app.clone(), "GET", &format!("/api/workspaces/{pid}/diagrams/codemap"), None).await;
        let layer =
            whole["blocks"].as_array().unwrap().iter().find(|b| b["id"] == alpha.as_str()).unwrap()
                ["group"]
                .as_str()
                .unwrap()
                .to_string();
        let (st, seg) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/codemap?segment={layer}"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{seg}");
        assert_eq!(seg["focus"]["kind"], "segment");
        assert_eq!(seg["focus"]["id"], layer.as_str());
        assert!(
            seg["focus"]["members"].as_array().unwrap().contains(&serde_json::json!(alpha)),
            "{seg}"
        );

        let (st, _) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/codemap?focus={pkg}/nowhere"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, _) = req(
            app,
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/codemap?focus={alpha}&segment={layer}"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }

    /// #133: choosing a glyph mode in Settings stamps when it was chosen, so
    /// the sync with the dōjō can tell the later choice.
    #[tokio::test]
    async fn choosing_a_glyph_mode_records_when() {
        use sensei_engine::dojo_client::glyph_sync::{GLYPHS_KEY, GLYPHS_SET_AT_KEY};
        let (app, state) = test_app().await;
        let before = (
            state.pg.get_config(GLYPHS_KEY).await.unwrap(),
            state.pg.get_config(GLYPHS_SET_AT_KEY).await.unwrap(),
        );
        let start = chrono::Utc::now();
        let (st, _) =
            req(app, "PUT", "/api/config", Some(serde_json::json!({ GLYPHS_KEY: "icon" }))).await;
        assert_eq!(st, StatusCode::OK);
        let at = state.pg.get_config(GLYPHS_SET_AT_KEY).await.unwrap().expect("stamped");
        let at = chrono::DateTime::parse_from_rfc3339(&at).expect("RFC 3339");
        assert!(at >= start - chrono::Duration::seconds(1), "{at} is when it was chosen");
        for (key, value) in [(GLYPHS_KEY, before.0), (GLYPHS_SET_AT_KEY, before.1)] {
            match value {
                Some(v) => state.pg.set_config(key, &v).await.unwrap(),
                None => state.pg.delete_config(key).await.unwrap(),
            }
        }
    }

    /// A workspace's image icon is offered only when the daemon can serve it:
    /// the list marks it `available`, so the app asks for no image that answers
    /// 404 — a repository no longer on disk, or a logo since removed.
    #[tokio::test]
    async fn the_workspace_list_says_whether_an_image_icon_can_be_served() {
        let (app, state) = test_app().await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("logo.svg"), "<svg/>").unwrap();
        let uniq = uuid::Uuid::new_v4();
        let (here, _) = sensei_store::pg_store::test_support::seed_workspace_folder_at(
            &state.pg,
            &uniq,
            &dir.path().to_string_lossy(),
        )
        .await;
        let (gone, _) = sensei_store::pg_store::test_support::seed_metrics_workspace_folder(
            &state.pg,
            &uuid::Uuid::new_v4(),
        )
        .await;
        for (pid, rel) in [(here, "logo.svg"), (gone, "logo.svg")] {
            state
                .pg
                .set_workspace_icon(
                    &pid,
                    &serde_json::json!({"kind": "image", "value": rel, "source": "logo_file"}),
                )
                .await
                .unwrap();
        }
        let (st, body) = req(app, "GET", "/api/workspaces", None).await;
        assert_eq!(st, StatusCode::OK);
        let icon = |pid: uuid::Uuid| {
            body.as_array().unwrap().iter().find(|w| w["id"] == pid.to_string()).unwrap()["icon"]
                .clone()
        };
        assert_eq!(icon(here)["available"], true);
        assert_eq!(icon(gone)["available"], false, "its folder is not on disk");
    }

    /// Availability and serving must agree on the folder set: an icon whose
    /// file lives under a NESTED folder (a repo inside the workspace root,
    /// kind `folder`, not a `git` root) is listed `available` — the list
    /// checks every folder — so the serve route must look there too, or the
    /// app requests an image that answers 404 (a favicon found under a nested
    /// repo folder while no root folder carries it at that path).
    #[tokio::test]
    async fn an_image_icon_under_a_nested_folder_is_served_not_just_available() {
        let (app, state) = test_app().await;
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("repo");
        std::fs::create_dir(&nested).unwrap();
        std::fs::write(nested.join("logo.svg"), "<svg/>").unwrap();
        let uniq = uuid::Uuid::new_v4();
        let (pid, root_fid) = sensei_store::pg_store::test_support::seed_workspace_folder_at(
            &state.pg,
            &uniq,
            &dir.path().to_string_lossy(),
        )
        .await;
        // Membership since #210 flows through the folder's repository: the
        // nested folder carries the root folder's repository_id, so the
        // folder_workspaces view resolves it into this workspace.
        let (rid,): (uuid::Uuid,) =
            sqlx_core::query_as::query_as("SELECT repository_id FROM sensei.folders WHERE id = $1")
                .bind(root_fid)
                .fetch_one(state.pg.pool())
                .await
                .unwrap();
        sqlx_core::query::query(
            "INSERT INTO sensei.folders(root_id, kind, name, path, abs_path, repository_id) \
             VALUES('00000000-0000-0000-0000-000000000001', 'folder'::sensei.folder_kind, 'repo', 'repo', $1, $2)",
        )
        .bind(nested.to_string_lossy().to_string())
        .bind(rid)
        .execute(state.pg.pool())
        .await
        .unwrap();
        state
            .pg
            .set_workspace_icon(
                &pid,
                &serde_json::json!({"kind": "image", "value": "logo.svg", "source": "logo_file"}),
            )
            .await
            .unwrap();

        let (st, body) = req(app.clone(), "GET", "/api/workspaces", None).await;
        assert_eq!(st, StatusCode::OK);
        let icon = body
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["id"] == pid.to_string())
            .unwrap()["icon"]
            .clone();
        assert_eq!(icon["available"], true, "the nested folder carries the logo");

        let (st, _) = req(app, "GET", &format!("/api/workspaces/{pid}/icon"), None).await;
        assert_eq!(st, StatusCode::OK, "available must mean servable");
    }

    /// The workspace window reads its one workspace, not all of them (it loaded
    /// every workspace and a folder tree each — 4–11 s — to show one): the
    /// single read is the list's own entry for it, folders and icon included,
    /// by uuid or by name; one that does not exist is a 404.
    #[tokio::test]
    async fn one_workspace_reads_as_its_entry_in_the_list() {
        let (app, state) = test_app().await;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("logo.svg"), "<svg/>").unwrap();
        let (pid, _) = sensei_store::pg_store::test_support::seed_workspace_folder_at(
            &state.pg,
            &uuid::Uuid::new_v4(),
            &dir.path().to_string_lossy(),
        )
        .await;
        state
            .pg
            .set_workspace_icon(
                &pid,
                &serde_json::json!({"kind": "image", "value": "logo.svg", "source": "logo_file"}),
            )
            .await
            .unwrap();

        let (st, list) = req(app.clone(), "GET", "/api/workspaces", None).await;
        assert_eq!(st, StatusCode::OK);
        let entry =
            list.as_array().unwrap().iter().find(|w| w["id"] == pid.to_string()).unwrap().clone();
        let (st, one) = req(app.clone(), "GET", &format!("/api/workspaces/{pid}"), None).await;
        assert_eq!(st, StatusCode::OK, "{one}");
        assert_eq!(one, entry);
        let name = entry["name"].as_str().unwrap().to_string();
        let (st, by_name) = req(app.clone(), "GET", &format!("/api/workspaces/{name}"), None).await;
        assert_eq!((st, by_name["id"].clone()), (StatusCode::OK, entry["id"].clone()));
        let (st, _) =
            req(app, "GET", &format!("/api/workspaces/{}", uuid::Uuid::new_v4()), None).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    /// A request as the CLI or the app sends it: addressed to loopback, which
    /// `caller_guard` requires of every request (#334).
    fn local_request() -> axum::http::request::Builder {
        Request::builder().header("host", "127.0.0.1:7744")
    }

    /// Send one request through the real router; returns `(status, json_body)`.
    async fn req(
        app: Router,
        method: &str,
        uri: &str,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let builder = local_request().method(method).uri(uri);
        let request = match body {
            Some(v) => builder
                .header("content-type", "application/json")
                .body(Body::from(v.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let resp = app.oneshot(request).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, json)
    }

    /// Registering a watch root SCANS it (#215).
    ///
    /// `add_watch_root` wrote the row and registered the path with the watcher
    /// but enqueued nothing, so a newly added folder sat unindexed until the
    /// 5-minute reconcile happened by. Measured on a from-scratch database:
    /// registered, then 150s of `folders=0 repos=0 files=0 nodes=0`.
    ///
    /// Mutation that must break this test: drop the `enqueue_unique` from
    /// `add_watch_root`.
    #[tokio::test]
    async fn registering_a_watch_root_enqueues_a_scan_for_it() {
        let (app, state) = test_app().await;
        // A real directory: `scan_root` hard-errors on a missing path and
        // ScanRoot is NOT retryable, so enqueueing one for a path that does not
        // exist would mint a permanently-failed task.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_string_lossy().to_string();

        let (status, _) = req(
            app.clone(),
            "POST",
            "/api/scan/roots",
            Some(serde_json::json!({ "path": path, "excluded": [] })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Scoped to the root this test owns — the queue is shared and other
        // tests enqueue into it (#183).
        let mine: Vec<_> = state
            .task_queue
            .snapshot()
            .await
            .into_iter()
            .filter(|(k, _, p)| *k == sensei_engine::tasks::TaskKind::ScanRoot && p == &path)
            .collect();
        assert_eq!(mine.len(), 1, "exactly one ScanRoot for the new root; got {mine:?}");

        // Idempotent: re-POSTing the same root must not stack a second walk.
        let _ = req(
            app,
            "POST",
            "/api/scan/roots",
            Some(serde_json::json!({ "path": path, "excluded": [] })),
        )
        .await;
        let again: Vec<_> = state
            .task_queue
            .snapshot()
            .await
            .into_iter()
            .filter(|(k, _, p)| *k == sensei_engine::tasks::TaskKind::ScanRoot && p == &path)
            .collect();
        assert_eq!(again.len(), 1, "re-registering must not enqueue a second scan");
    }

    /// Deleting a watch root UNREGISTERS it from the watcher.
    ///
    /// Companion to #216. While `process_batch` asked the database for the root
    /// list, a deleted row quietly filtered the stale in-memory registration
    /// out. Now that the watcher resolves against its OWN roots, a registration
    /// that outlives its row would keep resolving edits under a deleted tree —
    /// and `scan_root` calls `add_watch_root` when a path has no enclosing root,
    /// so the row would RESURRECT itself. It also leaves notify watching a tree
    /// nobody asked about, which is a leak in its own right.
    ///
    /// Mutation that must break this test: drop the `unregister` from
    /// `delete_watch_root`.
    #[tokio::test]
    async fn deleting_a_watch_root_unregisters_it_from_the_watcher() {
        let (app, state) = test_app().await;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_string_lossy().to_string();

        let (status, body) = req(
            app.clone(),
            "POST",
            "/api/scan/roots",
            Some(serde_json::json!({ "path": path, "excluded": [] })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let id = body["id"].as_str().unwrap().to_string();

        let registered = {
            let w = sensei_engine::watcher::root_watcher::RootWatcher::instance(
                state.task_queue.clone(),
            );
            let g = w.lock().unwrap();
            g.roots().contains_key(std::path::Path::new(&path))
        };
        assert!(registered, "precondition: POST registers the root with the watcher");

        let (status, _) =
            req(app, "DELETE", &format!("/api/scan/roots/{id}?repositories=remove"), None).await;
        assert_eq!(status, StatusCode::OK);

        // Scoped to THIS path — the watcher singleton is shared across tests (#183).
        let still_there = {
            let w = sensei_engine::watcher::root_watcher::RootWatcher::instance(
                state.task_queue.clone(),
            );
            let g = w.lock().unwrap();
            g.roots().contains_key(std::path::Path::new(&path))
        };
        assert!(!still_there, "a deleted root must not stay registered with the watcher");
    }

    /// Seed a root at a real temp directory with two repository folders `a` and
    /// `b`, each with its own `repositories` row. Returns (root id, root path,
    /// the tempdir guard).
    async fn seed_root_with_two_repos(
        app: &Router,
        state: &AppState,
    ) -> (uuid::Uuid, String, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().to_string();
        let (status, body) = req(
            app.clone(),
            "POST",
            "/api/scan/roots",
            Some(serde_json::json!({ "path": root, "excluded": [] })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let id = uuid::Uuid::parse_str(body["id"].as_str().unwrap()).unwrap();
        let tag = uuid::Uuid::new_v4();
        for name in ["a", "b"] {
            sensei_store::pg_store::test_support::seed_repo_folder(
                &state.pg,
                &id,
                &format!("{name}-{tag}"),
                &format!("{root}/{name}"),
            )
            .await
            .unwrap();
        }
        (id, root, dir)
    }

    async fn folder_exists(state: &AppState, abs_path: &str) -> bool {
        let (n,): (i64,) = sqlx_core::query_as::query_as(
            "SELECT count(*) FROM sensei.folders WHERE abs_path = $1",
        )
        .bind(abs_path)
        .fetch_one(state.pg.pool())
        .await
        .unwrap();
        n > 0
    }

    async fn repository_of_folder_named(state: &AppState, abs_path: &str) -> Option<uuid::Uuid> {
        sqlx_core::query_as::query_as::<_, (Option<uuid::Uuid>,)>(
            "SELECT repository_id FROM sensei.folders WHERE abs_path = $1",
        )
        .bind(abs_path)
        .fetch_optional(state.pg.pool())
        .await
        .unwrap()
        .and_then(|r| r.0)
    }

    async fn repository_exists(state: &AppState, id: uuid::Uuid) -> bool {
        let (n,): (i64,) =
            sqlx_core::query_as::query_as("SELECT count(*) FROM sensei.repositories WHERE id = $1")
                .bind(id)
                .fetch_one(state.pg.pool())
                .await
                .unwrap();
        n > 0
    }

    /// **PRUNING A REPOSITORY UNDER A LIVE ROOT REMOVES IT AND EXCLUDES IT, SO A
    /// RESCAN DOES NOT BRING IT BACK (#247).**
    ///
    /// Mutations that must break this test: skip adding the exclusion, add it
    /// twice on a second prune, accept the root's own path, or prune with the
    /// folder-only `DELETE` that leaves the repository row behind.
    #[tokio::test]
    async fn pruning_under_a_live_root_removes_and_excludes_and_refuses_the_root_itself() {
        let (app, state) = test_app().await;
        let (id, root, _dir) = seed_root_with_two_repos(&app, &state).await;
        let a = format!("{root}/a");
        let a_repo = repository_of_folder_named(&state, &a).await.expect("a has a repository");

        let (status, body) =
            req(app.clone(), "POST", "/api/scan/prune", Some(serde_json::json!({ "path": a })))
                .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["pruned"]["folders"], 1, "{body}");
        assert_eq!(body["pruned"]["repositories"], 1, "{body}");
        assert_eq!(body["excluded"], "a", "the exclusion is relative to the root: {body}");
        assert!(!folder_exists(&state, &a).await);
        assert!(!repository_exists(&state, a_repo).await, "the repository row goes too");
        assert!(folder_exists(&state, &format!("{root}/b")).await, "its sibling stays");

        let excluded = |state: &AppState| {
            let pg = state.pg.clone();
            async move { pg.get_watch_root(&id).await.unwrap().unwrap().1 }
        };
        assert_eq!(excluded(&state).await, vec!["a".to_string()]);

        // Again: nothing left to prune, and the exclusion is not duplicated.
        let (status, body) =
            req(app.clone(), "POST", "/api/scan/prune", Some(serde_json::json!({ "path": a })))
                .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["pruned"]["folders"], 0);
        assert_eq!(excluded(&state).await, vec!["a".to_string()]);

        // The root itself is a ROOT removal, which asks keep-or-remove first.
        let (status, _) =
            req(app.clone(), "POST", "/api/scan/prune", Some(serde_json::json!({ "path": root })))
                .await;
        assert_eq!(status, StatusCode::CONFLICT, "pruning a whole root goes through DELETE");

        // Nothing indexed lives under a path no root encloses.
        let nowhere = format!("/_nowhere_{}", uuid::Uuid::new_v4());
        let (status, _) = req(
            app.clone(),
            "POST",
            "/api/scan/prune",
            Some(serde_json::json!({ "path": nowhere })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let _ =
            req(app, "DELETE", &format!("/api/scan/roots/{id}?repositories=remove"), None).await;
    }

    /// **REMOVING A ROOT ASKS FIRST: keep pauses it with its data, remove prunes
    /// everything it held (#247).**
    ///
    /// Mutations that must break this test: default a missing decision, let
    /// `keep` delete the row (the folder cascade would take the data), leave a
    /// kept root registered with the watcher, or remove without pruning the
    /// repository rows.
    #[tokio::test]
    async fn removing_a_root_asks_keep_or_remove_and_does_what_it_was_told() {
        let (app, state) = test_app().await;
        let (id, root, _dir) = seed_root_with_two_repos(&app, &state).await;
        let a = format!("{root}/a");
        let a_repo = repository_of_folder_named(&state, &a).await.unwrap();

        // What will stop syncing, so the screen can ask about it by name.
        let (status, body) =
            req(app.clone(), "GET", &format!("/api/scan/roots/{id}/repositories"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let paths: Vec<&str> =
            body.as_array().unwrap().iter().filter_map(|r| r["path"].as_str()).collect();
        assert!(paths.contains(&a.as_str()) && paths.len() == 2, "{body}");

        for bad in ["", "?repositories=maybe"] {
            let (status, _) =
                req(app.clone(), "DELETE", &format!("/api/scan/roots/{id}{bad}"), None).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "no decision is not a decision ({bad})");
        }

        let (status, body) =
            req(app.clone(), "DELETE", &format!("/api/scan/roots/{id}?repositories=keep"), None)
                .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(folder_exists(&state, &a).await, "keep leaves the data readable");
        let synced: Vec<String> = state
            .pg
            .list_watch_roots_to_sync()
            .await
            .unwrap()
            .iter()
            .filter_map(|r| r["id"].as_str().map(str::to_string))
            .collect();
        assert!(!synced.contains(&id.to_string()), "a kept root is paused, not synced");
        let registered = {
            let w = sensei_engine::watcher::root_watcher::RootWatcher::instance(
                state.task_queue.clone(),
            );
            let g = w.lock().unwrap();
            g.roots().contains_key(std::path::Path::new(&root))
        };
        assert!(!registered, "a paused root is not watched");

        let (status, body) =
            req(app.clone(), "DELETE", &format!("/api/scan/roots/{id}?repositories=remove"), None)
                .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["pruned"]["folders"], 2, "{body}");
        assert!(!folder_exists(&state, &a).await);
        assert!(!repository_exists(&state, a_repo).await, "no orphan repository is left behind");
        assert!(state.pg.get_watch_root(&id).await.unwrap().is_none(), "the root row is gone");
    }

    /// **DETACHING A SUB-ROOT HANDS ITS FOLDERS TO THE COVERING PARENT ROOT
    /// AND DELETES ONLY THE ROW (#19 1.6).**
    ///
    /// The paused sub-roots under `~/Developer` were removable only by
    /// hand-SQL: `keep` pauses (row stays), `remove` prunes the graph.
    /// Detach is the third decision for a root whose parent already watches
    /// the same tree. Mutations that must break this test: detach without a
    /// covering parent succeeding, folders staying pointed at the deleted
    /// row (cascade takes them), or the child row surviving.
    #[tokio::test]
    async fn detaching_a_sub_root_reassigns_its_folders_to_the_parent() {
        let (app, state) = test_app().await;
        let (parent_id, parent_root, _dir) = seed_root_with_two_repos(&app, &state).await;
        let child_path = format!("{parent_root}/b");

        let (status, body) = req(
            app.clone(),
            "POST",
            "/api/scan/roots",
            Some(serde_json::json!({ "path": child_path, "excluded": [] })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let child_id = uuid::Uuid::parse_str(body["id"].as_str().unwrap()).unwrap();

        // The b folder currently sits under the parent; hand it to the child
        // root the way a scan under the sub-root would have.
        sqlx_core::query::query("UPDATE sensei.folders SET root_id = $2 WHERE abs_path = $1")
            .bind(&child_path)
            .bind(child_id)
            .execute(state.pg.pool())
            .await
            .unwrap();

        let (status, body) = req(
            app.clone(),
            "DELETE",
            &format!("/api/scan/roots/{child_id}?repositories=detach"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["detached"], true, "{body}");
        assert_eq!(body["folders_moved"], 1, "{body}");
        assert!(folder_exists(&state, &child_path).await, "detach prunes nothing");
        let (root_id,): (uuid::Uuid,) =
            sqlx_core::query_as::query_as("SELECT root_id FROM sensei.folders WHERE abs_path = $1")
                .bind(&child_path)
                .fetch_one(state.pg.pool())
                .await
                .unwrap();
        assert_eq!(root_id, parent_id, "the folder now belongs to the covering parent");
        assert!(
            state.pg.get_watch_root(&child_id).await.unwrap().is_none(),
            "the sub-root row is gone"
        );

        // No covering parent → detach is not a decision that can be honoured.
        let (status, _) = req(
            app.clone(),
            "DELETE",
            &format!("/api/scan/roots/{parent_id}?repositories=detach"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "detach needs a covering parent root");

        let _ =
            req(app, "DELETE", &format!("/api/scan/roots/{parent_id}?repositories=remove"), None)
                .await;
    }

    /// **WORKSPACE MEMBERSHIP ENDPOINTS LINK/UNLINK ONE REPOSITORY (#19 2.1).**
    ///
    /// Add is idempotent (manual source), remove reports whether a row
    /// existed, and issue-refs on a trackerless workspace is an honest
    /// empty list. Mutations that must break this test: silent re-link
    /// duplicates, unlink deleting the repository row itself, or
    /// issue-refs erroring instead of answering.
    #[tokio::test]
    async fn workspace_repository_link_unlink_and_issue_refs_endpoints() {
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4().simple().to_string();
        let ws = state
            .pg
            .create_workspace(&format!("_test:membership:{uniq}"), None, None)
            .await
            .unwrap();
        let (rid,): (uuid::Uuid,) = sqlx_core::query_as::query_as(
            "INSERT INTO sensei.repositories (repo_key, name) VALUES ($1, 'member') RETURNING id",
        )
        .bind(format!("github.com/test/member-{uniq}"))
        .fetch_one(state.pg.pool())
        .await
        .unwrap();

        let (st, body) = req(
            app.clone(),
            "POST",
            &format!("/api/workspaces/{ws}/repositories"),
            Some(serde_json::json!({ "repository_id": rid.to_string() })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["linked"], true, "{body}");

        let (st, body) = req(
            app.clone(),
            "POST",
            &format!("/api/workspaces/{ws}/repositories"),
            Some(serde_json::json!({ "repository_id": rid.to_string() })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["linked"], false, "re-linking is a no-op, not a duplicate");

        let (st, body) =
            req(app.clone(), "GET", &format!("/api/workspaces/{ws}/candidate-repositories"), None)
                .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let candidate_ids: Vec<&str> = body["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["id"].as_str())
            .collect();
        assert!(
            !candidate_ids.contains(&rid.to_string().as_str()),
            "a linked repository is not offered as a candidate again: {body}"
        );

        let (st, body) =
            req(app.clone(), "GET", &format!("/api/workspaces/{ws}/issue-refs"), None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["refs"], serde_json::json!([]), "no trackers yet → empty refs");

        let (st, body) =
            req(app.clone(), "DELETE", &format!("/api/workspaces/{ws}/repositories/{rid}"), None)
                .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["removed"], true, "{body}");

        let (st, body) =
            req(app.clone(), "GET", &format!("/api/workspaces/{ws}/candidate-repositories"), None)
                .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let candidate_ids: Vec<&str> = body["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["id"].as_str())
            .collect();
        assert!(
            candidate_ids.contains(&rid.to_string().as_str()),
            "an unlinked repository is offered as a candidate again: {body}"
        );

        let (st, body) =
            req(app.clone(), "DELETE", &format!("/api/workspaces/{ws}/repositories/{rid}"), None)
                .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["removed"], false, "second unlink finds nothing");

        // Unlink never deletes the repository itself.
        let (kept,): (bool,) = sqlx_core::query_as::query_as(
            "SELECT EXISTS (SELECT 1 FROM sensei.repositories WHERE id = $1)",
        )
        .bind(rid)
        .fetch_one(state.pg.pool())
        .await
        .unwrap();
        assert!(kept);

        sqlx_core::query::query("DELETE FROM sensei.repositories WHERE id = $1")
            .bind(rid)
            .execute(state.pg.pool())
            .await
            .unwrap();
        state.pg.delete_workspace(&ws).await.ok();
    }

    /// **GROUP-TOGETHER MOVES MEMBER FOLDERS UNDER THE ROOT LAYOUT (#19 2.2).**
    ///
    /// A cloned member's directory is renamed to
    /// `<watch_root>/<workspace-slug>/<repo>` and its folder row follows;
    /// an uncloned member reports `missing_local` when cloning was not
    /// requested (never a silent skip). Mutations that must break this
    /// test: moving without updating `folders.abs_path`, or grouping an
    /// uncloned member without reporting it.
    #[tokio::test]
    async fn workspace_group_together_moves_folders_under_root_layout() {
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4().simple().to_string();
        let base = std::env::temp_dir().join(format!("sensei-group-{uniq}"));
        let root_dir = base.join("root");
        let stray_dir = base.join("stray");
        std::fs::create_dir_all(root_dir.join("placeholder")).unwrap();
        let repo_a_dir = stray_dir.join("repo-a");
        std::fs::create_dir_all(&repo_a_dir).unwrap();
        std::fs::write(repo_a_dir.join("marker.txt"), b"a").unwrap();

        let root_id = uuid::Uuid::new_v4();
        sqlx_core::query::query(
            "INSERT INTO sensei.folders_to_watch(id, path, name, status) \
             VALUES($1, $2, $3, 'watching'::sensei.watch_status)",
        )
        .bind(root_id)
        .bind(root_dir.to_string_lossy().into_owned())
        .bind(format!("group-root-{uniq}"))
        .execute(state.pg.pool())
        .await
        .unwrap();

        let ws =
            state.pg.create_workspace(&format!("_test:group:{uniq}"), None, None).await.unwrap();
        let (rid_a,): (uuid::Uuid,) = sqlx_core::query_as::query_as(
            "INSERT INTO sensei.repositories (repo_key, name) VALUES ($1, 'repo-a') RETURNING id",
        )
        .bind(format!("github.com/test/repo-a-{uniq}"))
        .fetch_one(state.pg.pool())
        .await
        .unwrap();
        let folder_id = uuid::Uuid::new_v4();
        sqlx_core::query::query(
            "INSERT INTO sensei.folders(id, root_id, kind, name, path, abs_path, repository_id) \
             VALUES($1, $2, 'git'::sensei.folder_kind, 'repo-a', 'repo-a', $3, $4)",
        )
        .bind(folder_id)
        .bind(root_id)
        .bind(repo_a_dir.to_string_lossy().into_owned())
        .bind(rid_a)
        .execute(state.pg.pool())
        .await
        .unwrap();
        state.pg.link_workspace_repository(&ws, &rid_a).await.unwrap();
        let (rid_b,): (uuid::Uuid,) = sqlx_core::query_as::query_as(
            "INSERT INTO sensei.repositories (repo_key, name) VALUES ($1, 'repo-b') RETURNING id",
        )
        .bind(format!("github.com/test/repo-b-{uniq}"))
        .fetch_one(state.pg.pool())
        .await
        .unwrap();
        state.pg.link_workspace_repository(&ws, &rid_b).await.unwrap();

        let (st, body) = req(
            app.clone(),
            "POST",
            &format!("/api/workspaces/{ws}/group-together"),
            Some(serde_json::json!({
                "watch_root_id": root_id.to_string(),
                "clone_missing": false,
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let results = body["results"].as_array().unwrap();
        let by_key = |key: &str| {
            results
                .iter()
                .find(|r| r["repo_key"].as_str() == Some(key))
                .unwrap_or_else(|| panic!("no result for {key}: {body}"))
                .clone()
        };
        let a = by_key(&format!("github.com/test/repo-a-{uniq}"));
        assert_eq!(a["action"], "moved", "{a}");
        let expected_to = root_dir.join(format!("test-group-{uniq}")).join("repo-a");
        assert_eq!(a["to"].as_str(), Some(expected_to.to_string_lossy().as_ref()), "{a}");
        assert!(expected_to.join("marker.txt").exists(), "the directory moved");
        assert!(!repo_a_dir.exists(), "the old location is gone");
        let (path,): (String,) =
            sqlx_core::query_as::query_as("SELECT abs_path FROM sensei.folders WHERE id = $1")
                .bind(folder_id)
                .fetch_one(state.pg.pool())
                .await
                .unwrap();
        assert_eq!(path, expected_to.to_string_lossy().into_owned());

        let b = by_key(&format!("github.com/test/repo-b-{uniq}"));
        assert_eq!(b["action"], "missing_local", "{b}");

        // Junction membership is untouched by a disk move.
        let members = state.pg.workspace_member_folders(&ws).await.unwrap();
        assert_eq!(members.len(), 2);

        let _ = std::fs::remove_dir_all(&base);
        sqlx_core::query::query("DELETE FROM sensei.folders_to_watch WHERE id = $1")
            .bind(root_id)
            .execute(state.pg.pool())
            .await
            .unwrap();
        sqlx_core::query::query("DELETE FROM sensei.repositories WHERE id IN ($1, $2)")
            .bind(rid_a)
            .bind(rid_b)
            .execute(state.pg.pool())
            .await
            .unwrap();
        state.pg.delete_workspace(&ws).await.ok();
    }

    /// **ACCEPTING A PROPOSAL CREATES THE WORKSPACE, LINKS LOCAL REPOS,
    /// AND SUGGESTS THE GITHUB TEAM (#19 2.3).**
    ///
    /// Repo keys the dojo knows but this machine has not cloned report
    /// `not_local` — never fabricated rows. Deciding twice is a 409;
    /// dismissing an unknown id is a 404. Mutations that must break
    /// this test: linking a not-local repo, accepting twice, or
    /// creating anything on the forge.
    #[tokio::test]
    async fn workspace_proposal_accept_links_repos_and_suggests_team() {
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4().simple().to_string();
        let owner = format!("acme-{uniq}");
        let key_a = format!("github.com/{owner}/api");
        let key_b = format!("github.com/{owner}/web");
        let key_missing = format!("github.com/{owner}/missing");
        let mut repo_ids = Vec::new();
        for (key, name) in [(&key_a, "api"), (&key_b, "web")] {
            let (rid,): (uuid::Uuid,) = sqlx_core::query_as::query_as(
                "INSERT INTO sensei.repositories (repo_key, name) VALUES ($1, $2) RETURNING id",
            )
            .bind(key)
            .bind(name)
            .fetch_one(state.pg.pool())
            .await
            .unwrap();
            repo_ids.push(rid);
        }
        let proposal = sensei_store::pg_store::sync::NewWorkspaceProposal {
            signature: format!("sig-{uniq}"),
            owner: owner.clone(),
            provider: "github".to_string(),
            repo_keys: vec![key_a.clone(), key_b.clone(), key_missing.clone()],
            active_repos: 2,
            last_activity_at: None,
        };
        state.pg.upsert_workspace_proposals(&[proposal]).await.unwrap();
        let pid = state
            .pg
            .list_workspace_proposals("open")
            .await
            .unwrap()
            .into_iter()
            .find(|r| r.owner == owner)
            .expect("seeded proposal")
            .id;

        let (st, body) = req(app.clone(), "GET", "/api/workspace-proposals", None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert!(
            body["proposals"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["id"].as_str() == Some(pid.to_string().as_str())),
            "the open proposal is listed: {body}"
        );

        let (st, body) = req(
            app.clone(),
            "POST",
            &format!("/api/workspace-proposals/{pid}/accept"),
            Some(serde_json::json!({ "name": "My Team" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["workspace_created"], true, "{body}");
        assert_eq!(body["workspace_name"], "My Team", "{body}");
        let linked: Vec<&str> =
            body["linked"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert_eq!(linked.len(), 2, "{body}");
        assert!(linked.contains(&key_a.as_str()) && linked.contains(&key_b.as_str()));
        assert_eq!(body["not_local"], serde_json::json!([key_missing]), "{body}");
        assert_eq!(body["team_suggestion"]["org"], owner, "{body}");
        assert_eq!(body["team_suggestion"]["suggested_slug"], "my-team", "{body}");
        assert!(body["team_suggestion"]["url"].as_str().unwrap().ends_with("/teams/new"), "{body}");
        let ws_id: uuid::Uuid = body["workspace_id"].as_str().unwrap().parse().unwrap();
        let members = state.pg.workspace_member_folders(&ws_id).await.unwrap();
        assert_eq!(members.len(), 2, "exactly the local repos are linked");

        let (st, _) = req(
            app.clone(),
            "POST",
            &format!("/api/workspace-proposals/{pid}/accept"),
            Some(serde_json::json!({})),
        )
        .await;
        assert_eq!(st, StatusCode::CONFLICT, "a decided proposal cannot be accepted again");

        // Dismiss path: a second proposal, dismissed, then 409 on repeat
        // and 404 on an unknown id.
        let p2 = sensei_store::pg_store::sync::NewWorkspaceProposal {
            signature: format!("sig2-{uniq}"),
            owner: owner.clone(),
            provider: "github".to_string(),
            repo_keys: vec![key_a.clone()],
            active_repos: 1,
            last_activity_at: None,
        };
        state.pg.upsert_workspace_proposals(&[p2]).await.unwrap();
        let pid2 = state
            .pg
            .list_workspace_proposals("open")
            .await
            .unwrap()
            .into_iter()
            .find(|r| r.signature == format!("sig2-{uniq}"))
            .expect("second proposal")
            .id;
        let (st, body) =
            req(app.clone(), "POST", &format!("/api/workspace-proposals/{pid2}/dismiss"), None)
                .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let (st, _) =
            req(app.clone(), "POST", &format!("/api/workspace-proposals/{pid2}/dismiss"), None)
                .await;
        assert_eq!(st, StatusCode::CONFLICT);
        let (st, _) = req(
            app.clone(),
            "POST",
            &format!("/api/workspace-proposals/{}/dismiss", uuid::Uuid::new_v4()),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::NOT_FOUND);

        sqlx_core::query::query(
            "DELETE FROM sensei.workspace_proposals WHERE signature IN ($1, $2)",
        )
        .bind(format!("sig-{uniq}"))
        .bind(format!("sig2-{uniq}"))
        .execute(state.pg.pool())
        .await
        .unwrap();
        for rid in &repo_ids {
            sqlx_core::query::query("DELETE FROM sensei.repositories WHERE id = $1")
                .bind(rid)
                .execute(state.pg.pool())
                .await
                .unwrap();
        }
        state.pg.delete_workspace(&ws_id).await.ok();
    }

    /// `POST /api/repos/{id}/exclude` IS a prune now: it used to delete nodes and
    /// one folder row and add no exclusion, so the next scan brought it back.
    ///
    /// Mutation that must break this test: restore the node-and-row delete.
    #[tokio::test]
    async fn excluding_a_repository_prunes_it_and_keeps_it_out() {
        let (app, state) = test_app().await;
        let (id, root, _dir) = seed_root_with_two_repos(&app, &state).await;
        let b = format!("{root}/b");
        let b_repo = repository_of_folder_named(&state, &b).await.unwrap();
        let (name,): (String,) =
            sqlx_core::query_as::query_as("SELECT name FROM sensei.folders WHERE abs_path = $1")
                .bind(&b)
                .fetch_one(state.pg.pool())
                .await
                .unwrap();

        let (status, body) =
            req(app.clone(), "POST", &format!("/api/repos/{name}/exclude"), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(!folder_exists(&state, &b).await);
        assert!(!repository_exists(&state, b_repo).await);
        assert_eq!(state.pg.get_watch_root(&id).await.unwrap().unwrap().1, vec!["b".to_string()]);

        let _ =
            req(app, "DELETE", &format!("/api/scan/roots/{id}?repositories=remove"), None).await;
    }

    /// `/hook/event` must answer with a decodable JSON body. The MCP proxy
    /// (`crates/mcp` `daemon_result`) decodes every 2xx as JSON, so a bare
    /// `StatusCode::OK` (empty body) makes `log_event` report "unreadable
    /// success response" and silently drop the capture event.
    #[tokio::test]
    async fn hook_event_returns_decodable_json_ack() {
        let (app, _state) = test_app().await;
        let (status, body) = req(
            app,
            "POST",
            "/hook/event",
            Some(serde_json::json!({
                "hook_event_name": "PostToolUse",
                "session_id": "t-hook-ack",
                "tool_name": "Bash",
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            body["ok"], true,
            "empty 2xx body breaks the MCP JSON decoder that log_event relies on",
        );
    }

    /// A Windows hook whose cwd is a SUBFOLDER of a tracked repo is attributed to
    /// it, whatever separator or drive-letter case the cwd carries
    /// (sensei-core#34, sensei#65). Before core-v0.29.46 only an exact match on
    /// the repo root resolved, so no session row was created and nothing logged.
    #[tokio::test]
    async fn hook_event_attributes_a_windows_subfolder_cwd() {
        let (app, state) = test_app().await;
        state.pg.execute_raw(
            "INSERT INTO sensei.folders_to_watch(id, path, name, status) VALUES('00000000-0000-0000-0000-000000000001','/_test','_test','watching'::sensei.watch_status) ON CONFLICT DO NOTHING"
        ).await.unwrap();
        let (repo,): (uuid::Uuid,) = sqlx_core::query_as::query_as(
            "INSERT INTO sensei.folders(root_id, kind, name, path, abs_path) \
             VALUES('00000000-0000-0000-0000-000000000001','git'::sensei.folder_kind,'hook-win','hook-win',$1) \
             ON CONFLICT(abs_path) DO UPDATE SET kind = EXCLUDED.kind RETURNING id",
        )
        .bind(r"D:\_test\hook-win\app")
        .fetch_one(state.pg.pool())
        .await
        .unwrap();
        for (session, cwd) in [
            ("_test-hook-win-bs", r"D:\_test\hook-win\app\backend"),
            ("_test-hook-win-fwd", "d:/_test/hook-win/app/backend"),
        ] {
            state
                .pg
                .execute_raw(&format!(
                    "DELETE FROM activity.sessions WHERE client_session_id = '{session}'"
                ))
                .await
                .unwrap();
            let (status, body) = req(
                app.clone(),
                "POST",
                "/hook/event",
                Some(serde_json::json!({
                    "hook_event_name": "SessionStart",
                    "session_id": session,
                    "cwd": cwd,
                })),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let row: Option<(Option<uuid::Uuid>, Option<uuid::Uuid>)> =
                sqlx_core::query_as::query_as(
                    "SELECT folder_id, repo_folder_id FROM activity.sessions \
                     WHERE client_session_id = $1",
                )
                .bind(session)
                .fetch_optional(state.pg.pool())
                .await
                .unwrap();
            assert_eq!(
                row,
                Some((Some(repo), Some(repo))),
                "{cwd} attributes to the repo at D:\\…\\app"
            );
        }
    }

    /// Seed an ACTIVE `sensei.metrics` registry row for a metrics-endpoint test and
    /// return its id. `type`/`direction` are the enum text values; the facets are
    /// fixed known strings so assertions have a stable target. `effective_from`
    /// defaults to `current_date`, so the row is active today. Cleaned up by caller.
    async fn seed_metric(
        pg: &sensei_store::pg_store::PgStore,
        key: &str,
        mtype: &str,
        direction: &str,
    ) -> uuid::Uuid {
        let row: (uuid::Uuid,) = sqlx_core::query_as::query_as(
            "INSERT INTO sensei.metrics
                (key, name, description, family, type, direction, purpose, how_to_read, formula, task_name)
             VALUES ($1, $1, 'test metric', 'quality'::sensei.metric_family, $2::sensei.metric_type,
                     $3::sensei.metric_direction, 'test purpose', 'test how', 'test formula', 'session_outcomes')
             RETURNING id",
        )
        .bind(key).bind(mtype).bind(direction)
        .fetch_one(pg.pool()).await.unwrap();
        row.0
    }

    /// 7.1 `GET /api/metrics/registry` returns the active catalog: 200 + a non-empty
    /// array in which EVERY row carries the self-describing facets (`purpose` AND
    /// `direction`) — the endpoint serves the daemon-owned registry, not a stub.
    #[tokio::test]
    async fn get_metrics_registry_endpoint() {
        let (app, state) = test_app().await;
        let key = format!("_test:reg:{}", uuid::Uuid::new_v4());
        let mid = seed_metric(&state.pg, &key, "pct", "higher_better").await;

        let (st, body) = req(app, "GET", "/api/metrics/registry", None).await;
        assert_eq!(st, StatusCode::OK);
        let metrics = body["metrics"].as_array().expect("metrics is an array");
        assert!(!metrics.is_empty(), "the active registry is non-empty");
        for m in metrics {
            assert!(
                m["purpose"].as_str().is_some_and(|s| !s.is_empty()),
                "every metric carries a purpose: {m}"
            );
            assert!(
                m["direction"].as_str().is_some_and(|s| !s.is_empty()),
                "every metric carries a direction: {m}"
            );
        }
        let ours = metrics
            .iter()
            .find(|m| m["key"].as_str() == Some(key.as_str()))
            .expect("seeded metric is in the active registry");
        assert_eq!(ours["direction"], "higher_better");
        assert_eq!(ours["purpose"], "test purpose");

        sqlx_core::query::query("DELETE FROM sensei.metrics WHERE id = $1")
            .bind(mid)
            .execute(state.pg.pool())
            .await
            .unwrap();
    }

    /// `GET /api/reason-codes/{domain}`: a domain's vocabulary, for screens whose
    /// figures carry codes in lists (tracker-sdlc-metrics A10). Every SDLC reason
    /// resolves to a summary; a domain with no codes is a 404, never `{}`.
    #[tokio::test]
    async fn a_reason_domain_is_served_whole_and_an_unknown_one_is_not_found() {
        let (app, _state) = test_app().await;
        let (st, body) = req(app.clone(), "GET", "/api/reason-codes/sdlc_metrics", None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let reasons = body["reasons"].as_object().expect("keyed by code");
        let codes = sensei_engine::sdlc::registered_reasons();
        assert!(!codes.is_empty(), "the datafile registers sdlc_metrics codes");
        for code in codes {
            assert!(
                reasons[&code]["summary"].as_str().is_some_and(|s| !s.is_empty()),
                "{code} has a summary"
            );
        }
        let (st, _) = req(app, "GET", "/api/reason-codes/no_such_domain", None).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }

    /// `GET /api/metrics/status?repo=` — one repository's per-metric computation
    /// state, which answers "why is there no row for today?" in one read (it
    /// previously needed three tables and the planner's source).
    ///
    /// Five properties, each one a way the endpoint could lie:
    ///
    /// 1. **The reason vocabulary travels once, and every row's code resolves in
    ///    it.** A `reason_code` with no entry in `reasons` renders as a bare slug,
    ///    which is the failure this registry exists to prevent.
    /// 2. **A known repository has a row for EVERY registry metric.** The view
    ///    cross-joins on purpose: a metric that never ran still needs a row, or its
    ///    absence is the one thing you cannot explain.
    /// 3. **A deactivation is OBSERVABLE.** This is the gap #140 recorded — the
    ///    repo-scope skip had never been seen live, because with no row appearing
    ///    either way, "the gate works" and "the gate does nothing" looked identical.
    ///    Here the ruling changes `reason_code` to `deactivated` and carries the
    ///    remedy, so the two are finally distinguishable.
    /// 4. **An unknown repository is a 404, not an empty success.** Because of the
    ///    cross join, a known repository ALWAYS has rows — so `[]` can only mean the
    ///    key names nothing, and reporting that as a 200 would read as "this
    ///    repository has no metrics".
    /// 5. **`repo` is required, and its absence is a 400 — never "all of them".**
    ///    The unbounded read is the defect this asserts against: `repositories ×
    ///    metrics` is 1,943 rows on the dev install but 10,928,780 in `sensei_test`
    ///    (3,619 repositories × 3,019 accumulated synthetic metrics), where it
    ///    exhausted the request. A silent default to "all" would be a latent
    ///    outage on any large install.
    ///
    /// The registry-coverage check is BRACKETED rather than equal to one count:
    /// sibling tests in this binary seed and drop `sensei.metrics` rows
    /// concurrently, so a single `count(*)` compared for equality is off by however
    /// many landed mid-read. Bracketing is what is actually knowable under
    /// concurrency, and still fails loudly if the cross join drops metrics.
    #[tokio::test]
    async fn get_metric_status_endpoint() {
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4();
        let (pid, fid) =
            sensei_store::pg_store::test_support::seed_metrics_workspace_folder(&state.pg, &uniq)
                .await;
        let rid =
            sensei_store::pg_store::test_support::seed_bare_repository(&state.pg, &pid, &uniq)
                .await;
        let repo_key = format!("test/bare-{uniq}");
        let key = format!("_test:status:{}", uuid::Uuid::new_v4());
        let mid = seed_metric(&state.pg, &key, "pct", "higher_better").await;

        // ── 5: no `repo` is a 400, not a whole-estate read ──────────────────
        let (st, _) = req(app.clone(), "GET", "/api/metrics/status", None).await;
        assert_eq!(
            st,
            StatusCode::BAD_REQUEST,
            "a missing repo is a 400 — defaulting to every repository is an \
             unbounded cross join (10.9M rows in sensei_test)"
        );

        // ── 1 + 2: the read, then the two structural properties ─────────────
        let (st, body) =
            req(app.clone(), "GET", &format!("/api/metrics/status?repo={repo_key}"), None).await;
        assert_eq!(st, StatusCode::OK);
        let reasons = body["reasons"].as_object().expect("the reason vocabulary is an object");
        assert!(!reasons.is_empty(), "the reason registry is served, not omitted");
        for (code, r) in reasons {
            assert!(
                r["summary"].as_str().is_some_and(|s| !s.is_empty()),
                "reason `{code}` carries a summary line: {r}"
            );
            assert!(
                r["kind"].as_str().is_some_and(|s| !s.is_empty()),
                "reason `{code}` carries a kind, so the UI can tell fine from broken: {r}"
            );
        }

        assert_eq!(body["repo_key"], repo_key.as_str(), "the read names the repository it is for");
        let rows = body["metrics"].as_array().expect("metrics is an array");

        // ONE row per registry metric, asserted as DISTINCTNESS rather than a count.
        // A count cannot be checked here: sibling tests seed and drop registry rows
        // throughout, so the number oscillates and even a before/after bracket is
        // unsound (observed: 3,096 rows against a 3,093..=3,094 bracket).
        //
        // Distinctness is also the property most at risk — the `computed` join added
        // for #128 fans out and duplicates every row if its grouping is wrong, which
        // a count would only catch by accident.
        let mut seen = std::collections::HashSet::new();
        for row in rows {
            let m = row["metric"].as_str().expect("every row names its metric");
            assert!(seen.insert(m), "metric `{m}` appears twice — the join fanned out");
        }

        for row in rows {
            let code = row["reason_code"].as_str().unwrap_or_default();
            assert!(
                reasons.contains_key(code),
                "row's reason_code `{code}` resolves in the served vocabulary: {row}"
            );
        }

        // The seeded metric has never computed for this fresh repository, and that
        // is a real state with its own code — not a blank.
        let seeded = rows
            .iter()
            .find(|r| r["metric"].as_str() == Some(key.as_str()))
            .expect("the seeded metric has a row for this repository");
        assert_eq!(
            seeded["reason_code"], "never_computed",
            "a metric with no watermark reports never_computed, never an empty reason"
        );
        assert_eq!(seeded["deactivated"], false, "nothing has been switched off yet");
        assert!(
            seeded["sealed_through"].is_null(),
            "a never-computed metric has no watermark — honest-null, never a fabricated date"
        );

        // ── 3: the deactivation the daemon mirrors from the dōjō is visible ──
        sqlx_core::query::query(
            "INSERT INTO sensei.metric_deactivations (repository_id, metric_key) VALUES ($1, $2)",
        )
        .bind(rid)
        .bind(&key)
        .execute(state.pg.pool())
        .await
        .unwrap();

        let (st, body) =
            req(app.clone(), "GET", &format!("/api/metrics/status?repo={repo_key}"), None).await;
        assert_eq!(st, StatusCode::OK);
        let after = body["metrics"]
            .as_array()
            .expect("the read carries the repository's rows")
            .iter()
            .find(|r| r["metric"].as_str() == Some(key.as_str()))
            .cloned()
            .expect("the seeded metric still has a row");
        assert_eq!(after["deactivated"], true, "the mirrored ruling is reported");
        assert_eq!(
            after["reason_code"], "deactivated",
            "a choice outranks progress: the row says deactivated, not never_computed"
        );
        assert!(
            body["reasons"]["deactivated"]["remedy"].as_str().is_some_and(|s| !s.is_empty()),
            "the deactivated reason carries what to DO — it is a refusal, not a fault"
        );

        // ── 5: VALUES but no watermark is not "never computed" ──────────────
        // Measured on the live install: 201 pairs read `never_computed`, and 12 of
        // them had metric values as recent as that day. The cause is cadence — a
        // SNAPSHOT group (`cost`, `coverage`, `knowledge`) computes today-only and
        // writes NO watermark by design (`planner::snapshot_active`), so keying the
        // reason on the watermark alone calls a working group "never run".
        //
        // Asserted on the OBSERVATION, not on a classification: this seeded metric
        // has a value and no watermark, which is all the view can see. Naming the
        // state after the observation is what keeps it honest for the other way to
        // reach it too — a day-keyed group that wrote days and then failed to seal.
        //
        // The step-3 deactivation is lifted first: a tenant's ruling outranks
        // progress by design, so leaving it would mask the state under test rather
        // than testing it.
        sqlx_core::query::query("DELETE FROM sensei.metric_deactivations WHERE repository_id = $1")
            .bind(rid)
            .execute(state.pg.pool())
            .await
            .unwrap();
        state
            .pg
            .upsert_workspace_metric_repo(&MetricRow {
                metric_id: &mid,
                repository_id: &rid,
                scope: "repo",
                identity: None,
                commit_sha: None,
                computed_on: chrono::Utc::now().date_naive(),
                grain: "daily",
                value: 0.5,
                props: &serde_json::json!({}),
                source: "measured",
            })
            .await
            .unwrap();

        let (st, body) =
            req(app.clone(), "GET", &format!("/api/metrics/status?repo={repo_key}"), None).await;
        assert_eq!(st, StatusCode::OK);
        let valued = body["metrics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["metric"].as_str() == Some(key.as_str()))
            .cloned()
            .expect("the seeded metric still has a row");
        assert_ne!(
            valued["reason_code"], "never_computed",
            "this pair HAS a value, so 'never computed' is a false statement about it"
        );
        assert_eq!(
            valued["reason_code"], "no_day_cursor",
            "values with no watermark is its own state: computed, but this group \
             keeps no day cursor"
        );
        assert_eq!(
            valued["cadence"], "snapshot",
            "cadence follows the same observation — no cursor to advance"
        );
        assert!(
            body["reasons"]["no_day_cursor"]["summary"].as_str().is_some_and(|s| !s.is_empty()),
            "the new code resolves in the served vocabulary rather than rendering \
             as a bare slug"
        );

        // ── 6: a SEALED pair with no values is current, not "never computed" ──
        // The regression the first fix introduced, caught only against live data:
        // deciding "never" from the values alone moved 1,126 pairs out of `sealed`,
        // because a day group SEALS AN EMPTY DAY. A repository whose days are all
        // settled and which simply had nothing to measure is fully covered.
        //
        // This seals the group's cursor WITHOUT writing a value, which is exactly
        // that shape.
        let bare_key = format!("_test:bare:{}", uuid::Uuid::new_v4());
        let bare_mid = seed_metric(&state.pg, &bare_key, "pct", "higher_better").await;
        let group: (String,) =
            sqlx_core::query_as::query_as("SELECT task_name FROM sensei.metrics WHERE id = $1")
                .bind(bare_mid)
                .fetch_one(state.pg.pool())
                .await
                .unwrap();
        state
            .pg
            .advance_metric_watermark(&rid, &group.0, chrono::Utc::now().date_naive())
            .await
            .unwrap();

        let (st, body) =
            req(app.clone(), "GET", &format!("/api/metrics/status?repo={repo_key}"), None).await;
        assert_eq!(st, StatusCode::OK);
        let bare = body["metrics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["metric"].as_str() == Some(bare_key.as_str()))
            .cloned()
            .expect("the cursor-only metric has a row");
        assert!(
            bare["last_computed_on"].is_null(),
            "fixture check: this pair has no values, which is the case under test"
        );
        assert_eq!(
            bare["reason_code"], "sealed",
            "a settled cursor means covered — an empty day still seals, so having \
             no values is not 'never computed'"
        );
        assert_eq!(bare["cadence"], "day", "a cursor exists, so the cadence is day");

        sqlx_core::query::query("DELETE FROM sensei.metrics WHERE id = $1")
            .bind(bare_mid)
            .execute(state.pg.pool())
            .await
            .unwrap();

        // ── 4: unknown repository is a 404, never an empty 200 ──────────────
        let (st, _) =
            req(app, "GET", &format!("/api/metrics/status?repo=test/does-not-exist-{uniq}"), None)
                .await;
        assert_eq!(
            st,
            StatusCode::NOT_FOUND,
            "an unknown repo_key is a 404 — an empty 200 would read as \
             'this repository has no metrics'"
        );

        sqlx_core::query::query("DELETE FROM sensei.metric_deactivations WHERE repository_id = $1")
            .bind(rid)
            .execute(state.pg.pool())
            .await
            .unwrap();
        sqlx_core::query::query("DELETE FROM sensei.metrics WHERE id = $1")
            .bind(mid)
            .execute(state.pg.pool())
            .await
            .unwrap();
        // Drops the workspace, its folders, and the repositories seeded onto them —
        // including `rid`, so there is no separate repository delete here.
        sensei_store::pg_store::test_support::cleanup_metrics_fixture(
            &state.pg,
            &pid,
            Some(&fid),
            &[],
        )
        .await;
    }

    /// `GET /api/metrics/status/summary` — the whole estate, aggregated. The
    /// bounded companion to the per-repository read, and the reason the latter can
    /// require `?repo=`.
    ///
    /// Three properties:
    ///
    /// 1. **Each repository appears EXACTLY ONCE, with its reasons merged.** The
    ///    seeded repository is given TWO distinct reason codes on purpose — one
    ///    metric deactivated, the rest never computed — because with a single code
    ///    a repository is one row and no grouping bug can show. That is not
    ///    hypothetical: the first version of this test seeded one code, and a probe
    ///    that removed the store's `ORDER BY` (which the handler's run-length
    ///    grouping then depended on) did NOT fail it. The handler now accumulates
    ///    into a map keyed on `repository_id`, and this asserts the merge.
    /// 2. **`total` equals the sum of its own counts**, and lands in the registry
    ///    bracket. A tally that does not equal the thing it names is the defect.
    /// 3. **Every counted code resolves in `reasons`** — same contract as the
    ///    per-repository read, so a client can rank by `precedence` without
    ///    inventing a fallback for a code it does not recognise.
    #[tokio::test]
    async fn get_metric_status_summary_endpoint() {
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4();
        let (pid, fid) =
            sensei_store::pg_store::test_support::seed_metrics_workspace_folder(&state.pg, &uniq)
                .await;
        let rid =
            sensei_store::pg_store::test_support::seed_bare_repository(&state.pg, &pid, &uniq)
                .await;
        let repo_key = format!("test/bare-{uniq}");

        // A SECOND reason code for this repository, so grouping has something to
        // merge. Without it the repository is a single row and property 1 is
        // vacuous — it passes whether the handler groups correctly or not.
        let key = format!("_test:summary:{}", uuid::Uuid::new_v4());
        let mid = seed_metric(&state.pg, &key, "pct", "higher_better").await;
        sqlx_core::query::query(
            "INSERT INTO sensei.metric_deactivations (repository_id, metric_key) VALUES ($1, $2)",
        )
        .bind(rid)
        .bind(&key)
        .execute(state.pg.pool())
        .await
        .unwrap();

        let (st, body) = req(app, "GET", "/api/metrics/status/summary", None).await;
        assert_eq!(st, StatusCode::OK);
        let reasons = body["reasons"].as_object().expect("the reason vocabulary travels here too");
        let repos = body["repositories"].as_array().expect("repositories is an array");

        // 1: exactly once, with BOTH of its reason codes merged into one entry.
        let ours: Vec<_> =
            repos.iter().filter(|r| r["repo_key"].as_str() == Some(repo_key.as_str())).collect();
        assert_eq!(
            ours.len(),
            1,
            "the seeded repository appears exactly once — a second entry means its \
             reasons were split across entries with partial counts"
        );
        let ours = ours[0];

        // 2: the tally equals what it names, twice over.
        let by_reason = ours["by_reason"].as_object().expect("by_reason is a code → count map");
        assert!(
            by_reason.contains_key("deactivated") && by_reason.contains_key("never_computed"),
            "both of the repository's reason codes landed in ONE entry — this is the \
             merge property, and it is only testable because the fixture seeds two: {ours}"
        );
        let summed: i64 = by_reason.values().filter_map(serde_json::Value::as_i64).sum();
        assert_eq!(
            ours["total"].as_i64(),
            Some(summed),
            "total equals the sum of its own per-reason counts: {ours}"
        );
        // No count bracket: the registry oscillates under concurrent tests, so the
        // only sound statement is that the repository is counted at all and its
        // tally is self-consistent (asserted just above).
        assert!(summed > 0, "the seeded repository is counted, not omitted");

        // 3: no unresolvable code.
        for code in by_reason.keys() {
            assert!(
                reasons.contains_key(code),
                "counted reason `{code}` resolves in the served vocabulary"
            );
        }

        sqlx_core::query::query("DELETE FROM sensei.metric_deactivations WHERE repository_id = $1")
            .bind(rid)
            .execute(state.pg.pool())
            .await
            .unwrap();
        sqlx_core::query::query("DELETE FROM sensei.metrics WHERE id = $1")
            .bind(mid)
            .execute(state.pg.pool())
            .await
            .unwrap();
        sensei_store::pg_store::test_support::cleanup_metrics_fixture(
            &state.pg,
            &pid,
            Some(&fid),
            &[],
        )
        .await;
    }

    /// `GET /api/graph/imports` — what import edges ARE, not merely that they are
    /// unresolved.
    ///
    /// MEASURED: 136,484 import edges, 0% resolved — which reads as total failure
    /// and is not. 81% (110,501) point outside the indexed codebase: `node:fs`,
    /// `java.util.List`, `lombok.Getter`. Those are complete facts about a file's
    /// dependencies, not resolutions that failed. Only ~19% could ever point at a
    /// local node.
    ///
    /// Same misattribution `sensei.metric_status` carried before #128, and the same
    /// remedy: name the state instead of implying one.
    ///
    /// Three properties:
    ///
    /// 1. **Every class in the served breakdown is a known label**, so a caller
    ///    never renders a bare slug.
    /// 2. **The per-class edge counts sum to the total.** A breakdown that does not
    ///    add up is worse than no breakdown — it invites the reader to trust a
    ///    number that is missing rows.
    /// 3. **External and local are reported separately**, because conflating them
    ///    is the entire defect. An install with any import at all must report a
    ///    non-zero external share, since every codebase imports something it does
    ///    not contain.
    #[tokio::test]
    async fn get_graph_imports_breakdown_endpoint() {
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4();
        let (pid, fid) =
            sensei_store::pg_store::test_support::seed_metrics_workspace_folder(&state.pg, &uniq)
                .await;

        // One of each shape, so the breakdown has something known to report.
        let src = state
            .pg
            .seed_node(&fid, "file", "src/probe.ts", "src/probe.ts", None, None, None, None)
            .await
            .unwrap();
        for target in ["node:fs", "java.util.List", "./sibling", "$lib/x", "crate::db", "@/alias"] {
            state
                .pg
                .insert_edge(
                    &fid,
                    &src,
                    sensei_store::pg_store::EdgeTarget::Unresolved {
                        name: Some(target),
                        file: None,
                    },
                    "imports",
                )
                .await
                .unwrap();
        }

        let (st, body) = req(app, "GET", "/api/graph/imports", None).await;
        assert_eq!(st, StatusCode::OK);

        let classes = body["classes"].as_object().expect("classes is a code → counts map");
        const KNOWN: [&str; 5] =
            ["external", "relative", "sveltekit-alias", "ts-alias", "internal"];
        for name in classes.keys() {
            assert!(
                KNOWN.contains(&name.as_str()),
                "class `{name}` is a known label, not a bare slug"
            );
        }

        // 2: the breakdown adds up.
        let summed: i64 = classes.values().filter_map(|v| v["edges"].as_i64()).sum();
        assert_eq!(
            body["total_edges"].as_i64(),
            Some(summed),
            "the per-class counts sum to the total: {body}"
        );

        // 3: external is reported, and separately from local.
        let external = classes["external"]["edges"].as_i64().unwrap_or(0);
        assert!(
            external > 0,
            "every codebase imports something it does not contain — reporting zero \
             external means the two are still conflated"
        );
        assert!(
            classes.contains_key("relative"),
            "the local classes are reported alongside, not folded into external"
        );
        assert!(
            body["external_edges"].as_i64().unwrap_or(0) >= external,
            "the headline external count agrees with the per-class figure"
        );

        // The seeded shapes each landed in their own class.
        for expected in ["external", "relative", "sveltekit-alias", "ts-alias", "internal"] {
            assert!(
                classes.contains_key(expected),
                "seeded a `{expected}` import, so the breakdown reports it: {body}"
            );
        }

        sensei_store::pg_store::test_support::cleanup_metrics_fixture(
            &state.pg,
            &pid,
            Some(&fid),
            &[],
        )
        .await;
    }

    /// `GET /api/dojo/sync-state` — when each entity last agreed with the dōjō,
    /// and what went wrong if it is not agreeing now.
    ///
    /// The store has three WRITERS (`mark_synced` / `mark_sync_error` /
    /// `mark_sync_skipped`) and had no reader at all, so nothing could show this.
    ///
    /// Four properties:
    ///
    /// 1. **A failure keeps `synced_at`.** `mark_sync_error` deliberately does not
    ///    clear it, because it still says when the two sides last agreed — the
    ///    first thing worth knowing when a sync starts failing. If the read drops
    ///    it, a broken-since-Tuesday entity is indistinguishable from one that has
    ///    never synced.
    /// 2. **`last_error` travels.** A row that says `error` with no message sends
    ///    the reader to the logs for something the table already knows.
    /// 3. **`skipped` is not `error`.** Deliberate and faulty must stay
    ///    distinguishable — the distinction `sensei.sync_state` was built for.
    /// 4. **A success CLEARS the error.** A stale message beside a `synced` state
    ///    reads as "it failed".
    /// `GET /api/dojo/repositories?persona=` is routed (WP8): the app's sync toggle
    /// reads the dōjō's rulings through it. Without a persona it is a 400 that
    /// names the field — never a 404 (unrouted) or an empty list.
    #[tokio::test]
    async fn get_dojo_repositories_is_routed_and_needs_a_persona() {
        let (app, _state) = test_app().await;
        let (st, body) = req(app, "GET", "/api/dojo/repositories", None).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{body}");
        assert!(body["error"].as_str().unwrap_or_default().contains("persona"), "{body}");
    }

    /// The rulings list the person's repositories and spend their session: a page
    /// on a foreign origin must not read them through the daemon.
    #[tokio::test]
    async fn get_dojo_repositories_refuses_a_foreign_origin() {
        let (app, _state) = test_app().await;
        let request = local_request()
            .method("GET")
            .uri("/api/dojo/repositories?persona=slot-1")
            .header("origin", "https://evil.example")
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(request).await.unwrap();
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn get_dojo_sync_state_endpoint() {
        use sensei_store::pg_store::sync::SyncMark;
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4();
        let ok_key = format!("test/sync-ok-{uniq}");
        let err_key = format!("test/sync-err-{uniq}");
        let skip_key = format!("test/sync-skip-{uniq}");

        let ok = SyncMark { entity: "repository", key: &ok_key, direction: "push", persona: "p" };
        let err = SyncMark { entity: "repository", key: &err_key, direction: "push", persona: "p" };
        let skip =
            SyncMark { entity: "repository", key: &skip_key, direction: "push", persona: "p" };

        state.pg.mark_synced(&ok, Some(7)).await.unwrap();
        // Synced FIRST, then failed — so this row carries both a `synced_at` and
        // an error, which is property 1.
        state.pg.mark_synced(&err, None).await.unwrap();
        state.pg.mark_sync_error(&err, "the dojo refused: 402").await.unwrap();
        state.pg.mark_sync_skipped(&skip, "repository is private").await.unwrap();

        let (st, body) = req(app, "GET", "/api/dojo/sync-state", None).await;
        assert_eq!(st, StatusCode::OK);
        let rows = body["entities"].as_array().expect("entities is an array");
        let find = |key: &str| {
            rows.iter()
                .find(|r| r["entity_key"].as_str() == Some(key))
                .unwrap_or_else(|| panic!("row for {key} is served"))
                .clone()
        };

        let ok_row = find(&ok_key);
        assert_eq!(ok_row["state"], "synced");
        assert!(ok_row["synced_at"].is_string(), "a synced row carries when it agreed");
        assert!(ok_row["last_error"].is_null(), "nothing failed, so no message");

        // ── 1 + 2: a failure keeps the last agreement AND carries the reason ──
        let err_row = find(&err_key);
        assert_eq!(err_row["state"], "error");
        assert_eq!(
            err_row["last_error"], "the dojo refused: 402",
            "the error travels — otherwise the reader goes to the logs for \
             something this table already knows"
        );
        assert!(
            err_row["synced_at"].is_string(),
            "a FAILED row keeps synced_at: it still says when the two sides last \
             agreed, and losing it makes broken-since-Tuesday look never-synced"
        );

        // ── 3: deliberate is not faulty ─────────────────────────────────────
        let skip_row = find(&skip_key);
        assert_eq!(
            skip_row["state"], "skipped",
            "a deliberate skip stays distinguishable from a fault — the whole \
             reason sync_state has four states rather than a boolean"
        );
        assert_eq!(skip_row["last_error"], "repository is private");

        // ── 4: recovering clears the message ────────────────────────────────
        state.pg.mark_synced(&err, Some(9)).await.unwrap();
        let (st, body) = req(
            crate::api::routes::create_router(state.clone()),
            "GET",
            "/api/dojo/sync-state",
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let recovered = body["entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["entity_key"].as_str() == Some(err_key.as_str()))
            .cloned()
            .expect("the recovered row is still served");
        assert_eq!(recovered["state"], "synced");
        assert!(
            recovered["last_error"].is_null(),
            "a stale error beside a synced state reads as 'it failed'"
        );

        sqlx_core::query::query("DELETE FROM sensei.sync_state WHERE entity_key = ANY($1)")
            .bind(vec![ok_key, err_key, skip_key])
            .execute(state.pg.pool())
            .await
            .unwrap();
    }

    /// 7.2 `GET /api/workspaces/{id}/metrics`: latest-per-metric + facets + trend +
    /// retired-metric exclusion (a retired metric's durable rows must NOT render).
    /// Also pins the never-fabricate cases — a workspace with no rows is honest-empty
    /// (200 []), an unknown workspace is a 404.
    #[tokio::test]
    async fn get_workspace_metrics_endpoint() {
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4();
        let pid =
            state.pg.create_workspace(&format!("_test:pme:{uniq}"), None, None).await.unwrap();
        // Repo-grain (_v2): `workspace_health` is a SHARED registry metric — a
        // NULL-repository write is unique only per (metric,day,grain), so concurrent
        // test workspaces collide on the fixed `w2` day. Pin its durable row to a
        // per-test repository so the retirement-exclusion assertion can't be poisoned
        // by another run's write.
        let (rid,): (uuid::Uuid,) = sqlx_core::query_as::query_as(
            "INSERT INTO sensei.repositories (repo_key, name) VALUES ($1, $1) RETURNING id",
        )
        .bind(format!("test/{uniq}"))
        .fetch_one(state.pg.pool())
        .await
        .unwrap();
        // The repository must reach the workspace through a folder: workspace_metrics
        // derives workspace_id from that link, so an unlinked repo's rows exist but
        // are invisible to every workspace-filtered read.
        sensei_store::pg_store::test_support::link_repository_to_workspace(
            &state.pg, &rid, &pid, "pme",
        )
        .await;

        // Base metric A (ratio) across TWO ISO weeks → weekly trend has prior/delta.
        let key_a = format!("_test:pme:{uniq}:cov");
        let mid_a = seed_metric(&state.pg, &key_a, "ratio", "higher_better").await;
        let w1 = chrono::NaiveDate::from_ymd_opt(2020, 1, 6).unwrap(); // Monday
        let w2 = chrono::NaiveDate::from_ymd_opt(2020, 1, 13).unwrap(); // next Monday
        state
            .pg
            .upsert_workspace_metric_repo(&MetricRow {
                metric_id: &mid_a,
                repository_id: &rid,
                scope: "user",
                identity: None,
                commit_sha: None,
                computed_on: w1,
                grain: "daily",
                value: 0.5,
                props: &serde_json::json!({"numerator": 1, "denominator": 2}),
                source: "measured",
            })
            .await
            .unwrap();
        state
            .pg
            .upsert_workspace_metric_repo(&MetricRow {
                metric_id: &mid_a,
                repository_id: &rid,
                scope: "user",
                identity: None,
                commit_sha: None,
                computed_on: w2,
                grain: "daily",
                value: 0.75,
                props: &serde_json::json!({"numerator": 3, "denominator": 4}),
                source: "measured",
            })
            .await
            .unwrap();

        // Base metric B (ratio) — a SINGLE week → no prior period (trend is null).
        let key_b = format!("_test:pme:{uniq}:dup");
        let mid_b = seed_metric(&state.pg, &key_b, "ratio", "lower_better").await;
        state
            .pg
            .upsert_workspace_metric_repo(&MetricRow {
                metric_id: &mid_b,
                repository_id: &rid,
                scope: "user",
                identity: None,
                commit_sha: None,
                computed_on: w1,
                grain: "daily",
                value: 0.25,
                props: &serde_json::json!({"numerator": 1, "denominator": 4}),
                source: "measured",
            })
            .await
            .unwrap();

        // A RETIRED metric with a durable daily row: workspace_health carries a past
        // effective_until in the registry (retirement is in-place, never hand-delete a
        // row), so its stored value must NOT render as an active card — asserted below.
        let (health_mid,): (uuid::Uuid,) = sqlx_core::query_as::query_as(
            "SELECT id FROM sensei.metrics WHERE key = 'workspace_health'",
        )
        .fetch_one(state.pg.pool())
        .await
        .expect("workspace_health seeded in registry");
        state
            .pg
            .upsert_workspace_metric_repo(&MetricRow {
                metric_id: &health_mid,
                repository_id: &rid,
                scope: "user",
                identity: None,
                commit_sha: None,
                computed_on: w2,
                grain: "daily",
                value: 82.0,
                props: &serde_json::json!({"components": 2}),
                source: "measured",
            })
            .await
            .unwrap();

        let (st, body) =
            req(app.clone(), "GET", &format!("/api/workspaces/{pid}/metrics"), None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let metrics = body["metrics"].as_array().expect("metrics array");

        let a = metrics
            .iter()
            .find(|m| m["metric"].as_str() == Some(key_a.as_str()))
            .expect("metric A present");
        assert_eq!(a["value"], 0.75, "latest daily value for A");
        assert_eq!(a["purpose"], "test purpose", "facet: purpose attached");
        assert_eq!(a["direction"], "higher_better", "facet: direction attached");
        assert_eq!(a["how_to_read"], "test how", "facet: how_to_read attached");
        // Trend attached where available: A has two weekly periods → prior/delta.
        assert_eq!(a["prior"].as_f64(), Some(0.5), "A weekly prior (Σnum/Σden of week 1)");
        assert_eq!(a["delta"].as_f64(), Some(0.25), "A weekly delta = value - prior");

        let b = metrics
            .iter()
            .find(|m| m["metric"].as_str() == Some(key_b.as_str()))
            .expect("metric B present");
        assert_eq!(b["value"], 0.25);
        // The sparklines' daily series ride along, dated (the app read one series
        // per metric, 27 requests, after this one returned).
        assert_eq!(
            body["series"][key_b.as_str()],
            serde_json::json!([{ "period": w1.to_string(), "value": 0.25 }]),
            "{body}"
        );
        // Honest-null trend: B has a single week → prior/delta null, never a fake 0.
        assert!(b["prior"].is_null(), "B has no prior week — null, not a fabricated 0");
        assert!(b["delta"].is_null());

        // Retired-metric exclusion: workspace_health is past its effective_until, so
        // even with a durable daily row the endpoint filters it out of the active
        // dashboard (get_workspace_metrics' ACTIVE_METRIC_PREDICATE) — never a stale card.
        assert!(
            metrics.iter().all(|m| m["metric"].as_str() != Some("workspace_health")),
            "retired workspace_health is excluded from the active metrics, not rendered as a stale card"
        );

        // Honest-empty: a workspace with NO metric rows → 200 with an empty list.
        let empty_pid = state
            .pg
            .create_workspace(&format!("_test:pme-empty:{uniq}"), None, None)
            .await
            .unwrap();
        let (st, body) =
            req(app.clone(), "GET", &format!("/api/workspaces/{empty_pid}/metrics"), None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(
            body["metrics"].as_array().map(|a| a.len()),
            Some(0),
            "no rows → honest-empty list, not a fabricated row"
        );

        // Unknown workspace id → 404 (matches GET /api/workspaces/{id}/ftr), never a 200-empty.
        let (st, _) =
            req(app, "GET", &format!("/api/workspaces/{}/metrics", uuid::Uuid::new_v4()), None)
                .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "unknown workspace → 404, never a fabricated empty");

        // cleanup — workspace_metrics cascade from the metric + workspace; the shared
        // workspace_health registry row is left intact (its test row cascades w/ pid).
        sqlx_core::query::query("DELETE FROM sensei.metrics WHERE id = ANY($1)")
            .bind(vec![mid_a, mid_b])
            .execute(state.pg.pool())
            .await
            .unwrap();
        sqlx_core::query::query("DELETE FROM sensei.workspaces WHERE id = ANY($1)")
            .bind(vec![pid, empty_pid])
            .execute(state.pg.pool())
            .await
            .unwrap();
        // Repo-grain: drop the per-test repository (its uniq-derived repo_key must not
        // leak — the health_mid row already cascaded with `pid`).
        sqlx_core::query::query("DELETE FROM sensei.repositories WHERE id = $1")
            .bind(rid)
            .execute(state.pg.pool())
            .await
            .unwrap();
    }

    /// 8.2: the legacy FTR surfaces — the HTTP route `GET /api/metrics/{workspace}`
    /// and the MCP `get_metrics` tool — are store-backed and NEVER fabricate a `0`
    /// FTR on a miss. A workspace WITH `ftr` rows reports the store number (the same
    /// Σnum/Σden `/workspaces/{id}/ftr` serves); a workspace WITHOUT any is honest
    /// `null`, not `0.0`. Both surfaces are pinned.
    #[tokio::test]
    async fn no_fabricated_zero_ftr_in_metrics_surfaces() {
        let (app, state) = test_app().await;
        let (ftr_mid,): (uuid::Uuid,) =
            sqlx_core::query_as::query_as("SELECT id FROM sensei.metrics WHERE key = 'ftr'")
                .fetch_one(state.pg.pool())
                .await
                .expect("ftr metric seeded in registry");
        let today = chrono::Utc::now().date_naive();

        // Workspace WITH ftr data — folder name is what both surfaces resolve on.
        let uniq_has = uuid::Uuid::new_v4();
        let (pid_has, fid_has) =
            sensei_store::pg_store::test_support::seed_metrics_workspace_folder(
                &state.pg, &uniq_has,
            )
            .await;
        let name_has = format!("metrics-{uniq_has}");
        // Repo-grain (_v2): `ftr` is a SHARED registry metric — a NULL-repository write
        // is unique only per (metric,day,grain), so concurrent test workspaces writing
        // `today` collide and steal each other's workspace_id. Pin it to the fixture's
        // repository (scope=user) so this workspace's row is its own.
        let rid_has =
            sensei_store::pg_store::test_support::repository_for_folder(&state.pg, &fid_has).await;
        state
            .pg
            .upsert_workspace_metric_repo(&MetricRow {
                metric_id: &ftr_mid,
                repository_id: &rid_has,
                scope: "user",
                identity: None,
                commit_sha: None,
                computed_on: today,
                grain: "daily",
                value: 0.75,
                props: &serde_json::json!({"numerator": 3, "denominator": 4}),
                source: "measured",
            })
            .await
            .unwrap();

        // Workspace WITHOUT any ftr data.
        let uniq_no = uuid::Uuid::new_v4();
        let (pid_no, fid_no) = sensei_store::pg_store::test_support::seed_metrics_workspace_folder(
            &state.pg, &uniq_no,
        )
        .await;
        let name_no = format!("metrics-{uniq_no}");
        let rid_no =
            sensei_store::pg_store::test_support::repository_for_folder(&state.pg, &fid_no).await;

        // ── HTTP surface: GET /api/metrics/{workspace} ──────────────────────
        let (st, body) = req(app.clone(), "GET", &format!("/api/metrics/{name_has}"), None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert!(
            (body["ftr"].as_f64().expect("ftr is a number when data exists") - 0.75).abs() < 1e-9,
            "HTTP ftr = store Σnum/Σden (0.75), not a re-computed completion rate"
        );

        let (st, body) = req(app.clone(), "GET", &format!("/api/metrics/{name_no}"), None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert!(
            body["ftr"].is_null(),
            "HTTP ftr is honest-null with no data — NEVER a fabricated 0.0; got {}",
            body["ftr"]
        );

        // ── MCP surface: POST /api/mcp/call get_metrics ───────────────────
        let call =
            |name: &str| serde_json::json!({"tool": "get_metrics", "params": {"repoId": name}});
        let (st, body) = req(app.clone(), "POST", "/api/mcp/call", Some(call(&name_has))).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert!(
            (body["ftr"].as_f64().expect("mcp ftr is a number when data exists") - 0.75).abs()
                < 1e-9,
            "MCP ftr = store Σnum/Σden (0.75)"
        );

        let (st, body) = req(app.clone(), "POST", "/api/mcp/call", Some(call(&name_no))).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert!(
            body["ftr"].is_null(),
            "MCP ftr is honest-null with no data — NEVER a fabricated 0.0; got {}",
            body["ftr"]
        );

        // cleanup — sessions (none) + folders + workspaces; workspace_metrics cascade.
        sqlx_core::query::query("DELETE FROM sensei.folders WHERE id = ANY($1)")
            .bind(vec![fid_has, fid_no])
            .execute(state.pg.pool())
            .await
            .unwrap();
        sqlx_core::query::query("DELETE FROM sensei.workspaces WHERE id = ANY($1)")
            .bind(vec![pid_has, pid_no])
            .execute(state.pg.pool())
            .await
            .unwrap();
        // Repo-grain: drop the per-fixture repositories (folders.repository_id is
        // ON DELETE SET NULL, and the ftr row already cascaded with its workspace).
        sqlx_core::query::query("DELETE FROM sensei.repositories WHERE id = ANY($1)")
            .bind(vec![rid_has, rid_no])
            .execute(state.pg.pool())
            .await
            .unwrap();
    }

    /// 7.3 `GET /api/workspaces/{id}/metrics/{key}?grain=weekly`: the weekly series
    /// matches the view's re-derived Σnum/Σden (never the mean of daily ratios).
    /// Also pins: an invalid grain is a 400; an unknown key is honest-empty (200 []).
    #[tokio::test]
    async fn get_workspace_metric_series_endpoint() {
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4().simple().to_string();
        let pid =
            state.pg.create_workspace(&format!("_test_pms_{uniq}"), None, None).await.unwrap();
        let rid = sensei_store::pg_store::test_support::seed_bare_repository(
            &state.pg,
            &pid,
            &uuid::Uuid::new_v4(),
        )
        .await;
        let key = format!("_test_pms_{uniq}_cov"); // URL-safe (no colons) — it goes in the path
        let mid = seed_metric(&state.pg, &key, "ratio", "higher_better").await;

        // Four daily ratio rows across two ISO weeks, with UNEQUAL denominators
        // within each week so Σnum/Σden differs from the mean of daily ratios —
        // proving the weekly view re-derives from sums, not by averaging ratios.
        // (daily value = num/den; the weekly roll-up reads props, not this value.)
        let days = [
            (chrono::NaiveDate::from_ymd_opt(2020, 1, 6).unwrap(), 1, 1), // wk 01-06: ratio 1.000
            (chrono::NaiveDate::from_ymd_opt(2020, 1, 8).unwrap(), 1, 3), //           ratio 0.333
            (chrono::NaiveDate::from_ymd_opt(2020, 1, 13).unwrap(), 3, 4), // wk 01-13: ratio 0.750
            (chrono::NaiveDate::from_ymd_opt(2020, 1, 15).unwrap(), 3, 12), //           ratio 0.250
        ];
        for (d, num, den) in days {
            state
                .pg
                .upsert_workspace_metric_repo(&MetricRow {
                    metric_id: &mid,
                    repository_id: &rid,
                    scope: "user",
                    identity: None,
                    commit_sha: None,
                    computed_on: d,
                    grain: "daily",
                    value: num as f64 / den as f64,
                    props: &serde_json::json!({"numerator": num, "denominator": den}),
                    source: "measured",
                })
                .await
                .unwrap();
        }
        // Expected weekly values re-derived Σnum/Σden:
        //   wk1 = (1+1)/(1+3)  = 0.5   [mean of daily ratios would be 0.667 — rejected]
        //   wk2 = (3+3)/(4+12) = 0.375 [mean of daily ratios would be 0.5   — rejected]
        let expect = [
            (chrono::NaiveDate::from_ymd_opt(2020, 1, 6).unwrap(), 0.5_f64),
            (chrono::NaiveDate::from_ymd_opt(2020, 1, 13).unwrap(), 0.375_f64),
        ];

        let (st, body) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/metrics/{key}?grain=weekly"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["grain"], "weekly");
        assert_eq!(body["metric"].as_str(), Some(key.as_str()));
        assert_eq!(
            body["formula"].as_str(),
            Some("test formula"),
            "series carries the metric's formula facet (how it's calculated)"
        );
        let series = body["series"].as_array().expect("series array");
        assert_eq!(series.len(), 2, "one point per ISO week");
        for (point, (period, value)) in series.iter().zip(expect) {
            assert_eq!(
                point["period"].as_str(),
                Some(period.to_string().as_str()),
                "period is the week start"
            );
            let got = point["value"].as_f64().expect("numeric value");
            assert!(
                (got - value).abs() < 1e-9,
                "weekly value re-derived Σnum/Σden: got {got}, want {value}"
            );
        }

        // Invalid grain → 400 (never a silent default that would mismeasure).
        let (st, _) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/metrics/{key}?grain=yearly"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "invalid grain → 400");

        // Unknown metric key (no rows) → 200 with an empty series (honest-empty)
        // and an honest-null formula (the key names no registered metric).
        let (st, body) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/metrics/{key}_nope?grain=weekly"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(
            body["series"].as_array().map(|a| a.len()),
            Some(0),
            "unknown key → honest-empty series, not a failure"
        );
        assert!(
            body["formula"].is_null(),
            "unknown key → honest-null formula, not a fabricated string"
        );

        sqlx_core::query::query("DELETE FROM sensei.metrics WHERE id = $1")
            .bind(mid)
            .execute(state.pg.pool())
            .await
            .unwrap();
        sqlx_core::query::query("DELETE FROM sensei.workspaces WHERE id = $1")
            .bind(pid)
            .execute(state.pg.pool())
            .await
            .unwrap();
    }

    /// `GET /api/workspaces/{id}/metrics/{key}/sessions?day=YYYY-MM-DD`: the
    /// datapoint→sessions drill-down returns that day's measurable sessions
    /// (folder-join scope) with the structural one-liner fields; an absent or
    /// malformed `day` is a 400; a day with none is honest-empty (200 []).
    #[tokio::test]
    async fn get_workspace_metric_day_sessions_endpoint() {
        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4();
        let (pid, fid) =
            sensei_store::pg_store::test_support::seed_metrics_workspace_folder(&state.pg, &uniq)
                .await;
        let key = format!("_test_pmds_{}", uniq.simple()); // URL-safe (no colons) — it goes in the path

        let utc = |ts: &str| {
            chrono::DateTime::parse_from_rfc3339(ts).unwrap().with_timezone(&chrono::Utc)
        };
        // `client_session_id` is globally unique — scope the ids to this run's uniq.
        let sid = |n: &str| format!("cs-{n}-{}", uniq.simple());
        // Two measurable sessions on the target day + one in-flight (excluded).
        for (cs, task, outcome, ftr, turns, corr, at) in [
            (sid("1"), "task-a", Some("completed"), Some(true), 3, 0, "2020-06-15T12:00:00Z"),
            (sid("2"), "task-b", Some("corrected"), Some(false), 5, 2, "2020-06-15T20:00:00Z"),
            (sid("x"), "task-x", None, None, 0, 0, "2020-06-15T13:00:00Z"),
        ] {
            sqlx_core::query::query(
                "INSERT INTO activity.sessions
                    (folder_id, workspace_id, client_session_id, task, outcome, ftr, turns, corrections, started_at)
                 VALUES ($1, $2, $3, $4, $5::sensei.session_outcome, $6, $7, $8, $9)")
                .bind(fid).bind(pid).bind(cs).bind(task).bind(outcome).bind(ftr)
                .bind(turns).bind(corr).bind(utc(at))
                .execute(state.pg.pool()).await.unwrap();
        }

        // Happy path: 200 + the two measurable sessions (newest-first), each with the
        // structural fields the client renders its one-liner from.
        let (st, body) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/metrics/{key}/sessions?day=2020-06-15"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["day"], "2020-06-15");
        assert_eq!(body["metric"].as_str(), Some(key.as_str()));
        assert_eq!(
            body["count"].as_u64(),
            Some(2),
            "two measurable sessions that day (in-flight excluded)"
        );
        let sessions = body["sessions"].as_array().expect("sessions array");
        assert_eq!(sessions.len(), 2);
        let s0 = &sessions[0];
        assert_eq!(s0["client_session_id"].as_str(), Some(sid("2").as_str()), "newest-first");
        for field in ["outcome", "ftr", "turns", "corrections", "task", "summary", "started_at"] {
            assert!(s0.get(field).is_some(), "structural field {field} present");
        }
        assert_eq!(s0["outcome"], "corrected");
        assert_eq!(s0["ftr"], serde_json::json!(false));
        assert_eq!(s0["turns"], 5);
        assert_eq!(s0["corrections"], 2);

        // Absent day → 400 (no datapoint to scope to).
        let (st, _) =
            req(app.clone(), "GET", &format!("/api/workspaces/{pid}/metrics/{key}/sessions"), None)
                .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "absent day → 400");
        // Malformed day → 400 (never a silent default).
        let (st, _) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/metrics/{key}/sessions?day=nope"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "malformed day → 400");
        // A day with no measurable session → honest-empty (200 []).
        let (st, body) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/metrics/{key}/sessions?day=2019-01-01"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(body["count"].as_u64(), Some(0), "no sessions that day → honest-empty");

        sqlx_core::query::query("DELETE FROM activity.sessions WHERE folder_id = $1")
            .bind(fid)
            .execute(state.pg.pool())
            .await
            .unwrap();
        sqlx_core::query::query("DELETE FROM sensei.workspaces WHERE id = $1")
            .bind(pid)
            .execute(state.pg.pool())
            .await
            .unwrap();
    }

    /// The drill-down attaches a per-session, per-metric `observation` (the "why
    /// this session moved this metric" line). On a CACHE HIT it serves the stored
    /// model copy; on a MISS it serves the deterministic, row-derived fallback
    /// (title = metric label, detail = a structural line) — never blank, never
    /// fabricated. Seeds one `narration_cache` row for one session's exact
    /// `facts_hash` and leaves a second session uncached to pin both paths.
    #[tokio::test]
    async fn get_workspace_metric_day_sessions_attaches_observation() {
        use sensei_engine::analysis::session_metric_note::SessionMetricFacts;
        use sensei_model::model::analysis::narration::{InsightKind, facts_hash};

        let (app, state) = test_app().await;
        let uniq = uuid::Uuid::new_v4();
        let (pid, fid) =
            sensei_store::pg_store::test_support::seed_metrics_workspace_folder(&state.pg, &uniq)
                .await;
        // URL-safe key (goes in the path). seed_metric sets name = key and
        // how_to_read = 'test how', so label = key and meaning = "test how".
        let key = format!("_test_smo_{}", uniq.simple());
        let mid = seed_metric(&state.pg, &key, "ratio", "higher_better").await;

        let utc = |ts: &str| {
            chrono::DateTime::parse_from_rfc3339(ts).unwrap().with_timezone(&chrono::Utc)
        };
        let sid = |n: &str| format!("cs-{n}-{}", uniq.simple());
        // Two measurable sessions on the target day. The MISS one is newer → first.
        for (cs, task, summary, outcome, ftr, turns, corr, at) in [
            (
                sid("hit"),
                "task-hit",
                "did the hit thing",
                "completed",
                true,
                3,
                0,
                "2020-06-15T12:00:00Z",
            ),
            (
                sid("miss"),
                "task-miss",
                "did the miss thing",
                "corrected",
                false,
                5,
                2,
                "2020-06-15T20:00:00Z",
            ),
        ] {
            sqlx_core::query::query(
                "INSERT INTO activity.sessions
                    (folder_id, workspace_id, client_session_id, task, summary, outcome, ftr, turns, corrections, started_at)
                 VALUES ($1, $2, $3, $4, $5, $6::sensei.session_outcome, $7, $8, $9, $10)")
                .bind(fid).bind(pid).bind(cs).bind(task).bind(summary).bind(outcome).bind(ftr)
                .bind(turns).bind(corr).bind(utc(at))
                .execute(state.pg.pool()).await.unwrap();
        }

        // Seed the cache for exactly the HIT session's facts (label is display-only
        // and NOT hashed, so the meaning + session signals are what the hash keys on).
        let hit_row = serde_json::json!({
            "outcome": "completed", "ftr": true, "turns": 3, "corrections": 0,
            "task": "task-hit", "summary": "did the hit thing",
        });
        let hit_facts = SessionMetricFacts::from_session_row(&hit_row, &key, &key, "test how");
        let hit_hash =
            facts_hash(InsightKind::SessionMetricObservation, &hit_facts.to_facts_json());
        state
            .pg
            .upsert_narration_cache(&sensei_store::pg_store::NarrationRow {
                kind: "session_metric_observation",
                facts_hash: &hit_hash,
                title: "first-try win",
                detail: "this session resolved on the first attempt, lifting the rate",
                model_provider: None,
                model_id: None,
            })
            .await;

        let (st, body) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/metrics/{key}/sessions?day=2020-06-15"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let sessions = body["sessions"].as_array().expect("sessions array");
        assert_eq!(sessions.len(), 2);

        let by_id = |cs: &str| {
            sessions
                .iter()
                .find(|s| s["client_session_id"].as_str() == Some(cs))
                .unwrap_or_else(|| panic!("session {cs} present"))
        };

        // HIT: the stored model copy is served verbatim.
        let hit = by_id(&sid("hit"));
        assert_eq!(hit["observation"]["title"], "first-try win", "cache hit → stored model title");
        assert_eq!(
            hit["observation"]["detail"],
            "this session resolved on the first attempt, lifting the rate",
            "cache hit → stored model detail"
        );

        // MISS: the deterministic, row-derived fallback — title = metric label
        // (the seeded name == key), detail = the structural line from the row. This is
        // a NON-EFFORT metric (is_effort gates the correction count to ftr/rework_ratio),
        // so the fallback is the neutral "outcome · turns" line — the row's corrections
        // are deliberately NOT shown (they'd imply an effort relevance this metric lacks).
        let miss = by_id(&sid("miss"));
        assert_eq!(miss["observation"]["title"], key, "cache miss → metric label as title");
        assert_eq!(
            miss["observation"]["detail"], "outcome corrected; 5 turns",
            "cache miss → deterministic neutral line for a non-effort metric, never blank or fabricated"
        );

        sqlx_core::query::query(
            "DELETE FROM sensei.narration_cache WHERE kind = 'session_metric_observation' AND facts_hash = $1")
            .bind(&hit_hash).execute(state.pg.pool()).await.unwrap();
        sqlx_core::query::query("DELETE FROM activity.sessions WHERE folder_id = $1")
            .bind(fid)
            .execute(state.pg.pool())
            .await
            .unwrap();
        sqlx_core::query::query("DELETE FROM sensei.metrics WHERE id = $1")
            .bind(mid)
            .execute(state.pg.pool())
            .await
            .unwrap();
        sqlx_core::query::query("DELETE FROM sensei.workspaces WHERE id = $1")
            .bind(pid)
            .execute(state.pg.pool())
            .await
            .unwrap();
    }

    /// End-to-end automated-run flow through the REAL router against sensei_test:
    /// register a plan graph, flip both tasks, read nudges, mark the run done.
    /// Proves the AR routes dispatch to their handlers — including the static
    /// `/api/runs/plan` (must win over `/{id}`) and the two-param
    /// `/api/runs/{id}/tasks/{task_id}` — and that the stored graph reflects the flips.
    #[tokio::test]
    async fn automated_run_flow_through_the_router() {
        let (app, state) = test_app().await;
        let plan = serde_json::json!({
            "goal": "smoke the automated-run path",
            "plan": { "phases": [{ "title": "Build", "tasks": [
                { "id": "t1", "title": "one", "agent": "general-purpose", "model": "sonnet" },
                { "id": "t2", "title": "two", "model": "opus", "deps": ["t1"] }
            ]}]}
        });

        // register_plan → 201 + a running run (the static /plan route beats /{id}).
        let (st, body) = req(app.clone(), "POST", "/api/runs/plan", Some(plan)).await;
        assert_eq!(st, StatusCode::CREATED, "register_plan routed + created: {body}");
        assert_eq!(body["run"]["status"], "running");
        let run_id = body["run"]["id"].as_str().unwrap().to_string();

        // GET the run resolves (not swallowed by a static route).
        let (st, _) = req(app.clone(), "GET", &format!("/api/runs/{run_id}"), None).await;
        assert_eq!(st, StatusCode::OK, "GET /api/runs/{{id}} routed");

        // Flip both tasks done via the two-param /tasks/{task_id} route.
        let (st, _) = req(
            app.clone(),
            "POST",
            &format!("/api/runs/{run_id}/tasks/t1"),
            Some(serde_json::json!({ "state": "done" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "update_task_status routed (t1)");
        let (st, ok) = req(
            app.clone(),
            "POST",
            &format!("/api/runs/{run_id}/tasks/t2"),
            Some(serde_json::json!({ "state": "done" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(ok["state"], "done");

        // nudges → 200 with an empty list (no enrolled dojo in the test DB).
        let (st, nj) = req(app.clone(), "GET", &format!("/api/runs/{run_id}/nudges"), None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(nj["nudges"], serde_json::json!([]));

        // The stored plan graph reflects both flips (the authored-run source of truth).
        let rid = uuid::Uuid::parse_str(&run_id).unwrap();
        let g = state.pg.run_plan_graph(&rid).await.unwrap().unwrap();
        assert_eq!(g["phases"][0]["tasks"][0]["state"], "done");
        assert_eq!(g["phases"][0]["tasks"][1]["state"], "done");

        // report_run_outcome → terminal done.
        let (st, body) = req(
            app.clone(),
            "POST",
            &format!("/api/runs/{run_id}/outcome"),
            Some(serde_json::json!({ "outcome": "done", "summary": "smoke ok" })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(body["run"]["status"], "done");

        sqlx_core::query::query("DELETE FROM activity.runs WHERE id = $1")
            .bind(rid)
            .execute(state.pg.pool())
            .await
            .unwrap();
    }

    // #236 step 4e: signing in is joining — there is no pairing to post, so a
    // device token has nowhere to go.
    #[tokio::test]
    async fn a_membership_cannot_be_posted_only_joined_by_signing_in() {
        let (app, _) = test_app().await;
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/dojo/memberships")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"membership_id":"x","tenant_key":"a/b","kind":"employer","credential":"t"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::METHOD_NOT_ALLOWED);
    }

    // #236 step 4e: a rules source is a dōjō tenant, reached with the session
    // of the persona whose membership owns it — the source holds no key.
    #[tokio::test]
    async fn a_knowledge_source_registers_without_a_key_of_its_own() {
        let (app, state) = test_app().await;
        let url = format!("http://localhost:7755/v1/t/organization/src-{}", uuid::Uuid::new_v4());
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/knowledge/sources")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({ "name": "team rules", "url": url }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let id: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let id = uuid::Uuid::parse_str(id["id"].as_str().unwrap()).unwrap();
        let source = state.pg.get_knowledge_source(&id).await.unwrap().expect("registered");
        assert_eq!(source.url, url);
        state.pg.delete_knowledge_source(&id).await.unwrap();
    }

    // #263: a source is listed by its name, so a blank one is refused, not stored.
    #[tokio::test]
    async fn a_knowledge_source_with_a_blank_name_is_refused() {
        let (app, _) = test_app().await;
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/knowledge/sources")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({ "name": "  ", "url": "http://localhost:7755/v1/t/organization/x" })
                            .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    /// Full mode answers health at the same two paths degraded mode does, so a
    /// probe of `/api/health` does not 404 only when the daemon is healthy.
    #[tokio::test]
    async fn health_is_served_at_both_paths() {
        let (app, _) = test_app().await;
        for path in ["/health", "/api/health"] {
            let resp = app
                .clone()
                .oneshot(local_request().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK, "{path}");
        }
    }

    #[tokio::test]
    async fn health_check() {
        let (app, _) = test_app().await;
        let resp =
            app.oneshot(local_request().uri("/health").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        // /health now returns sensei_bootstrap::HealthPayload (Phase 1b).
        assert!(json["version"].is_string());
        assert_eq!(json["packageManager"]["id"], "homebrew");
        assert!(json["components"].is_array());
        assert_eq!(json["components"].as_array().unwrap().len(), 5);
        let status = json["status"].as_str().unwrap();
        assert!(
            matches!(status, "ok" | "needs-action" | "checking" | "resolving"),
            "unexpected status {status}"
        );
    }

    /// `/live` is the cheap probe `senseid status` and the CLI use (#102):
    /// version + uptime, and NO component check — the absence of
    /// `components` is the proof, since `/health` carries five and takes
    /// seconds on Windows (Podman VM calls behind a 3 s timeout).
    #[tokio::test]
    async fn live_skips_the_component_check() {
        let (app, _) = test_app().await;
        let resp =
            app.oneshot(local_request().uri("/live").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(json["version"].is_string(), "{json}");
        assert!(json["uptime_seconds"].is_number(), "{json}");
        assert!(json["pid"].is_number(), "{json}");
        assert!(json.get("components").is_none(), "/live ran the component check: {json}");
    }

    /// Degraded mode serves `/live` too: the daemon is alive, only its
    /// database is down — exactly the distinction `status` must report.
    /// `/live` also carries the daemon's own pid (#72): `senseid stop`
    /// uses it to end the daemon that answered, never a pid recycled
    /// from a stale pid file.
    #[tokio::test]
    async fn live_is_served_while_degraded() {
        let app = create_degraded_router(
            "postgresql://localhost:5432/sensei".to_string(),
            "pool timed out".to_string(),
        );
        let resp =
            app.oneshot(local_request().uri("/live").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(json["pid"].is_number(), "/live must report its pid: {json}");
    }

    /// With no provisioning supervisor (default build / non-embedded), the
    /// provision POST must degrade to 501 with a clear JSON error — never a
    /// panic or a silent success. `test_app()` carries `provisioning: None`.
    #[tokio::test]
    async fn provision_model_without_supervisor_is_501() {
        let (app, _) = test_app().await;
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/gateway/models/gemma2:2b/provision")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::NOT_IMPLEMENTED);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(
            json["error"].as_str().unwrap_or_default().contains("not available"),
            "expected an explanatory error, got {json}"
        );
    }

    /// The status GET always answers 200 with a `models` array — empty when no
    /// supervisor is wired (default build), so a UI can poll unconditionally.
    #[tokio::test]
    async fn provision_status_without_supervisor_is_empty_list() {
        let (app, _) = test_app().await;
        let resp = app
            .oneshot(
                local_request()
                    .uri("/api/gateway/models/provision/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["models"].as_array().map(|a| a.len()), Some(0));
    }

    /// #205 — the Structure endpoint REFUSES a level or kind it does not know,
    /// rather than quietly answering a narrower question.
    ///
    /// `level` reaches a `GROUP BY` expression and `kinds` a `= ANY`, so an
    /// unrecognised value has two possible readings: a 400, or an empty graph.
    /// An empty graph is the wrong one — this screen exists to distinguish "no
    /// edges here" from "nothing resolved", and a third silent meaning ("you
    /// asked for something that does not exist") makes both unreadable.
    ///
    /// Mutation that must break this: drop either `contains` guard.
    #[tokio::test]
    async fn structure_diagram_rejects_an_unknown_level_or_kind() {
        let (app, state) = test_app().await;
        let pid = state
            .pg
            .create_workspace(&format!("_test:struct:{}", uuid::Uuid::new_v4()), None, None)
            .await
            .unwrap();

        let (bad_level, _) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/structure?level=symbol"),
            None,
        )
        .await;
        assert_eq!(bad_level, StatusCode::BAD_REQUEST, "an unknown level is refused");

        let (bad_kind, _) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/structure?kinds=calls,teleports"),
            None,
        )
        .await;
        assert_eq!(bad_kind, StatusCode::BAD_REQUEST, "an unknown edge kind is refused");

        // And a workspace that does not exist is a 404, not a 500 and not an
        // empty graph.
        let (missing, _) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{}/diagrams/structure", uuid::Uuid::new_v4()),
            None,
        )
        .await;
        assert_eq!(missing, StatusCode::NOT_FOUND, "an unknown workspace is 404");

        // A real but EMPTY workspace answers 200 with empty arrays and a coverage
        // block — honest-empty, because it genuinely is empty.
        let (ok, body) = req(
            app,
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/structure?level=module"),
            None,
        )
        .await;
        assert_eq!(ok, StatusCode::OK);
        assert_eq!(body["nodes"].as_array().map(|a| a.len()), Some(0));
        assert_eq!(body["level"], "module", "the level is echoed, so a client can tell");
        assert!(body["coverage"]["unplaced"].is_number(), "coverage is always present");

        state.pg.delete_workspace(&pid).await.ok();
    }

    /// #222 — the layering endpoint ranks a real seeded graph, end to end.
    ///
    /// This is the only test that proves the whole chain AGREES: `module_of`
    /// names a unit, `module_edges` names its dependencies with the same
    /// expression, `structure_nodes` supplies the universe, and
    /// `analysis::layering` ranks them. A unit test of the algorithm cannot
    /// catch the two SQL expressions drifting apart — that failure shows up as
    /// nodes with no edges, which renders as a perfectly plausible diagram.
    ///
    /// The seeded shape: `alpha` and `beta` depend on each other (a cycle),
    /// `beta` depends on `gamma` (below it), and `alpha` has two files that
    /// refer to each other (a module self-dependency, which exists only at
    /// module grain). `alpha -> beta` is observed twice and `beta -> alpha`
    /// once, so the weakest link is unambiguous.
    ///
    /// Mutation that must break this test: have `structure_group_sql("module")`
    /// spell the identity itself instead of calling `sensei.module_of` — the
    /// units stop matching the edges and `cycles` empties.
    #[tokio::test]
    async fn layering_endpoint_ranks_a_seeded_graph_and_names_the_cut() {
        let (app, state) = test_app().await;
        let pg = &state.pg;
        let tag = uuid::Uuid::new_v4();
        let pid = pg.create_workspace(&format!("_test:layering:{tag}"), None, None).await.unwrap();
        let root = format!("/_test/layering/{tag}");
        let root_id = pg.add_watch_root(&root, "lay-wt", &serde_json::json!([])).await.unwrap();
        let fid = pg.upsert_repo(&root_id, "lay", &root).await.unwrap();
        sensei_store::pg_store::test_support::place_folder_in_workspace(
            pg,
            &fid,
            &pid,
            &format!("lay-{tag}"),
        )
        .await
        .unwrap();

        // `rust·<package>·<module>·<symbol>` — segment 2 is the package and
        // segment 3 the module, which is the decomposition every structure view
        // reads (see `structure_graph`).
        //
        // THE MODULE SEGMENTS CARRY BOTH SEPARATORS (`alpha::core`, `beta/web`)
        // ON PURPOSE. `module_of` takes the first segment after splitting on
        // `/` AND `::`, so bare names like `alpha` would collapse to the same
        // id under almost any wrong expression and the drift this test exists
        // to catch would survive — verified: with bare names, replacing the
        // `sensei.module_of` call with an inline expression that forgets the
        // `::` split left the test GREEN.
        let def = |path: &'static str| sensei_store::pg_store::FqnDef {
            file_path: path,
            signature: None,
            line_start: Some(1),
            line_end: Some(2),
            is_exported: true,
            parent_id: None,
        };
        let node = |fqn: &str, name: &str, path: &'static str| {
            let (fqn, name) = (fqn.to_string(), name.to_string());
            async move {
                pg.seed_node_by_fqn(&fid, &fqn, "function", &name, Some("rust"), Some(def(path)))
                    .await
                    .unwrap()
            }
        };
        let a1 = node("rust·p·alpha::core·one", "one", "a1.rs").await;
        let a1b = node("rust·p·alpha::core·five", "five", "a1.rs").await;
        let a2 = node("rust·p·alpha::core·four", "four", "a2.rs").await;
        let b1 = node("rust·p·beta/web·two", "two", "b1.rs").await;
        let c1 = node("rust·p·gamma::util·three", "three", "c1.rs").await;

        for (s, t) in [(&a1, &b1), (&a1b, &b1), (&b1, &a1), (&b1, &c1), (&a1, &a2)] {
            pg.insert_edge(&fid, s, sensei_store::pg_store::EdgeTarget::Node(t), "calls")
                .await
                .unwrap();
        }

        let (status, body) =
            req(app, "GET", &format!("/api/workspaces/{pid}/diagrams/layering?level=module"), None)
                .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["layerSource"], "derived", "the screen must know which layering this is");

        let layer = |m: &str| {
            body["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|n| n["id"] == m)
                .unwrap_or_else(|| panic!("{m} missing from {}", body["nodes"]))["layer"]
                .as_u64()
                .unwrap()
        };
        assert_eq!(layer("p/alpha"), layer("p/beta"), "the cycle's members share a rank");
        assert_eq!(layer("p/gamma"), layer("p/alpha") + 1, "gamma sits one below the cycle");

        let cycles = body["cycles"].as_array().unwrap();
        assert_eq!(cycles.len(), 1, "one cycle, got {}", body["cycles"]);
        assert_eq!(cycles[0]["members"], serde_json::json!(["p/alpha", "p/beta"]));
        assert_eq!(
            (cycles[0]["cut"]["source"].as_str(), cycles[0]["cut"]["target"].as_str()),
            (Some("p/beta"), Some("p/alpha")),
            "the cut is the direction observed once, not the one observed twice"
        );

        // The self-dependency survives: two files of one module referring to
        // each other is a fact about the module, and dropping it here is how a
        // module with no outward dependency disappears from the diagram.
        let selfs = body["selfDependencies"].as_array().unwrap();
        assert_eq!(selfs.len(), 1, "got {}", body["selfDependencies"]);
        assert_eq!(selfs[0]["source"], "p/alpha");

        // ... and it is NOT a graph edge, so it cannot be mistaken for a cycle.
        let edges = body["edges"].as_array().unwrap();
        assert!(
            !edges.iter().any(|e| e["source"] == e["target"]),
            "a self-dependency is never drawn as an edge"
        );
        assert_eq!(
            edges.iter().find(|e| e["source"] == "p/beta" && e["target"] == "p/gamma").unwrap()["conformance"],
            "down",
            "beta -> gamma descends exactly one layer"
        );

        // Every dependency in this fixture names a known unit, so the omission
        // counter is zero — and it is PRESENT, which is what lets a screen tell
        // "nothing was dropped" from "nobody counted".
        assert_eq!(body["coverage"]["unknownUnit"], 0);
        assert_eq!(body["coverage"]["units"], 3);

        // An unknown grain is refused rather than silently answered at another.
        let (bad, _) = req(
            app_clone(&state),
            "GET",
            &format!("/api/workspaces/{pid}/diagrams/layering?level=package"),
            None,
        )
        .await;
        assert_eq!(bad, StatusCode::BAD_REQUEST, "package is not a layering grain");

        pg.delete_workspace(&pid).await.ok();
    }

    /// A second router over the same state, for a test that needs two requests.
    fn app_clone(state: &AppState) -> Router {
        create_router(state.clone())
    }

    /// #223 — Martin's abstractness against instability, end to end.
    ///
    /// The seeded shape makes every number checkable by hand. Dependencies are
    /// `alpha -> beta` (a call), `gamma -> beta` (a call), `delta -> beta` (a
    /// call) and `beta -> alpha` (an IMPLEMENTS, which is a dependency too —
    /// beta implements a contract alpha owns).
    ///
    /// - `p/alpha` — 2 types, 1 implemented. A = 1/2. Ca = {beta}; Ce is {beta}
    ///   plus the library package `extpkg` it calls, and NOT the `$lib` alias it
    ///   also calls, so Ce = 2, I = 2/3 and D = 1/6.
    /// - `p/beta` — 1 type, nothing implements it, so A = 0. Ca = {alpha, gamma,
    ///   delta} = 3, Ce = {alpha} = 1, so I = 1/4 and D = 3/4. `pain`: concrete
    ///   and widely depended upon.
    /// - `p/delta` — 2 types, 1 implemented (by its own sibling, which is
    ///   cohesion and not coupling). A = 1/2. Nothing depends on it and it
    ///   depends on beta, so I = 1 and D = 1/2. `useless`.
    /// - `p/gamma` — NO type at all, and it calls beta. A is undefined, so D and
    ///   the zone are too, even though I is perfectly well defined at 1.
    /// - `p/zeta` — one type and NO coupling whatsoever. The mirror case: A is
    ///   defined at 0, I is not, and D is undefined again.
    ///
    /// That last one is the case worth having a test for. The mockup computes
    /// `A = abstract / types`, which is NaN at zero types, and `I = 0` when a
    /// module has no coupling at all. Both are fabrications — a module that
    /// declares no type is not maximally concrete, and an isolated one is not
    /// maximally stable — so this reports NULL and the screen omits the point.
    ///
    /// NOT EXERCISED: the `risk` band (0.25 < D <= 0.4). It is the same CASE arm
    /// as the two tested thresholds with a different constant, and hitting it
    /// needs coupling ratios that would double the size of this fixture for no
    /// new behaviour.
    ///
    /// Mutation that must break this test: coalesce `abstractness` to 0 when a
    /// module declares no types.
    ///
    /// One property here is guarded TWICE and so needs a two-line mutation to
    /// break: coupling counts distinct partners both because `me` groups the
    /// module pairs and because `afferent`/`efferent` count distinct. Removing
    /// either alone leaves the answer correct. That is deliberate — `module_edges`
    /// carries one row per KIND, so a future reader who drops the group-by must
    /// still get the right number.
    #[tokio::test]
    async fn zones_endpoint_computes_the_main_sequence_and_refuses_to_invent_one() {
        let (app, state) = test_app().await;
        let pg = &state.pg;
        let tag = uuid::Uuid::new_v4();
        let pid = pg.create_workspace(&format!("_test:zones:{tag}"), None, None).await.unwrap();
        let root = format!("/_test/zones/{tag}");
        let root_id = pg.add_watch_root(&root, "zone-wt", &serde_json::json!([])).await.unwrap();
        let fid = pg.upsert_repo(&root_id, "zone", &root).await.unwrap();
        sensei_store::pg_store::test_support::place_folder_in_workspace(
            pg,
            &fid,
            &pid,
            &format!("zn-{tag}"),
        )
        .await
        .unwrap();

        let def = |path: &'static str| sensei_store::pg_store::FqnDef {
            file_path: path,
            signature: None,
            line_start: Some(1),
            line_end: Some(2),
            is_exported: true,
            parent_id: None,
        };
        let node = |fqn: &str, kind: &str, name: &str, path: &'static str| {
            let (fqn, kind, name) = (fqn.to_string(), kind.to_string(), name.to_string());
            async move {
                pg.seed_node_by_fqn(&fid, &fqn, &kind, &name, Some("rust"), Some(def(path)))
                    .await
                    .unwrap()
            }
        };
        let ifc = node("rust·p·alpha::core·Ifc", "interface", "Ifc", "a.rs").await;
        let _s1 = node("rust·p·alpha::core·S1", "struct", "S1", "a.rs").await;
        let fn1 = node("rust·p·alpha::core·one", "function", "one", "a.rs").await;
        let s2 = node("rust·p·beta/web·S2", "struct", "S2", "b.rs").await;
        let fn2 = node("rust·p·beta/web·two", "function", "two", "b.rs").await;
        let fn3 = node("rust·p·gamma::util·three", "function", "three", "c.rs").await;
        let ifc2 = node("rust·p·delta/x·Ifc2", "interface", "Ifc2", "d.rs").await;
        let imp2 = node("rust·p·delta/x·Impl2", "struct", "Impl2", "d2.rs").await;
        let fn4 = node("rust·p·delta/x·four", "function", "four", "d.rs").await;
        // A module with a type and NO coupling at all — the other half of the
        // NULL story, and the one the mockup would place at perfect stability.
        let _s5 = node("rust·p·zeta/none·S5", "struct", "S5", "z.rs").await;
        // A SYMBOL whose fqn puts it in a module-shaped name no file is modal
        // for — #231's shape. `a.rs` holds three `alpha::core` symbols and this
        // one, so `alpha::core` wins the file and `p/Widget` is recognised by
        // nothing. It must not become a point.
        let _w = node("rust·p·Widget·inner", "struct", "inner", "a.rs").await;
        // LIBRARY SURFACE: `lib·<package>·…` with no definition, so `file_id` is
        // NULL — which is exactly what makes a node library surface rather than
        // code. `$lib` is SvelteKit's alias for a package's OWN source and must
        // NOT count as an external dependency; `extpkg` must.
        let ext = pg
            .seed_node_by_fqn(&fid, "lib·extpkg·thing", "function", "thing", None, None)
            .await
            .unwrap();
        let alias = pg
            .seed_node_by_fqn(&fid, "lib·$lib·helper", "function", "helper", None, None)
            .await
            .unwrap();

        // `S2 implements Ifc` is what makes Ifc an abstraction — abstractness is
        // derived from the EDGES, never from the keyword (see `abstractions`).
        pg.insert_edge(&fid, &s2, sensei_store::pg_store::EdgeTarget::Node(&ifc), "implements")
            .await
            .unwrap();
        // Delta's abstraction is implemented by its own sibling, so delta stays
        // abstract WITHOUT gaining an afferent dependency.
        pg.insert_edge(&fid, &imp2, sensei_store::pg_store::EdgeTarget::Node(&ifc2), "implements")
            .await
            .unwrap();
        for (s, t) in [(&fn1, &fn2), (&fn3, &fn2), (&fn4, &fn2), (&fn1, &ext), (&fn1, &alias)] {
            pg.insert_edge(&fid, s, sensei_store::pg_store::EdgeTarget::Node(t), "calls")
                .await
                .unwrap();
        }
        // A SECOND edge of a different kind between the same module pair, so
        // `module_edges` carries two rows for `alpha -> beta`. Coupling counts
        // DISTINCT partners, so this must not move Ce(alpha) or Ca(beta) —
        // without it, counting rows and counting partners agree and the
        // difference is untestable.
        pg.insert_edge(&fid, &fn1, sensei_store::pg_store::EdgeTarget::Node(&fn2), "references")
            .await
            .unwrap();

        let (status, body) =
            req(app, "GET", &format!("/api/workspaces/{pid}/diagrams/zones"), None).await;
        assert_eq!(status, StatusCode::OK);

        let point = |m: &str| {
            body["points"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["component"] == m)
                .unwrap_or_else(|| panic!("{m} missing from {}", body["points"]))
                .clone()
        };
        let num = |v: &serde_json::Value| v.as_f64().unwrap();
        let close = |v: &serde_json::Value, want: f64, what: &str| {
            assert!((num(v) - want).abs() < 1e-9, "{what}: expected {want}, got {v}")
        };

        let a = point("p/alpha");
        assert_eq!((a["types"].as_i64(), a["abstractTypes"].as_i64()), (Some(2), Some(1)));
        close(&a["abstractness"], 0.5, "A(alpha)");
        assert_eq!(
            (a["ca"].as_i64(), a["ce"].as_i64()),
            (Some(1), Some(2)),
            "Ce counts the library package too — and NOT the `$lib` alias, which \
             resolves to the package's own source"
        );
        close(&a["instability"], 2.0 / 3.0, "I(alpha)");
        close(&a["distance"], 1.0 / 6.0, "D(alpha) = |0.5 + 2/3 - 1|");
        assert_eq!(a["zone"], "main", "abstract in proportion to how unstable it is");

        let b = point("p/beta");
        close(&b["abstractness"], 0.0, "A(beta) — a type nothing implements");
        assert_eq!((b["ca"].as_i64(), b["ce"].as_i64()), (Some(3), Some(1)));
        close(&b["instability"], 0.25, "I(beta)");
        close(&b["distance"], 0.75, "D(beta)");
        assert_eq!(b["zone"], "pain", "concrete and depended upon");

        let d = point("p/delta");
        close(&d["abstractness"], 0.5, "A(delta)");
        assert_eq!(
            (d["ca"].as_i64(), d["ce"].as_i64()),
            (Some(0), Some(1)),
            "implementing its OWN contract is cohesion, not an afferent dependency"
        );
        close(&d["instability"], 1.0, "I(delta)");
        close(&d["distance"], 0.5, "D(delta)");
        assert_eq!(d["zone"], "useless", "abstract and depended upon by nothing");

        // The module that declares no type: NULL, not zero, and only for the
        // half that is genuinely undefined.
        let g = point("p/gamma");
        assert_eq!(g["types"].as_i64(), Some(0));
        assert!(g["abstractness"].is_null(), "no type declared is not 'maximally concrete'");
        close(&g["instability"], 1.0, "I(gamma) — coupling IS defined for it");
        assert!(g["distance"].is_null(), "and so D cannot be computed");
        assert!(g["zone"].is_null());

        // ... and the module nothing touches: A is defined, I is not.
        let z = point("p/zeta");
        close(&z["abstractness"], 0.0, "A(zeta)");
        assert_eq!((z["ca"].as_i64(), z["ce"].as_i64()), (Some(0), Some(0)));
        assert!(z["instability"].is_null(), "no coupling at all is not 'maximally stable'");
        assert!(z["distance"].is_null());
        assert!(z["zone"].is_null());

        // The node universe is the one every other diagram draws: a module is
        // one `structure_graph` names. Without that, #231's symbol-shaped names
        // become points — on workspace `sensei` that is 391 "modules" against a
        // real 151, with the worst-distance list led by a C struct.
        assert!(
            !body["points"].as_array().unwrap().iter().any(|p| p["component"] == "p/Widget"),
            "a symbol-shaped module no file is modal for is not a point: {}",
            body["points"]
        );

        // The count sits beside the picture, so a reader can tell an omitted
        // point from one that happens to land at the origin.
        assert_eq!(body["coverage"]["unplaceable"], 2, "gamma has no A, zeta has no I");
        assert_eq!(body["coverage"]["points"], 5);
        // The mean is over the PLACEABLE points only: (1/6 + 3/4 + 1/2) / 3.
        close(&body["meanDistance"], (1.0 / 6.0 + 0.75 + 0.5) / 3.0, "mean distance");

        pg.delete_workspace(&pid).await.ok();
    }

    /// **THE DIAGRAM CACHE IS READ, AND IT IS KEYED ON THE GRAPH VERSION (#233).**
    ///
    /// Asserted through the HANDLER, because the cache unit tests prove the
    /// cache works and not that anything uses it. Observed by CHANGING THE
    /// GRAPH BEHIND THE ENDPOINT'S BACK: a new edge that moves no
    /// `files.indexed_at` must not appear, because the version did not move and
    /// the stored answer is still the answer the daemon has. Then touching
    /// `indexed_at` must bring it in.
    ///
    /// That is the only observation that distinguishes a cache being READ from
    /// one merely being WRITTEN. Timing would be flaky and `cache.len()` would
    /// pass on a cache nothing ever consults.
    ///
    /// It is worth the 1.5-74 s this guards: measured 2026-10-06 on workspace
    /// `sensei` at module grain, one layering request is 37 s, and Layers and
    /// Cycles read the SAME payload — so visiting both paid it twice before.
    ///
    /// Mutation that must break this test: drop the `state.diagrams.get` early
    /// return in `handlers::diagrams::cached`, or key the entry without the
    /// version.
    #[tokio::test]
    async fn the_layering_endpoint_serves_a_cached_payload_until_the_graph_moves() {
        let (app, state) = test_app().await;
        let pg = &state.pg;
        let tag = uuid::Uuid::new_v4();
        let pid = pg.create_workspace(&format!("_test:cache:{tag}"), None, None).await.unwrap();
        let root = format!("/_test/cache/{tag}");
        let root_id = pg.add_watch_root(&root, "cache-wt", &serde_json::json!([])).await.unwrap();
        let fid = pg.upsert_repo(&root_id, "cache", &root).await.unwrap();
        sensei_store::pg_store::test_support::place_folder_in_workspace(
            pg,
            &fid,
            &pid,
            &format!("ca-{tag}"),
        )
        .await
        .unwrap();
        // A `files` row is what gives the workspace a version at all — with none,
        // every request would share the single `None` version and the test
        // could not tell a hit from a miss.
        //
        // ONE FILE PER MODULE, because `structure_graph` takes the MODAL module
        // across a file's symbols. Three modules declared in one file roll up to
        // one unit, which is a graph with no edge in it at all — and an endpoint
        // returning nothing proves nothing about a cache.
        for path in ["a.rs", "b.rs", "c.rs"] {
            pg.upsert_file_row(
                &sensei_store::pg_store::FileFingerprint {
                    folder_id: &fid,
                    file_path: path,
                    mtime: 1,
                    content_hash: "seed",
                },
                None,
            )
            .await
            .unwrap();
        }

        let def = |path: &'static str| sensei_store::pg_store::FqnDef {
            file_path: path,
            signature: None,
            line_start: Some(1),
            line_end: Some(2),
            is_exported: true,
            parent_id: None,
        };
        let node = |fqn: &str, name: &str, path: &'static str| {
            let (fqn, name) = (fqn.to_string(), name.to_string());
            async move {
                pg.seed_node_by_fqn(&fid, &fqn, "function", &name, Some("rust"), Some(def(path)))
                    .await
                    .unwrap()
            }
        };
        let a = node("rust·p·alpha::core·one", "one", "a.rs").await;
        let b = node("rust·p·beta/web·two", "two", "b.rs").await;
        let c = node("rust·p·gamma::util·three", "three", "c.rs").await;
        pg.insert_edge(&fid, &a, sensei_store::pg_store::EdgeTarget::Node(&b), "calls")
            .await
            .unwrap();

        let url = format!("/api/workspaces/{pid}/diagrams/layering?level=module&kinds=calls");
        let (status, first) = req(app.clone(), "GET", &url, None).await;
        assert_eq!(status, StatusCode::OK);
        let edges_at_first = first["edges"].as_array().expect("edges").len();
        assert!(edges_at_first > 0, "the fixture must draw an edge: {first}");

        // BEHIND THE ENDPOINT'S BACK: a real new dependency, and no file
        // re-indexed. The daemon has not been told the graph moved, so it must
        // keep answering what it last computed.
        pg.insert_edge(&fid, &b, sensei_store::pg_store::EdgeTarget::Node(&c), "calls")
            .await
            .unwrap();
        let (status, cached) = req(app.clone(), "GET", &url, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            cached["edges"].as_array().unwrap().len(),
            edges_at_first,
            "the version did not move, so the stored answer is still the answer"
        );

        // ...and now it did move. Same request, recomputed, the new edge in it.
        sqlx_core::query::query("UPDATE sensei.files SET indexed_at = now() WHERE folder_id = $1")
            .bind(fid)
            .execute(pg.pool())
            .await
            .unwrap();
        let (status, fresh) = req(app, "GET", &url, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            fresh["edges"].as_array().unwrap().len(),
            edges_at_first + 1,
            "a moved version is a miss, and the recomputed answer carries the new dependency"
        );

        pg.delete_workspace(&pid).await.ok();
    }

    /// **THE NEIGHBOURHOOD ENDPOINT WALKS RINGS BY DEPTH, AND REFUSES WHAT IT
    /// CANNOT DRAW (#220).**
    ///
    /// `analysis::neighbourhood` owns the step and `pg_store::neighbourhood` the
    /// hop read. What only the endpoint shows is the loop between them: that
    /// depth 2 reaches a callee's callee and depth 1 does not, that a library
    /// callee is drawn and never walked through, that every edge points at a
    /// node the payload carries, and that the refusals are refusals.
    ///
    /// Mutations that must break this test: run the loop `depth + 1` times,
    /// seed the next ring from `reached` instead of `frontier`, or default a
    /// missing focus.
    #[tokio::test]
    async fn the_neighbourhood_endpoint_walks_rings_and_refuses_what_it_cannot_draw() {
        let (app, state) = test_app().await;
        let pg = &state.pg;
        let tag = uuid::Uuid::new_v4();
        let mine = pg.create_workspace(&format!("_test:hood:{tag}"), None, None).await.unwrap();
        let root = format!("/_test/hood-route/{tag}");
        let root_id = pg.add_watch_root(&root, "hood-wt", &serde_json::json!([])).await.unwrap();
        let fid = pg.upsert_repo(&root_id, &format!("h-{tag}"), &root).await.unwrap();
        sensei_store::pg_store::test_support::place_folder_in_workspace(
            pg,
            &fid,
            &mine,
            &format!("h-{tag}"),
        )
        .await
        .unwrap();
        let node = |fqn: String, name: &'static str| {
            let def = sensei_store::pg_store::FqnDef {
                file_path: "a.rs",
                signature: None,
                line_start: Some(1),
                line_end: Some(2),
                is_exported: true,
                parent_id: None,
            };
            async move {
                pg.seed_node_by_fqn(&fid, &fqn, "function", name, Some("rust"), Some(def))
                    .await
                    .unwrap()
            }
        };
        let focus = node(format!("rust·h{tag}·m·focus·item"), "focus").await;
        let caller = node(format!("rust·h{tag}·m·caller·item"), "caller").await;
        let callee = node(format!("rust·h{tag}·m·callee·item"), "callee").await;
        let deeper = node(format!("rust·h{tag}·m·deeper·item"), "deeper").await;
        let library = node(format!("lib·serde{tag}·json·to_string"), "to_string").await;
        let beyond = node(format!("rust·h{tag}·m·beyond·item"), "beyond").await;
        for (s, t) in [(caller, focus), (focus, callee), (callee, deeper), (focus, library)] {
            pg.insert_edge(&fid, &s, sensei_store::pg_store::EdgeTarget::Node(&t), "calls")
                .await
                .unwrap();
        }
        // Something the library "calls" — only reachable by walking THROUGH it.
        pg.insert_edge(&fid, &library, sensei_store::pg_store::EdgeTarget::Node(&beyond), "calls")
            .await
            .unwrap();

        let url = |q: &str| format!("/api/workspaces/{mine}/diagrams/neighbourhood?{q}");
        let ids = |body: &serde_json::Value| -> Vec<String> {
            body["nodes"]
                .as_array()
                .expect("nodes")
                .iter()
                .map(|n| n["id"].as_str().unwrap().to_string())
                .collect()
        };

        let (status, one) = req(app.clone(), "GET", &url(&format!("focus={focus}")), None).await;
        assert_eq!(status, StatusCode::OK, "{one}");
        assert_eq!(one["depth"], 1, "depth defaults to one hop");
        assert_eq!(one["focus"]["id"], focus.to_string());
        let got = ids(&one);
        for want in [focus, caller, callee, library] {
            assert!(got.contains(&want.to_string()), "{want} at depth 1: {got:?}");
        }
        assert!(!got.contains(&deeper.to_string()), "a callee's callee is depth 2: {got:?}");

        let (status, two) =
            req(app.clone(), "GET", &url(&format!("focus={focus}&depth=2")), None).await;
        assert_eq!(status, StatusCode::OK, "{two}");
        let got = ids(&two);
        assert!(got.contains(&deeper.to_string()), "depth 2 reaches the callee's callee");
        assert!(!got.contains(&beyond.to_string()), "a library is a leaf: {got:?}");

        // Every edge is a dependency between two carried nodes — the layout
        // words its columns "called by / calls" from that kind, and an edge to a
        // missing node is a line to nowhere.
        for e in two["edges"].as_array().expect("edges") {
            assert_eq!(e["kind"], "dependency", "{e}");
            assert!(got.contains(&e["source"].as_str().unwrap().to_string()), "{e}");
            assert!(got.contains(&e["target"].as_str().unwrap().to_string()), "{e}");
        }
        assert!(two["coverage"]["unplacedCallees"].is_i64(), "{}", two["coverage"]);
        assert!(two["coverage"]["namedUnplaced"].is_i64(), "{}", two["coverage"]);

        // The refusals.
        for (q, want, why) in [
            (String::new(), StatusCode::BAD_REQUEST, "a neighbourhood needs a focus"),
            ("focus=not-a-uuid".to_string(), StatusCode::BAD_REQUEST, "a focus is a node id"),
            (format!("focus={focus}&depth=4"), StatusCode::BAD_REQUEST, "three hops is the most"),
            (format!("focus={focus}&depth=0"), StatusCode::BAD_REQUEST, "zero hops is no picture"),
            (
                format!("focus={}", uuid::Uuid::new_v4()),
                StatusCode::NOT_FOUND,
                "not this workspace's",
            ),
        ] {
            let (status, _) = req(app.clone(), "GET", &url(&q), None).await;
            assert_eq!(status, want, "{why} ({q})");
        }

        sqlx_core::query::query("DELETE FROM sensei.folders_to_watch WHERE id = $1")
            .bind(root_id)
            .execute(pg.pool())
            .await
            .ok();
        pg.delete_workspace(&mine).await.ok();
    }

    /// **READING TRANSCRIPTS IS ITS OWN CONSENT, PER ASSISTANT, OFF UNTIL SAID
    /// (#218).** The endpoint lists every source with a plain label and its
    /// state, and a PUT flips one. An unknown source is a 404, never a stored
    /// key that governs nothing.
    ///
    /// Mutations that must break this test: store an unknown source, or report
    /// `consented` from anything but the stored key.
    #[tokio::test]
    async fn transcript_consent_is_listed_per_source_and_set_one_at_a_time() {
        let (app, state) = test_app().await;
        sensei_engine::transcript::consent::set(&state.pg, "zed", false).await.unwrap();

        let (status, body) = req(app.clone(), "GET", "/api/transcripts/consent", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let rows = body.as_array().expect("a list");
        assert_eq!(rows.len(), sensei_engine::transcript::consent::SOURCES.len());
        let zed = rows.iter().find(|r| r["source"] == "zed").expect("zed is listed");
        assert_eq!(zed["label"], "Zed");
        assert_eq!(zed["consented"], false);

        let (status, _) = req(
            app.clone(),
            "PUT",
            "/api/transcripts/consent/zed",
            Some(serde_json::json!({ "consented": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (_, body) = req(app.clone(), "GET", "/api/transcripts/consent", None).await;
        let zed = body.as_array().unwrap().iter().find(|r| r["source"] == "zed").unwrap().clone();
        assert_eq!(zed["consented"], true);

        let (status, _) = req(
            app,
            "PUT",
            "/api/transcripts/consent/notepad",
            Some(serde_json::json!({ "consented": true })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "an unknown source is not stored");

        sensei_engine::transcript::consent::set(&state.pg, "zed", false).await.unwrap();
    }

    async fn seed_export_turn(state: &AppState, source: &str, sess: &str, user: &str, asst: &str) {
        state
            .pg
            .upsert_transcript_turns(
                &sensei_store::pg_store::TranscriptSource {
                    source,
                    session_id: sess,
                    family: "test",
                    provider: None,
                    model: Some("test-model"),
                },
                &[sensei_transcript::TranscriptTurn {
                    turn_index: 1,
                    user_text: Some(user.into()),
                    assistant_text: asst.into(),
                    attrs: serde_json::json!({ "uuid": "u1" }),
                    ..Default::default()
                }],
            )
            .await
            .unwrap();
    }

    async fn seed_export_mark(state: &AppState, sess: &str, file_path: &str) {
        state
            .pg
            .set_capture_watermark(&sensei_store::pg_store::CaptureWatermarkRow {
                source: "claude_code",
                file_path,
                session_id: Some(sess),
                mtime_ns: 1,
                turns: 1,
            })
            .await
            .unwrap();
    }

    /// Export serves kept turns as marked JSONL; an unknown session is a 404.
    #[tokio::test]
    async fn transcript_export_serves_marked_jsonl_and_404s_unknown() {
        let (app, state) = test_app().await;
        seed_export_turn(&state, "claude_code", "_test-export-jsonl", "do it", "done").await;
        seed_export_mark(&state, "_test-export-jsonl", "/nonexistent/sensei-test-gone.jsonl").await;

        let resp = app
            .clone()
            .oneshot(
                local_request()
                    .uri("/api/transcripts/export/_test-export-jsonl")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers().get("content-type").unwrap(), "application/x-ndjson");
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        let lines: Vec<serde_json::Value> =
            text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["message"]["content"], "do it");
        assert_eq!(lines[1]["message"]["content"][0]["text"], "done");
        assert!(lines.iter().all(|l| l["sensei_regenerated"] == true));

        let (status, _) =
            req(app, "GET", "/api/transcripts/export/_test-export-nobody", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    /// A file that still exists — or no watermark to judge by — is a 409:
    /// only proven-gone files are rebuilt, never touched otherwise.
    #[tokio::test]
    async fn transcript_export_refuses_present_and_unwatermarked_files() {
        let (app, state) = test_app().await;
        seed_export_turn(&state, "claude_code", "_test-export-here", "do it", "done").await;
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().join("here.jsonl");
        std::fs::write(&here, "{}\n").unwrap();
        seed_export_mark(&state, "_test-export-here", here.to_str().unwrap()).await;
        seed_export_turn(&state, "claude_code", "_test-export-nowm", "do it", "done").await;

        let (status, _) =
            req(app.clone(), "GET", "/api/transcripts/export/_test-export-here", None).await;
        assert_eq!(status, StatusCode::CONFLICT);
        let (status, _) = req(app, "GET", "/api/transcripts/export/_test-export-nowm", None).await;
        assert_eq!(status, StatusCode::CONFLICT);
    }

    /// Shapes the exporter doesn't know are refused, not misshaped.
    #[tokio::test]
    async fn transcript_export_refuses_unsupported_sources() {
        let (app, state) = test_app().await;
        seed_export_turn(&state, "zed", "_test-export-zed", "do it", "done").await;

        let (status, body) =
            req(app, "GET", "/api/transcripts/export/_test-export-zed", None).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }

    /// The missing-file list: gone paths with kept turns, not present files.
    #[tokio::test]
    async fn transcript_missing_lists_gone_paths_with_turns() {
        let (app, state) = test_app().await;
        seed_export_turn(&state, "claude_code", "_test-missing-gone", "do it", "done").await;
        seed_export_turn(&state, "claude_code", "_test-missing-here", "do it", "done").await;
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().join("here.jsonl");
        std::fs::write(&here, "{}\n").unwrap();
        for (sess, path) in [
            ("_test-missing-gone", "/nonexistent/sensei-test-gone.jsonl"),
            ("_test-missing-here", here.to_str().unwrap()),
        ] {
            state
                .pg
                .set_capture_watermark(&sensei_store::pg_store::CaptureWatermarkRow {
                    source: "claude_code",
                    file_path: path,
                    session_id: Some(sess),
                    mtime_ns: 1,
                    turns: 1,
                })
                .await
                .unwrap();
        }

        let (status, body) = req(app, "GET", "/api/transcripts/missing", None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let ids: Vec<&str> =
            body.as_array().unwrap().iter().map(|r| r["session_id"].as_str().unwrap()).collect();
        assert!(ids.contains(&"_test-missing-gone"), "{ids:?}");
        assert!(!ids.contains(&"_test-missing-here"), "{ids:?}");
    }

    #[tokio::test]
    async fn index_doctor_endpoint_returns_readonly_report() {
        let (app, _) = test_app().await;
        let resp = app
            .oneshot(local_request().uri("/api/index/doctor").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        // The read-only doctor report carries the per-class drift shape.
        assert_eq!(json["repair"], false, "doctor is read-only");
        assert!(json["orphan_files"].is_number());
        assert!(json["ghost_folders"].is_number());
        assert!(json["nested_standalone"].is_number());
        assert!(json["duplicate_name_workspaces"].is_number());
        assert!(json["samples"].is_object());
    }

    #[tokio::test]
    async fn builds_endpoint_returns_readonly_status_report() {
        // Pin an empty volume via config so the report never walks the real one.
        let vol = tempfile::tempdir().unwrap();
        let (app, state) = test_app().await;
        state.pg.set_config("builds_volume.root", &vol.path().to_string_lossy()).await.unwrap();
        let resp = app
            .oneshot(local_request().uri("/api/builds").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["volume"], vol.path().to_string_lossy().as_ref(), "{json}");
        assert_eq!(json["volume_exists"], true, "{json}");
        assert!(json["workspaces"].is_array(), "{json}");
        assert!(json["volume_folders"].is_array(), "{json}");
        assert!(json["reclaim_candidates"].is_array(), "{json}");
        assert!(json["reclaimable_bytes"].is_number(), "{json}");
        // Phase-4 opt-ins default off; sections exist either way.
        assert_eq!(json["node_modules_opted_in"], false, "{json}");
        assert!(json["node_modules"].is_array(), "{json}");
        assert_eq!(json["jvm_target_opted_in"], false, "{json}");
        assert!(json["jvm_targets"].is_array(), "{json}");
    }

    #[tokio::test]
    async fn builds_link_and_reclaim_passes_are_ok_without_a_volume() {
        // Manual triggers (`sensei builds link|reclaim`) run the scheduled
        // workers' passes; with no volume configured there is nothing to
        // do, and both must answer ok rather than error — the same
        // fail-open no-op the tickers log and move on from.
        let vol = tempfile::tempdir().unwrap();
        let missing = vol.path().join("no-such-volume");
        let (app, state) = test_app().await;
        state.pg.set_config("builds_volume.root", &missing.to_string_lossy()).await.unwrap();
        for uri in ["/api/builds/link", "/api/builds/reclaim"] {
            let resp = app
                .clone()
                .oneshot(local_request().method("POST").uri(uri).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(resp.status(), StatusCode::OK, "{uri}");
            let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
            let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(json["ok"], true, "{uri}: {json}");
        }
    }

    #[tokio::test]
    async fn refocus_returns_grounding_pack_markdown() {
        let (app, state) = test_app().await;
        let pid = state.pg.ensure_test_workspace("refocus").await.unwrap();
        let name = state.pg.get_workspace(&pid).await.unwrap().unwrap()["name"]
            .as_str()
            .unwrap()
            .to_string();
        let abs_path = format!("/_test/refocus-{}/repo", uuid::Uuid::new_v4());
        let root_id =
            state.pg.add_watch_root(&abs_path, "refocus", &serde_json::json!([])).await.unwrap();
        let folder_id = state
            .pg
            .upsert_folder(&sensei_store::pg_store::FolderRow {
                root_id: &root_id,
                kind: "git",
                name: "repo",
                path: "repo",
                abs_path: &abs_path,
                parent_id: None,
                workspace_root_id: None,
            })
            .await
            .unwrap();
        sensei_store::pg_store::test_support::place_folder_in_workspace(
            &state.pg, &folder_id, &pid, "repo",
        )
        .await
        .unwrap();
        state
            .pg
            .create_memory(&sensei_store::pg_store::MemoryRow {
                workspace_id: None,
                scope: "global",
                scope_filter: None,
                mem_type: "convention",
                title: "_test:refocus-rule",
                content: "refocus rule body",
                impact: None,
                session_id: None,
                spine_slot: None,
                feature: None,
            })
            .await
            .unwrap();
        state
            .pg
            .insert_memory(&sensei_store::pg_store::InsertMemory {
                workspace_id: Some(pid),
                scope: "workspace".into(),
                scope_filter: None,
                mtype: "convention".into(),
                title: "_test:refocus-memory".into(),
                content: "refocus memory body".into(),
                impact: None,
                tags: vec![],
                triage_signal: None,
                status: "active".into(),
                namespace_id: None,
                enforcement: None,
                origin: None,
                source_id: None,
                spine_slot: None,
                feature: None,
            })
            .await
            .unwrap();

        let resp = app
            .oneshot(
                local_request()
                    .uri(format!("/api/knowledge/refocus?folder={abs_path}&workspace={name}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("# Sensei refocus"), "{text}");
        assert!(text.contains("## Guardrails"), "{text}");
        assert!(
            text.contains("Measure, then keep what helps"),
            "constitution mandatory rule renders in the pack: {text}"
        );
        assert!(text.contains("## Memory"), "{text}");
        assert!(text.contains("refocus memory body"), "{text}");
    }

    #[tokio::test]
    async fn workflow_config_resolves_acp_override_over_defaults() {
        let (app, state) = test_app().await;
        let pid = state.pg.ensure_test_workspace("workflowcfg").await.unwrap();
        let name = state.pg.get_workspace(&pid).await.unwrap().unwrap()["name"]
            .as_str()
            .unwrap()
            .to_string();
        let pool = state.pg.pool().clone();
        sqlx_core::query::query(
            "UPDATE sensei.workspaces SET preferred_acp = 'claude-code' WHERE id = $1",
        )
        .bind(pid)
        .execute(&pool)
        .await
        .unwrap();
        state.pg.set_config("workflow.claude-code.spec_tool", "adr").await.unwrap();
        state.pg.set_config("workflow.issue_tool", "jira").await.unwrap();

        let (status, json) =
            get_json(&app, &format!("/api/workflow/config?workspace={name}")).await;
        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(json["acp"], "claude-code");
        assert_eq!(json["spec_tool"], "adr", "ACP-scoped key wins: {json}");
        assert_eq!(json["issue_tool"], "jira", "global key applies where ACP has none: {json}");
        assert_eq!(json["flow"], "git-flow", "unset keys take shipped defaults: {json}");
    }

    #[tokio::test]
    async fn run_command_parks_pending_then_decide_denies() {
        let (app, state) = test_app().await;
        let _ = &state;
        let resp = app
            .clone()
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/workflow/run-command")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"argv":["rm","-rf","build"]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["status"], "pending_approval", "{json}");
        let id = json["id"].as_i64().unwrap();

        let resp = app
            .clone()
            .oneshot(
                local_request()
                    .method("POST")
                    .uri(format!("/api/workflow/approvals/{id}/decide"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"approve":false,"decided_by":"relay:test"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["status"], "denied", "{json}");

        // Second decision on the same row conflicts (first decision stands).
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri(format!("/api/workflow/approvals/{id}/decide"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"approve":true}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn folder_remap_endpoint_404_when_new_path_not_indexed() {
        let (app, _) = test_app().await;
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/folders/remap")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"old":"/_test/remap-ep-gone","new":"/_test/remap-ep-never-indexed"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::NOT_FOUND,
            "the rename destination must be an indexed folder"
        );
    }

    #[tokio::test]
    async fn folder_remap_endpoint_aliases_old_and_reattaches_sessions() {
        let (app, state) = test_app().await;
        // The rename destination must be an indexed folder.
        state.pg.execute_raw(
            "INSERT INTO sensei.folders_to_watch(id, path, name, status) VALUES('00000000-0000-0000-0000-000000000001','/_test','_test','watching'::sensei.watch_status) ON CONFLICT DO NOTHING"
        ).await.unwrap();
        state.pg.execute_raw(
            "INSERT INTO sensei.folders(root_id, kind, name, path, abs_path) VALUES('00000000-0000-0000-0000-000000000001','git'::sensei.folder_kind,'remap-ep-new','remap-ep-new','/_test/remap-ep-new') ON CONFLICT(abs_path) DO NOTHING"
        ).await.unwrap();
        // Start clean, then leave an orphaned event captured under the OLD (renamed) path.
        state
            .pg
            .execute_raw(
                "DELETE FROM activity.sessions WHERE client_session_id = '_test-remap-ep-session'",
            )
            .await
            .unwrap();
        state
            .pg
            .execute_raw(
                "DELETE FROM activity.assistant_events WHERE session_id = '_test-remap-ep-session'",
            )
            .await
            .unwrap();
        state
            .pg
            .insert_hook_event(&HookEventRow {
                session_id: "_test-remap-ep-session",
                assistant_family: "claude",
                event_type: "PreToolUse",
                tool_name: None,
                cwd: Some("/_test/remap-ep-old"),
                ts: 1_700_000_500,
                success: None,
                payload: &serde_json::json!({}),
            })
            .await
            .unwrap();

        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/folders/remap")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"old":"/_test/remap-ep-old","new":"/_test/remap-ep-new"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["ok"], true);
        assert_eq!(json["remapped"], false, "old had no folder row → alias-only");
        assert_eq!(json["aliased"], true);
        assert!(
            json["sessions_repaired"].as_u64().unwrap() >= 1,
            "the orphaned session under old is re-attached"
        );

        // The old path now aliases forward to the new folder.
        let new_id = state.pg.folder_id_by_abs_path("/_test/remap-ep-new").await.unwrap().unwrap();
        let resolved = state.pg.get_folder_ids_by_path("/_test/remap-ep-old").await.unwrap();
        assert_eq!(
            resolved.map(|(f, _)| f),
            Some(new_id),
            "the old path resolves to the new folder via the alias"
        );
    }

    #[tokio::test]
    async fn save_memory_rejects_a_secret_and_does_not_leak_it() {
        let (app, _) = test_app().await;
        // Token built at runtime (split parts) so no secret-format literal is in the source.
        let token = format!("ghp_{}", "b".repeat(38));
        let body = format!(
            r#"{{"scope":"workspace","type":"convention","title":"note","content":"the token is {token}"}}"#
        );
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/knowledge/memories")
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "a memory carrying a secret is rejected (fail closed)"
        );
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            text.contains("secret") && text.contains("github token"),
            "the error names the kind: {text}"
        );
        assert!(!text.contains(&token), "the secret value is never echoed back: {text}");
    }

    #[tokio::test]
    async fn save_memory_records_and_surfaces_evidence() {
        let (app, _) = test_app().await;
        let body = r#"{"scope":"global","type":"convention","title":"ev-note","content":"reuse the shared helper","evidence":"crates/senseid/src/x.rs:42"}"#;
        let resp = app
            .clone()
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/knowledge/memories")
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let id = saved["id"].as_str().expect("id");
        // The read surfaces the save-time source note as evidence.
        let get = app
            .oneshot(
                local_request()
                    .uri(format!("/api/knowledge/memories/{id}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(get.status(), StatusCode::OK);
        let gb = axum::body::to_bytes(get.into_body(), usize::MAX).await.unwrap();
        let detail: serde_json::Value = serde_json::from_slice(&gb).unwrap();
        let ev = detail["evidence"].as_array().expect("evidence array");
        assert!(
            ev.iter()
                .any(|e| e["note"] == "crates/senseid/src/x.rs:42" && e["session_id"].is_null()),
            "the save-time source note is surfaced with a null session_id: {:?}",
            ev
        );
    }

    #[tokio::test]
    async fn library_skills_endpoints_serve_capabilities() {
        use sensei_indexer::libraries::manifest::ProvidedSkill;
        let (app, state) = test_app().await;
        let lib = format!("_libep_{}", uuid::Uuid::new_v4());
        let lid = state
            .pg
            .upsert_library(&sensei_store::pg_store::LibraryRow {
                name: &lib,
                ecosystem: "npm",
                version: Some("1"),
                description: None,
                source_type: None,
                base_url: None,
            })
            .await
            .unwrap();
        state
            .pg
            .replace_library_capabilities(
                &lid,
                &sensei_store::pg_store::LibraryCapabilities {
                    source: "manifest",
                    version_range: Some("1"),
                    skills: &[ProvidedSkill {
                        url: None,
                        name: "semantic-styles-rokkit".into(),
                        focus: "styling".into(),
                        path: Some("p.md".into()),
                        body: Some("# body".into()),
                    }],
                    agents: &[],
                },
            )
            .await
            .unwrap();

        let list = app
            .clone()
            .oneshot(
                local_request().uri(format!("/api/libs/{lib}/skills")).body(Body::empty()).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(list.status(), StatusCode::OK);
        let lb = axum::body::to_bytes(list.into_body(), usize::MAX).await.unwrap();
        let arr: serde_json::Value = serde_json::from_slice(&lb).unwrap();
        assert_eq!(arr.as_array().unwrap().len(), 1);
        assert_eq!(arr[0]["focus"], "styling");

        let get = app
            .clone()
            .oneshot(
                local_request()
                    .uri(format!("/api/libs/{lib}/skills/styling"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(get.status(), StatusCode::OK);
        let gb = axum::body::to_bytes(get.into_body(), usize::MAX).await.unwrap();
        let one: serde_json::Value = serde_json::from_slice(&gb).unwrap();
        assert_eq!(one["name"], "semantic-styles-rokkit");
        assert_eq!(one["body"], "# body");

        let miss = app
            .oneshot(
                local_request()
                    .uri(format!("/api/libs/{lib}/skills/nope"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            miss.status(),
            StatusCode::NOT_FOUND,
            "unknown focus → 404, not a fabricated empty"
        );
    }

    #[tokio::test]
    async fn risk_class_endpoint_classifies_by_path() {
        let (app, _) = test_app().await;
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/review/risk-class")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        r#"{"paths":["database/ddl/x.ddl","docs/y.md"],"task":"tweak schema"}"#,
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["class"], "approve", "a DDL change requires approve");
        assert!(
            json["reasons"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r.as_str().unwrap_or("").contains(".ddl")),
            "reasons name the DDL driver: {:?}",
            json["reasons"]
        );
    }

    #[tokio::test]
    async fn create_and_list_repos() {
        let (app, _) = test_app().await;

        // Create
        let resp = app
            .clone()
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/repos")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"repoId":"test","path":"/tmp/test"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);

        // List
        let resp = app
            .oneshot(local_request().uri("/api/repos").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let repos: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();
        assert!(repos.iter().any(|r| r["name"] == "test"), "created repo should be in list");
    }

    #[tokio::test]
    async fn delete_workspace_returns_ok() {
        let (app, state) = test_app().await;
        // Register a repo via PgStore
        let root_id = state
            .pg
            .add_watch_root("/_test/del_proj", "test", &serde_json::json!([]))
            .await
            .unwrap();
        sensei_store::pg_store::test_support::seed_repo_folder(
            &state.pg,
            &root_id,
            "x",
            "/_test/del_proj/x",
        )
        .await
        .unwrap();
        let resp = app
            .oneshot(
                local_request().method("DELETE").uri("/api/repos/x").body(Body::empty()).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn create_and_list_solutions() {
        let (app, _) = test_app().await;

        let resp = app
            .clone()
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/workspaces")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"name":"Acme","repos":[]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(json["id"].is_string());

        let resp = app
            .oneshot(local_request().uri("/api/workspaces").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let solutions: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();
        assert!(solutions.iter().any(|s| s["name"] == "Acme"), "Acme workspace should be in list");
    }

    /// #307 R3b: sensei says workspace on its API too. The old `/api/projects`
    /// routes are gone — no alias, no redirect (pre-v1) — so a client still on
    /// them hears a 404 instead of a silently-kept second name.
    #[tokio::test]
    async fn the_workspace_routes_answer_and_the_project_routes_are_gone() {
        let (app, _) = test_app().await;
        let status = |uri: &'static str| {
            let app = app.clone();
            async move {
                app.oneshot(local_request().uri(uri).body(Body::empty()).unwrap())
                    .await
                    .unwrap()
                    .status()
            }
        };
        assert_eq!(status("/api/workspaces").await, StatusCode::OK);
        assert_eq!(status("/api/projects").await, StatusCode::NOT_FOUND);
        assert_eq!(status("/api/projects/x/overview").await, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn index_repo_via_api() {
        let (app, _) = test_app().await;

        // Create a temp repo with a Python file
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join("hello.py"), "def greet(name):\n    return f'hi {name}'\n")
            .unwrap();

        let body = serde_json::json!({
            "repoId": "test-repo",
            "repoPath": dir.path().to_string_lossy(),
        });

        let resp = app
            .clone()
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/index")
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["ok"], true);
        assert_eq!(json["queued"], true);

        // Note: indexing happens async via worker — graph won't have data in unit test
        // (no worker spawned in test_app). The e2e_server test covers the full flow.

        // Verify queue status endpoint works
        let resp = app
            .oneshot(local_request().uri("/api/index/status").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(json["queue"].is_object());
    }

    /// #60 Part A — handler-level scoping: index a 2-folder workspace (root + child
    /// with a function in the child) and assert that search_functions and
    /// workspace_summary scoped to the WORKSPACE NAME include the child-folder data.
    #[tokio::test]
    async fn scoped_search_includes_child_folders() {
        let (app, state) = test_app().await;

        // Use a unique suffix to avoid conflicts with parallel test runs on the shared DB.
        let uniq = uuid::Uuid::new_v4().simple().to_string();
        let proj_name = format!("ScopeTestWorkspace-{}", &uniq[..8]);
        let root_path = format!("/_test/scope_{}", &uniq[..8]);
        let root_name = format!("scope-root-{}", &uniq[..8]);
        let child_name = format!("scope-child-{}", &uniq[..8]);
        let fn_name = format!("scope_child_fn_{}", &uniq[..8]);

        // Setup: root + child folders registered under a workspace.
        let root_id =
            state.pg.add_watch_root(&root_path, "test", &serde_json::json!([])).await.unwrap();
        let root_fid = sensei_store::pg_store::test_support::seed_repo_folder(
            &state.pg,
            &root_id,
            &root_name,
            &format!("{}/{}", root_path, root_name),
        )
        .await
        .unwrap();
        let child_fid = state
            .pg
            .upsert_subfolder(&sensei_store::pg_store::SubfolderRow {
                root_id: &root_id,
                kind: "folder",
                name: &child_name,
                path: &format!("{}/{}", root_name, child_name),
                abs_path: &format!("{}/{}/{}", root_path, root_name, child_name),
                parent_id: Some(&root_fid),
            })
            .await
            .unwrap();

        let proj_id = state.pg.create_workspace(&proj_name, None, None).await.unwrap();
        state.pg.set_folder_workspace(&root_fid, &proj_id, "backend", None).await.unwrap();
        state.pg.set_folder_workspace(&child_fid, &proj_id, "backend", None).await.unwrap();

        // Insert a function only in the child folder.
        state
            .pg
            .seed_node(
                &child_fid,
                "function",
                &fn_name,
                "src/lib.rs",
                None,
                Some(&format!("fn {}()", fn_name)),
                Some(1),
                Some(5),
            )
            .await
            .unwrap();

        // GET /api/graph/functions?repoId=<proj>&q=<fn>
        let resp = app
            .clone()
            .oneshot(
                local_request()
                    .uri(format!("/api/graph/functions?repoId={}&q={}", proj_name, fn_name))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "search_functions should succeed");
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let results: Vec<serde_json::Value> = serde_json::from_slice(&body).unwrap();
        assert!(
            results.iter().any(|r| r["name"] == fn_name),
            "child-folder function must appear when searching by workspace name; got: {:?}",
            results
        );

        // GET /api/repos/{repo_id}/summary — scoped counts should include child.
        let resp = app
            .clone()
            .oneshot(
                local_request()
                    .uri(format!("/api/repos/{}/summary", proj_name))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "workspace_summary should succeed");
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let summary: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let fn_count = summary["functions"].as_i64().unwrap_or(0);
        assert!(
            fn_count >= 1,
            "summary must count child-folder function; got functions={}",
            fn_count
        );
    }

    #[tokio::test]
    async fn assistants_health_endpoint_returns_status_and_adapters() {
        let (app, _) = test_app().await;
        let resp = app
            .oneshot(local_request().uri("/api/assistants/health").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(json["status"].is_string());
        assert!(json["adapters"].is_array());
    }

    #[tokio::test]
    async fn collective_preferences_put_then_get_roundtrip() {
        let (app, state) = test_app().await;

        // PUT a known-valid body → 200; the response echoes the saved shape.
        let put = app.clone().oneshot(
            local_request().method("PUT").uri("/api/preferences/collective")
                .header("content-type", "application/json")
                .body(Body::from(serde_json::json!({
                    "destination": "global", "cadence": "weekly", "attribution_default": "anonymous",
                    "categories": { "memory": false }
                }).to_string())).unwrap()
        ).await.unwrap();
        assert_eq!(put.status(), StatusCode::OK);
        let body = axum::body::to_bytes(put.into_body(), usize::MAX).await.unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(saved["destination"], "global");
        assert_eq!(saved["cadence"], "weekly");
        assert_eq!(saved["attribution_default"], "anonymous");
        assert_eq!(saved["categories"]["memory"], false);
        assert_eq!(saved["categories"]["pattern"], true);
        assert!(saved["updated_at"].is_string(), "PUT response carries updated_at");

        // GET reflects the write, with the full category shape.
        let get = app
            .oneshot(
                local_request().uri("/api/preferences/collective").body(Body::empty()).unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(get.status(), StatusCode::OK);
        let body = axum::body::to_bytes(get.into_body(), usize::MAX).await.unwrap();
        let got: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(got["destination"], "global");
        assert_eq!(got["categories"]["memory"], false);
        for cat in ["memory", "pattern", "rule", "prompt", "guard", "skill", "agent"] {
            assert!(got["categories"][cat].is_boolean(), "category {cat} present in GET");
        }

        // Cleanup the shared singleton row.
        sqlx_core::query::query("DELETE FROM sensei.collective_preferences")
            .execute(state.pg.pool())
            .await
            .ok();
    }

    #[tokio::test]
    async fn collective_preferences_put_rejects_invalid_destination() {
        let (app, _) = test_app().await;
        let resp = app
            .oneshot(
                local_request()
                    .method("PUT")
                    .uri("/api/preferences/collective")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"destination":"everyone"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(json["error"].as_str().unwrap_or_default().contains("destination"));
    }

    #[tokio::test]
    async fn scan_folder_finds_repos() {
        let (app, _) = test_app().await;

        // Create a temp dir with a "repo" (has .git)
        let root = tempfile::TempDir::new().unwrap();
        let repo = root.path().join("my-workspace");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::write(
            repo.join("package.json"),
            r#"{"name":"test","dependencies":{"express":"4"}}"#,
        )
        .unwrap();

        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/scan")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({"root": root.path().to_string_lossy()}).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        // scan_folder returns {"ok": true, "scanning": true} — scan runs async in background
        let result: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(result["ok"], true);
        assert_eq!(result["scanning"], true);
    }

    // ── Memory lifecycle action routes (archive/reinforce/challenge/dismiss/merge) ──

    /// #569 slice 2 (D65): one verb, Share, along the promotion path. Without
    /// an id it proposes (triage); with an id it promotes (a proposal at the
    /// broader scope, never auto-applied); with both or neither it 400s.
    #[tokio::test]
    async fn share_without_id_proposes_to_triage() {
        let (app, _) = test_app().await;
        let (status, body) = req(
            app,
            "POST",
            "/api/knowledge/memories/share",
            Some(serde_json::json!({
                "scope": "global", "type": "decision",
                "title": "_test:share_proposes", "content": "c",
                "triage_signal": "revert",
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "proposed");
        assert!(body["id"].as_str().is_some_and(|s| !s.is_empty()));
    }

    #[tokio::test]
    async fn share_with_id_promotes_without_applying() {
        let (app, state) = test_app().await;
        let id = seed_memory(&state, "_test:share_promotes", "c").await;
        let (status, body) = req(
            app,
            "POST",
            "/api/knowledge/memories/share",
            Some(serde_json::json!({ "id": id })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "proposed");
        assert_eq!(body["origin"], "promoted");
    }

    #[tokio::test]
    async fn share_with_both_or_neither_is_a_400() {
        let (app, state) = test_app().await;
        let id = seed_memory(&state, "_test:share_ambiguous", "c").await;
        let (status, _) = req(
            app.clone(),
            "POST",
            "/api/knowledge/memories/share",
            Some(serde_json::json!({ "id": id, "title": "t", "content": "c" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "id + content is ambiguous");
        let (status, _) =
            req(app, "POST", "/api/knowledge/memories/share", Some(serde_json::json!({}))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "neither id nor content");
    }

    /// #569 slice 2 (D65/D74): Reinforce / Retire, driven by Impact's verdict.
    /// A verdict linked to a memory drives it on decision: success
    /// reinforces, failure retires (archives), mixed keeps and suggests
    /// retire. An unlinked verdict just records.
    async fn seed_verdict_workspace(state: &AppState, name: &str) -> uuid::Uuid {
        state.pg.ensure_test_workspace(name).await.unwrap()
    }

    #[tokio::test]
    async fn verdict_create_links_a_memory() {
        let (app, state) = test_app().await;
        let ws = seed_verdict_workspace(&state, "verdict-link").await;
        let mid = seed_memory(&state, "_test:verdict_link_mem", "c").await;
        let (status, body) = req(
            app.clone(),
            "POST",
            &format!("/api/workspaces/{ws}/impact-verdicts"),
            Some(serde_json::json!({ "title": "_test:verdict_link", "memory_id": mid })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (lstatus, list) =
            req(app, "GET", &format!("/api/workspaces/{ws}/impact-verdicts"), None).await;
        assert_eq!(lstatus, StatusCode::OK, "{list}");
        let ours = list["verdicts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["title"] == "_test:verdict_link")
            .unwrap_or_else(|| panic!("verdict missing from list: {list}"));
        assert_eq!(ours["memoryId"], mid.to_string());
    }

    #[tokio::test]
    async fn verdict_success_reinforces_and_failure_retires() {
        let (app, state) = test_app().await;
        let ws = seed_verdict_workspace(&state, "verdict-drive").await;
        let won = seed_memory(&state, "_test:verdict_won", "c").await;
        let lost = seed_memory(&state, "_test:verdict_lost", "c").await;
        for (mid, title) in [(won, "_test:verdict_win"), (lost, "_test:verdict_loss")] {
            let (status, _) = req(
                app.clone(),
                "POST",
                &format!("/api/workspaces/{ws}/impact-verdicts"),
                Some(serde_json::json!({ "title": title, "memory_id": mid })),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
        }
        let (_, list) =
            req(app.clone(), "GET", &format!("/api/workspaces/{ws}/impact-verdicts"), None).await;
        let find = |t: &str| {
            list["verdicts"].as_array().unwrap().iter().find(|v| v["title"] == t).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let (status, _) = req(
            app.clone(),
            "PUT",
            &format!("/api/workspaces/{ws}/impact-verdicts/{}", find("_test:verdict_win")),
            Some(serde_json::json!({ "verdict": "success" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = req(
            app.clone(),
            "PUT",
            &format!("/api/workspaces/{ws}/impact-verdicts/{}", find("_test:verdict_loss")),
            Some(serde_json::json!({ "verdict": "failure" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let won_row = state.pg.get_memory(&won).await.unwrap().unwrap();
        assert!(won_row["strength"].as_f64().unwrap() > 1.0, "success reinforces");
        let lost_row = state.pg.get_memory(&lost).await.unwrap().unwrap();
        assert_eq!(lost_row["status"], "archived", "failure retires");
    }

    #[tokio::test]
    async fn verdict_mixed_keeps_and_suggests_retire() {
        let (app, state) = test_app().await;
        let ws = seed_verdict_workspace(&state, "verdict-mixed").await;
        let mid = seed_memory(&state, "_test:verdict_mixed_mem", "c").await;
        let (status, body) = req(
            app.clone(),
            "POST",
            &format!("/api/workspaces/{ws}/impact-verdicts"),
            Some(serde_json::json!({ "title": "_test:verdict_mix", "memory_id": mid })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let vid = body["id"].as_str().unwrap().to_string();
        let (status, _) = req(
            app.clone(),
            "PUT",
            &format!("/api/workspaces/{ws}/impact-verdicts/{vid}"),
            Some(serde_json::json!({ "verdict": "mixed" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let row = state.pg.get_memory(&mid).await.unwrap().unwrap();
        assert_eq!(row["status"], "active", "mixed keeps the memory");
        let (_, list) =
            req(app, "GET", &format!("/api/workspaces/{ws}/impact-verdicts"), None).await;
        let ours = list["verdicts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["title"] == "_test:verdict_mix")
            .unwrap();
        assert_eq!(ours["suggestedAction"], "retire", "mixed offers retire (D74)");
    }

    /// #569 slice 3: the failure → lesson loop reports. `report_memory_use`
    /// maps session-end self-report (followed/skipped/violated) onto outcome
    /// rows — the existing trigger applies counts and transitions.
    /// `report_learning` proposes assistant-flagged learnings to triage.
    #[tokio::test]
    async fn report_memory_use_records_and_applies() {
        let (app, state) = test_app().await;
        let used = seed_memory(&state, "_test:use_followed", "c").await;
        let skipped = seed_memory(&state, "_test:use_skipped", "c").await;
        let broke = seed_memory(&state, "_test:use_violated", "c").await;
        let (status, body) = req(
            app,
            "POST",
            "/api/knowledge/memories/use-reports",
            Some(serde_json::json!({
                "session_id": "sess-1",
                "followed": [{ "id": used, "note": "used it" }],
                "skipped": [{ "id": skipped, "reason": "not relevant" }],
                "violated": [{ "id": broke, "how": "overruled" }],
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["recorded"], 3);
        assert!(body["unknown"].as_array().unwrap().is_empty());
        let row = state.pg.get_memory(&used).await.unwrap().unwrap();
        assert!(row["strength"].as_f64().unwrap() > 1.0, "followed reinforces");
        let row = state.pg.get_memory(&broke).await.unwrap().unwrap();
        // Strength 1.0 − 0.7 lands under 1.0, so the trigger archives rather
        // than challenging (challenged is for memories with strength to lose).
        assert_eq!(row["status"], "archived", "violated at low strength retires");
        let row = state.pg.get_memory(&skipped).await.unwrap().unwrap();
        assert_eq!(row["status"], "active", "skipped touches nothing");
        assert_eq!(row["strength"].as_f64().unwrap(), 1.0);
    }

    #[tokio::test]
    async fn report_memory_use_names_unknown_ids_without_failing() {
        let (app, _) = test_app().await;
        let ghost = uuid::Uuid::new_v4();
        let (status, body) = req(
            app,
            "POST",
            "/api/knowledge/memories/use-reports",
            Some(serde_json::json!({
                "session_id": "sess-2",
                "followed": [{ "id": ghost }],
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["recorded"], 0);
        assert_eq!(body["unknown"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn report_memory_use_rejects_empty_session_and_bad_ids() {
        let (app, _) = test_app().await;
        let (status, _) = req(
            app.clone(),
            "POST",
            "/api/knowledge/memories/use-reports",
            Some(serde_json::json!({ "session_id": "  ", "followed": [] })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "session required");
        let (status, _) = req(
            app,
            "POST",
            "/api/knowledge/memories/use-reports",
            Some(serde_json::json!({ "session_id": "s", "followed": [{ "id": "nope" }] })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "malformed id");
    }

    #[tokio::test]
    async fn report_learning_proposes_with_evidence() {
        let (app, state) = test_app().await;
        let (status, body) = req(
            app,
            "POST",
            "/api/knowledge/learnings",
            Some(serde_json::json!({
                "session": "sess-9",
                "observation": "we corrected the auth handler shape three times",
                "evidence": "turns 4,9,12",
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["status"], "proposed");
        let id = uuid::Uuid::parse_str(body["id"].as_str().unwrap()).unwrap();
        let row = state.pg.get_memory(&id).await.unwrap().unwrap();
        assert_eq!(row["status"], "proposed");
    }

    #[tokio::test]
    async fn report_learning_rejects_empty_observation() {
        let (app, _) = test_app().await;
        let (status, _) = req(
            app,
            "POST",
            "/api/knowledge/learnings",
            Some(serde_json::json!({ "session": "s", "observation": "  " })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    /// #569 slice 4: `?status=bogus` is a 400 naming the valid values, not a
    /// 200 with whatever the database made of it.
    #[tokio::test]
    async fn memory_list_rejects_unknown_status() {
        let (app, _) = test_app().await;
        let (status, body) =
            req(app.clone(), "GET", "/api/knowledge/memories?status=bogus", None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        let (status, _) = req(app, "GET", "/api/knowledge/memories?status=active", None).await;
        assert_eq!(status, StatusCode::OK);
    }

    /// Seed one active memory (`status='active'`, `strength=1.0`) and return its id.
    async fn seed_memory(state: &AppState, title: &str, content: &str) -> uuid::Uuid {
        state
            .pg
            .create_memory(&MemoryRow {
                workspace_id: None,
                scope: "global",
                scope_filter: None,
                mem_type: "decision",
                title,
                content,
                impact: None,
                session_id: None,
                spine_slot: None,
                feature: None,
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn memory_archive_action_sets_archived() {
        let (app, state) = test_app().await;
        let mid = seed_memory(&state, "_test:route_archive", "rule a").await;
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri(format!("/api/knowledge/memories/{mid}/archive"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let m = state.pg.get_memory(&mid).await.unwrap().unwrap();
        assert_eq!(m["status"], "archived");
    }

    #[tokio::test]
    async fn memory_reinforce_action_bumps_strength() {
        let (app, state) = test_app().await;
        let mid = seed_memory(&state, "_test:route_reinforce", "rule r").await;
        assert_eq!(state.pg.get_memory(&mid).await.unwrap().unwrap()["strength"], 1.0);
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri(format!("/api/knowledge/memories/{mid}/reinforce"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        // Strength moves; status promotion is the analyzer's job, not this action.
        assert_eq!(state.pg.get_memory(&mid).await.unwrap().unwrap()["strength"], 2.0);
    }

    #[tokio::test]
    async fn memory_challenge_action_sets_challenged() {
        let (app, state) = test_app().await;
        let mid = seed_memory(&state, "_test:route_challenge", "rule c").await;
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri(format!("/api/knowledge/memories/{mid}/challenge"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["status"], "challenged");
        assert_eq!(state.pg.get_memory(&mid).await.unwrap().unwrap()["status"], "challenged");
    }

    #[tokio::test]
    async fn memory_dismiss_action_sets_rejected() {
        let (app, state) = test_app().await;
        let mid = seed_memory(&state, "_test:route_dismiss", "rule d").await;
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri(format!("/api/knowledge/memories/{mid}/dismiss"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(state.pg.get_memory(&mid).await.unwrap().unwrap()["status"], "rejected");
    }

    #[tokio::test]
    async fn memory_merge_action_links_and_archives_member() {
        let (app, state) = test_app().await;
        let member = seed_memory(&state, "_test:route_merge_member", "member text").await;
        let rep = seed_memory(&state, "_test:route_merge_rep", "surviving text").await;
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri(format!("/api/knowledge/memories/{member}/merge"))
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::json!({"into": rep.to_string()}).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        // Member leaves the active set (archived) and is linked under the survivor.
        assert_eq!(state.pg.get_memory(&member).await.unwrap().unwrap()["status"], "archived");
        assert_eq!(state.pg.get_memory_parent(&member).await.unwrap(), Some(rep));
    }

    #[tokio::test]
    async fn memory_action_bad_uuid_is_400() {
        let (app, _) = test_app().await;
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/knowledge/memories/not-a-uuid/archive")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn memory_merge_missing_into_is_400() {
        let (app, state) = test_app().await;
        let mid = seed_memory(&state, "_test:route_merge_nointo", "x").await;
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri(format!("/api/knowledge/memories/{mid}/merge"))
                    .header("content-type", "application/json")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn memory_merge_invalid_into_is_400() {
        let (app, state) = test_app().await;
        let mid = seed_memory(&state, "_test:route_merge_badinto", "x").await;
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri(format!("/api/knowledge/memories/{mid}/merge"))
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"into":"not-a-uuid"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    }

    // ── Spine anchoring on the save/propose HTTP path ────────────────────

    #[tokio::test]
    async fn save_memory_scope_validates_spine_slot() {
        let (app, state) = test_app().await;

        // brief is a feature-scope slot; without a feature it must be rejected.
        let resp = app
            .clone()
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/knowledge/memories")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "scope": "global", "type": "decision",
                            "title": "_test:slot_brief_nofeature", "content": "c",
                            "spine_slot": "brief",
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "feature-scope slot needs a feature");

        // Unknown slot is a 400 too.
        let resp = app
            .clone()
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/knowledge/memories")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "scope": "global", "type": "decision",
                            "title": "_test:slot_nonsense", "content": "c",
                            "spine_slot": "nonsense",
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "unknown spine_slot rejected");

        // brief + feature is valid and persists both columns.
        let resp = app
            .oneshot(
                local_request()
                    .method("POST")
                    .uri("/api/knowledge/memories")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "scope": "global", "type": "decision",
                            "title": "_test:slot_brief_auth", "content": "c",
                            "spine_slot": "brief", "feature": "auth",
                        })
                        .to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let id = uuid::Uuid::parse_str(json["id"].as_str().unwrap()).unwrap();
        let row: (Option<String>, Option<String>) = sqlx_core::query_as::query_as(
            "SELECT spine_slot::text, feature FROM sensei.memories WHERE id = $1",
        )
        .bind(id)
        .fetch_one(state.pg.pool())
        .await
        .unwrap();
        assert_eq!(row, (Some("brief".into()), Some("auth".into())));

        sqlx_core::query::query("DELETE FROM sensei.memories WHERE id = $1")
            .bind(id)
            .execute(state.pg.pool())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn get_context_slot_hint_leads_the_bundle() {
        // The MCP `get_layered_context` slot hint (Task 5) reaches this handler as
        // ?slot=&feature=, which get_context forwards into assemble_context's
        // `slot` param. A slot-anchored memory must lead the bundle when the hint
        // is present, and the endpoint's prior behavior (no slot) must stay
        // unchanged when the hint is absent.
        let (app, state) = test_app().await;
        let pid = state.pg.ensure_test_workspace("route-slot-context").await.unwrap();

        // Both fixtures carry a run-unique tag and both queries below are scoped
        // to it. `assemble_context` blends workspace + stack + global scopes and
        // keeps the top N by strength, so the shared test DB's accumulated global
        // memories eventually crowd freshly-seeded fixtures out of the window and
        // this fails only in a full run. Scoping does not weaken what is asserted
        // here — slot-led ORDERING is still compared within the returned bundle.
        // Both fixtures carry a run-unique tag and both queries below are scoped
        // to it. `assemble_context` blends workspace + stack + global scopes and
        // keeps the top N by strength, so the shared test DB's accumulated global
        // memories eventually crowd freshly-seeded fixtures out of the window and
        // this fails only in a full run. Scoping does not weaken what is asserted
        // here — slot-led ORDERING is still compared within the returned bundle.
        let tag = format!("route-slot-{}", uuid::Uuid::new_v4());
        let fixture = |title: &str, slot: Option<&str>| sensei_store::pg_store::InsertMemory {
            workspace_id: Some(pid),
            scope: "workspace".into(),
            scope_filter: None,
            mtype: "decision".into(),
            title: title.into(),
            content: "c".into(),
            impact: None,
            tags: vec![tag.clone()],
            triage_signal: None,
            status: "active".into(),
            namespace_id: None,
            enforcement: None,
            origin: None,
            source_id: None,
            spine_slot: slot.map(str::to_string),
            feature: None,
        };
        let m_unanchored =
            state.pg.insert_memory(&fixture("_test:route_slot_unanchored", None)).await.unwrap();
        let m_design = state
            .pg
            .insert_memory(&fixture("_test:route_slot_design", Some("design")))
            .await
            .unwrap();

        // With ?slot=design: the slot-anchored memory leads.
        let (status, blob) = get_json(
            &app,
            &format!("/api/knowledge/context?workspace_id={pid}&slot=design&tags={tag}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let ids: Vec<String> = blob["memories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(
            ids.first().map(String::as_str),
            Some(m_design.to_string().as_str()),
            "slot-anchored memory must lead when ?slot= is present"
        );
        assert!(ids.contains(&m_unanchored.to_string()), "general blend still present");

        // Without ?slot=: unchanged general blend (order not slot-led).
        let (status_plain, blob_plain) =
            get_json(&app, &format!("/api/knowledge/context?workspace_id={pid}&tags={tag}")).await;
        assert_eq!(status_plain, StatusCode::OK);
        let plain_ids: Vec<String> = blob_plain["memories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap().to_string())
            .collect();
        assert!(
            plain_ids.contains(&m_design.to_string())
                && plain_ids.contains(&m_unanchored.to_string()),
            "both memories still present with no slot hint"
        );

        sqlx_core::query::query("DELETE FROM sensei.memories WHERE id = ANY($1)")
            .bind(&[m_unanchored, m_design][..])
            .execute(state.pg.pool())
            .await
            .unwrap();
    }

    // ── MCP-proxy ↔ daemon seam ──────────────────────────────────────────
    //
    // The sensei MCP proxy (crates/mcp) resolves a caller's workspace to its
    // *name* (see `resolve_workspace`) and drives these two knowledge endpoints
    // with it. This test crosses that seam by issuing the EXACT query shapes
    // the (fixed) proxy sends — `?workspace=<name>` — and asserting a genuine,
    // correctly-resolved, non-empty result.
    //
    // It goes RED on the original bug: the proxy sent a name but the context
    // handler required `workspace_id=<uuid>` and the rules handler required
    // `folder=<abs_path>`, so `?workspace=<name>` → HTTP 400 and every sensei
    // MCP knowledge lookup came back empty. Unit tests on each side stayed
    // green in isolation because nothing exercised the crossing.
    async fn get_json(app: &Router, uri: &str) -> (StatusCode, serde_json::Value) {
        let resp = app
            .clone()
            .oneshot(local_request().uri(uri).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let body = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json = serde_json::from_slice(&body).unwrap_or(serde_json::json!(null));
        (status, json)
    }

    #[tokio::test]
    async fn mcp_proxy_knowledge_context_and_rules_resolve_by_workspace_name() {
        let (app, state) = test_app().await;

        // Seed: a workspace + a git repo folder linked to it (so name→abs_path
        // resolves) + a workspace-scoped memory + a general-scoped rule.
        let pid = state.pg.ensure_test_workspace("mcp-seam").await.unwrap();
        let name = state.pg.get_workspace(&pid).await.unwrap().unwrap()["name"]
            .as_str()
            .unwrap()
            .to_string(); // "_test:mcp-seam"
        let abs_path = "/_test/mcp-seam/repo".to_string();
        let root_id =
            state.pg.add_watch_root(&abs_path, "mcp-seam", &serde_json::json!([])).await.unwrap();
        let folder_id = state
            .pg
            .upsert_folder(&sensei_store::pg_store::FolderRow {
                root_id: &root_id,
                kind: "git",
                name: "repo",
                path: "repo",
                abs_path: &abs_path,
                parent_id: None,
                workspace_root_id: None,
            })
            .await
            .unwrap();
        sensei_store::pg_store::test_support::place_folder_in_workspace(
            &state.pg, &folder_id, &pid, "repo",
        )
        .await
        .unwrap();

        // Tagged, and both context queries below are scoped to that tag, for the
        // same reason as `mcp_proxy_knowledge_and_workspace_tools_contract`:
        // `assemble_context` blends workspace + stack + global scopes and keeps the
        // top N by strength, so the shared test DB's accumulated global memories
        // eventually crowd a freshly-seeded fixture out of the window. The
        // name↔uuid equivalence this test proves is unaffected — both queries are
        // scoped identically, so a resolver that landed on the wrong workspace
        // still fails.
        let mem_tag = format!("seam-fixture-{}", uuid::Uuid::new_v4());
        let mem_title = format!("_test:mcp-seam-memory-{mem_tag}");
        state
            .pg
            .insert_memory(&sensei_store::pg_store::InsertMemory {
                workspace_id: Some(pid),
                scope: "workspace".into(),
                scope_filter: None,
                mtype: "convention".into(),
                title: mem_title.clone(),
                content: "seam memory".into(),
                impact: None,
                tags: vec![mem_tag.clone()],
                triage_signal: None,
                status: "active".into(),
                namespace_id: None,
                enforcement: None,
                origin: None,
                source_id: None,
                spine_slot: None,
                feature: None,
            })
            .await
            .unwrap();
        // A general-scoped rule (namespace_id NULL, active) so the resolved
        // folder's ruleset is non-empty regardless of DB baseline.
        state
            .pg
            .create_memory(&MemoryRow {
                workspace_id: None,
                scope: "global",
                scope_filter: None,
                mem_type: "convention",
                title: "_test:mcp-seam-rule",
                content: "seam rule",
                impact: None,
                session_id: None,
                spine_slot: None,
                feature: None,
            })
            .await
            .unwrap();

        // ── get_layered_context: proxy sends ?workspace=<name> ──
        let (st_name, ctx_by_name) =
            get_json(&app, &format!("/api/knowledge/context?workspace={name}&tags={mem_tag}"))
                .await;
        assert_eq!(
            st_name,
            StatusCode::OK,
            "context by workspace NAME must resolve — this was HTTP 400 on the original bug"
        );
        let has_title = |ctx: &serde_json::Value| {
            ctx["memories"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["title"].as_str() == Some(mem_title.as_str()))
        };
        assert!(
            has_title(&ctx_by_name),
            "context resolved by name must contain the workspace-scoped memory (proves name→correct workspace uuid)"
        );

        // Old contract still works AND resolves to the SAME workspace's memories.
        let (st_uuid, ctx_by_uuid) =
            get_json(&app, &format!("/api/knowledge/context?workspace_id={pid}&tags={mem_tag}"))
                .await;
        assert_eq!(st_uuid, StatusCode::OK, "explicit workspace_id=<uuid> must keep working");
        assert!(
            has_title(&ctx_by_uuid),
            "name and uuid must resolve to the same workspace → same workspace memory present"
        );

        // ── get_rules: proxy sends ?workspace=<name> ──
        let (st_rules, rules_by_name) =
            get_json(&app, &format!("/api/knowledge/rules?workspace={name}")).await;
        assert_eq!(
            st_rules,
            StatusCode::OK,
            "rules by workspace NAME must resolve the folder — this was HTTP 400 on the original bug"
        );
        assert_eq!(
            rules_by_name["folder"], abs_path,
            "rules-by-name must resolve to the workspace's repo abs_path"
        );
        assert!(
            rules_by_name["total"].as_i64().unwrap_or(0) >= 1,
            "the general-scoped rule must resolve for the workspace"
        );

        // Old contract still works: ?folder=<abs_path>.
        let (st_folder, rules_by_folder) =
            get_json(&app, &format!("/api/knowledge/rules?folder={abs_path}")).await;
        assert_eq!(st_folder, StatusCode::OK, "explicit folder=<abs_path> must keep working");
        assert_eq!(rules_by_folder["folder"], abs_path);
    }

    // ── MCP↔daemon CONTRACT (anti-drift, table-driven) ───────────────────
    //
    // Generalizes the single seam test above into a table over the knowledge /
    // workspace MCP tools. For EACH tool we:
    //   1. shape the request with the REAL proxy code — `sensei_mcp::
    //      daemon_request_for(tool, args, cwd, Some(<seeded workspace name>))` —
    //      exactly what the sensei MCP binary sends;
    //   2. issue that shaped request against the in-process daemon router;
    //   3. assert HTTP 200 (never 400/404) AND that the SEEDED workspace's data
    //      genuinely comes back (name → the right workspace uuid / folders).
    //
    // This fails the suite on ANY future drift: a renamed daemon path, a changed
    // query key, a dropped tool, or a proxy that stops matching the daemon. The
    // per-crate unit suites stay green in isolation — only this crossing catches
    // the disagreement (the original context/rules bug class).

    /// Percent-encode a query value (space, `&`, `:`, … → %XX). Path segments are
    /// left raw: a `:` in a non-leading path segment is a valid pchar and axum's
    /// matchit captures the segment verbatim.
    fn qenc(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for b in s.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    out.push(b as char)
                }
                _ => out.push_str(&format!("%{b:02X}")),
            }
        }
        out
    }

    /// Issue a lib-shaped [`sensei_mcp::DaemonRequest`] against the in-process
    /// router — the same translation the binary's `send_daemon_request` does,
    /// minus the network. Returns `(status, raw daemon JSON)`.
    async fn send_shaped(
        app: &Router,
        req: &sensei_mcp::DaemonRequest,
    ) -> (StatusCode, serde_json::Value) {
        let mut uri = req.path.clone();
        if !req.query.is_empty() {
            let qs: Vec<String> =
                req.query.iter().map(|(k, v)| format!("{}={}", qenc(k), qenc(v))).collect();
            uri.push('?');
            uri.push_str(&qs.join("&"));
        }
        let method = match req.method {
            sensei_mcp::HttpMethod::Get => "GET",
            sensei_mcp::HttpMethod::Post => "POST",
            sensei_mcp::HttpMethod::Put => "PUT",
            sensei_mcp::HttpMethod::Delete => "DELETE",
        };
        let mut builder = local_request().method(method).uri(&uri);
        let body = match &req.body {
            Some(b) => {
                builder = builder.header("content-type", "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        let request = builder.body(body).unwrap();
        let resp = app.clone().oneshot(request).await.unwrap();
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::json!(null));
        (status, json)
    }

    #[tokio::test]
    async fn mcp_proxy_knowledge_and_workspace_tools_contract() {
        use sensei_mcp::daemon_request_for;
        let (app, state) = test_app().await;

        // Unique suffix so parallel test runs on the shared DB never collide.
        let uniq = uuid::Uuid::new_v4().simple().to_string();
        let short = uniq[..8].to_string();

        // Seed: a workspace + ONE git-repo folder whose NAME equals the workspace
        // name (so both the workspace-scoped resolvers AND the folder-name
        // resolvers — get_file_tags — land on it) + a workspace memory + a global
        // rule + code nodes + a tagged file + a discoverable command.
        let pid = state.pg.ensure_test_workspace(&format!("contract-{short}")).await.unwrap();
        let name = state.pg.get_workspace(&pid).await.unwrap().unwrap()["name"]
            .as_str()
            .unwrap()
            .to_string(); // "_test:contract-XXXX"
        let abs_path = format!("/_test/contract-{short}/repo");
        let root_id = state
            .pg
            .add_watch_root(&abs_path, &format!("contract-{short}"), &serde_json::json!([]))
            .await
            .unwrap();
        // Folder name == workspace name: get_file_tags looks up folders.name.
        let folder_id = state
            .pg
            .upsert_folder(&sensei_store::pg_store::FolderRow {
                root_id: &root_id,
                kind: "git",
                name: &name,
                path: "repo",
                abs_path: &abs_path,
                parent_id: None,
                workspace_root_id: None,
            })
            .await
            .unwrap();
        sensei_store::pg_store::test_support::place_folder_in_workspace(
            &state.pg, &folder_id, &pid, &name,
        )
        .await
        .unwrap();

        let mem_title = format!("_test:contract-mem-{short}");
        // Tagged, and every context query below is scoped to that tag.
        //
        // `assemble_context` matches `workspace_id = $2 OR scope='stack' OR
        // scope='global'` and then takes the top N by strength. The shared test
        // DB accumulates hundreds of global memories from other suites, so a
        // freshly-seeded workspace memory at default strength eventually falls
        // outside the window and this test fails — but only in a full run, and
        // only once the DB has grown enough. That is the same crowding-out
        // documented in `knowledge_tests::assemble_context_blends_three_scopes`,
        // and the same fix: the tags filter is part of the real contract, so
        // the workspace↔uuid equivalence this test exists to prove is still
        // exercised.
        let mem_tag = format!("contract-fixture-{short}");
        state
            .pg
            .insert_memory(&sensei_store::pg_store::InsertMemory {
                workspace_id: Some(pid),
                scope: "workspace".into(),
                scope_filter: None,
                mtype: "convention".into(),
                title: mem_title.clone(),
                content: "seam memory".into(),
                impact: None,
                tags: vec![mem_tag.clone()],
                triage_signal: None,
                status: "active".into(),
                namespace_id: None,
                enforcement: None,
                origin: None,
                source_id: None,
                spine_slot: None,
                feature: None,
            })
            .await
            .unwrap();
        let rule_title = format!("_test:contract-rule-{short}");
        state
            .pg
            .create_memory(&MemoryRow {
                workspace_id: None,
                scope: "global",
                scope_filter: None,
                mem_type: "convention",
                title: &rule_title,
                content: "seam rule",
                impact: None,
                session_id: None,
                spine_slot: None,
                feature: None,
            })
            .await
            .unwrap();

        let fn_name = format!("contract_fn_{short}");
        state
            .pg
            .seed_node(
                &folder_id,
                "function",
                &fn_name,
                "src/lib.rs",
                None,
                Some(&format!("fn {fn_name}()")),
                Some(1),
                Some(5),
            )
            .await
            .unwrap();
        let struct_name = format!("ContractType{short}");
        state
            .pg
            .seed_node(
                &folder_id,
                "struct",
                &struct_name,
                "src/lib.rs",
                None,
                Some(&format!("struct {struct_name}")),
                Some(7),
                Some(9),
            )
            .await
            .unwrap();

        // A tagged file so get_patterns (→ get_file_tags) resolves a hit — the
        // tags live on `sensei.files`; the indexer writes no `file` node.
        let file_path = "src/widget.rs".to_string();
        let file_id =
            sensei_store::pg_store::test_support::seed_file(&state.pg, &folder_id, &file_path)
                .await
                .unwrap();
        let tag = "route";
        sqlx_core::query::query("UPDATE sensei.files SET tags = $2 WHERE id = $1")
            .bind(file_id)
            .bind(vec![tag.to_string()])
            .execute(state.pg.pool())
            .await
            .unwrap();

        // A discoverable command so get_commands resolves a hit.
        state
            .pg
            .replace_folder_commands(
                &folder_id,
                "npm",
                Some("package.json"),
                &[("test".to_string(), "cargo test".to_string(), Some("test"))],
            )
            .await
            .unwrap();

        // cwd is only consulted by the rules FALLBACK (no workspace) + governance;
        // here a workspace always resolves, so its value is inert.
        let cwd = "/tmp/contract-cwd";

        // ── Direct Chunk-A guards: the request SHAPE the proxy produces ──────
        // These go RED on the exact original bug (name sent as workspace_id /
        // cwd sent as folder) regardless of daemon tolerance.
        let ctx_req =
            daemon_request_for("get_layered_context", &serde_json::json!({}), cwd, Some(&name))
                .unwrap();
        assert!(
            ctx_req.query.iter().any(|(k, v)| k == "workspace" && v == &name),
            "context proxy must send ?workspace=<name>"
        );
        assert!(
            !ctx_req.query.iter().any(|(k, _)| k == "workspace_id"),
            "context proxy must NOT send the name as workspace_id (the Chunk-A bug shape)"
        );
        let rules_req =
            daemon_request_for("get_rules", &serde_json::json!({}), cwd, Some(&name)).unwrap();
        assert!(
            rules_req.query.iter().any(|(k, v)| k == "workspace" && v == &name),
            "rules proxy must send ?workspace=<name>, not folder=<cwd> (the Chunk-A bug shape)"
        );

        // ── The contract table ──────────────────────────────────────────────
        // Each entry: (tool, caller args, discriminating check on the daemon
        // body proving the SEEDED workspace resolved). The check returns Err with
        // a reason so a failure names the offending tool.
        type Check = Box<dyn Fn(&serde_json::Value) -> Result<(), String>>;
        let arr_has = |v: &serde_json::Value, key: &str, field: &str, want: &str| -> bool {
            v[key]
                .as_array()
                .map(|a| a.iter().any(|e| e[field].as_str() == Some(want)))
                .unwrap_or(false)
        };
        let cases: Vec<(&str, serde_json::Value, Check)> = vec![
            (
                "get_layered_context",
                serde_json::json!({ "tags": mem_tag.clone() }),
                Box::new({
                    let t = mem_title.clone();
                    move |b| {
                        if arr_has(b, "memories", "title", &t) {
                            Ok(())
                        } else {
                            Err(format!("seeded workspace memory '{t}' absent from context"))
                        }
                    }
                }),
            ),
            (
                "get_rules",
                serde_json::json!({}),
                Box::new({
                    let ap = abs_path.clone();
                    move |b| {
                        if b["folder"].as_str() == Some(&ap)
                            && b["total"].as_i64().unwrap_or(0) >= 1
                        {
                            Ok(())
                        } else {
                            Err(format!(
                                "rules folder={:?} total={:?} (want folder={ap}, total>=1)",
                                b["folder"], b["total"]
                            ))
                        }
                    }
                }),
            ),
            (
                "search",
                serde_json::json!({ "query": fn_name.clone() }),
                Box::new({
                    let f = fn_name.clone();
                    move |b| {
                        if arr_has(b, "functions", "name", &f) {
                            Ok(())
                        } else {
                            Err(format!("search missing seeded function '{f}'"))
                        }
                    }
                }),
            ),
            (
                "list_workspaces",
                serde_json::json!({}),
                Box::new({
                    let n = name.clone();
                    move |b| {
                        // A workspace row (it counts its repositories), not a
                        // folder row that happens to share the name.
                        let row = b["workspaces"]
                            .as_array()
                            .and_then(|ws| ws.iter().find(|w| w["name"].as_str() == Some(&n)));
                        match row {
                            Some(w) if w["repos_count"].as_i64().unwrap_or(0) >= 1 => Ok(()),
                            other => Err(format!(
                                "list_workspaces must list the seeded workspace with its repos; got {other:?}"
                            )),
                        }
                    }
                }),
            ),
            (
                "get_workspace_summary",
                serde_json::json!({}),
                Box::new({
                    let n = name.clone();
                    move |b| {
                        if b["workspace"]["name"].as_str() == Some(&n)
                            && b["functions"].as_i64().unwrap_or(0) >= 1
                        {
                            Ok(())
                        } else {
                            Err(format!(
                                "summary workspace={:?} functions={:?}",
                                b["workspace"]["name"], b["functions"]
                            ))
                        }
                    }
                }),
            ),
            (
                "get_workspace_conventions",
                serde_json::json!({}),
                Box::new(move |b| {
                    if arr_has(b, "naming", "kind", "function") {
                        Ok(())
                    } else {
                        Err(format!("conventions missing function naming; got {}", b["naming"]))
                    }
                }),
            ),
            (
                "get_patterns",
                serde_json::json!({ "pattern": tag }),
                Box::new({
                    let fp = file_path.clone();
                    move |b| {
                        if arr_has(b, "files", "file_path", &fp) {
                            Ok(())
                        } else {
                            Err(format!("get_patterns missing tagged file '{fp}'; got {b}"))
                        }
                    }
                }),
            ),
            (
                "get_duplicates",
                serde_json::json!({}),
                Box::new(move |b| {
                    // The seam must resolve the WORKSPACE (name → its
                    // repositories), which is what drift would break: the
                    // seeded workspace has one repository.
                    if b["repositories"].as_i64() == Some(1) && b["total"].is_i64() {
                        Ok(())
                    } else {
                        Err(format!(
                            "duplicates repositories={:?} total={:?} (want the workspace's one repository)",
                            b["repositories"], b["total"]
                        ))
                    }
                }),
            ),
            (
                "get_commands",
                serde_json::json!({}),
                Box::new(move |b| {
                    if arr_has(b, "commands", "raw_name", "test") {
                        Ok(())
                    } else {
                        Err(format!(
                            "get_commands missing seeded 'test' command; got {}",
                            b["commands"]
                        ))
                    }
                }),
            ),
        ];

        for (tool, args, check) in &cases {
            let req = daemon_request_for(tool, args, cwd, Some(&name))
                .unwrap_or_else(|| panic!("daemon_request_for returned None for '{tool}' (workspace resolved) — the proxy stopped shaping a daemon request"));
            let (status, body) = send_shaped(&app, &req).await;
            assert_eq!(
                status,
                StatusCode::OK,
                "{tool}: expected HTTP 200, got {status} — proxy request shape ({} {}) drifted from the daemon.\nbody={body}",
                match req.method {
                    sensei_mcp::HttpMethod::Get => "GET",
                    sensei_mcp::HttpMethod::Post => "POST",
                    sensei_mcp::HttpMethod::Put => "PUT",
                    sensei_mcp::HttpMethod::Delete => "DELETE",
                },
                req.path
            );
            // The /api/mcp/call proxy answers 200 even for an unrecognized tool,
            // carrying {"error":"Unknown tool: …"} — treat that as drift too.
            if req.path == "/api/mcp/call" {
                assert!(
                    body.get("error").and_then(|e| e.as_str()).is_none(),
                    "{tool}: daemon mcp proxy returned an error (tool-name drift?): {}",
                    body["error"]
                );
            }
            check(&body).unwrap_or_else(|e| panic!("{tool}: request crossed the seam but did NOT genuinely resolve the seeded workspace: {e}"));
        }

        // ── Chunk-A bug class, at the DATA level: workspace=name ≡ workspace_id=uuid ──
        // Resolve context by the explicit UUID and assert it lands on the SAME
        // workspace → the same seeded memory. Proves name and uuid are interchangeable.
        let by_uuid = daemon_request_for(
            "get_layered_context",
            &serde_json::json!({ "workspace_id": pid.to_string(), "tags": mem_tag.clone() }),
            cwd,
            Some(&name),
        )
        .unwrap();
        assert!(
            by_uuid.query.iter().any(|(k, v)| k == "workspace_id" && v == &pid.to_string()),
            "explicit uuid must ride on ?workspace_id="
        );
        let (st_uuid, body_uuid) = send_shaped(&app, &by_uuid).await;
        assert_eq!(st_uuid, StatusCode::OK, "context by explicit uuid must keep working");
        assert!(
            body_uuid["memories"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["title"].as_str() == Some(mem_title.as_str())),
            "workspace=name and workspace_id=uuid must resolve to the SAME workspace → same seeded memory"
        );
    }

    // ── find_workspaces: folder-scoped workspace discovery crosses the seam ──────
    //
    // The MCP `find_workspaces` tool shapes `GET /api/workspaces?under=<path>`. This
    // proves the shape reaches the daemon (never 404/400) AND that the daemon's
    // path-boundary filter genuinely scopes: a workspace with a folder under the
    // path is present; the same workspace is absent for a sibling path that only
    // shares the textual prefix. Goes RED on any drift in the route/query key.
    #[tokio::test]
    async fn mcp_proxy_find_workspaces_scopes_by_under() {
        use sensei_mcp::daemon_request_for;
        let (app, state) = test_app().await;

        let short = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
        let base = format!("/_test/fp-{short}");
        let under = format!("{base}/repo");

        // Seed: a workspace with ONE folder under `base`.
        let pid = state.pg.ensure_test_workspace(&format!("fp-{short}")).await.unwrap();
        let name = state.pg.get_workspace(&pid).await.unwrap().unwrap()["name"]
            .as_str()
            .unwrap()
            .to_string();
        let root = state
            .pg
            .add_watch_root(&base, &format!("fp-{short}"), &serde_json::json!([]))
            .await
            .unwrap();
        let fid = state
            .pg
            .upsert_folder(&sensei_store::pg_store::FolderRow {
                root_id: &root,
                kind: "git",
                name: &name,
                path: "repo",
                abs_path: &under,
                parent_id: None,
                workspace_root_id: None,
            })
            .await
            .unwrap();
        sensei_store::pg_store::test_support::place_folder_in_workspace(
            &state.pg, &fid, &pid, &name,
        )
        .await
        .unwrap();

        // Shape guard: no `under` arg → default to the call cwd.
        let dflt =
            daemon_request_for("find_workspaces", &serde_json::json!({}), &base, None).unwrap();
        assert_eq!(dflt.path, "/api/workspaces");
        assert!(
            dflt.query.iter().any(|(k, v)| k == "under" && v == &base),
            "find_workspaces with no `under` arg must default to the call cwd"
        );

        let names = |b: &serde_json::Value| -> Vec<String> {
            b.as_array()
                .map(|a| a.iter().filter_map(|p| p["name"].as_str().map(str::to_string)).collect())
                .unwrap_or_default()
        };

        // Under `base` → the seeded workspace appears.
        let req = daemon_request_for(
            "find_workspaces",
            &serde_json::json!({ "under": base.clone() }),
            "/irrelevant/cwd",
            None,
        )
        .unwrap();
        let (status, body) = send_shaped(&app, &req).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "find_workspaces must reach GET /api/workspaces?under=<path>; body={body}"
        );
        assert!(
            names(&body).contains(&name),
            "a workspace with a folder under `{base}` must be in the scoped list"
        );

        // Under a sibling that only shares the textual prefix → workspace is gone.
        let sib = daemon_request_for(
            "find_workspaces",
            &serde_json::json!({ "under": format!("{base}-other") }),
            "/x",
            None,
        )
        .unwrap();
        let (st_sib, body_sib) = send_shaped(&app, &sib).await;
        assert_eq!(st_sib, StatusCode::OK);
        assert!(
            !names(&body_sib).contains(&name),
            "sibling `{base}-other` must NOT include the workspace (path boundary)"
        );

        state.pg.delete_workspace(&pid).await.unwrap();
    }

    // ── find_workspaces returns COMPACT folders (no `kind:'folder'` bloat) ─────
    //
    // The `?under=` call is the MCP find_workspaces discovery path. Its response
    // carried each workspace's FULL nested folder tree (hundreds of
    // `kind:'folder'` descendants) → ~72K chars for sensei, over the MCP client
    // token cap. The scoped call must now return ONLY repo-root folders
    // (git/standalone) while keeping the scalar summary fields; the un-`under`
    // app path is unchanged (full tree). Goes RED if the compact trim regresses.
    // ── Following one queued task ───────────────────────────────────────────

    #[tokio::test]
    async fn the_kind_catalogue_covers_every_pipeline() {
        // The catalogue is derived from the kind descriptors, so this also proves
        // every kind reached a pipeline — a kind with no home would simply be
        // absent from the response rather than erroring anywhere.
        let (app, _state) = test_app().await;
        let (status, body) = req(app, "GET", "/api/tasks/kinds", None).await;
        assert_eq!(status, StatusCode::OK);
        let pipelines = body["pipelines"].as_object().expect("pipelines object");
        for expected in ["index", "library", "activity", "metrics", "inference"] {
            assert!(pipelines.contains_key(expected), "missing pipeline {expected}: {body:?}");
        }
        let total: usize = pipelines.values().map(|v| v.as_array().map_or(0, |a| a.len())).sum();
        assert_eq!(total, TaskKind::ALL.len(), "every kind appears exactly once");
    }

    #[tokio::test]
    async fn the_task_id_route_does_not_swallow_its_static_siblings() {
        // `/api/tasks/{id}` sits alongside `/status`, `/progress` and
        // `/scheduled`. If the dynamic segment won, those would try to parse
        // "status" as a u64 and 400 — breaking three shipped endpoints to add
        // one. Static-wins is matchit's documented behaviour; this pins it,
        // because the failure would be silent until something called them.
        let (app, _state) = test_app().await;
        let (status, body) = req(app, "GET", "/api/tasks/status", None).await;
        assert_eq!(status, StatusCode::OK, "static sibling still routes: {body:?}");
        assert!(body.get("queue").is_some(), "reached task_status, not the id route: {body:?}");
    }

    #[tokio::test]
    async fn following_an_unknown_task_is_a_404_not_an_empty_success() {
        // The one answer a follower must never get is a 200 that looks like
        // "nothing has happened yet" for an id that does not exist — it would
        // poll forever.
        let (app, _state) = test_app().await;
        let (status, _) = req(app, "GET", "/api/tasks/999999999", None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn a_queued_but_unstarted_task_is_followable_before_it_runs() {
        // The gap the durable log alone cannot cover: the executor writes the
        // execution row on START, so between enqueue and start there is no row.
        // Reporting 404 there would 404 the id the enqueue endpoint just handed
        // back — the most likely instant for a caller to look it up.
        let (app, state) = test_app().await;
        let id = state.task_queue.enqueue(Task::new(TaskKind::IngestCaptures, "", "")).await;
        let (status, body) = req(app, "GET", &format!("/api/tasks/{id}"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["status"], "queued", "{body:?}");
        assert_eq!(body["kind"], "ingest_captures", "{body:?}");
    }

    #[tokio::test]
    async fn find_workspaces_under_returns_compact_folders() {
        use sensei_mcp::daemon_request_for;
        let (app, state) = test_app().await;

        let short = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
        let base = format!("/_test/fpc-{short}");
        let name = format!("fpc-{short}");
        let pid = state.pg.ensure_test_workspace(&name).await.unwrap();
        let pname = state.pg.get_workspace(&pid).await.unwrap().unwrap()["name"]
            .as_str()
            .unwrap()
            .to_string();
        let root = state.pg.add_watch_root(&base, &name, &serde_json::json!([])).await.unwrap();

        // One git repo root + many nested `kind:'folder'` descendants.
        // The ANCHOR is placed first. The 40 descendants below need no
        // membership of their own — `upsert_folder` resolves their repository
        // from the anchor, which is where the workspace now lives.
        let anchor = state
            .pg
            .upsert_folder(&sensei_store::pg_store::FolderRow {
                root_id: &root,
                kind: "git",
                name: &pname,
                path: "repo",
                abs_path: &format!("{base}/repo"),
                parent_id: None,
                workspace_root_id: None,
            })
            .await
            .unwrap();
        sensei_store::pg_store::test_support::place_folder_in_workspace(
            &state.pg, &anchor, &pid, &pname,
        )
        .await
        .unwrap();
        for i in 0..40 {
            state
                .pg
                .upsert_folder(&sensei_store::pg_store::FolderRow {
                    root_id: &root,
                    kind: "folder",
                    name: &format!("d{i}"),
                    path: &format!("repo/src/d{i}"),
                    abs_path: &format!("{base}/repo/src/d{i}"),
                    parent_id: None,
                    workspace_root_id: None,
                })
                .await
                .unwrap();
        }

        // Scoped (find_workspaces) → compact folders.
        let req = daemon_request_for(
            "find_workspaces",
            &serde_json::json!({ "under": base.clone() }),
            "/x",
            None,
        )
        .unwrap();
        let (status, body) = send_shaped(&app, &req).await;
        assert_eq!(status, StatusCode::OK);
        let proj = body
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"].as_str() == Some(&pname))
            .expect("seeded workspace must be in the scoped list");

        let folders = proj["folders"].as_array().unwrap();
        assert_eq!(
            folders.len(),
            1,
            "scoped response must carry ONLY the repo root, not the 40 descendants"
        );
        assert!(
            folders.iter().all(|f| matches!(f["kind"].as_str(), Some("git") | Some("standalone"))),
            "no `kind:'folder'` rows may leak into the scoped response",
        );
        // Scalar summary fields still present.
        for k in ["id", "name", "maturity", "repos_count", "libs_count", "sessions7d"] {
            assert!(!proj[k].is_null(), "compact row must still carry `{k}`");
        }
        // Rough size guard: even a many-folder workspace's compact row stays small.
        let row_bytes = serde_json::to_vec(proj).unwrap().len();
        assert!(row_bytes < 4096, "compact workspace row should be small; was {row_bytes} bytes");

        // Un-`under` (the app path: GET /api/workspaces, no query) → full tree
        // unchanged. Exercise the real handler branch and assert the seeded
        // workspace still carries all 41 folders including `kind:'folder'` rows.
        let resp = app
            .clone()
            .oneshot(local_request().uri("/api/workspaces").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let all: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let app_proj = all
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"].as_str() == Some(&pname))
            .expect("un-scoped list must include the seeded workspace");
        let app_folders = app_proj["folders"].as_array().unwrap();
        assert_eq!(app_folders.len(), 41, "un-scoped (app) folder set keeps roots + descendants");
        assert!(
            app_folders.iter().any(|f| f["kind"].as_str() == Some("folder")),
            "app path must still expose the nested `kind:'folder'` descendants",
        );

        // `?folders=roots` — what the MCP resolves a workspace name, and the
        // current folder, against: every workspace, each with its repo roots
        // only (the full tree made that lookup outlast the MCP's patience).
        let resp = app
            .clone()
            .oneshot(
                local_request()
                    .uri(sensei_mcp::WORKSPACES_FOR_RESOLUTION)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let roots: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let mine = roots
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"].as_str() == Some(&pname))
            .expect("every workspace is listed, not only those under a folder");
        assert_eq!(mine["folders"].as_array().map(Vec::len), Some(1), "{mine}");

        state.pg.delete_workspace(&pid).await.unwrap();
    }

    /// PRE-DEPLOY GATE (P0–P8) — ONE end-to-end pass of the WHOLE metrics pipeline
    /// on a single seeded workspace in `sensei_test`, exercised together in sequence:
    ///
    ///   scheduler enqueue contract → real `TaskQueue` → real `spawn_workers`
    ///   executor dispatch (`ComputeGroupMetrics`→compute, `ComputeHealth`→compute_health)
    ///   → the `blocked_by` health barrier → all six base computers → the retired
    ///   health barrier no-ops → the three read endpoints → FTR parity.
    ///
    /// DRIVE PATH: the strongest feasible one — the FULL worker queue. We replicate
    /// the metrics scheduler's `enqueue_metrics_pass` (that fn is private) using the
    /// public `Task`/`TaskKind`/`TaskQueue` API and the REAL active registry
    /// (`active_task_names()` minus the `health` barrier name), enqueue one
    /// `ComputeGroupMetrics` per active base group + one `blocked_by` `ComputeHealth`, then
    /// let real `spawn_workers` drain the graph through the actual executor dispatch.
    /// This proves the health barrier only releases after its base metrics land.
    ///
    /// RETIRED composite: `workspace_health` carries a past `effective_until` in the
    /// registry (seeded from the catalog via `import_metrics`), so it is inactive. The
    /// `ComputeHealth` barrier is still enqueued + blocked + released, but
    /// `compute_health` resolves no active composite id and writes NO `workspace_health`
    /// row — the barrier lands as a harmless no-op (honest-empty, never fabricated).
    /// So exactly the 11 base rows are stored, and the registry/values endpoints do NOT
    /// carry a composite. The `quality` group (`duplication_ratio`/`module_quality`) is
    /// GIT-worktree + `qlty`-sourced: the seed repo has no committed `.qlty` config, so
    /// the scan misses → honest-empty (no quality rows) — the group is exercised end-to-
    /// end but writes nothing here (its computer is unit-tested with an injected scan).
    /// Seed values (still exercised by the base computers):
    ///   ftr 0.75 · rework_ratio 0.5 · throughput 4 · churn_rate 2 · churn_concentration
    ///   4/6 · rework_density 0.25 · interruption_rate 0.4 ·
    ///   run_completion 0.8 · memory_promotion 0.5 · unused_tools 0 · time_to_useful_result.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn metrics_pipeline_end_to_end() {
        use sensei_engine::tasks::executor::spawn_workers;
        use sensei_engine::tasks::handlers::metrics::HEALTH_TASK_NAME;
        use sensei_engine::tasks::test_support::{
            make_ctx, purge_assistant_events, purge_corrections, purge_runs, seed_assistant_event,
            seed_correction, seed_detected_pattern, seed_file_node, seed_git_workspace_folder,
            seed_memory, seed_metrics_client_session, seed_metrics_session, seed_metrics_turn,
            seed_pattern_with_instances, seed_run,
        };
        use sensei_engine::tasks::{Task, TaskKind};
        use sensei_model::git::test_support::git_commit_on_day;
        use sensei_store::pg_store::test_support::cleanup_metrics_fixture;
        use sqlx_core::query_as::query_as;
        use std::collections::HashMap;

        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;

        let (app, state) = test_app().await;
        let pg = &state.pg;
        let uniq = uuid::Uuid::new_v4();
        // The folder's abs_path is a REAL on-disk git repo so the git-sourced churn
        // computer (via workspace_root_path) has a repo to read. KEEP `repo` bound —
        // dropping the TempDir would delete the repo mid-test.
        let (pid, fid, repo) = seed_git_workspace_folder(pg, &uniq).await;
        let folder_abs = repo.path().to_string_lossy().to_string();
        let pid_str = pid.to_string();

        // no-FK client-session ids / correction signatures (explicit purge).
        let csid_auto = format!("_test:e2e-auto:{uniq}");
        let sig_a = format!("_test:e2e-corr-a:{uniq}");
        let sig_b = format!("_test:e2e-corr-b:{uniq}");

        // Idempotent pre-clean of the tables that never cascade (guards a prior
        // crashed run that leaked rows under these ids).
        purge_assistant_events(pg, &[&csid_auto]).await;
        purge_corrections(pg, &[&sig_a, &sig_b]).await;
        purge_runs(pg, &[&pid]).await;

        let ts = chrono::Utc::now() - chrono::Duration::hours(2); // in-window, fixed day
        let now = chrono::Utc::now();

        // ── session_outcomes: 3 first-try + 1 corrected + 1 in-flight (excluded) ──
        for _ in 0..3 {
            let sid =
                seed_metrics_session(pg, &fid, &pid, Some("completed"), Some(true), 0, ts).await;
            seed_metrics_turn(pg, &sid, 2, ts).await; // 3×2 = 6 first-try tool-calls
        }
        let corrected =
            seed_metrics_session(pg, &fid, &pid, Some("corrected"), Some(false), 2, ts).await;
        seed_metrics_turn(pg, &corrected, 6, ts).await; // 6 corrected tool-calls
        let inflight = seed_metrics_session(pg, &fid, &pid, None, None, 0, ts).await; // outcome NULL
        seed_metrics_turn(pg, &inflight, 5, ts).await; // must be excluded from every metric
        // → ftr 3/4 = 0.75 · rework 6/12 = 0.5 · throughput 4

        // ── churn: a git commit today (the git-sourced churn source) + file nodes
        //    + a rework flag. One commit changing a.rs (+4 lines) and b.rs (+2 lines)
        //    → 2 distinct files (churn_rate), line-churn a=4/b=2 (concentration). ──
        let churn_day = ts.format("%Y-%m-%d").to_string(); // today (in the rolling window)
        git_commit_on_day(repo.path(), &churn_day, &[("a.rs", "1\n2\n3\n4\n"), ("b.rs", "1\n2\n")]);
        for f in ["a.rs", "b.rs", "c.rs", "d.rs"] {
            seed_file_node(pg, &fid, &format!("{folder_abs}/{f}")).await;
        }
        seed_detected_pattern(pg, &pid, Some(&fid), "rework: a.rs", true).await;
        // → churn_rate 2 (a.rs,b.rs) · churn_concentration 4/6 (top-1 a.rs=4 / total 6) · rework_density 1/4 = 0.25

        // ── quality (duplication_ratio / module_quality): GIT-worktree + qlty-sourced.
        //    Config-pinning (P-B) injects the fixed ruler into the scanned worktree, so
        //    the seed repo's committed files ARE measured when the qlty CLI is present
        //    (real rows) and honest-empty when it is absent — asserted (qlty-gated) below. ──

        // ── autonomy: client-session-linked assistant events + runs ──
        seed_metrics_client_session(pg, &fid, &pid, &csid_auto, ts).await;
        for _ in 0..4 {
            seed_assistant_event(pg, &csid_auto, "Stop", ts).await;
        }
        for _ in 0..10 {
            seed_assistant_event(pg, &csid_auto, "UserPromptSubmit", ts).await;
        }
        for _ in 0..4 {
            seed_run(pg, &pid, "done", ts).await;
        }
        seed_run(pg, &pid, "crashed", ts).await;
        // → interruption_rate 4/10 = 0.4 · run_completion 4/5 = 0.8 · false_crash_rate NONE

        // ── knowledge: in-window memories + eligible patterns + eligible corrections ──
        seed_memory(pg, &pid, now - chrono::Duration::hours(2)).await;
        seed_memory(pg, &pid, now - chrono::Duration::hours(3)).await;
        seed_pattern_with_instances(pg, &pid, Some(&fid), &format!("kp1-{uniq}"), true, 3).await;
        seed_pattern_with_instances(pg, &pid, Some(&fid), &format!("kp2-{uniq}"), true, 4).await;
        seed_correction(pg, &sig_a, 3, &[pid]).await;
        seed_correction(pg, &sig_b, 5, &[pid]).await;
        // → memory_promotion 2/(2 patterns + 2 corrections) = 2/4 = 0.5

        // (tool: the `unused_tools` snapshot is RETIRED — tool usage is now the
        //  repo-grain `activity.tool_usage_by_repository` view over the raw event
        //  stream, not a computed metric, so nothing is seeded/asserted for it here.)

        // ── DRIVE: replicate the scheduler's enqueue, run the REAL worker pool ──
        let ctx = make_ctx().await;
        // `active_task_names()` is a GLOBAL registry read, and the health roll-up
        // tests seed ACTIVE synthetic metrics (`_test:health:<uuid>:…`) with their
        // own task_name. Those make the parent fan out extra children, and — worse —
        // the count moves between this read and the parent's own read when a sibling
        // test seeds or purges concurrently. Counting them made the drain assertion
        // race: observed `pending=0 blocked=0 running=0 completed=40` with the graph
        // fully drained and only the arithmetic wrong.
        //
        // Depend on the REAL base groups only. Synthetic ones can add tasks but never
        // remove them, so `completed >= expected` stays a valid floor either way.
        let base_names: Vec<String> = pg
            .active_task_names()
            .await
            .unwrap()
            .into_iter()
            .filter(|t| t != HEALTH_TASK_NAME) // `health` is the ComputeHealth kind, not a base group
            .filter(|t| !t.starts_with("_test:")) // another test's fixture, not a shipped group
            .collect();
        const REQUIRED_GROUPS: [&str; 6] =
            ["session_outcomes", "churn", "quality", "autonomy", "knowledge", "coverage"];
        for g in REQUIRED_GROUPS {
            assert!(
                base_names.iter().any(|t| t == g),
                "base group `{g}` is active in the registry: {base_names:?}"
            );
        }
        // Enqueue the per-workspace PARENT only: ComputeWorkspaceMetrics freezes one
        // frozen as_of, fans out one ComputeGroupMetrics per active base group, and
        // enqueues the ComputeHealth barrier blocked on them — the whole engine graph.
        ctx.queue.enqueue(Task::new(TaskKind::ComputeWorkspaceMetrics, &pid_str, "")).await;
        // parent (1) + one child per REQUIRED base group + the health barrier (1).
        //
        // Counted from the fixed list, NOT from `base_names.len()`. Filtering
        // `_test:` fixtures narrowed the race above but did not close it: a sibling
        // test can seed an active group WITHOUT that prefix, which this read counts
        // and the sibling's cleanup then removes before the parent fans out — an
        // expectation one higher than any number of tasks that can ever run
        // (observed: fully drained at `completed=11`, only the arithmetic wrong).
        // The six required groups are asserted present just above and no test
        // removes them, so they are a floor that cannot move underneath us; extra
        // groups only ever ADD tasks, which `completed >= expected` tolerates.
        let expected_tasks = REQUIRED_GROUPS.len() + 2;

        // Only the parent is runnable up front; the group children + the health
        // barrier are enqueued when the parent runs.
        let pre = ctx.queue.status().await;
        assert_eq!(pre.pending, 1, "just the ComputeWorkspaceMetrics parent is pending up front");

        spawn_workers(ctx.clone(), 2);

        // Poll until the whole graph drains through the real executor.
        //
        // BOUNDED ON PROGRESS, NOT ON WALL CLOCK. The bound exists to make a stuck
        // barrier or a failing handler fail loud rather than hang — and "stuck" is
        // precisely "`completed` stopped moving", which is what is asserted here.
        //
        // A fixed 800×25ms = 20s cap answered a different question: "did this
        // finish fast enough". It drains in well under a second idle, but this
        // suite shares a machine with cargo, psql and a dev server, and under that
        // contention it FAILED at `pending=7 blocked=1 running=2 completed=88` —
        // still advancing, two tasks from done. That is a slow machine, not a bug,
        // and a test that calls it one is a test that cries wolf in CI.
        //
        // Progress RESETS the budget, so a slow machine finishes and a stuck one
        // still fails loudly. The threshold is deliberately the same magnitude as
        // the old TOTAL cap — but 20s of NO MOVEMENT is a far weaker claim than
        // 20s overall, and it is the claim the assertion actually wants to make.
        //
        // Measured, not guessed: at 16-way CPU saturation the workers are starved
        // hard enough to go quiet for seconds at a time, so a 5s threshold called
        // a healthy graph stuck. The original failure was nothing like that —
        // `completed` had reached 88 of ~90 and was still climbing.
        const STALL_POLLS: u32 = 800; // 20s with no forward movement at all
        let mut drained = false;
        let mut best_completed = 0usize;
        let mut stalled_for = 0u32;
        while stalled_for < STALL_POLLS {
            let s = ctx.queue.status().await;
            if s.pending == 0 && s.blocked == 0 && s.running == 0 && s.completed >= expected_tasks {
                drained = true;
                break;
            }
            if s.completed > best_completed {
                best_completed = s.completed;
                stalled_for = 0;
            } else {
                stalled_for += 1;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }
        let fs = ctx.queue.status().await;
        assert!(
            drained,
            "metrics graph must drain through the real executor (barrier released after its ComputeGroupMetrics); \
             pending={} blocked={} running={} completed={}",
            fs.pending, fs.blocked, fs.running, fs.completed,
        );

        // ── STORE: every seeded group produced ≥1 workspace-scope daily row ──
        let rows = pg.get_workspace_metrics(&pid).await.unwrap();
        let mut val: HashMap<String, f64> = HashMap::new();
        let mut props: HashMap<String, serde_json::Value> = HashMap::new();
        let mut mtype: HashMap<String, String> = HashMap::new();
        for r in &rows {
            val.insert(r.metric.clone(), r.value);
            props.insert(r.metric.clone(), r.props.clone());
            mtype.insert(r.metric.clone(), r.metric_type.clone());
        }
        let get = |k: &str| {
            *val.get(k).unwrap_or_else(|| {
                panic!("BLOCKER: group produced NO workspace daily row for metric `{k}`")
            })
        };

        assert!(close(get("ftr"), 0.75), "ftr = 3/4 = 0.75 (got {})", get("ftr"));
        assert!(
            close(get("rework_ratio"), 0.5),
            "rework_ratio = 6/12 = 0.5 (got {})",
            get("rework_ratio")
        );
        assert!(
            close(get("throughput"), 4.0),
            "throughput = 4 measurable sessions (got {})",
            get("throughput")
        );
        assert!(
            close(get("churn_rate"), 2.0),
            "churn_rate = 2 distinct files changed by the day's commit (got {})",
            get("churn_rate")
        );
        assert!(
            close(get("churn_concentration"), 4.0 / 6.0),
            "churn_concentration = top-file line-churn 4 / total 6 (got {})",
            get("churn_concentration")
        );
        assert!(
            close(get("rework_density"), 0.25),
            "rework_density = 1/4 = 0.25 (got {})",
            get("rework_density")
        );
        // duplication_ratio / module_quality (quality group) are GIT-worktree + qlty-
        // sourced; config-pinning measures them when the qlty CLI is present — asserted
        // (qlty-gated) below, alongside the row count.
        assert!(
            close(get("interruption_rate"), 0.4),
            "interruption_rate = 4/10 = 0.4 (got {})",
            get("interruption_rate")
        );
        assert!(
            close(get("run_completion"), 0.8),
            "run_completion = 4/5 = 0.8 (got {})",
            get("run_completion")
        );
        assert!(
            close(get("memory_promotion"), 0.5),
            "memory_promotion = 2/4 = 0.5 (got {})",
            get("memory_promotion")
        );
        // (unused_tools RETIRED — replaced by the tool_usage_by_repository view; not computed.)
        // context_pressure_rate: 0 of the 4 measurable sessions carried a context-
        // pressure trouble signal → 0/4 = 0.0 (an honest zero — a real row, not fabricated).
        assert!(
            close(get("context_pressure_rate"), 0.0),
            "context_pressure_rate = 0/4 = 0.0 (no pressure signals seeded) (got {})",
            get("context_pressure_rate")
        );

        // 11 base metric rows; no composite. The five session_outcomes metrics
        // (ftr, rework_ratio, throughput, time_to_useful_result, context_pressure_rate),
        // churn's three (churn_rate, churn_concentration, rework_density), autonomy's two
        // (interruption_rate, run_completion; false_crash_rate is declared-but-uncomputed),
        // and memory_promotion. unused_tools is RETIRED (→ tool_usage_by_repository view)
        // and coverage is honest-empty here (no lcov in the seed repo). workspace_health is
        // RETIRED, so the health barrier wrote no composite row.
        //
        // The quality group (duplication_ratio/module_quality) is now CONFIG-PINNED
        // (P-B): the pinned ruler is injected into the scanned worktree, so on a host
        // WITH the qlty CLI it measures the seed repo's committed files (2 more rows);
        // WITHOUT qlty it is honest-empty. Gate on qlty so the E2E passes both locally
        // and on a bare CI — never a fabricated score either way.
        let base_rows = 11;
        let qlty_present = std::process::Command::new("qlty")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if qlty_present {
            assert_eq!(
                rows.len(),
                base_rows + 2,
                "base metrics + config-pinned duplication_ratio + module_quality"
            );
            assert!(
                val.contains_key("duplication_ratio"),
                "config-pinning → duplication_ratio measured (qlty present)"
            );
            assert!(
                val.contains_key("module_quality"),
                "config-pinning → module_quality measured (qlty present)"
            );
        } else {
            assert_eq!(
                rows.len(),
                base_rows,
                "base metrics only (quality honest-empty without the qlty CLI)"
            );
            assert!(
                !val.contains_key("duplication_ratio"),
                "duplication_ratio honest-empty (no qlty CLI — never fabricated)"
            );
            assert!(
                !val.contains_key("module_quality"),
                "module_quality honest-empty (no qlty CLI — never fabricated)"
            );
        }

        // ── RETIRED HEALTH: the barrier ran (drained above) but wrote NO composite ──
        // workspace_health carries a past effective_until in the registry, so it is
        // inactive: absent from the active `health` task, and `compute_health` no-ops.
        let active = pg.active_metrics().await.unwrap();
        assert!(
            !active.iter().any(|m| m.key == "workspace_health"),
            "workspace_health is retired → absent from the active registry",
        );
        assert!(
            !val.contains_key("workspace_health"),
            "no workspace_health value row: the retired composite is never computed (honest-empty, not a fabricated score)"
        );
        let (ph_rows,): (i64,) = query_as(
            "SELECT count(*) FROM sensei.workspace_metrics pm JOIN sensei.metrics m ON m.id = pm.metric_id \
              WHERE pm.workspace_id = $1 AND m.key = 'workspace_health'",
        )
        .bind(pid)
        .fetch_one(pg.pool())
        .await
        .unwrap();
        assert_eq!(ph_rows, 0, "retired workspace_health wrote no workspace_metrics row");

        // ── NEVER-FABRICATE: every ratio/pct row carries numerator + denominator ──
        for r in &rows {
            if r.metric_type == "ratio" || r.metric_type == "pct" {
                assert!(
                    r.props.get("numerator").and_then(|v| v.as_i64()).is_some(),
                    "ratio/pct `{}` carries props.numerator: {}",
                    r.metric,
                    r.props
                );
                assert!(
                    r.props.get("denominator").and_then(|v| v.as_i64()).is_some(),
                    "ratio/pct `{}` carries props.denominator: {}",
                    r.metric,
                    r.props
                );
            }
        }
        // Honest-absence spot-check: a metric in a seeded group that is deliberately
        // NOT computed (autonomy's false_crash_rate — NEEDS_CONTEXT) writes NO row.
        let (fcr_rows,): (i64,) = query_as(
            "SELECT count(*) FROM sensei.workspace_metrics pm JOIN sensei.metrics m ON m.id = pm.metric_id \
              WHERE pm.workspace_id = $1 AND m.key = 'false_crash_rate'",
        )
        .bind(pid)
        .fetch_one(pg.pool())
        .await
        .unwrap();
        assert_eq!(
            fcr_rows, 0,
            "honest-absence: false_crash_rate produced NO row (never fabricated)"
        );
        assert!(
            !val.contains_key("false_crash_rate"),
            "false_crash_rate is not in the read surface"
        );

        // ── ENDPOINT 1: GET /api/metrics/registry serves every ACTIVE metric + facets ──
        let (st, body) = req(app.clone(), "GET", "/api/metrics/registry", None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let reg = body["metrics"].as_array().expect("registry metrics array");
        for k in [
            "ftr",
            "rework_ratio",
            "throughput",
            "time_to_useful_result",
            "churn_rate",
            "churn_concentration",
            "rework_density",
            "duplication_ratio",
            "interruption_rate",
            "run_completion",
            "memory_promotion",
        ] {
            let m = reg
                .iter()
                .find(|m| m["key"].as_str() == Some(k))
                .unwrap_or_else(|| panic!("registry endpoint serves `{k}`"));
            assert!(
                m["purpose"].as_str().is_some_and(|s| !s.is_empty()),
                "`{k}` carries a purpose facet"
            );
            assert!(
                m["direction"].as_str().is_some_and(|s| !s.is_empty()),
                "`{k}` carries a direction facet"
            );
        }
        // The retired composite + the retired unused_tools are served by NEITHER the
        // registry (active-only) …
        assert!(
            !reg.iter().any(|m| m["key"].as_str() == Some("workspace_health")),
            "registry endpoint does NOT serve the retired workspace_health"
        );
        assert!(
            !reg.iter().any(|m| m["key"].as_str() == Some("unused_tools")),
            "registry endpoint does NOT serve the retired unused_tools (→ tool_usage_by_repository view)"
        );

        // ── ENDPOINT 2: GET /api/workspaces/{id}/metrics returns the seeded data ──
        let (st, body) =
            req(app.clone(), "GET", &format!("/api/workspaces/{pid}/metrics"), None).await;
        assert_eq!(st, StatusCode::OK, "{body}");
        let ms = body["metrics"].as_array().expect("workspace metrics array");
        assert_eq!(
            ms.len(),
            if qlty_present { base_rows + 2 } else { base_rows },
            "endpoint returns the latest-per-metric rows (base + config-pinned quality when qlty present; no retired composite)"
        );
        // … nor the values endpoint: the retired workspace_health has no row to serve.
        assert!(
            !ms.iter().any(|m| m["metric"].as_str() == Some("workspace_health")),
            "values endpoint does NOT carry the retired workspace_health"
        );
        let e_ftr = ms
            .iter()
            .find(|m| m["metric"].as_str() == Some("ftr"))
            .expect("ftr present on the endpoint");
        assert!(close(e_ftr["value"].as_f64().unwrap(), 0.75), "endpoint ftr = 0.75");
        assert_eq!(
            e_ftr["direction"].as_str(),
            Some("higher_better"),
            "facet: ftr direction attached"
        );
        assert!(
            e_ftr["purpose"].as_str().is_some_and(|s| !s.is_empty()),
            "facet: ftr purpose attached"
        );
        assert!(
            e_ftr["props"]["numerator"].as_i64().is_some()
                && e_ftr["props"]["denominator"].as_i64().is_some(),
            "endpoint ftr carries numerator/denominator facets"
        );
        for m in ms {
            let t = m["metric_type"].as_str().unwrap_or("");
            if t == "ratio" || t == "pct" {
                assert!(
                    m["props"]["numerator"].as_i64().is_some(),
                    "endpoint ratio/pct `{}` carries props.numerator",
                    m["metric"]
                );
                assert!(
                    m["props"]["denominator"].as_i64().is_some(),
                    "endpoint ratio/pct `{}` carries props.denominator",
                    m["metric"]
                );
            }
        }

        // ── ENDPOINT 3: GET /api/workspaces/{id}/metrics/{key}?grain=weekly re-derives Σnum/Σden ──
        let (st, body) = req(
            app.clone(),
            "GET",
            &format!("/api/workspaces/{pid}/metrics/rework_ratio?grain=weekly"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["grain"], "weekly");
        assert_eq!(body["metric"].as_str(), Some("rework_ratio"));
        let series = body["series"].as_array().expect("weekly series array");
        assert!(!series.is_empty(), "the weekly series has a point");
        let wk_val = series.last().unwrap()["value"].as_f64().expect("weekly value");
        let rr_num = props["rework_ratio"]["numerator"].as_f64().unwrap();
        let rr_den = props["rework_ratio"]["denominator"].as_f64().unwrap();
        assert!(
            close(wk_val, rr_num / rr_den),
            "weekly rework_ratio re-derives Σnum/Σden = {rr_num}/{rr_den}"
        );
        assert!(close(wk_val, 0.5), "weekly rework_ratio = 0.5");

        // ── FTR PARITY: store daily == get_ftr_daily == direct base arithmetic; headline == Σnum/Σden ──
        let (direct_rate, direct_count): (f64, i64) = query_as(
            "SELECT avg(CASE WHEN s.ftr THEN 1.0 ELSE 0.0 END)::float8, count(*)::int8 \
               FROM activity.sessions s \
               JOIN sensei.folder_workspaces fp ON fp.folder_id = s.folder_id \
              WHERE fp.workspace_id = $1 AND s.outcome IS NOT NULL",
        )
        .bind(pid)
        .fetch_one(pg.pool())
        .await
        .unwrap();
        assert!(
            close(direct_rate, 0.75) && direct_count == 4,
            "direct FTR base = 0.75 over 4 measurable sessions"
        );
        assert!(
            close(get("ftr"), direct_rate),
            "store daily ftr == avg(case when ftr) over the measurable base"
        );

        let ftr_daily = pg.get_ftr_daily(Some(&pid), 14).await.unwrap();
        assert_eq!(ftr_daily.len(), 1, "one daily ftr row for the workspace");
        assert!(
            close(ftr_daily[0]["ftr_rate"].as_f64().unwrap(), 0.75),
            "get_ftr_daily ftr_rate = 0.75"
        );
        assert_eq!(
            ftr_daily[0]["session_count"].as_i64(),
            Some(4),
            "get_ftr_daily session_count = 4"
        );
        assert!(
            close(ftr_daily[0]["ftr_rate"].as_f64().unwrap(), get("ftr")),
            "get_ftr_daily (store-backed) == the store daily ftr value"
        );

        let headline = pg.get_workspace_ftr(&pid).await.unwrap();
        assert!(
            close(headline["ftr14d"].as_f64().unwrap(), 0.75),
            "get_workspace_ftr ftr14d == Σnum/Σden = 3/4 = 0.75"
        );
        assert_eq!(
            headline["sessions7d"].as_i64(),
            Some(4),
            "get_workspace_ftr sessions7d == Σdenominator = 4"
        );
        let rate = pg
            .get_workspace_ftr_rate(&pid)
            .await
            .unwrap()
            .expect("ftr rate present for a workspace with ftr rows");
        assert!(close(rate, 0.75), "get_workspace_ftr_rate == 0.75 headline");

        // ── CLEANUP: purge the no-FK tables, then the workspace + folder (cascades) ──
        purge_runs(pg, &[&pid]).await;
        purge_assistant_events(pg, &[&csid_auto]).await;
        purge_corrections(pg, &[&sig_a, &sig_b]).await;
        cleanup_metrics_fixture(pg, &pid, Some(&fid), &[]).await;
    }

    // ── L3 · ActionItems act: snooze, and acting only through the rec's own workspace ──

    async fn rec_in(state: &AppState, ws: &uuid::Uuid, action_type: &str) -> uuid::Uuid {
        state
            .pg
            .create_recommendation_full(&sensei_store::pg_store::RecommendationRow {
                workspace_id: ws,
                title: "_test:rec_actions_api",
                why: "why",
                impact: None,
                action_type,
                urgency: "medium",
                based_on: &serde_json::json!({}),
                reasoning_trace_id: None,
                prompt: None,
            })
            .await
            .unwrap()
    }

    async fn test_workspace(state: &AppState) -> uuid::Uuid {
        let name = format!("_test:rec_actions_{}", uuid::Uuid::new_v4().simple());
        state.pg.create_workspace(&name, None, None).await.unwrap()
    }

    async fn pending_ids(app: &Router, ws: &uuid::Uuid) -> Vec<String> {
        let uri = format!("/api/workspaces/{ws}/recommendations?status=pending");
        let (st, list) = req(app.clone(), "GET", &uri, None).await;
        assert_eq!(st, StatusCode::OK, "{list}");
        list.as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect()
    }

    fn snooze_uri(ws: impl std::fmt::Display, rec: impl std::fmt::Display) -> String {
        format!("/api/workspaces/{ws}/recommendations/{rec}/snooze")
    }

    /// A snooze hides the recommendation from the pending read and says when it
    /// wakes. A re-snooze replaces the wake time (coordinator ruling, r1 L1).
    #[tokio::test]
    async fn snoozing_a_recommendation_hides_it_from_the_pending_read() {
        let (app, state) = test_app().await;
        let ws = test_workspace(&state).await;
        let rec = rec_in(&state, &ws, "cross_workspace").await;
        let wake = |body: &serde_json::Value| {
            chrono::DateTime::parse_from_rfc3339(
                body["snoozed_until"].as_str().expect("snoozed_until"),
            )
            .expect("rfc3339")
        };

        let (st, body) =
            req(app.clone(), "POST", &snooze_uri(ws, rec), Some(serde_json::json!({ "days": 7 })))
                .await;
        assert_eq!(st, StatusCode::OK, "{body}");
        assert_eq!(body["ok"], true, "{body}");
        let week = wake(&body);
        assert!(week > chrono::Utc::now() + chrono::Duration::days(6), "{body}");
        assert!(pending_ids(&app, &ws).await.is_empty(), "the snoozed rec is not pending-shown");

        let (st, body) =
            req(app.clone(), "POST", &snooze_uri(ws, rec), Some(serde_json::json!({ "days": 2 })))
                .await;
        assert_eq!(st, StatusCode::OK, "a re-snooze answers: {body}");
        let two = wake(&body);
        assert!(two < week, "a re-snooze replaces the wake time: {two} vs {week}");
        assert!(two > chrono::Utc::now() + chrono::Duration::days(1), "{body}");
        state.pg.delete_workspace(&ws).await.unwrap();
    }

    /// Refusals say what was wrong, never a 200 that did nothing: a snooze length
    /// outside 1–90 days, a malformed id, a rec that is not this workspace's
    /// (404, coordinator ruling r1 M2), a rec already decided (409), and a
    /// workspace the daemon does not know (404).
    #[tokio::test]
    async fn a_snooze_it_cannot_make_is_refused() {
        let (app, state) = test_app().await;
        let ws = test_workspace(&state).await;
        let rec = rec_in(&state, &ws, "cross_workspace").await;
        let snooze = |uri: String, days: serde_json::Value| {
            let app = app.clone();
            async move { req(app, "POST", &uri, Some(serde_json::json!({ "days": days }))).await }
        };
        for days in [serde_json::json!(0), serde_json::json!(91), serde_json::json!(-1)] {
            let (st, body) = snooze(snooze_uri(ws, rec), days.clone()).await;
            assert_eq!(st, StatusCode::BAD_REQUEST, "days={days}: {body}");
        }
        let (st, body) = snooze(snooze_uri(ws, "not-a-uuid"), serde_json::json!(7)).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{body}");
        let (st, body) = snooze(snooze_uri(ws, uuid::Uuid::new_v4()), serde_json::json!(7)).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "unknown rec: {body}");
        let no_ws = format!("no-such-{}", uuid::Uuid::new_v4().simple());
        let (st, body) = snooze(snooze_uri(no_ws, rec), serde_json::json!(7)).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "unknown workspace: {body}");
        assert_eq!(pending_ids(&app, &ws).await, vec![rec.to_string()], "no refusal changed it");

        state.pg.reject_recommendation(&rec).await.unwrap();
        let (st, body) = snooze(snooze_uri(ws, rec), serde_json::json!(7)).await;
        assert_eq!(st, StatusCode::CONFLICT, "a decided rec: {body}");
        assert_eq!(
            body["error"].as_str().map(|e| e.contains("already decided")),
            Some(true),
            "the refusal says why: {body}"
        );
        state.pg.delete_workspace(&ws).await.unwrap();
    }

    /// Every recommendation action acts only through the rec's own workspace
    /// (coordinator ruling r1 M2): through another workspace's URL it is a 404 and
    /// nothing changes (the rec stays pending, no memory is written); through its
    /// own it works. Accept, reject, preview, materialize and snooze each ignored
    /// the path's workspace before. One test per handler, over this helper.
    async fn acts_only_through_its_own_workspace(
        verb: &str,
        method: &str,
        action_type: &str,
        body: Option<serde_json::Value>,
    ) {
        let (app, state) = test_app().await;
        let a = test_workspace(&state).await;
        let b = test_workspace(&state).await;
        let rec = rec_in(&state, &a, action_type).await;
        let uri = |ws: &uuid::Uuid| format!("/api/workspaces/{ws}/recommendations/{rec}/{verb}");
        let memories = || async {
            let (n,): (i64,) =
                sqlx_core::query_as::query_as("SELECT count(*) FROM sensei.memories")
                    .fetch_one(state.pg.pool())
                    .await
                    .unwrap();
            n
        };

        let before = memories().await;
        let (st, out) = req(app.clone(), method, &uri(&b), body.clone()).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{verb} through another workspace: {out}");
        assert!(
            pending_ids(&app, &a).await.contains(&rec.to_string()),
            "{verb} through another workspace left the rec pending"
        );
        assert_eq!(memories().await, before, "{verb} through another workspace wrote no memory");

        let (st, out) = req(app.clone(), method, &uri(&a), body).await;
        assert_eq!(st, StatusCode::OK, "{verb} through its own workspace: {out}");
        state.pg.delete_workspace(&a).await.unwrap();
        state.pg.delete_workspace(&b).await.unwrap();
    }

    #[tokio::test]
    async fn accept_acts_only_through_the_recs_own_workspace() {
        acts_only_through_its_own_workspace(
            "accept",
            "POST",
            "cross_workspace",
            Some(serde_json::json!({})),
        )
        .await;
    }

    #[tokio::test]
    async fn reject_acts_only_through_the_recs_own_workspace() {
        acts_only_through_its_own_workspace(
            "reject",
            "POST",
            "cross_workspace",
            Some(serde_json::json!({})),
        )
        .await;
    }

    #[tokio::test]
    async fn preview_reads_only_through_the_recs_own_workspace() {
        acts_only_through_its_own_workspace("preview", "GET", "revise_rule", None).await;
    }

    #[tokio::test]
    async fn materialize_acts_only_through_the_recs_own_workspace() {
        acts_only_through_its_own_workspace(
            "materialize",
            "POST",
            "revise_rule",
            Some(serde_json::json!({ "gov_scope": "general" })),
        )
        .await;
    }

    #[tokio::test]
    async fn snooze_acts_only_through_the_recs_own_workspace() {
        acts_only_through_its_own_workspace(
            "snooze",
            "POST",
            "cross_workspace",
            Some(serde_json::json!({ "days": 7 })),
        )
        .await;
    }

    // ── Assistant auth modes (openspec assistant-auth-modes) ──────────

    #[tokio::test]
    async fn assistants_auth_endpoint_reports_modes_since_and_drift() {
        let (app, state) = test_app().await;
        let pg = &state.pg;
        let prev_config = pg.get_config("assistants.auth_modes").await.unwrap();
        pg.set_config("assistants.auth_modes", r#"{"claude-code":"subscription"}"#).await.unwrap();
        let seeded = pg
            .apply_auth_transition(sensei_store::pg_store::AuthTransitionWrite {
                surface_kind: "assistant",
                surface_id: "claude-code",
                from_mode: "api_key",
                to_mode: "subscription",
                actor: "user",
                reason: None,
            })
            .await
            .unwrap();

        let (_status, json) = req(app.clone(), "GET", "/api/assistants/auth", None).await;
        let claude = json["assistants"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == "claude-code")
            .expect("claude-code listed")
            .clone();
        assert_eq!(claude["mode"], "subscription");
        assert_eq!(claude["drift"], false, "config and latest history agree");
        assert!(claude["since"].is_string(), "since carries the transition time");
        assert_eq!(claude["last_transition"]["to_mode"], "subscription");
        assert!(claude["checks"].is_array());

        // Drift: config edited behind the transition service's back.
        pg.set_config("assistants.auth_modes", r#"{"claude-code":"api_key"}"#).await.unwrap();
        let (status, json) = req(app, "GET", "/api/assistants/auth", None).await;
        let claude = json["assistants"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["id"] == "claude-code")
            .expect("claude-code listed")
            .clone();
        assert_eq!(status, StatusCode::OK);
        assert_eq!(claude["drift"], true, "config disagrees with the latest history row");

        sqlx_core::query::query("DELETE FROM sensei.assistant_auth_transitions WHERE id = $1")
            .bind(seeded.id)
            .execute(pg.pool())
            .await
            .unwrap();
        match prev_config {
            Some(v) => pg.set_config("assistants.auth_modes", &v).await.unwrap(),
            None => pg.delete_config("assistants.auth_modes").await.unwrap(),
        }
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn assistant_auth_mode_rejects_unknown_assistant_and_bad_mode() {
        let (app, _) = test_app().await;
        let (status, _) = req(
            app.clone(),
            "POST",
            "/api/assistants/auth-mode",
            Some(serde_json::json!({ "assistant_id": "no-such", "mode": "subscription" })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = req(
            app,
            "POST",
            "/api/assistants/auth-mode",
            Some(serde_json::json!({ "assistant_id": "claude-code", "mode": "bogus" })),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn assistant_auth_mode_commits_when_subscription_login_present() {
        // HOME sandbox (foundation home_dir reads $HOME first): a fake
        // ~/.claude/.credentials.json makes claude-code's probe fire.
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".claude")).unwrap();
        std::fs::write(dir.path().join(".claude/.credentials.json"), "{}").unwrap();
        let prev_home = std::env::var_os("HOME");
        unsafe { std::env::set_var("HOME", dir.path()) };

        let (app, state) = test_app().await;
        let pg = &state.pg;
        let prev_config = pg.get_config("assistants.auth_modes").await.unwrap();
        pg.set_config("assistants.auth_modes", "{}").await.unwrap();
        let (status, json) = req(
            app,
            "POST",
            "/api/assistants/auth-mode",
            Some(
                serde_json::json!({ "assistant_id": "claude-code", "mode": "subscription", "reason": "auth-test" }),
            ),
        )
        .await;
        let latest = pg.latest_auth_transition("assistant", "claude-code").await.unwrap();
        match prev_home {
            Some(v) => unsafe { std::env::set_var("HOME", v) },
            None => unsafe { std::env::remove_var("HOME") },
        }
        if let Some(row) = &latest {
            sqlx_core::query::query("DELETE FROM sensei.assistant_auth_transitions WHERE id = $1")
                .bind(row.id)
                .execute(pg.pool())
                .await
                .unwrap();
        }
        match prev_config {
            Some(v) => pg.set_config("assistants.auth_modes", &v).await.unwrap(),
            None => pg.delete_config("assistants.auth_modes").await.unwrap(),
        }

        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(json["outcome"], "committed");
        assert_eq!(json["to"], "subscription");
        let row = latest.expect("the committed transition is in history");
        assert_eq!(row.reason.as_deref(), Some("auth-test"));
    }

    fn keychain_kind_available() -> bool {
        use sensei_engine::auth_mode::AuthMode;
        sensei_engine::gateway_keys::set_key_for_mode("anthropic", AuthMode::Subscription, "probe")
            .is_ok()
    }

    #[tokio::test]
    async fn router_auth_mode_transitions_both_ways_and_refuses_without_credential() {
        if !keychain_kind_available() {
            return; // headless CI without a keyring: nothing to transition with
        }
        use sensei_engine::auth_mode::AuthMode;

        let (app, state) = test_app().await;
        let pg = &state.pg;
        let start = pg.router_auth_type("anthropic").await.unwrap().unwrap();
        sensei_engine::gateway_keys::set_key_for_mode(
            "anthropic",
            AuthMode::Subscription,
            "tok-sub",
        )
        .unwrap();

        let (status, json) = req(
            app.clone(),
            "POST",
            "/api/gateway/routers/anthropic/auth-mode",
            Some(serde_json::json!({ "mode": "subscription" })),
        )
        .await;
        let after_sub = pg.router_auth_type("anthropic").await.unwrap();
        let (status2, json2) = req(
            app.clone(),
            "POST",
            "/api/gateway/routers/anthropic/auth-mode",
            Some(serde_json::json!({ "mode": "subscription" })),
        )
        .await;

        // Back to api_key resolves iff a legacy/env credential exists.
        let api_ok =
            sensei_engine::gateway_keys::key_standing_for_mode("anthropic", AuthMode::ApiKey)
                .usable("anthropic")
                .is_some()
                || std::env::var("ANTHROPIC_API_KEY").is_ok();
        let (status3, json3) = req(
            app.clone(),
            "POST",
            "/api/gateway/routers/anthropic/auth-mode",
            Some(serde_json::json!({ "mode": "api_key" })),
        )
        .await;
        let after_back = pg.router_auth_type("anthropic").await.unwrap();

        let (status404, _) = req(
            app.clone(),
            "POST",
            "/api/gateway/routers/no-such-router/auth-mode",
            Some(serde_json::json!({ "mode": "subscription" })),
        )
        .await;

        // Restore the seeded state before asserting.
        if after_back.as_deref() != Some(start.as_str()) {
            let cur = AuthMode::parse_db(after_back.as_deref().unwrap_or("api_key"))
                .unwrap_or(AuthMode::ApiKey);
            pg.apply_auth_transition(sensei_store::pg_store::AuthTransitionWrite {
                surface_kind: "router",
                surface_id: "anthropic",
                from_mode: cur.as_db(),
                to_mode: start.as_str(),
                actor: "test-cleanup",
                reason: None,
            })
            .await
            .unwrap();
        }
        sensei_engine::gateway_keys::delete_key_for_mode("anthropic", AuthMode::Subscription)
            .unwrap();

        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(json["outcome"], "committed");
        assert_eq!(after_sub.as_deref(), Some("subscription"));
        assert_eq!(status2, StatusCode::OK, "{json2}");
        assert_eq!(json2["outcome"], "noop", "same-mode transition is a no-op");
        if api_ok {
            assert_eq!(status3, StatusCode::OK, "{json3}");
            assert_eq!(json3["outcome"], "committed");
            assert_eq!(after_back.as_deref(), Some("api_key"));
        } else {
            assert_eq!(status3, StatusCode::CONFLICT, "{json3}");
            assert_eq!(
                after_back.as_deref(),
                Some("subscription"),
                "a refused transition leaves the mode unchanged"
            );
        }
        assert_eq!(status404, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn router_auth_mode_refuses_unsupported_subscription_adapter() {
        if !keychain_kind_available() {
            return;
        }
        use sensei_engine::auth_mode::AuthMode;

        let (app, _) = test_app().await;
        sensei_engine::gateway_keys::set_key_for_mode("nvidia", AuthMode::Subscription, "tok-sub")
            .unwrap();
        let (status, json) = req(
            app,
            "POST",
            "/api/gateway/routers/nvidia/auth-mode",
            Some(serde_json::json!({ "mode": "subscription" })),
        )
        .await;
        sensei_engine::gateway_keys::delete_key_for_mode("nvidia", AuthMode::Subscription).unwrap();
        assert_eq!(status, StatusCode::CONFLICT, "{json}");
    }

    #[tokio::test]
    async fn routers_list_carries_auth_mode() {
        let (app, _) = test_app().await;
        let (status, json) = req(app, "GET", "/api/gateway/routers", None).await;
        assert_eq!(status, StatusCode::OK);
        for r in json["routers"].as_array().unwrap() {
            assert!(r["auth_mode"].is_string(), "router {} lacks auth_mode", r["id"]);
        }
    }

    #[tokio::test]
    async fn set_router_key_with_kind_stores_in_kind_slot() {
        if !keychain_kind_available() {
            return;
        }
        use sensei_engine::auth_mode::AuthMode;

        let (app, _) = test_app().await;
        let (status, json) = req(
            app.clone(),
            "POST",
            "/api/gateway/routers/openai/key",
            Some(serde_json::json!({ "key": "tok-kind", "kind": "subscription" })),
        )
        .await;
        let stored =
            sensei_engine::gateway_keys::get_key_for_mode("openai", AuthMode::Subscription);
        let (bad_status, _) = req(
            app,
            "POST",
            "/api/gateway/routers/openai/key",
            Some(serde_json::json!({ "key": "tok-kind", "kind": "bogus" })),
        )
        .await;
        sensei_engine::gateway_keys::delete_key_for_mode("openai", AuthMode::Subscription).unwrap();

        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(stored.unwrap(), "tok-kind");
        assert_eq!(bad_status, StatusCode::BAD_REQUEST);
    }

    // ── Cost split by credential kind (phase 5) ─────────────────────

    #[tokio::test]
    async fn cost_report_splits_tokens_by_credential_kind() {
        let (app, state) = test_app().await;
        let pg = &state.pg;
        let prev_modes = pg.get_config("assistants.auth_modes").await.unwrap();
        let prev_plan = pg.get_config("cost.subscription").await.unwrap();
        pg.set_config("assistants.auth_modes", r#"{"claude-code":"subscription"}"#).await.unwrap();
        pg.set_config("cost.subscription", r#"{"amount":200,"period":"monthly"}"#).await.unwrap();

        let seed = |acp: &'static str, tin: i64, tout: i64, days_ago: i64| {
            let pool = pg.pool().clone();
            async move {
                let row: (uuid::Uuid,) = sqlx_core::query_as::query_as(
                    "INSERT INTO activity.sessions (acp_id, tokens_in, tokens_out, started_at)
                     VALUES ($1, $2, $3, now() - ($4 || ' days')::interval) RETURNING id",
                )
                .bind(acp)
                .bind(tin)
                .bind(tout)
                .bind(days_ago.to_string())
                .fetch_one(&pool)
                .await
                .unwrap();
                row.0
            }
        };
        let claude_id = seed("claude", 700, 300, 1).await;
        let muse_id = seed("muse", 400, 100, 1).await;
        let old_id = seed("claude", 9000, 9000, 90).await;

        let (status, json) = req(app, "GET", "/api/cost/report?windowDays=30", None).await;

        for id in [claude_id, muse_id, old_id] {
            sqlx_core::query::query("DELETE FROM activity.sessions WHERE id = $1")
                .bind(id)
                .execute(pg.pool())
                .await
                .unwrap();
        }
        match prev_modes {
            Some(v) => pg.set_config("assistants.auth_modes", &v).await.unwrap(),
            None => pg.delete_config("assistants.auth_modes").await.unwrap(),
        }
        match prev_plan {
            Some(v) => pg.set_config("cost.subscription", &v).await.unwrap(),
            None => pg.delete_config("cost.subscription").await.unwrap(),
        }

        assert_eq!(status, StatusCode::OK, "{json}");
        assert_eq!(json["subscription_tokens"], 1000, "claude in-window tokens only: {json}");
        assert_eq!(json["api_key_tokens"], 500, "muse tokens: {json}");
        let allocated = json["subscription_allocated"].as_f64().expect("plan figure present");
        assert!((allocated - 200.0).abs() < 3.0, "≈ one month fee: {allocated}");
        let surfaces = json["surfaces"].as_array().expect("per-surface breakdown");
        let claude = surfaces.iter().find(|s| s["surface"] == "claude").expect("claude listed");
        assert_eq!(claude["mode"], "subscription");
    }
}
