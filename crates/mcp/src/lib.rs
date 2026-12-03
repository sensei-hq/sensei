//! sensei-mcp library surface.
//!
//! The binary (`main.rs`) is a thin stdio JSON-RPC loop; everything that is
//! pure — the tool catalog and, crucially, the **daemon-request shaping** for
//! each tool — lives here so it can be unit-tested and, more importantly,
//! contract-tested against the real daemon router in one process (see
//! `crates/senseid/tests/mcp_contract.rs`).
//!
//! The proxy's job is to turn one MCP `tools/call` into one daemon HTTP call.
//! When the *shape* of that call (path, query params, body) drifts from what
//! the daemon accepts, tools silently 400/404. [`daemon_request_for`] is the
//! single place that decides the shape, so a drift is catchable by a test that
//! crosses the seam.

pub mod services;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// HTTP method for a shaped daemon request. Mirrors the reqwest verbs the
/// binary drives; kept dependency-free so the library needs no HTTP client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Delete,
}

/// A fully-shaped daemon HTTP request: everything the proxy would send for one
/// tool, minus the base URL (the binary prepends `daemon_url()`; a test prepends
/// nothing and drives the in-process router by `path`).
///
/// `query` is an ordered list of key/value pairs (some daemon handlers read
/// several, e.g. `?workspace=…&limit=…&tags=…`); `body` is the JSON payload for
/// `POST`/`PUT` tools (`None` for plain `GET`s). `headers` carries request
/// headers — relay lane calls authenticate over the Authorization header
/// (never the query: tokens must not land in access logs).
#[derive(Debug, Clone, PartialEq)]
pub struct DaemonRequest {
    pub method: HttpMethod,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub body: Option<Value>,
    pub headers: Vec<(String, String)>,
}

impl DaemonRequest {
    fn get(path: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Get,
            path: path.into(),
            query: Vec::new(),
            body: None,
            headers: Vec::new(),
        }
    }
    fn post_json(path: impl Into<String>, body: Value) -> Self {
        Self {
            method: HttpMethod::Post,
            path: path.into(),
            query: Vec::new(),
            body: Some(body),
            headers: Vec::new(),
        }
    }
    fn put_json(path: impl Into<String>, body: Value) -> Self {
        Self {
            method: HttpMethod::Put,
            path: path.into(),
            query: Vec::new(),
            body: Some(body),
            headers: Vec::new(),
        }
    }
    fn with_query(mut self, key: impl Into<String>, val: impl Into<String>) -> Self {
        self.query.push((key.into(), val.into()));
        self
    }
}

/// Shape the daemon HTTP request the proxy sends for `tool`.
///
/// `resolved_workspace` is the workspace **name** the binary already resolved
/// (via `resolve_workspace` / `resolve_cwd_from_daemon`); `None` when nothing
/// resolved (equivalent to the binary's empty `repo_id`). `cwd` is the MCP
/// process working directory — some tools (rules fallback, governance folder,
/// workflow `workspace_path`) forward it.
///
/// Returns:
///   * `Some(req)` — a straightforward daemon call whose response the binary
///     pipes through `daemon_result`. This covers every knowledge / workspace /
///     patterns / workflow tool plus the `/api/mcp/call` proxy default.
///   * `None` — a tool the binary must handle inline because it needs a custom
///     HTTP client (longer timeout), bespoke response parsing, or makes no
///     daemon call at all: `infer`, `embed`, `gateway_status`, `consensus`,
///     `generate_image`, `log_event`. `get_layered_context` also returns `None`
///     in the one degenerate case where no workspace can be resolved (the binary
///     then returns a friendly "no workspace" error instead of a daemon 400).
///
/// This is the anti-drift seam: the contract test builds requests here and
/// issues them against the real daemon router, so a renamed path, a changed
/// query key, or a dropped tool fails the suite.
/// The workspace list the MCP resolves a name, and the current folder, against:
/// every workspace with its repo-root folders only — enough for the longest-prefix
/// cwd match, and a fraction of the full tree the app's list carries.
pub const WORKSPACES_FOR_RESOLUTION: &str = "/api/workspaces?folders=roots";

/// The tools that name their workspace in the daemon path. With none resolved
/// they are not sent (an empty path segment read as a workspace with nothing in
/// it); the binary answers that no workspace was resolved.
pub const NEEDS_WORKSPACE: &[&str] = &[
    "update_phase",
    "get_workflow_state",
    "match_pattern",
    "get_pattern_for",
    "get_duplicates",
    "get_workspace_conventions",
    "get_commands",
];

/// `s` as one URL path segment: RFC 3986 unreserved characters as they are,
/// everything else percent-encoded (so `#12` cannot end the path, and
/// `owner/repo#12` stays one segment).
fn path_segment(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub fn daemon_request_for(
    tool: &str,
    args: &Value,
    cwd: &str,
    resolved_workspace: Option<&str>,
) -> Option<DaemonRequest> {
    daemon_request_for_cwd(tool, args, cwd, resolved_workspace, "")
}

/// The folder-aware request builder the binary calls: `cwd_folder` is the
/// cwd-matched repo-root abs_path ("" when the cwd matched no single folder),
/// which `get_rules` prefers over the workspace name (#541). [`daemon_request_for`]
/// is the no-cwd-match delegate (pin / explicit-name resolution).
pub fn daemon_request_for_cwd(
    tool: &str,
    args: &Value,
    cwd: &str,
    resolved_workspace: Option<&str>,
    cwd_folder: &str,
) -> Option<DaemonRequest> {
    // The binary's `repo_id`: the resolved workspace NAME, or "" when unresolved.
    let repo_id = resolved_workspace.unwrap_or("");
    let named = args["workspace"].as_str().is_some_and(|s| !s.is_empty());
    if repo_id.is_empty() && !named && NEEDS_WORKSPACE.contains(&tool) {
        return None;
    }

    // Each family of tools is its own dispatcher (DeepSource RS-R1000: one function
    // of every tool had a cyclomatic complexity of 105).
    if let Some(req) = workspace_request(tool, args, repo_id, cwd)
        .or_else(|| code_lookup_request(tool, args, repo_id))
        .or_else(|| context_lookup_request(tool, args, repo_id, cwd, cwd_folder))
        .or_else(|| knowledge_request(tool, args, repo_id, cwd))
        .or_else(|| relay_claim_request(tool, args))
        .or_else(|| relay_crew_request(tool, args))
        .or_else(|| run_control_request(tool, args, repo_id))
        .or_else(|| playbook_request(tool, args, repo_id))
    {
        return req;
    }

    match tool {
        // ── Handled inline by the binary (custom client / response / no-op) ──
        // `use_workspace` is here too: it needs the daemon workspace list, a
        // {id,name} resolve, and a pin-file WRITE — no single daemon call.
        "infer" | "embed" | "gateway_status" | "consensus" | "generate_image" | "log_event"
        | "use_workspace" | "use_checkout" => None,

        // ── Everything else → the daemon mcp proxy ──────────────────────────
        _ => {
            let mut params = build_daemon_params(args, repo_id);
            // A code-graph read is served from the checkout the caller works
            // in: the daemon finds it from the cwd (it may be one no workspace
            // knows yet) and says when it serves another. `named` marks an
            // explicit `workspace=`, which the daemon honours as asked.
            if sensei_bootstrap::tools::CODE_GRAPH_TOOLS.contains(&tool)
                && !cwd.is_empty()
                && let Some(obj) = params.as_object_mut()
            {
                obj.insert("cwd".into(), json!(cwd));
                obj.insert("named".into(), json!(named));
            }
            // `get_lib_docs` matches docs to the version the ASKING folder
            // pins (02b S9), so it needs to know which folder is asking. The
            // model rarely thinks to say, and cwd is the answer it would give
            // — default it here rather than serve the latest docs to a repository
            // on an older release and call that an answer.
            if tool == "get_lib_docs"
                && args["folder"].as_str().filter(|s| !s.is_empty()).is_none()
                && !cwd.is_empty()
                && let Some(obj) = params.as_object_mut()
            {
                obj.insert("folder".into(), json!(cwd));
            }
            Some(DaemonRequest::post_json(
                "/api/mcp/call",
                json!({ "tool": map_daemon_tool(tool), "params": params }),
            ))
        }
    }
}

/// The line to put above a code-graph response whose `index` block says it
/// is incomplete, stale, or served from another checkout; `None` otherwise.
/// The checkout a session pinned with `use_checkout`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckoutPin {
    pub path: Option<String>,
    pub branch: Option<String>,
}

/// Where a call reads: its arguments with the branch to send, and the
/// directory that stands for the caller's cwd. The call's `path` replaces the
/// pin; a call's `branch` alone replaces only the pinned branch; then the pin;
/// then the server's `cwd`.
pub fn locate(args: &Value, pin: Option<&CheckoutPin>, cwd: &str) -> (Value, String) {
    let given = |key: &str| args[key].as_str().filter(|v| !v.is_empty()).map(str::to_string);
    let (path, branch) = match (given("path"), given("branch")) {
        (Some(path), branch) => (Some(path), branch),
        (None, Some(branch)) => (pin.and_then(|p| p.path.clone()), Some(branch)),
        (None, None) => pin.map_or((None, None), |p| (p.path.clone(), p.branch.clone())),
    };
    let mut args = args.clone();
    if let Some(obj) = args.as_object_mut() {
        obj.remove("path");
        match &branch {
            Some(b) => obj.insert("branch".into(), json!(b)),
            None => obj.remove("branch"),
        };
    }
    (args, path.unwrap_or_else(|| cwd.to_string()))
}

/// The daemon request that resolves where `use_checkout` points: the scope a
/// code read from `path` (or of `branch`) would get, without a read.
pub fn code_scope_request(workspace: &str, path: &str, branch: &str) -> DaemonRequest {
    DaemonRequest::post_json(
        "/api/code-scope",
        json!({ "repoId": workspace, "cwd": path, "branch": branch }),
    )
}

/// `use_checkout`'s answer to the scope the daemon resolved: whether to pin,
/// and what to tell the agent. A checkout that resolves (or is being scanned)
/// is pinned; a branch no checkout has, or several do, is not.
pub fn use_checkout_reply(resolved: &Value) -> (bool, String) {
    let scope = &resolved["scope"];
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    let reason = scope["reason"].as_str();
    if matches!(
        reason,
        Some("branch_not_checked_out" | "branch_ambiguous" | "no_checkout" | "cwd_unreadable")
    ) {
        let checkouts: Vec<String> = scope["checkouts"]
            .as_array()
            .map(|a| a.iter().map(|c| checkout_label(&c["path"], &c["branch"])).collect())
            .unwrap_or_default();
        let mut msg = format!("Not pinned ({}): {}", text(&scope["reason"]), text(&scope["fix"]));
        if !checkouts.is_empty() {
            msg.push_str(&format!(". Checkouts: {}", checkouts.join(", ")));
        }
        return (false, msg);
    }
    let here = checkout_label(&scope["checkout"], &scope["branch"]);
    let mut msg = format!(
        "Pinned checkout {} for this session; code reads are served from {here}. Pass path/branch on a read to override it once, or call use_checkout with no arguments to clear it.",
        text(&scope["asked"])
    );
    if reason.is_some() {
        msg.push_str(&format!(" Note ({}): {}", text(&scope["reason"]), text(&scope["fix"])));
    }
    (true, msg)
}

/// "path (branch)", or the path alone when the branch is unknown.
fn checkout_label(path: &Value, branch: &Value) -> String {
    let path = path.as_str().unwrap_or("");
    match branch.as_str() {
        Some(b) => format!("{path} ({b})"),
        None => path.to_string(),
    }
}

pub fn index_notice(data: &Value) -> Option<String> {
    let index = data.get("index")?;
    let scope = &index["scope"];
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    let here = checkout_label(&scope["checkout"], &scope["branch"]);
    if scope["reason"] == "no_checkout" {
        return Some(format!(
            "NOTE: {} is in no checkout and no workspace is named, so nothing was searched. Fix: {}",
            text(&scope["asked"]),
            text(&scope["fix"]),
        ));
    }
    let mut lines = Vec::new();
    if matches!(scope["reason"].as_str(), Some("branch_not_checked_out" | "branch_ambiguous")) {
        let checkouts: Vec<String> = scope["checkouts"]
            .as_array()
            .map(|a| a.iter().map(|c| checkout_label(&c["path"], &c["branch"])).collect())
            .unwrap_or_default();
        lines.push(format!(
            "NOTE: branch {} ({}); this answer is from {here}. Checkouts: {}. Fix: {}",
            text(&scope["asked_branch"]),
            text(&scope["reason"]),
            checkouts.join(", "),
            text(&scope["fix"]),
        ));
    } else if scope["match"] == false {
        let from =
            if scope["checkout"].is_string() { here.clone() } else { text(&scope["served"]) };
        lines.push(format!(
            "NOTE: your checkout {} is not indexed ({}); this answer is from {from}. Fix: {}",
            text(&scope["asked"]),
            text(&scope["reason"]),
            text(&scope["fix"]),
        ));
    }
    match index["state"].as_str() {
        Some("indexing") => lines.push(format!(
            "NOTE: read {here}; index incomplete: {} files not indexed yet; results may be missing.",
            index["pending"]["count"]
        )),
        Some("unindexed") => lines.push(format!(
            "NOTE: {} has no indexed files yet; search the files directly.",
            if here.is_empty() { text(&scope["served"]) } else { here }
        )),
        Some("stale") => {
            let files: Vec<String> = index["stale"]
                .as_array()
                .map(|a| a.iter().map(|f| text(&f["file"])).collect())
                .unwrap_or_default();
            lines.push(format!(
                "NOTE: changed on disk since indexing: {}; re-read them before trusting line numbers.",
                files.join(", ")
            ));
        }
        _ => {}
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Workspace discovery, who is working, the stance and the workflow state.
/// `None` when `tool` is not one of them; the inner `None` is a tool the binary answers.
fn workspace_request(
    tool: &str,
    args: &Value,
    repo_id: &str,
    cwd: &str,
) -> Option<Option<DaemonRequest>> {
    Some(match tool {
        // ── Folder-scoped workspace discovery ─────────────────────────────────
        // `find_workspaces` is the folder-scoped view of `list_workspaces`: shape
        // `GET /api/workspaces?under=<path>`, defaulting the scope to the MCP
        // call's cwd when the caller gives no `under`.
        "find_workspaces" => {
            let under = args["under"].as_str().filter(|s| !s.is_empty()).unwrap_or(cwd);
            Some(DaemonRequest::get("/api/workspaces").with_query("under", under))
        }

        // ── Who is doing the work: the folder's effective git author ─────────
        // `get_user_for_workspace` resolves the git `user.name`/`user.email` (with
        // git's own local→global precedence) + the owning workspace, defaulting to
        // the MCP call's cwd — same folder-scoping as `find_workspaces`. The
        // resolved identity matches the commit author and the Dōjō sign-in, so
        // a run/plan can be registered to the right person.
        "get_user_for_workspace" => {
            let under = args["under"].as_str().filter(|s| !s.is_empty()).unwrap_or(cwd);
            Some(DaemonRequest::get("/api/user").with_query("under", under))
        }

        // ── Set the user's behavioural stance (autonomy · sharing · review) ─────
        // `set_stance` POSTs `/api/stance`; `under` defaults to the MCP cwd (same
        // folder-scoping + git-identity resolution as `get_user_for_workspace`).
        // `scope` picks the rung (omitted → the user's default); each omitted dial
        // takes its stored default. The daemon validates the dial values.
        "set_stance" => {
            let under = args["under"].as_str().filter(|s| !s.is_empty()).unwrap_or(cwd);
            let mut body = json!({ "under": under });
            for k in ["user", "scope", "autonomy", "sharing", "review"] {
                if let Some(v) = args[k].as_str().filter(|s| !s.is_empty()) {
                    body[k] = json!(v);
                }
            }
            Some(DaemonRequest::post_json("/api/stance", body))
        }

        // ── Workflow state ──────────────────────────────────────────────────
        // `workspace` pins the workflow state to a specific workspace instead of the
        // cwd-resolved one — the escape hatch when the cwd mis-resolves (issue #109:
        // MCP default cwd = the `sensei-hq` container → wrong workspace), which
        // otherwise makes two concurrent sessions clobber one shared state row.
        // Mirrors start_run/register_plan's `workspace` handling.
        "update_phase" => {
            let workspace = args["workspace"].as_str().filter(|s| !s.is_empty()).unwrap_or(repo_id);
            let body = json!({
                "active_phase":   args["phase"].as_str(),
                "active_task":    args["task"].as_str(),
                "active_issue":   args["issue"].as_str().and_then(|s| s.parse::<i64>().ok()),
                "active_plan":    args["plan"].as_str(),
                "last_checkpoint": args["checkpoint"].as_str(),
                "workspace_path": cwd,
            });
            Some(DaemonRequest::put_json(format!("/api/state/{workspace}"), body))
        }
        "get_workflow_state" => {
            let workspace = args["workspace"].as_str().filter(|s| !s.is_empty()).unwrap_or(repo_id);
            Some(DaemonRequest::get(format!("/api/state/{workspace}")))
        }

        _ => return None,
    })
}

/// Lookups about the code: patterns, duplicates, conventions, the risk class and
/// library capabilities.
/// `None` when `tool` is not one of them; the inner `None` is a tool the binary answers.
fn code_lookup_request(tool: &str, args: &Value, repo_id: &str) -> Option<Option<DaemonRequest>> {
    Some(match tool {
        // ── Pattern engine (direct /api/patterns endpoints) ─────────────────
        "match_pattern" => {
            let desc = args["description"].as_str().unwrap_or("");
            Some(
                DaemonRequest::get(format!("/api/patterns/{repo_id}/match"))
                    .with_query("description", desc),
            )
        }
        "get_pattern_for" => {
            let symbol = args["symbol"].as_str().unwrap_or("");
            Some(DaemonRequest::get(format!("/api/patterns/{repo_id}/for/{symbol}")))
        }
        "get_duplicates" => {
            let mut req = DaemonRequest::get(format!("/api/patterns/{repo_id}/duplicates"));
            let limit = match &args["limit"] {
                Value::Number(n) => Some(n.to_string()),
                Value::String(s) if !s.is_empty() => Some(s.clone()),
                _ => None,
            };
            if let Some(l) = limit {
                req = req.with_query("limit", &l);
            }
            Some(req)
        }
        "get_workspace_conventions" => {
            Some(DaemonRequest::get(format!("/api/patterns/{repo_id}/conventions")))
        }

        // ── Review-depth gate (E1) ──────────────────────────────────────────
        "resolve_risk_class" => {
            let paths = args.get("paths").cloned().unwrap_or_else(|| serde_json::json!([]));
            let mut body = serde_json::json!({ "paths": paths });
            if let Some(t) = args.get("task").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                body["task"] = serde_json::json!(t);
            }
            Some(DaemonRequest::post_json("/api/review/risk-class", body))
        }

        // ── Library-provided capabilities (workstream D) ────────────────────
        "list_library_skills" => {
            let name = args["name"].as_str().unwrap_or("");
            Some(DaemonRequest::get(format!("/api/libs/{name}/skills")))
        }
        "get_library_skill" => {
            let name = args["name"].as_str().unwrap_or("");
            let focus = args["focus"].as_str().unwrap_or("");
            Some(DaemonRequest::get(format!("/api/libs/{name}/skills/{focus}")))
        }
        "list_library_agents" => {
            let name = args["name"].as_str().unwrap_or("");
            Some(DaemonRequest::get(format!("/api/libs/{name}/agents")))
        }

        _ => return None,
    })
}

/// Lookups about the work: tickets, rules, commands and the layered context.
/// `None` when `tool` is not one of them; the inner `None` is a tool the binary answers.
fn context_lookup_request(
    tool: &str,
    args: &Value,
    repo_id: &str,
    cwd: &str,
    cwd_folder: &str,
) -> Option<Option<DaemonRequest>> {
    Some(match tool {
        // ── Governance rules ────────────────────────────────────────────────
        // ── Tickets (TG5, D63) ───────────────────────────────────────────────
        // `get_ticket` reads the ticket live and starts work on it in the cwd's
        // repository; the key is a path segment (`#12` → `%2312`).
        "get_ticket" => {
            // No key, no request — `Some(None)`, not `?`: here `None` means "not this family".
            let Some(key) = args["key"].as_str().filter(|s| !s.is_empty()) else {
                return Some(None);
            };
            let mut body = json!({ "folder": cwd });
            if let Some(sid) = args["session_id"].as_str().filter(|s| !s.is_empty()) {
                body["session_id"] = json!(sid);
            }
            Some(DaemonRequest::post_json(
                format!("/api/tickets/{}/fetch", path_segment(key)),
                body,
            ))
        }

        "get_rules" => {
            let (key, val) = rules_query_param(repo_id, cwd, cwd_folder);
            Some(DaemonRequest::get("/api/knowledge/rules").with_query(key, val))
        }

        // ── Commands surface (#83) ──────────────────────────────────────────
        "get_commands" => {
            let mut req = DaemonRequest::get(format!("/api/workspaces/{repo_id}/commands"));
            let category = args["category"].as_str().unwrap_or("");
            if !category.is_empty() {
                req = req.with_query("category", category);
            }
            Some(req)
        }

        // ── Layered memory context ──────────────────────────────────────────
        "get_layered_context" => {
            let explicit_pid = args["workspace_id"].as_str().unwrap_or("");
            // `None` → no workspace resolvable; the binary returns a guidance error.
            let Some((key, val)) = context_workspace_param(explicit_pid, repo_id) else {
                return Some(None);
            };
            let mut req = DaemonRequest::get("/api/knowledge/context").with_query(key, val);
            if let Some(l) = args["limit"].as_str().filter(|s| !s.is_empty()) {
                req = req.with_query("limit", l);
            }
            if let Some(t) = args["tags"].as_str().filter(|s| !s.is_empty()) {
                req = req.with_query("tags", t);
            }
            if let Some(s) = args["slot"].as_str().filter(|s| !s.is_empty()) {
                req = req.with_query("slot", s);
            }
            if let Some(f) = args["feature"].as_str().filter(|s| !s.is_empty()) {
                req = req.with_query("feature", f);
            }
            Some(req)
        }

        _ => return None,
    })
}

/// Knowledge writes, outcomes, planning and checkers.
/// `None` when `tool` is not one of them; the inner `None` is a tool the binary answers.
fn knowledge_request(
    tool: &str,
    args: &Value,
    repo_id: &str,
    cwd: &str,
) -> Option<Option<DaemonRequest>> {
    Some(match tool {
        // ── Knowledge writes ────────────────────────────────────────────────
        "propose_memory" | "save_memory" => {
            let body = build_memory_body(args, cwd, repo_id);
            let path = if tool == "propose_memory" {
                "/api/knowledge/proposals"
            } else {
                "/api/knowledge/memories"
            };
            Some(DaemonRequest::post_json(path, body))
        }
        "promote_memory" => {
            let id = args["id"].as_str().unwrap_or("");
            Some(DaemonRequest::post_json(
                format!("/api/knowledge/memories/{id}/promote"),
                build_governance_body(args, cwd),
            ))
        }
        // #569 slice 2 (D65): one verb, Share — the memory body plus an
        // optional id; the daemon routes by id presence (propose/promote).
        "share_memory" => {
            let mut body = build_memory_body(args, cwd, repo_id);
            if let Some(id) = args["id"].as_str().filter(|s| !s.is_empty()) {
                body["id"] = json!(id);
            }
            Some(DaemonRequest::post_json("/api/knowledge/memories/share", body))
        }
        // #569 slice 3: the failure → lesson loop reports, passed through.
        "report_memory_use" => {
            Some(DaemonRequest::post_json("/api/knowledge/memories/use-reports", args.clone()))
        }
        "report_learning" => {
            Some(DaemonRequest::post_json("/api/knowledge/learnings", args.clone()))
        }
        "accept_proposal" => {
            let id = args["id"].as_str().unwrap_or("");
            Some(DaemonRequest::post_json(
                format!("/api/knowledge/proposals/{id}/accept"),
                json!({}),
            ))
        }
        "reject_proposal" => {
            let id = args["id"].as_str().unwrap_or("");
            let body = match args["reason"].as_str().filter(|s| !s.is_empty()) {
                Some(r) => json!({ "reason": r }),
                None => json!({}),
            };
            Some(DaemonRequest::post_json(format!("/api/knowledge/proposals/{id}/reject"), body))
        }
        // Outcomes it cannot read are the binary's to refuse (`record_outcome_body`).
        "record_outcome" => record_outcome_body(args)
            .ok()
            .map(|body| DaemonRequest::post_json("/api/knowledge/outcomes", body)),

        // `plan` (D-PLANNER) decomposes a goal/spec/issue into a structured plan
        // (phases → features → acceptance criteria) + rendered docs/plan markdown.
        "plan" => {
            let mut body = json!({ "goal": args["goal"].as_str().unwrap_or("") });
            if let Some(ctx) = args["context"].as_str().filter(|s| !s.is_empty()) {
                body["context"] = json!(ctx);
            }
            Some(DaemonRequest::post_json("/api/planner/generate", body))
        }

        // `run_checkers` (D-CHECKER) runs the repo's adopted checker-backed rules
        // (their `checker_ref` command) and returns pass/fail verdicts.
        "run_checkers" => {
            // #109: only fall back to the cwd `folder` when NO workspace is given.
            // Sending folder=cwd alongside a workspace let the daemon prefer the
            // (container-mis-resolved) folder and 404 even with workspace:'sensei'.
            let mut body = json!({});
            if let Some(p) = args["workspace"].as_str().filter(|s| !s.is_empty()) {
                body["workspace"] = json!(p);
            } else {
                let folder = args["folder"].as_str().filter(|s| !s.is_empty()).unwrap_or(cwd);
                body["folder"] = json!(folder);
            }
            Some(DaemonRequest::post_json("/api/checkers/run", body))
        }

        _ => return None,
    })
}

/// The editor this MCP session runs in (#455), from the client's `initialize`
/// name, else `TERM_PROGRAM` (with `CURSOR_TRACE_ID`). None when neither names
/// one: detection never guesses. `env` is injected, never read from the process.
/// The values are the ones the clients on this machine sent (design.md, task 5.1).
/// The id it gives is only a proposal: the daemon keeps it only when the
/// catalogue knows it as an editor.
pub fn detect_host(
    client_name: Option<&str>,
    env: &std::collections::HashMap<String, String>,
) -> Option<&'static str> {
    let client = client_name.map(|n| n.trim().to_ascii_lowercase()).unwrap_or_default();
    let by_client = match client.as_str() {
        c if c.starts_with("cursor") => Some("cursor"),
        "zed" => Some("zed"),
        "visual studio code" | "vscode" => Some("vscode"),
        c if c.starts_with("windsurf") => Some("windsurf"),
        c if c.starts_with("kiro") => Some("kiro"),
        _ => None,
    };
    by_client.or_else(|| {
        let set = |k: &str| env.get(k).map(|v| v.trim()).filter(|v| !v.is_empty());
        // The env half is the shared table (#512): one mapping, both binaries.
        sensei_foundation::host::detect_host_from_env(
            set("TERM_PROGRAM"),
            set("CURSOR_TRACE_ID").is_some(),
        )
    })
}

/// `relay_register` arguments with the detected host set (#455), or without the
/// key when nothing was detected. A `host_detected` the caller passed is
/// dropped: only this binary detects.
pub fn with_detected_host(args: &Value, detected: Option<&str>) -> Value {
    let mut args = args.clone();
    if let Some(map) = args.as_object_mut() {
        map.remove("host_detected");
        if let Some(host) = detected {
            map.insert("host_detected".into(), json!(host));
        }
    }
    args
}

/// The relay lane loop: register, claim, heartbeat, report and review.
/// `None` when `tool` is not one of them; the inner `None` is a tool the binary answers.
fn relay_claim_request(tool: &str, args: &Value) -> Option<Option<DaemonRequest>> {
    Some(match tool {
        // ── Relay lanes (L3, slice 1 item 2) ───────────────────────────────
        // `relay_wait_for_task` is inline (a hold of up to 50 s outlives the
        // default client); the binary shapes it with `build_relay_wait_request`.
        "relay_wait_for_task" => None,
        "relay_register" => {
            let mut body = serde_json::Map::new();
            for k in [
                "role",
                "family",
                "version",
                "model",
                "capabilities",
                "repo",
                "worktree",
                "crew_id",
                "goal",
                "repo_key",
                "workspace_id",
                // Queue cutover: the name the assistant proposes for itself.
                "suggested_name",
                // #396: the editor the session runs in, as the session says.
                "host",
                // #455: the editor this binary detected; the daemon prefers it.
                "host_detected",
            ] {
                if let Some(v) = args.get(k).filter(|v| !v.is_null()) {
                    body.insert(k.into(), v.clone());
                }
            }
            // Register MINTS the token: no auth header.
            Some(DaemonRequest::post_json("/api/relay/register", Value::Object(body)))
        }
        // ── Queue cutover: the claim loop ──
        "relay_claim_next" => {
            let body = relay_lane_body(args);
            Some(relay_authed(
                DaemonRequest::post_json("/api/relay/tasks/claim_next", Value::Object(body)),
                args,
            ))
        }
        "relay_claim_task"
        | "relay_claim_review"
        | "relay_release_task"
        | "relay_checkpoint_task" => {
            let task_id = args["task_id"].as_str().unwrap_or("");
            let (op, keys): (&str, &[&str]) = match tool {
                "relay_claim_task" => ("claim", &[]),
                "relay_claim_review" => ("claim_review", &[]),
                "relay_release_task" => ("release", &["reason"]),
                _ => ("checkpoint", &["current_step", "notes", "steps"]),
            };
            let mut body = relay_lane_body(args);
            relay_forward(&mut body, args, keys);
            Some(relay_authed(
                DaemonRequest::post_json(
                    format!("/api/relay/tasks/{}/{op}", path_segment(task_id)),
                    Value::Object(body),
                ),
                args,
            ))
        }
        "relay_limit_resume" => {
            let body = relay_lane_body(args);
            Some(relay_authed(
                DaemonRequest::post_json("/api/relay/limit_resume", Value::Object(body)),
                args,
            ))
        }
        "relay_get_queue" => {
            let lane_id = args["lane_id"].as_str().unwrap_or("");
            Some(relay_authed(
                DaemonRequest::get("/api/relay/queue").with_query("lane_id", lane_id),
                args,
            ))
        }
        "relay_heartbeat" | "relay_reregister" | "relay_unregister" => {
            let op = tool.strip_prefix("relay_").unwrap_or(tool);
            let lane_id = args["lane_id"].as_str().unwrap_or("");
            Some(relay_authed(
                DaemonRequest::post_json(format!("/api/relay/{op}"), json!({ "lane_id": lane_id })),
                args,
            ))
        }
        "relay_get_tasks" => {
            let lane_id = args["lane_id"].as_str().unwrap_or("");
            Some(relay_authed(
                DaemonRequest::get("/api/relay/tasks").with_query("lane_id", lane_id),
                args,
            ))
        }
        "relay_report_task" => {
            let task_id = args["task_id"].as_str().unwrap_or("");
            let mut body = relay_lane_body(args);
            relay_forward(
                &mut body,
                args,
                &[
                    "phase",
                    "round",
                    "partial",
                    "summary",
                    "report_md",
                    "base",
                    "branch",
                    "commits",
                    "files",
                    "gates",
                    "telemetry",
                ],
            );
            Some(relay_authed(
                DaemonRequest::post_json(
                    format!("/api/relay/tasks/{}/report", path_segment(task_id)),
                    Value::Object(body),
                ),
                args,
            ))
        }
        "relay_submit_review" => {
            let task_id = args["task_id"].as_str().unwrap_or("");
            let mut body = relay_lane_body(args);
            relay_forward(
                &mut body,
                args,
                &["verdict", "summary", "findings", "probes", "telemetry"],
            );
            Some(relay_authed(
                DaemonRequest::post_json(
                    format!("/api/relay/tasks/{}/review", path_segment(task_id)),
                    Value::Object(body),
                ),
                args,
            ))
        }
        _ => return None,
    })
}

/// The relay crew calls: decisions, messages, planning and assignment, merges,
/// handovers, steps, pauses, closing the crew and resources.
/// `None` when `tool` is not one of them; the inner `None` is a tool the binary answers.
fn relay_crew_request(tool: &str, args: &Value) -> Option<Option<DaemonRequest>> {
    Some(match tool {
        "relay_ask_decision" => {
            let mut body = relay_lane_body(args);
            relay_forward(
                &mut body,
                args,
                &[
                    "task_id",
                    "question",
                    "context",
                    "options",
                    "recommended",
                    "response",
                    "blocks",
                    "asked_of",
                ],
            );
            Some(relay_authed(
                DaemonRequest::post_json("/api/relay/decisions", Value::Object(body)),
                args,
            ))
        }
        "relay_answer_decision" => {
            let decision_id = args["decision_id"].as_str().unwrap_or("");
            let mut body = relay_lane_body(args);
            relay_forward(&mut body, args, &["option", "values", "note"]);
            Some(relay_authed(
                DaemonRequest::post_json(
                    format!("/api/relay/decisions/{}/answer", path_segment(decision_id)),
                    Value::Object(body),
                ),
                args,
            ))
        }
        "relay_send_message" => {
            let mut body = relay_lane_body(args);
            relay_forward(&mut body, args, &["to", "task_id", "text", "surface"]);
            Some(relay_authed(
                DaemonRequest::post_json("/api/relay/messages", Value::Object(body)),
                args,
            ))
        }
        "relay_plan_item" => {
            let mut body = relay_lane_body(args);
            relay_forward(
                &mut body,
                args,
                &["item_id", "title", "phase", "repo_key", "workspace_id"],
            );
            Some(relay_authed(
                DaemonRequest::post_json("/api/relay/tasks/plan", Value::Object(body)),
                args,
            ))
        }
        "relay_assign_task" => {
            let task_id = args["task_id"].as_str().unwrap_or("");
            let mut body = relay_lane_body(args);
            relay_forward(
                &mut body,
                args,
                &[
                    "to_lane",
                    "title",
                    "phase",
                    "ticket",
                    "tags",
                    "brief",
                    "acceptance",
                    "owned_paths",
                    "deps",
                    "resources",
                    "lane_title",
                ],
            );
            Some(relay_authed(
                DaemonRequest::post_json(
                    format!("/api/relay/tasks/{}/assign", path_segment(task_id)),
                    Value::Object(body),
                ),
                args,
            ))
        }
        "relay_merge_task" => {
            let task_id = args["task_id"].as_str().unwrap_or("");
            let mut body = relay_lane_body(args);
            relay_forward(&mut body, args, &["commits", "into", "gates", "note"]);
            Some(relay_authed(
                DaemonRequest::post_json(
                    format!("/api/relay/tasks/{}/merge", path_segment(task_id)),
                    Value::Object(body),
                ),
                args,
            ))
        }
        "relay_cancel_task" => {
            let task_id = args["task_id"].as_str().unwrap_or("");
            let body = relay_lane_body(args);
            Some(relay_authed(
                DaemonRequest::post_json(
                    format!("/api/relay/tasks/{}/cancel", path_segment(task_id)),
                    Value::Object(body),
                ),
                args,
            ))
        }
        "relay_handover_task" => {
            let task_id = args["task_id"].as_str().unwrap_or("");
            let mut body = relay_lane_body(args);
            relay_forward(&mut body, args, &["to_lane", "note"]);
            Some(relay_authed(
                DaemonRequest::post_json(
                    format!("/api/relay/tasks/{}/handover", path_segment(task_id)),
                    Value::Object(body),
                ),
                args,
            ))
        }
        "relay_post_step" => {
            let task_id = args["task_id"].as_str().unwrap_or("");
            let mut body = relay_lane_body(args);
            relay_forward(&mut body, args, &["key", "title", "state", "reason"]);
            Some(relay_authed(
                DaemonRequest::post_json(
                    format!("/api/relay/tasks/{}/steps", path_segment(task_id)),
                    Value::Object(body),
                ),
                args,
            ))
        }
        "relay_limit_pause" => {
            let mut body = relay_lane_body(args);
            relay_forward(&mut body, args, &["scope", "resumes_at", "note"]);
            Some(relay_authed(
                DaemonRequest::post_json("/api/relay/limit_pause", Value::Object(body)),
                args,
            ))
        }
        "relay_close_crew" => {
            let crew_id = args["crew_id"].as_str().unwrap_or("");
            let body = relay_lane_body(args);
            Some(relay_authed(
                DaemonRequest::post_json(
                    format!("/api/relay/crews/{}/close", path_segment(crew_id)),
                    Value::Object(body),
                ),
                args,
            ))
        }
        "relay_request_resource" => {
            let mut body = relay_lane_body(args);
            relay_forward(&mut body, args, &["resource"]);
            Some(relay_authed(
                DaemonRequest::post_json("/api/relay/resources/request", Value::Object(body)),
                args,
            ))
        }
        "relay_release_resource" => {
            let mut body = relay_lane_body(args);
            relay_forward(&mut body, args, &["resource"]);
            Some(relay_authed(
                DaemonRequest::post_json("/api/relay/resources/release", Value::Object(body)),
                args,
            ))
        }
        _ => return None,
    })
}

/// Run control and the automated-run coordinator contract.
/// `None` when `tool` is not one of them; the inner `None` is a tool the binary answers.
fn run_control_request(tool: &str, args: &Value, repo_id: &str) -> Option<Option<DaemonRequest>> {
    Some(match tool {
        // ── Relay run-control (P3.8) → the daemon's /api/runs endpoints ─────
        // `start_run` POSTs a new run; `workspace` defaults to the resolved repo
        // (name), matching every other tool's cwd→workspace convention. The daemon
        // resolves the workspace name/uuid and creates the run.
        "start_run" => {
            let goal = args["goal"].as_str().unwrap_or("");
            // Caller-supplied workspace wins; else the cwd-resolved repo name.
            let workspace = args["workspace"].as_str().filter(|s| !s.is_empty()).unwrap_or(repo_id);
            let mut body = json!({ "goal": goal });
            if !workspace.is_empty() {
                body["workspace"] = json!(workspace);
            }
            if let Some(plan) = args["plan_ref"].as_str().filter(|s| !s.is_empty()) {
                body["plan_ref"] = json!(plan);
            }
            Some(DaemonRequest::post_json("/api/runs", body))
        }
        // `run_status` lists active runs, or one run + its events with a run_id.
        "run_status" => match args["run_id"].as_str().filter(|s| !s.is_empty()) {
            Some(id) => Some(DaemonRequest::get(format!("/api/runs/{id}"))),
            None => Some(DaemonRequest::get("/api/runs")),
        },
        // `pause_run` marks a run paused-until-reset (a limit-wait, auto-resumes) —
        // POSTs `/api/runs/pause`; `workspace` defaults to the cwd-resolved repo, so
        // the active run for the current workspace is paused when no run_id is given.
        "pause_run" => {
            let mut body = json!({ "until": args["until"].as_str().unwrap_or("") });
            let workspace = args["workspace"].as_str().filter(|s| !s.is_empty()).unwrap_or(repo_id);
            if !workspace.is_empty() {
                body["workspace"] = json!(workspace);
            }
            for k in ["reason", "run_id"] {
                if let Some(v) = args[k].as_str().filter(|s| !s.is_empty()) {
                    body[k] = json!(v);
                }
            }
            Some(DaemonRequest::post_json("/api/runs/pause", body))
        }

        // ── Automated-run coordinator contract (AR-3) → daemon /api/runs/* ───
        // `register_plan` seeds an authored plan GRAPH as a run (AR-2): the daemon
        // validates it (DAG), stores it, and authors the Dōjō outline from it.
        // `plan` is the graph as a JSON string (parsed here, like record_outcome).
        "register_plan" => {
            let goal = args["goal"].as_str().unwrap_or("");
            let plan: Value =
                serde_json::from_str(args["plan"].as_str().unwrap_or("")).unwrap_or(Value::Null);
            let workspace = args["workspace"].as_str().filter(|s| !s.is_empty()).unwrap_or(repo_id);
            let mut body = json!({ "goal": goal, "plan": plan });
            if !workspace.is_empty() {
                body["workspace"] = json!(workspace);
            }
            if let Some(p) = args["plan_ref"].as_str().filter(|s| !s.is_empty()) {
                body["plan_ref"] = json!(p);
            }
            if let Some(mc) = args["max_concurrency"].as_str().and_then(|s| s.parse::<i64>().ok()) {
                body["max_concurrency"] = json!(mc);
            }
            Some(DaemonRequest::post_json("/api/runs/plan", body))
        }
        // `update_task_status` flips one plan task's state as the executor works
        // the graph — re-projects the authored outline + feeds the progress clock.
        "update_task_status" => {
            let run_id = args["run_id"].as_str().unwrap_or("");
            let task_id = args["task_id"].as_str().unwrap_or("");
            let mut body = json!({ "state": args["state"].as_str().unwrap_or("") });
            if let Some(n) = args["note"].as_str().filter(|s| !s.is_empty()) {
                body["note"] = json!(n);
            }
            Some(DaemonRequest::post_json(format!("/api/runs/{run_id}/tasks/{task_id}"), body))
        }
        // `report_run_outcome` marks a run terminal (done|failed) — the one terminal
        // transition an external coordinator may set.
        "report_run_outcome" => {
            let run_id = args["run_id"].as_str().unwrap_or("");
            let mut body = json!({ "outcome": args["outcome"].as_str().unwrap_or("") });
            if let Some(s) = args["summary"].as_str().filter(|s| !s.is_empty()) {
                body["summary"] = json!(s);
            }
            Some(DaemonRequest::post_json(format!("/api/runs/{run_id}/outcome"), body))
        }
        // `get_pending_nudges` pulls the human→agent steer for a run (the "daemon
        // initiates a check" pull side). Read-only; fail-soft to an empty list.
        "get_pending_nudges" => {
            let run_id = args["run_id"].as_str().unwrap_or("");
            Some(DaemonRequest::get(format!("/api/runs/{run_id}/nudges")))
        }

        _ => return None,
    })
}

/// The front-door intake and the playbook learning loop.
/// `None` when `tool` is not one of them; the inner `None` is a tool the binary answers.
fn playbook_request(tool: &str, args: &Value, repo_id: &str) -> Option<Option<DaemonRequest>> {
    Some(match tool {
        // ── Front-door intake ────────────────────────────────────────────────
        "get_intake_guide" => Some(DaemonRequest::get("/api/playbook/guide")),
        "recommend_playbook" => {
            let mut body = serde_json::json!({
                "lifecycle": args["lifecycle"], "intent": args["intent"], "risk": args["risk"],
            });
            for k in ["session_id", "feature", "confirm"] {
                if let Some(v) = args[k].as_str().filter(|s| !s.is_empty()) {
                    body[k] = serde_json::json!(v);
                }
            }
            // Forward the workspace (explicit arg, else the cwd-resolved one) so the
            // daemon can suggest the skills/agents provided by libraries it depends on.
            let workspace = args["workspace"].as_str().filter(|s| !s.is_empty()).unwrap_or(repo_id);
            if !workspace.is_empty() {
                body["workspace"] = serde_json::json!(workspace);
            }
            Some(DaemonRequest::post_json("/api/playbook/recommend", body))
        }

        // ── §9 learning loop: accept path ────────────────────────────────────
        "list_playbook_rule_proposals" => Some(DaemonRequest::get("/api/playbook/rule-proposals")),
        "accept_playbook_rule" => {
            let id = args["id"].as_str().unwrap_or("");
            Some(DaemonRequest::post_json(format!("/api/playbook/rule/{id}/accept"), json!({})))
        }

        _ => return None,
    })
}

/// Shape the inline `relay_wait_for_task` daemon call (the binary sends it on
/// a longer-timeout client — a hold of up to 50 s outlives the default one).
/// Pure so the reds pin it: GET + `lane_id`/`timeout_ms` query, authenticating
/// over the Authorization header. `timeout_ms` passes through verbatim; the
/// daemon clamps.
pub fn build_relay_wait_request(
    lane_id: &str,
    lane_token: &str,
    timeout_ms: Option<u64>,
    timeout_seconds: Option<u64>,
) -> DaemonRequest {
    let mut req = DaemonRequest::get("/api/relay/tasks/wait").with_query("lane_id", lane_id);
    if let Some(ms) = timeout_ms {
        req = req.with_query("timeout_ms", ms.to_string());
    }
    // #404: seconds ride beside milliseconds; the daemon reads ms first.
    if let Some(secs) = timeout_seconds {
        req = req.with_query("timeout_seconds", secs.to_string());
    }
    req.headers.push(("authorization".into(), format!("Bearer {lane_token}")));
    req
}

/// A lane-call body starts with the caller; `lane_token` never joins it.
fn relay_lane_body(args: &Value) -> serde_json::Map<String, Value> {
    let mut body = serde_json::Map::new();
    body.insert("lane_id".into(), json!(args["lane_id"].as_str().unwrap_or("")));
    body
}

/// Forward the named args verbatim when present and non-null (absent stays
/// absent — never null-filled; the daemon defaults and validates).
fn relay_forward(body: &mut serde_json::Map<String, Value>, args: &Value, keys: &[&str]) {
    for k in keys {
        if let Some(v) = args.get(k).filter(|v| !v.is_null()) {
            body.insert((*k).into(), v.clone());
        }
    }
}

/// Lane auth rides the Authorization header, never path/query/body.
fn relay_authed(mut req: DaemonRequest, args: &Value) -> DaemonRequest {
    let token = args["lane_token"].as_str().unwrap_or("");
    req.headers.push(("authorization".into(), format!("Bearer {token}")));
    req
}

/// Pure: build the JSON body for `propose_memory` / `save_memory`. Both tools
/// send the identical body; only the endpoint differs. `workspace_id` precedence:
/// explicit arg wins, else the resolved workspace name (when scope=workspace).
/// Governance fields (`gov_scope` + `folder`=cwd, `enforcement`) are attached
/// only when the caller set them. Spine anchoring (`spine_slot`, `feature`) is
/// likewise attached only when the caller set them — the daemon's
/// `insert_with_status` validates the (slot, feature) scope rule and persists
/// both columns; absent here means unchanged behavior for every existing call.
fn build_memory_body(args: &Value, cwd: &str, repo_id: &str) -> Value {
    let scope = args["scope"].as_str().unwrap_or("");
    let tags: Vec<String> = args["tags"]
        .as_str()
        .unwrap_or("")
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let mut body = json!({
        "scope":   scope,
        "type":    args["type"].as_str().unwrap_or(""),
        "title":   args["title"].as_str().unwrap_or(""),
        "content": args["content"].as_str().unwrap_or(""),
        "tags":    tags,
    });
    for (arg_key, body_key) in [
        ("scope_filter", "scope_filter"),
        ("impact", "impact"),
        ("triage_signal", "triage_signal"),
        ("spine_slot", "spine_slot"),
        ("feature", "feature"),
        ("evidence", "evidence"),
    ] {
        if let Some(v) = args[arg_key].as_str().filter(|s| !s.is_empty()) {
            body[body_key] = json!(v);
        }
    }
    // workspace_id: explicit `workspace_id` param wins, else the resolved workspace
    // name (scope=workspace).
    if let Some(pid) = args["workspace_id"].as_str().filter(|s| !s.is_empty()) {
        body["workspace_id"] = json!(pid);
    } else if scope == "workspace" && !repo_id.is_empty() {
        body["workspace_id"] = json!(repo_id);
    }
    attach_governance(&mut body, args, cwd);
    body
}

/// Pure: build the `promote_memory` body — just the governance overlay.
fn build_governance_body(args: &Value, cwd: &str) -> Value {
    let mut body = json!({});
    attach_governance(&mut body, args, cwd);
    body
}

/// Attach `gov_scope` (+ `folder`=cwd) and `enforcement` onto a body when set.
/// The daemon resolves `gov_scope` against the repo at `folder`, so the cwd is
/// forwarded as the governing folder.
fn attach_governance(body: &mut Value, args: &Value, cwd: &str) {
    if let Some(gs) = args["gov_scope"].as_str().filter(|s| !s.is_empty()) {
        body["gov_scope"] = json!(gs);
        // #109: prefer an explicit workspace (the daemon resolves the gov_scope's
        // repo from it server-side); only forward the cwd `folder` when no workspace
        // is given. Sending folder=cwd unconditionally shadowed a passed workspace
        // and mis-resolved to the container → a 400 "folder is not an indexed repo".
        if let Some(p) = args["workspace"].as_str().filter(|s| !s.is_empty()) {
            body["workspace"] = json!(p);
        } else if !cwd.is_empty() {
            body["folder"] = json!(cwd);
        }
    }
    if let Some(enf) = args["enforcement"].as_str().filter(|s| !s.is_empty()) {
        body["enforcement"] = json!(enf);
    }
}

/// The `/api/knowledge/outcomes` body for `record_outcome`: its `outcomes` argument, a JSON
/// array string, parsed. A missing, unparseable or non-array value is refused with the reason —
/// never sent as `[]`, which the daemon would record as "no outcomes".
pub fn record_outcome_body(args: &Value) -> Result<Value, String> {
    let Some(raw) = args["outcomes"].as_str().filter(|s| !s.trim().is_empty()) else {
        return Err("record_outcome: outcomes is required (a JSON array string)".into());
    };
    match serde_json::from_str::<Value>(raw) {
        Ok(outcomes @ Value::Array(_)) => Ok(json!({ "outcomes": outcomes })),
        Ok(_) => {
            Err("record_outcome: outcomes must be a JSON array of {memory_id, outcome}".into())
        }
        Err(e) => Err(format!("record_outcome: outcomes is not valid JSON: {e}")),
    }
}

/// Build the `/hook/event` ingest body for `log_event` — the assistant-agnostic
/// capture path into `activity.assistant_events`. The `data` JSON (if an object)
/// is the base payload; the routing keys `hook_event_fields` reads
/// (`hook_event_name`/`assistant_family`/`session_id`/`tool_name`/`cwd`/`exit_code`)
/// are overlaid. `cwd` falls back to the MCP working dir so the event attributes
/// to a repository. Pure so it's unit-testable without a daemon.
pub fn build_log_event_body(args: &Value, cwd: &str) -> Value {
    let mut body = match args["data"].as_str() {
        Some(s) => match serde_json::from_str::<Value>(s) {
            Ok(Value::Object(m)) => Value::Object(m),
            Ok(v) => json!({ "data": v }),
            Err(_) => json!({ "data": s }),
        },
        None => json!({}),
    };
    body["hook_event_name"] = json!(args["type"].as_str().unwrap_or("unknown"));
    body["assistant_family"] =
        json!(args["family"].as_str().filter(|s| !s.is_empty()).unwrap_or("claude"));
    if let Some(sid) = args["session_id"].as_str().filter(|s| !s.is_empty()) {
        body["session_id"] = json!(sid);
    }
    if let Some(t) = args["tool_name"].as_str().filter(|s| !s.is_empty()) {
        body["tool_name"] = json!(t);
    }
    let event_cwd = args["cwd"].as_str().filter(|s| !s.is_empty()).unwrap_or(cwd);
    if !event_cwd.is_empty() {
        body["cwd"] = json!(event_cwd);
    }
    match args["success"].as_str() {
        Some("true") => {
            body["exit_code"] = json!(0);
        }
        Some("false") => {
            body["exit_code"] = json!(1);
        }
        _ => {}
    }
    body
}

pub fn handle_initialize() -> Value {
    json!({
        "protocolVersion": "2024-11-05",
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "sensei", "version": env!("CARGO_PKG_VERSION") }
    })
}

/// The arguments `tool_name` declares required that `args` does not give: absent,
/// null, or an empty string. A tool this server does not list requires nothing.
pub fn missing_required(tool_name: &str, args: &Value) -> Vec<String> {
    let tools = handle_list_tools();
    let Some(tool) = tools["tools"]
        .as_array()
        .and_then(|ts| ts.iter().find(|t| t["name"].as_str() == Some(tool_name)))
    else {
        return Vec::new();
    };
    tool["inputSchema"]["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|name| match args.get(*name) {
            None | Some(Value::Null) => true,
            Some(Value::String(s)) => s.is_empty(),
            Some(_) => false,
        })
        .map(str::to_string)
        .collect()
}

/// What every code-graph read's description adds: the answer carries an
/// `index` block, and `wait_ms` waits for edits just saved.
const CODE_READ_NOTE: &str = "Every answer carries an `index` block: the checkout and branch it read (`scope.match` is false when that is not your checkout), files not indexed yet (`pending`), and returned files changed since indexing (`stale`). When `absent_is_unproven` is true, search the files directly before concluding something does not exist.";
const WAIT_PARAM: (&str, &str, &str) = (
    "wait_ms",
    "number",
    "How long to wait for files you just saved to be indexed (default: up to 1500 ms when only a few are pending; max 10000; 0 = do not wait)",
);

const PATH_PARAM: (&str, &str, &str) = (
    "path",
    "string",
    "Read the checkout holding this directory (absolute path) instead of the session's: a worktree, or another repository. Also picks that checkout's workspace. Overrides use_checkout for this call.",
);
const BRANCH_PARAM: (&str, &str, &str) = (
    "branch",
    "string",
    "Read the checkout that has this branch checked out, among the checkouts of the repository at `path` (or of the workspace).",
);

/// The module owning an MCP tool (#549), or `None` when the tool predates
/// the map. `relay_*` matches by prefix (the family grows); everything
/// else is enumerated — the `every_listed_tool_has_a_module` test pins it.
pub fn tool_module(name: &str) -> Option<&'static str> {
    if let Some(first) = name.split('_').next()
        && first == "relay"
    {
        return Some("relay");
    }
    Some(match name {
        "register_plan"
        | "start_run"
        | "pause_run"
        | "run_status"
        | "update_task_status"
        | "report_run_outcome"
        | "record_outcome"
        | "get_pending_nudges"
        | "accept_playbook_rule"
        | "list_playbook_rule_proposals"
        | "recommend_playbook"
        | "plan"
        | "resolve_risk_class" => "runs-planning",
        "search"
        | "get_callers"
        | "get_callees"
        | "get_impact"
        | "get_duplicates"
        | "get_communities"
        | "context_pack"
        | "get_patterns"
        | "get_pattern_for"
        | "match_pattern"
        | "get_workspace_conventions"
        | "use_checkout" => "code-intelligence",
        "get_rules" | "run_checkers" | "set_stance" => "governance-scopes",
        "get_layered_context"
        | "propose_memory"
        | "save_memory"
        | "promote_memory"
        | "share_memory"
        | "report_memory_use"
        | "report_learning"
        | "accept_proposal"
        | "reject_proposal" => "learnings-knowledge",
        "create_session" | "update_session" => "sessions-analysis",
        "get_workflow_state" | "update_phase" | "log_event" | "get_commands"
        | "get_intake_guide" => "workflow-commands",
        "use_workspace"
        | "find_workspaces"
        | "list_workspaces"
        | "get_workspace_summary"
        | "get_user_for_workspace" => "observatory-home",
        "get_ticket" => "delivery-trackers",
        "add_library"
        | "get_lib_docs"
        | "get_library_skill"
        | "list_library_agents"
        | "list_library_skills"
        | "search_lib_docs" => "libraries-docs",
        "infer" | "embed" | "gateway_status" | "consensus" | "generate_image" => {
            "inference-gateway"
        }
        _ => return None,
    })
}

/// List tools with off-module tools hidden. A tool whose module is
/// explicitly off is unlisted; unmapped tools stay visible (fail open —
/// the map test forces new tools to get a mapping instead of vanishing).
pub fn handle_list_tools_with(manifest: &sensei_foundation::toggles::ToggleManifest) -> Value {
    let mut listed = full_catalog();
    if let Some(tools) = listed.get_mut("tools").and_then(|t| t.as_array_mut()) {
        tools.retain(|t| {
            let name = t.get("name").and_then(|n| n.as_str()).unwrap_or("");
            match tool_module(name) {
                Some(m) => manifest.modules.get(m).map(|s| s.state != "off").unwrap_or(true),
                None => true,
            }
        });
    }
    listed
}

/// Manifest load outcome. Missing and corrupt differ deliberately: no
/// file is the pre-toggles norm (list everything); a present-but-bad
/// file is tamper or disk rot (list nothing, loudly).
enum ManifestState {
    Missing,
    Verified(sensei_foundation::toggles::ToggleManifest),
    Corrupt,
}

/// Load the manifest `handle_list_tools` filters by: the same signed file
/// the daemon reads.
fn active_manifest() -> ManifestState {
    use sensei_foundation::toggles as tg;
    let path = tg::manifest_path();
    let text = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return ManifestState::Missing,
        Err(_) => {
            eprintln!("toggles: manifest unreadable — listing no tools");
            return ManifestState::Corrupt;
        }
        Ok(text) => text,
    };
    if text.trim().is_empty() {
        eprintln!("toggles: manifest empty — listing no tools");
        return ManifestState::Corrupt;
    }
    let Ok(signed) = serde_json::from_str::<tg::SignedManifest>(&text) else {
        eprintln!("toggles: manifest unparseable — listing no tools");
        return ManifestState::Corrupt;
    };
    match tg::verify_manifest(&signed, &tg::release_pubkey()) {
        Ok(m) => ManifestState::Verified(m.clone()),
        Err(_) => {
            eprintln!("toggles: manifest signature invalid — listing no tools");
            ManifestState::Corrupt
        }
    }
}

pub fn handle_list_tools() -> Value {
    match active_manifest() {
        ManifestState::Missing => full_catalog(),
        ManifestState::Verified(manifest) => handle_list_tools_with(&manifest),
        ManifestState::Corrupt => json!({ "tools": [] }),
    }
}

/// The name of every host tool, listed or not: a service may shadow none.
pub fn host_tool_names() -> &'static std::collections::HashSet<String> {
    static NAMES: std::sync::OnceLock<std::collections::HashSet<String>> =
        std::sync::OnceLock::new();
    NAMES.get_or_init(|| {
        full_catalog()["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["name"].as_str().map(str::to_string))
            .collect()
    })
}

/// `tools/list` under the verified manifest (or none), with each entitled add-on
/// service's tools after the host's (relay spec E2). Returns the routes the
/// listed service tools are called through. A service that cannot be listed
/// is left out and said on stderr, never silently.
pub fn handle_list_tools_with_services(
    manifest: Option<&sensei_foundation::toggles::ToggleManifest>,
    registry: &sensei_foundation::services::ServiceRegistry,
    client: &reqwest::blocking::Client,
) -> (Value, Vec<services::ServiceTool>) {
    let mut listed = match manifest {
        Some(manifest) => handle_list_tools_with(manifest),
        None => full_catalog(),
    };
    let entitled = services::listed_services(registry, manifest);
    let (tools, problems) = services::fetch_tools(client, &entitled, host_tool_names());
    for problem in problems {
        eprintln!("services: {problem}");
    }
    if let Some(list) = listed.get_mut("tools").and_then(Value::as_array_mut) {
        list.extend(tools.iter().map(|t| t.definition.clone()));
    }
    (listed, tools)
}

/// `tools/list` as the server answers it: the host's tools by the active
/// manifest, plus entitled services'. A corrupt manifest lists nothing.
pub fn handle_list_tools_and_services(
    client: &reqwest::blocking::Client,
) -> (Value, Vec<services::ServiceTool>) {
    match active_manifest() {
        ManifestState::Missing => {
            handle_list_tools_with_services(None, &service_registry(), client)
        }
        ManifestState::Verified(manifest) => {
            handle_list_tools_with_services(Some(&manifest), &service_registry(), client)
        }
        ManifestState::Corrupt => (json!({ "tools": [] }), vec![]),
    }
}

/// The installed add-on services; a manifest the registry rejected, or a
/// directory it cannot read, is said on stderr.
fn service_registry() -> sensei_foundation::services::ServiceRegistry {
    use sensei_foundation::services as svc;
    let dir = svc::services_dir(&sensei_foundation::config().sensei_dir());
    match svc::load(&dir) {
        Ok(registry) => {
            for r in &registry.rejected {
                eprintln!("services: {} rejected: {}", r.path.display(), r.reason);
            }
            registry
        }
        Err(e) => {
            eprintln!("services: {} unreadable, no add-on tools listed: {e}", dir.display());
            svc::ServiceRegistry::default()
        }
    }
}

/// The unfiltered catalog. `handle_list_tools` is the only production
/// caller; tests pin it via the filtered entry points.
fn full_catalog() -> Value {
    let code = |d: &str| format!("{d} {CODE_READ_NOTE}");
    json!({
        "tools": [
            tool("search", &code("Search functions, types, and symbols in the current workspace or a named library/workspace. Use this when you need to find where something is defined."), &[
                ("query", "string", "What to search for (function name, type name, etc)"),
            ], &[
                ("workspace", "string", "Workspace or library name to search in (e.g. 'rokkit', 'kavach'). Defaults to current workspace."),
                WAIT_PARAM,
                PATH_PARAM,
                BRANCH_PARAM,
            ]),
            tool("context_pack", &code("Assemble a ready-to-use context bundle for a task or concept: the most relevant symbols (ranked by keyword AND meaning) with their actual code snippets, in one call. Prefer this over `search` when you want the code, not just where it lives."), &[
                ("query", "string", "The task or concept to gather context for (natural language works — it's matched semantically)"),
            ], &[
                ("workspace", "string", "Workspace name. Defaults to current workspace."),
                WAIT_PARAM,
                PATH_PARAM,
                BRANCH_PARAM,
            ]),
            tool("get_callers", &code("Find all functions that call a given function. Use this to understand who depends on a function."), &[
                ("name", "string", "Function name to find callers of"),
            ], &[
                ("workspace", "string", "Workspace name. Defaults to current workspace."),
                WAIT_PARAM,
                PATH_PARAM,
                BRANCH_PARAM,
            ]),
            tool("get_callees", &code("Find all functions called by a given function. Use this to understand what a function depends on."), &[
                ("name", "string", "Function name to find callees of"),
            ], &[
                ("workspace", "string", "Workspace name. Defaults to current workspace."),
                WAIT_PARAM,
                PATH_PARAM,
                BRANCH_PARAM,
            ]),
            tool("get_impact", &code("Blast radius: everything that reaches a symbol within N hops, plus where the graph stops and WHY. Use before changing or renaming anything — `get_callers` answers one hop, this answers the transitive set. The `boundary` field lists use sites that name the symbol and could not be resolved, each with a reason, so you know how much the radius may be understating rather than trusting it as exact."), &[
                ("name", "string", "Symbol to find the blast radius of"),
            ], &[
                ("depth", "number", "How many hops of callers to walk (default 2, max 10)"),
                ("workspace", "string", "Workspace name. Defaults to current workspace."),
                WAIT_PARAM,
                PATH_PARAM,
                BRANCH_PARAM,
            ]),
            tool("get_workspace_summary", "Get overview of a workspace — function count, types, libraries used, tech stack.", &[], &[
                ("workspace", "string", "Workspace name. Defaults to current workspace."),
            ]),
            tool("get_lib_docs", "Get indexed documentation for a library. Without component param returns the index/overview. With component returns that specific component's docs (e.g. 'list', 'select', 'button').", &[
                ("name", "string", "Library name (e.g. 'bits-ui', 'rokkit', 'hono'); one two ecosystems share is named as ecosystem:name (e.g. 'cargo:uuid')"),
            ], &[
                ("component", "string", "Specific component name to get docs for (e.g. 'list', 'select', 'button'). Omit for the library index."),
                ("folder", "string", "Absolute path of the repository folder asking. Defaults to the current working directory. Used to serve docs matching the version YOUR repository pins, and to label the answer when none match."),
            ]),
            tool("search_lib_docs", "Search across all indexed library documentation. Use when looking for how to use a feature.", &[
                ("query", "string", "What to search for in library docs"),
            ], &[]),
            tool("list_library_skills", "List the focused skills a library provides (declared in its sensei.library.json manifest, or generated). Call when working with a library to see what curated how-to skills exist for it.", &[
                ("name", "string", "Library name (e.g. 'rokkit'); one two ecosystems share is named as ecosystem:name (e.g. 'cargo:uuid')"),
            ], &[]),
            tool("get_library_skill", "Get one library-provided skill by its topic focus (e.g. 'styling'). Returns the skill body to load. Use after list_library_skills.", &[
                ("name", "string", "Library name (e.g. 'rokkit'); one two ecosystems share is named as ecosystem:name (e.g. 'cargo:uuid')"),
                ("focus", "string", "Topic focus of the skill (e.g. 'styling')"),
            ], &[]),
            tool("list_library_agents", "List the review agents a library provides (declared in its sensei.library.json manifest) — e.g. a config/pattern reviewer for that library. Use during /sensei:review when the repository depends on the library.", &[
                ("name", "string", "Library name (e.g. 'rokkit'); one two ecosystems share is named as ecosystem:name (e.g. 'cargo:uuid')"),
            ], &[]),
            tool("get_communities", "Get code architecture — clusters of related functions detected by community analysis, largest first, with the total.", &[], &[
                ("workspace", "string", "Workspace name. Defaults to current workspace."),
                ("limit", "integer", "How many to return, largest first (default 50)."),
            ]),
            tool("get_patterns", "Get files tagged with a framework pattern (e.g. 'hook', 'middleware', 'route', 'component') — up to 200, by path, with the total.", &[
                ("pattern", "string", "Pattern to search for"),
            ], &[
                ("workspace", "string", "Workspace name. Defaults to current workspace."),
            ]),
            tool("list_workspaces", "List all known workspaces and their index status.", &[], &[]),
            tool("find_workspaces", "List the workspaces that live under a folder — the folder-scoped view of list_workspaces (which returns every workspace on the machine). Use this to discover which sensei workspace owns the directory you're working in. Defaults to the current working directory when 'under' is omitted.", &[], &[
                ("under", "string", "Absolute folder path to scope the search to. Defaults to the current working directory."),
            ]),
            tool("get_user_for_workspace", "Resolve the git author identity — user.name and user.email, using git's own local-over-global precedence (a repo .git/config override wins; otherwise ~/.gitconfig) — for the folder you're working in, plus the sensei workspace that owns it. This is the same identity as the commit author and the Dōjō sign-in, so it's how a run or plan gets registered to the right person for relay attribution. Defaults to the current working directory when 'under' is omitted.", &[], &[
                ("under", "string", "Absolute folder path to resolve the identity + owning workspace for. Defaults to the current working directory."),
            ]),
            tool("set_stance", "Set the user's behavioural stance — the three dials that govern HOW a run behaves (autonomy: how far it goes before asking · sharing: what surfaces to the dōjō · review: who signs off a rule) — at a scope. Complements the governance rules (WHAT a run may do). User-scoped and daemon-local. Omitting 'scope' sets the user's default across scopes; a scope key (e.g. 'workspace', 'organization') sets it for that rung and overrides the default there. Each omitted dial keeps its stored default. Defaults 'under' to the current working directory to resolve the git identity + scope namespace.", &[], &[
                ("autonomy", "string", "How far a run goes before asking: ask_always | ask_on_guarded (default) | ask_on_risky | run_freely."),
                ("sharing",  "string", "What surfaces to the dōjō: private | patterns (default) | patterns_prompts | derived."),
                ("review",   "string", "Approvers before a rule adopts: me_alone | one_maintainer (default) | two_maintainers | quorum."),
                ("scope",    "string", "Scope key to set the stance at (e.g. 'workspace', 'organization'). Omit for the user's default across scopes."),
                ("under",    "string", "Absolute folder path — resolves the git identity + the scope's namespace. Defaults to the current working directory."),
                ("user",     "string", "Explicit user key (git email) to set the stance for. Defaults to the git identity at 'under'."),
            ]),
            tool("use_workspace", "Pin the active workspace so every subsequent tool call resolves to it regardless of the server's working directory. Call this when the user tells you which workspace they're working on (e.g. use_workspace 'sensei'). The pin persists until you switch it by calling use_workspace again; an explicit workspace= argument on any other tool still overrides it for that one call.", &[
                ("workspace", "string", "Workspace name or UUID to pin as active (e.g. 'sensei')."),
            ], &[]),
            tool("use_checkout", "Say which checkout you are working in, for the rest of the session: every code read (search, context_pack, get_callers, get_callees, get_impact) is then served from it, and other tools resolve its workspace. Call it when you move into a worktree or another repository, since the server's own directory does not follow you. Give `path` (any directory in the checkout) and/or `branch` (resolved to the checkout that has it checked out). With no arguments it clears the pin. A code read's own `path`/`branch` override it for one call.", &[], &[
                ("path", "string", "A directory inside the checkout (absolute path)."),
                ("branch", "string", "A branch; resolved to the registered checkout that has it checked out."),
            ]),
            tool("create_session", "Start tracking a new coding session. Call at the beginning of a task.", &[
                ("task", "string", "Description of what you're working on"),
            ], &[]),
            tool("update_session", "Update a session with outcome and summary. Call when task is complete or blocked.", &[
                ("sessionId", "string", "Session ID returned by create_session"),
                ("outcome", "string", "completed, partial, or blocked"),
            ], &[
                ("summary", "string", "What was accomplished"),
                ("tokensIn", "string", "Input tokens used"),
                ("tokensOut", "string", "Output tokens used"),
            ]),
            tool("add_library", "Index an external library's documentation. Tries to auto-discover llms.txt from common URLs. Provide url only if auto-discovery fails.", &[
                ("name", "string", "Library name (e.g. 'bits-ui', 'hono', 'drizzle-orm')"),
            ], &[
                ("url", "string", "Explicit URL if auto-discovery fails"),
                ("version", "string", "Library version"),
            ]),
            // Workflow state
            tool("update_phase", "Update the workflow phase, task, or active issue. Call this at the start of every phase command. MANDATORY — do not skip.", &[
                ("phase", "string", "Phase name: ideate, analyze, blueprint, experiment, plan, build, validate, brainstorm"),
            ], &[
                ("task", "string", "Active task description"),
                ("issue", "string", "GitHub issue number"),
                ("plan", "string", "Path to active plan doc"),
                ("checkpoint", "string", "Checkpoint description"),
                ("workspace", "string", "Workspace name or UUID to pin the state to. Defaults to the current (cwd-resolved) workspace; pass it when concurrent sessions must not share one workspace's workflow state."),
            ]),
            tool("get_workflow_state", "Get current workflow state — active phase, task, issue, checkpoint. Call when you need orientation or feel lost.", &[], &[
                ("workspace", "string", "Workspace name or UUID. Defaults to the current (cwd-resolved) workspace."),
            ]),
            // Pattern matching
            tool("match_pattern", "Find applicable patterns for a task. Returns detected patterns from the codebase that match the description. Call during the locate step before writing code. MANDATORY in /sensei:build.", &[
                ("description", "string", "What you're about to build (e.g. 'add SQL parsing', 'new API endpoint')"),
            ], &[]),
            tool("get_pattern_for", "Check if a specific symbol belongs to a detected pattern. Use during /sensei:review to check pattern conformance.", &[
                ("symbol", "string", "Symbol name to check (e.g. 'SqlAdapter', 'TaskWorker')"),
            ], &[]),
            tool("get_duplicates", "Code duplicated in the workspace, as local qlty's scan found it at each repository's HEAD: groups of identical or similar copies (file + lines), largest first, with the total and how many repositories were measured. Use during /sensei:review to catch code duplication.", &[], &[
                ("limit", "integer", "How many groups to return, largest first (default 50)."),
            ]),
            tool("get_workspace_conventions", "Analyze workspace conventions — naming patterns, directory structure, design patterns. Use to understand how this workspace is structured.", &[], &[]),
            tool("resolve_risk_class", "Classify how hard a change must be reviewed (auto | review | approve) from its changed file paths. Call FIRST in /sensei:review to set the depth: 'approve' (identity/auth/money/secrets/schema/governance) demands the full adversarial review + human sign-off; 'review' is a standard review; 'auto' can skip the heavy pass. Returns {class, reasons}.", &[
                ("paths", "array", "Changed file paths (repo-relative or absolute)."),
            ], &[
                ("task", "string", "Optional task description; a sensitive/destructive task escalates an otherwise-low change."),
            ]),
            tool("get_rules", "Get the governance rules that apply to this repository, resolved across its scopes (organization — the dōjō — / workspace / repository, where detected stacks' packs apply) and ranked by enforcement. Rules flagged mandatory are non-negotiable and cannot be overridden. Call at the start of a task to learn the constraints you must obey. The response carries a `dojo_rules` marker (`not_bound` | `ok` with a count | `unavailable` with a reason) plus `rules_incomplete`, so a failed Dōjō pull reads as unavailable, never as no remote rules.", &[], &[]),
            tool("get_ticket", "Fetch a tracker ticket by its key and start work on it: the ticket as the tracker has it now, with the repository's rules and `sdd_framework`, the third-party spec-driven framework (openspec, spec_kit, kiro, bmad) first detected in the ticket's sessions, or null when none is. Call this first when the user hands you a ticket.", &[
                    ("key", "string", "The ticket's key, e.g. AUTH-420."),
                ], &[
                    ("session_id", "string", "Your session id, so the start of work is recorded against it."),
                ]),
            tool("get_commands", "List the discoverable commands for this workspace — the actual `test` / `build` / `lint` / `e2e` invocations, derived from each folder's manifest (package.json scripts, etc.). Call when you need to know how to run tests, build, or lint here without guessing. Optionally filter by canonical category verb.", &[], &[
                ("workspace",  "string", "Workspace name. Defaults to current workspace."),
                ("category", "string", "Canonical verb filter — test | build | lint | e2e | run | format | typecheck | bench | docs | dev | start."),
            ]),
            // Inference
            tool("infer", "Run inference using the gateway — chat, classify, summarize, or reason about text. Routes to the best available model automatically.", &[
                ("prompt", "string", "The text prompt or question"),
            ], &[
                ("system", "string", "System prompt to guide the response"),
                ("model", "string", "Specific model to use (e.g. 'gemma3:27b', 'claude-haiku')"),
                ("max_tokens", "string", "Maximum tokens in response"),
                ("capability", "string", "Capability: text_chat (default), text_complete"),
            ]),
            tool("embed", "Generate vector embeddings for text. Used for semantic search.", &[
                ("texts", "string", "Comma-separated texts to embed, or a single text"),
            ], &[
                ("model", "string", "Embedding model to use"),
            ]),
            tool("gateway_status", "Show inference gateway status — available adapters, models, health.", &[], &[]),
            tool("consensus", "Run a multi-model consensus analysis (MOE). Three models debate: proposer analyzes, challenger reviews, synthesizer produces consensus. Use for root cause analysis, architecture decisions, or any analysis that benefits from multiple perspectives.", &[
                ("signal", "string", "The signal, question, or topic to analyze"),
            ], &[
                ("context", "string", "Additional context (metrics, history, code snippets)"),
                ("proposer_model", "string", "Model for the proposer (default: best available)"),
                ("challenger_model", "string", "Model for the challenger (default: balanced)"),
                ("synthesizer_model", "string", "Model for the synthesizer (default: best available)"),
            ]),
            tool("generate_image", "Generate an image from a text prompt using the configured image provider (OpenAI by default). Saves to the given output_path (relative paths are resolved against CWD) or to a sensei-managed cache when omitted. Returns the absolute file path. Use this when the user asks for visual assets — logos, illustrations, diagrams, character art, mockup imagery — that belong in the repository.", &[
                ("prompt", "string", "Description of the image to generate"),
            ], &[
                ("output_path", "string", "Where to save the image. Relative to the current working directory, or absolute. If omitted, saves to ~/.sensei/generated/<hash>.png"),
                ("model", "string", "Model id, bare or router-qualified (e.g. 'dall-e-3', 'openai/dall-e-3')"),
                ("router", "string", "Which router to use (openai, stability, fal, replicate). Defaults to gateway selection."),
                ("size", "string", "Image size — provider-specific (e.g. 1024x1024 for OpenAI)"),
                ("quality", "string", "Image quality — provider-specific (standard|hd for OpenAI)"),
                ("style", "string", "Image style — provider-specific (vivid|natural for OpenAI)"),
                ("n", "string", "Number of images to generate (default 1)"),
            ]),
            // Event logging
            tool("log_event", "Record an activity/workflow event into the capture stream (activity.assistant_events) — the same sink Claude Code hooks write to and the analyzer reads for tool-usage + working-pattern signals. This is the assistant-AGNOSTIC capture path: assistants without a hook system (Cursor/Codex/etc.) call this to emit their tool-calls and workflow milestones so their activity is analyzed too. For tool-call capture set type=PreToolUse|PostToolUse + tool_name; for workflow milestones use phase_transition|command_invoked|review_finding|rework|checkpoint.", &[
                ("type", "string", "Event type — a hook name (PreToolUse, PostToolUse, Stop, SessionStart) for raw capture, or a workflow milestone (phase_transition, command_invoked, review_finding, rework, checkpoint, files_modified)"),
            ], &[
                ("data", "string", "JSON string with event-specific detail (stored as the event payload)"),
                ("session_id", "string", "Assistant session id (groups events into a session)"),
                ("family", "string", "Assistant family emitting the event (claude, cursor, codex, copilot, zed). Defaults to claude."),
                ("tool_name", "string", "The tool, for PreToolUse/PostToolUse events — required for tool-usage analysis"),
                ("cwd", "string", "Working directory (used to attribute the event to a repository). Defaults to the MCP working directory."),
                ("success", "string", "'true'/'false' for a tool/turn outcome"),
            ]),
            // ── Knowledge plane ───────────────────────────────────────
            tool("propose_memory",
                "Deprecated: use share_memory without an id. \
                 Capture an AI-detected learning into the triage queue. Use when a heuristic fires \
                 (revert / correction / 'actually...' / repeat_pattern / override / test_failure). \
                 User reviews these in the Learnings UI before they enter active memory.",
                &[
                    ("scope",         "string", "global | workspace | stack"),
                    ("type",          "string", "memory_type enum value (e.g. convention, pattern, decision)"),
                    ("title",         "string", "Short heading"),
                    ("content",       "string", "Rule body — what the agent should know"),
                    ("triage_signal", "string", "Which capture heuristic fired"),
                ],
                &[
                    ("workspace_id",   "string", "Workspace UUID (required when scope=workspace)"),
                    ("scope_filter", "string", "Required when scope=stack (e.g. 'rust')"),
                    ("impact",       "string", "What breaks if ignored"),
                    ("tags",         "string", "Comma-separated tag list (e.g. 'security,performance')"),
                    ("gov_scope",    "string", "Governance scope this rule governs: general|user|organization|workspace|repository (resolved against the current repo)"),
                    ("enforcement",  "string", "Authority: advisory|recommended|required|mandatory (default recommended; mandatory = non-overridable)"),
                    ("spine_slot",   "string", "spine slot to anchor to: vision|personas|journeys|roadmap|design|mockups|decisions|brief|plan|tests"),
                    ("feature",      "string", "feature name — required for feature-scope slots (brief/plan/tests)"),
                    ("evidence",     "string", "Optional source evidence — a file:line, test name, or run id — recorded as the memory's provenance"),
                ]),
            tool("save_memory",
                "Explicit memory save — used when the user runs /save. Goes straight into active state. \
                 Never call this on heuristic detection — use propose_memory for that.",
                &[
                    ("scope",   "string", "global | workspace | stack"),
                    ("type",    "string", "memory_type enum value"),
                    ("title",   "string", "Short heading"),
                    ("content", "string", "Rule body"),
                ],
                &[
                    ("workspace_id",   "string", "Workspace UUID"),
                    ("scope_filter", "string", "Required when scope=stack"),
                    ("impact",       "string", "What breaks if ignored"),
                    ("tags",         "string", "Comma-separated tags"),
                    ("gov_scope",    "string", "Governance scope this rule governs: general|user|organization|workspace|repository (resolved against the current repo)"),
                    ("enforcement",  "string", "Authority: advisory|recommended|required|mandatory (default recommended; mandatory = non-overridable)"),
                    ("spine_slot",   "string", "spine slot to anchor to: vision|personas|journeys|roadmap|design|mockups|decisions|brief|plan|tests"),
                    ("feature",      "string", "feature name — required for feature-scope slots (brief/plan/tests)"),
                    ("evidence",     "string", "Optional source evidence — a file:line, test name, or run id — recorded as the memory's provenance"),
                ]),
            tool("share_memory",
                "Share a learning along the promotion path (D65): without an id it proposes \
                 new content to triage; with an id it promotes a proven rule to a broader \
                 scope (a proposal, never auto-applied). The one verb replacing \
                 propose_memory and promote_memory.",
                &[],
                &[
                    ("id",           "string", "Memory id (UUID) to share onward — omit to propose new content"),
                    ("scope",        "string", "global | workspace | stack (new content only)"),
                    ("type",         "string", "memory_type enum value (new content only)"),
                    ("title",        "string", "Short heading (new content only)"),
                    ("content",      "string", "Rule body (new content only)"),
                    ("triage_signal","string", "Which capture heuristic fired (new content only)"),
                    ("workspace_id", "string", "Workspace UUID (new content, required when scope=workspace)"),
                    ("scope_filter", "string", "Required when scope=stack"),
                    ("impact",       "string", "What breaks if ignored"),
                    ("tags",         "string", "Comma-separated tag list"),
                    ("gov_scope",    "string", "Governance scope: general|user|organization|workspace|repository"),
                    ("workspace",    "string", "Workspace the gov_scope resolves against. Prefer this over the working directory."),
                    ("enforcement",  "string", "Authority: advisory|recommended|required|mandatory"),
                    ("spine_slot",   "string", "spine slot to anchor to"),
                    ("feature",      "string", "feature name — required for feature-scope slots"),
                    ("evidence",     "string", "Optional source evidence — a file:line, test name, or run id"),
                ]),
            tool("promote_memory",
                "Deprecated: use share_memory with an id. \
                 Promote a proven (battle-tested) rule to a broader governance scope, e.g. workspace → organization. \
                 Creates a proposal at the new scope for the user to accept; it never auto-applies.",
                &[("id", "string", "Memory id (UUID) to promote")],
                &[
                    ("gov_scope",   "string", "Target scope: organization|workspace|repository (resolved against the workspace's repo)"),
                    ("workspace",     "string", "Workspace the gov_scope resolves against (e.g. 'sensei'). Prefer this over the working directory."),
                    ("enforcement", "string", "Authority at the new scope: advisory|recommended|required|mandatory"),
                ]),
            tool("accept_proposal",
                "Accept a proposed memory — moves it from triage to active.",
                &[("id", "string", "Proposal memory id (UUID)")],
                &[]),
            tool("reject_proposal",
                "Reject a proposed memory — moves it to rejected state.",
                &[("id", "string", "Proposal memory id (UUID)")],
                &[("reason", "string", "Why it was rejected (logged)")]),
            tool("report_memory_use",
                "Report session-end memory use: which loaded memories were followed, \
                 skipped, or violated, each with a note. Followed reinforces, \
                 violated challenges; skipped is diagnostics-only (a memory skipped \
                 in 5 straight relevant sessions earns a retire suggestion).",
                &[("session_id", "string", "Client session id (any string)")],
                &[
                    ("followed", "array", "[{id, note?}] memories the session followed"),
                    ("skipped",  "array", "[{id, reason?}] loaded but not used"),
                    ("violated", "array", "[{id, how?}] overruled in this session"),
                ]),
            tool("report_learning",
                "Flag a candidate learning from this session for triage \
                 (\"we corrected X three times\"). Creates a proposed memory with \
                 the evidence attached; a human accepts it through the normal \
                 review flow.",
                &[
                    ("session",     "string", "Client session id (any string)"),
                    ("observation", "string", "What was learned, one observation"),
                ],
                &[("evidence", "string", "Supporting evidence — turns, files, run ids")]),
            tool("record_outcome",
                "Record one or more memory outcomes (applied / consulted / violated / ignored). \
                 Batched — call once per turn with all outcomes the session generated.",
                &[("outcomes", "string", "JSON array string of {memory_id, outcome[, session_id, context]}")],
                &[]),
            tool("get_layered_context",
                "Fetch the blended memory context for the current workspace — global + workspace + \
                 stack-matched memories, ordered by strength. Call at session start and on /recall.",
                &[],
                &[
                    ("workspace",    "string", "Workspace name. Defaults to current workspace."),
                    ("workspace_id", "string", "Workspace UUID — overrides workspace name lookup."),
                    ("limit",      "string", "Max memories to return (default 200, cap 500)"),
                    ("tags",       "string", "Comma-separated tag filter"),
                    ("slot",       "string", "optional: lead the context with memories anchored to this spine slot (vision|personas|journeys|roadmap|design|mockups|decisions|brief|plan|tests)"),
                    ("feature",    "string", "optional feature name for a feature-scope slot"),
                ]),
            // ── Planning (D-PLANNER) ─────────────────────────────────────────
            tool("plan",
                "Decompose a goal, spec, or issue into a structured plan — ordered phases, each with \
                 features that carry observable acceptance criteria, scope, and dependencies (shaped to \
                 clear the plan-depth-reviewer bar). Returns the structured plan plus rendered \
                 docs/plan markdown; review it, save it, then hand the path to `start_run` as plan_ref.",
                &[("goal", "string", "The goal / spec / issue to decompose into a plan")],
                &[("context", "string", "Optional grounding — a spec, an issue body, or conventions to plan against")]),
            tool("run_checkers",
                "Run this repo's checker-backed governance rules (D-CHECKER) — each rule whose \
                 verification is a `checker` runs its resolved command (e.g. the repo's lint/test) and \
                 yields a pass/fail verdict. Returns one result per rule; a rule with no matching command \
                 for this repo is 'skipped'. Makes adopted rules enforceable, not advisory-only.",
                &[],
                &[
                    ("folder",  "string", "Absolute repo path to check. Defaults to the current working directory."),
                    ("workspace", "string", "Workspace name or UUID instead of a path."),
                ]),
            // ── Relay run-control (P3.8) ─────────────────────────────────────
            tool("start_run",
                "Start a daemon-owned autonomous run against a goal (the relay engine). The daemon \
                 tracks it durably (survives restarts), pauses/auto-resumes on provider limits, and \
                 recovers from stalls — watch it with `run_status`. Note: whether it actually drives an \
                 agent depends on the daemon's OFF-by-default drive switch; creating the run is always safe. \
                 The response includes `track_url` (when a Dōjō is connected) — the auth-gated link to \
                 watch this run in the Dōjō; surface it to the user as the handoff.",
                &[("goal", "string", "What the run should accomplish — the objective it's anchored to")],
                &[
                    ("workspace",  "string", "Workspace name or UUID the run works in. Defaults to the current workspace."),
                    ("plan_ref", "string", "Path/ref of the committed plan doc the run executes (e.g. docs/plan/x.md)"),
                ]),
            tool("run_status",
                "Show daemon-owned autonomous runs. Without a run_id: lists the active runs \
                 (running / paused / stalled / blocked). With a run_id: returns that run plus its recent \
                 cadence events (the filtered feed — phase/feature/gate/commit markers, no code).",
                &[],
                &[("run_id", "string", "A specific run's UUID. Omit to list all active runs.")]),
            tool("pause_run",
                "Pause a run until a usage/rate limit resets — marks it 'paused' (not stalled) and the \
                 daemon auto-resumes it at the reset. Call this when you hit (or foresee) a limit so the \
                 watcher sees a resumable wait, not a stall. Defaults to the active run for the current workspace.",
                &[("until", "string", "RFC-3339 timestamp when the limit resets (e.g. 2026-07-25T11:30:00-05:00).")],
                &[
                    ("reason", "string", "Human-readable cause (e.g. 'usage limit', 'weekly cap')."),
                    ("workspace", "string", "Workspace name or UUID; defaults to the current workspace."),
                    ("run_id", "string", "A specific run's UUID; defaults to the active run for the workspace."),
                ]),
            // ── Automated-run coordinator contract (AR-3) ────────────────────
            tool("register_plan",
                "Register an authored plan GRAPH as a daemon-owned run and mirror it to Dōjō (phases → \
                 tasks, each carrying its assigned agent + model + a spec ref). The daemon validates the \
                 graph (unique task ids, deps resolve, no cycles), stores it, and authors the phone \
                 outline from it so the whole plan is watchable before execution. Pass `plan` as a JSON \
                 string: {\"goal\"?, \"phases\":[{\"title\", \"tasks\":[{\"id\", \"title\", \"agent\"?, \
                 \"model\"?, \"spec_ref\"?, \"deps\"?:[id], \"summary\"?}]}]}. Returns the run plus \
                 `track_url` (when a Dōjō is connected) — the auth-gated link to watch the plan/run in the \
                 Dōjō; surface it to the user as the handoff.",
                &[
                    ("goal", "string", "The run's objective — a short label; the plan graph carries the detail"),
                    ("plan", "string", "The plan graph as a JSON string (phases → tasks with agent/model/spec_ref/deps)"),
                ],
                &[
                    ("workspace", "string", "Workspace name or UUID the run works in. Defaults to the current workspace."),
                    ("plan_ref", "string", "Path to the committed human plan doc (e.g. docs/plan/<id>/plan.md)."),
                    ("max_concurrency", "string", "Max parallel tasks (integer as a string). Defaults to 1."),
                ]),
            tool("update_task_status",
                "Flip one plan task's state as the executor works the graph. Redraws the task's Dōjō \
                 segment and feeds the run's progress clock — call it when a task goes active / done / \
                 failed / blocked. Never touches the liveness heartbeat (that stays the daemon's).",
                &[
                    ("run_id", "string", "The run's UUID (from register_plan)."),
                    ("task_id", "string", "The task's id within the plan graph."),
                    ("state", "string", "New state: pending | active | done | skipped | failed | blocked | needs_review."),
                ],
                &[("note", "string", "Optional one-line note (no code) recorded on the cadence event.")]),
            tool("report_run_outcome",
                "Mark a run terminal — done or failed — when the plan is complete (or unrecoverable). The \
                 one terminal transition an external coordinator may set; the daemon watchdog keeps its \
                 own independent stall/crash authority.",
                &[
                    ("run_id", "string", "The run's UUID."),
                    ("outcome", "string", "'done' or 'failed'."),
                ],
                &[("summary", "string", "Optional one-line outcome summary (no code).")]),
            tool("get_pending_nudges",
                "Pull the pending human→agent steer for a run from Dōjō — the 'check in' pull side of the \
                 contract. Poll it each executor loop and act on any nudge/chat the human sent. Read-only \
                 and fail-soft (empty list if there's no dojo or the poll fails); a run the daemon \
                 has no record of is an error. Steer, not drive.",
                &[("run_id", "string", "The run's UUID.")],
                &[]),
            // ── Front-door intake ────────────────────────────────────────────
            tool("get_intake_guide",
                "Load the intake guide (grounding frame + per-axis elicitation prompts + the playbook \
                 catalog) to run /sensei:intake. Call at the start of an intake before asking the user anything.",
                &[],
                &[]),
            tool("recommend_playbook",
                "Recommend a playbook for the current work chunk from its lifecycle/intent/risk. \
                 Call after the intake dialogue has classified the chunk. Returns playbook + rationale.",
                &[
                    ("lifecycle", "string", "greenfield | stable"),
                    ("intent",    "string", "explore | ux | feature | enhancement | bug"),
                    ("risk",      "string", "low | high (blast-radius)"),
                ],
                &[
                    ("session_id", "string", "session UUID to attribute the run to"),
                    ("feature",    "string", "feature slug when the chunk maps to a dossier"),
                    ("confirm",    "string", "true to record the run as confirmed"),
                    ("workspace",    "string", "workspace name or UUID — enables suggested_skills/agents from the libraries it uses (defaults to the cwd-resolved workspace)"),
                ]),
            // ── §9 learning loop: accept path ─────────────────────────────────
            tool("list_playbook_rule_proposals",
                "List pending §9 learned-rule proposals (source='learned', not yet enabled) — new \
                 playbook rules the learning loop proposed from observed FTR outcomes. Review before accepting.",
                &[],
                &[]),
            tool("accept_playbook_rule",
                "Accept a §9 learned-rule proposal, flipping it enabled so the recommender starts using it.",
                &[("id", "string", "The proposal's rule UUID (from list_playbook_rule_proposals)")],
                &[]),
            // ── Relay lanes (L3, slice 1 item 2) ─────────────────────────────
            // Lane calls authenticate over the Authorization header (never the
            // query); `lane_token` never appears in a path, query or body.
            tool("relay_register",
                "Register a relay lane. With no role and no crew_id you join the one active crew as a contributor (409 relay_no_active_crew / relay_crew_ambiguous when there is none or several — then name crew_id); a coordinator without crew_id mints a crew (goal/repo_key/workspace_id ride the mint). Answers the lane token — every other lane call authenticates with it — plus lane_title: your suggested_name when you offer one, else `<code> · <family>` (bare code when family is empty), persisted on the lane and shown in census. The guidance it answers (v2) spells out the claim loop and the 600-char caps (messages, briefs, summaries, notes — 422 above) and how to work within them.",
                &[
                    ("family", "string", "Lane family, e.g. claude-code"),
                ],
                &[
                    ("role", "string", "coordinator | contributor (default contributor)"),
                    ("suggested_name", "string", "The name you propose for yourself: becomes the lane title (the code stays the handle)"),
                    ("host", "string", "The editor you run inside (cursor, zed), when you run in one; omit in a terminal. sensei also detects it, and what it detects wins"),
                    ("version", "string", "Lane version"),
                    ("model", "string", "Model the lane runs"),
                    ("capabilities", "array", "What the lane can do"),
                    ("repo", "string", "The lane's checkout"),
                    ("worktree", "string", "The lane's worktree"),
                    ("crew_id", "string", "Crew to join; omitted, the one active crew (coordinators mint without it)"),
                    ("goal", "string", "Crew goal (mint only)"),
                    ("repo_key", "string", "Crew repository, owner/repo#12 form (mint only)"),
                    ("workspace_id", "string", "Crew workspace uuid (mint only)"),
                ]),
            tool("relay_heartbeat",
                "Renew the lane lease (300 s) and stamp the crew heartbeat.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                ],
                &[]),
            tool("relay_reregister",
                "Resume after unregister (or a lapsed lease): clears the leave, grants a fresh lease, returns the checkpoint.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                ],
                &[]),
            tool("relay_unregister",
                "Leave the crew voluntarily: releases the lease and suspends the lane's task (resume with relay_reregister).",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                ],
                &[]),
            tool("relay_get_tasks",
                "Read the lane envelope: messages, answers, the review you claimed, and the task you hold. Reading never starts a task: claim with relay_claim_next.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                ],
                &[]),
            tool("relay_wait_for_task",
                "Hold the envelope open until something addressed to you lands (message, answer, a review you claimed, the task you hold) or the hold elapses — then an empty envelope. Handled inline on a longer-timeout client. Unknown query keys are refused (400).",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                ],
                &[
                    ("timeout_ms", "integer", "Hold length, clamped to 1..=50000 (default 25000)"),
                    ("timeout_seconds", "integer", "Hold length in seconds, read when timeout_ms is absent (same clamp)"),
                ]),
            tool("relay_claim_next",
                "Claim the next piece of work for this lane, atomically: a floating review first (never your own report), then a ready task whose dependencies are done, then a ready task you may start early (its report is gated until its dependencies are done). Answers claim_type review|task|none with the task's shape; a claimed task lands working on you.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                ],
                &[]),
            tool("relay_claim_task",
                "Claim a named ready task from the crew's queue (409 when you already hold one or it is not ready).",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("task_id", "string", "Task uuid"),
                ],
                &[]),
            tool("relay_claim_review",
                "Claim a named floating review (never your own report; one review claim per lane). Answers the report to review.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("task_id", "string", "Task uuid"),
                ],
                &[]),
            tool("relay_checkpoint_task",
                "Save in-turn progress on the task you hold without moving it: current_step, notes, and checklist steps. The holder's first write starts an assigned task.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("task_id", "string", "Task uuid"),
                ],
                &[
                    ("current_step", "string", "The ≤600-char step you are on"),
                    ("notes", "string", "≤600-char notes for whoever resumes"),
                    ("steps", "array", "[{key, title, state, reason?}] checklist steps (upsert by key)"),
                ]),
            tool("relay_release_task",
                "Give a claim back: a held task returns to the pool (checkpoint kept); a claimed review floats again.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("task_id", "string", "Task uuid"),
                ],
                &[
                    ("reason", "string", "The ≤600-char reason, recorded on the release"),
                ]),
            tool("relay_limit_resume",
                "End a quota pause early. Heartbeats never end it; the sweeper ends it at resumes_at. Answers resumed true|false.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                ],
                &[]),
            tool("relay_get_queue",
                "Read the crew's claim queue (read-only): floating reviews, ready tasks, claim-early tasks with their unmet dependencies. Reading never claims.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                ],
                &[]),
            tool("relay_report_task",
                "Report a work or rework turn: a full report floats the task on the review queue and frees your lane (any other lane claims the review); 409 relay_upstream_deps_unmet while a dependency is not done. partial:true records progress without moving.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                ],
                &[
                    ("task_id", "string", "Task uuid"),
                    ("phase", "string", "analysis | tests | impl | docs | mockup"),
                    ("round", "integer", "Must be the task's current round"),
                    ("partial", "boolean", "Progress only: stays working, no reviewer picked"),
                    ("summary", "object", "{changed, look_at?, flags?} — the turn summary; changed is ≤600 chars (422 above), the full text rides report_md"),
                    ("report_md", "string", "The full report markdown"),
                    ("base", "string", "Base ref the turn builds on"),
                    ("branch", "string", "Branch the turn lives on"),
                    ("commits", "array", "Commit shas the turn produced"),
                    ("files", "array", "[{path, added, removed}]"),
                    ("gates", "array", "[{cmd, exit, counts?}]"),
                    ("telemetry", "object", "Turn telemetry (tokens_*, started/ended_at, subagents, …)"),
                ]),
            tool("relay_submit_review",
                "Review a report you claimed (relay_claim_next / relay_claim_review): approved hands the task to the broker's merge gate when it names a branch in a gated run (done at once with nothing to merge); changes_requested sends it back and bumps the round.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("task_id", "string", "Task uuid"),
                    ("verdict", "string", "approved | changes_requested"),
                    ("summary", "string", "The ≤600-char verdict summary"),
                ],
                &[
                    ("findings", "array", "[{severity, class, text, file?, line?}] (class must exist)"),
                    ("probes", "integer", "How many probes the review ran"),
                    ("telemetry", "object", "Review telemetry"),
                ]),
            tool("relay_ask_decision",
                "Ask a decision of the person or a lane, blocking tasks until it answers (their states are remembered). Send options (buttons) or response (a form), never both. A response is {schema, layout?}: one object schema of 1-12 string/number/integer/boolean/array properties with enum (pick one), required, minimum/maximum, maxLength (≤600; ≤4000 with x-multiline: true, long text) and pattern (Rust regex, no (?, no \\w \\d \\s \\b; use [0-9] or \\p{L}); an array is pick-several: items {type: string, enum} and optional uniqueItems: true; anything else (format, minItems, nested objects) is refused with 422. Fields show in the order layout lists them; without a layout, in the order properties lists them.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("question", "string", "The ≤600-char question"),
                    ("asked_of", "string", "\"person\" or a lane uuid"),
                ],
                &[
                    ("options", "array", "[{id, label, detail?}] — buttons; or send response"),
                    ("response", "object", "{schema, layout?} — a form (the subset above); or send options"),
                    ("task_id", "string", "Task uuid the question belongs to"),
                    ("context", "string", "Extra context for the decider"),
                    ("recommended", "string", "Recommended option id (must name an option)"),
                    ("blocks", "array", "Task uuids this decision blocks"),
                ]),
            tool("relay_answer_decision",
                "Answer a decision asked of this lane: records the pick (option) or the form's values, and resumes what the ask blocked. The daemon checks values against the decision's schema before storing.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("decision_id", "string", "Decision uuid"),
                ],
                &[
                    ("option", "string", "Chosen option id, for an options decision"),
                    ("values", "object", "Values keyed by property name, for a form decision"),
                    ("note", "string", "The ≤600-char answer note"),
                ]),
            tool("relay_send_message",
                "Message the crew: the addressed lane, the coordinator, everyone, or the person. Lanes omit surface (the daemon sets lane).",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("to", "object", "{kind: coordinator|lane|everyone|person, lane_id?}"),
                    ("text", "string", "The ≤600-char message text (422 above) — split a longer message into numbered parts"),
                ],
                &[
                    ("task_id", "string", "Task uuid the message belongs to"),
                    ("surface", "string", "Forwarded verbatim when given (the daemon validates); omit it"),
                ]),
            tool("relay_plan_item",
                "Plan a queue item (or a manual title) into an unassigned task. Coordinator only.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                ],
                &[
                    ("item_id", "string", "Queue item uuid (moves it to planned)"),
                    ("title", "string", "Task title (manual plans must name it)"),
                    ("phase", "string", "analysis | tests | impl | docs | mockup"),
                    ("repo_key", "string", "Task repository — required unless item_id names an item with one; explicit null/empty is rejected (422)"),
                    ("workspace_id", "string", "Task workspace uuid"),
                ]),
            tool("relay_assign_task",
                "Hand a task to a lane: the authoritative hand-off (title/phase/brief/acceptance/paths), frozen into the brief. Coordinator only. lane_id is the calling coordinator, to_lane the assignee.",
                &[
                    ("lane_id", "string", "The calling coordinator's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("task_id", "string", "Task uuid"),
                    ("to_lane", "string", "Assignee lane uuid"),
                    ("title", "string", "Task title"),
                    ("phase", "string", "analysis | tests | impl | docs | mockup"),
                    ("brief", "object", "{summary, docs[]} — the frozen hand-off. summary is ≤600 chars (422 above): keep it slim and put the detail in docs[] files"),
                ],
                &[
                    ("ticket", "object", "{provider, key, url?}"),
                    ("tags", "array", "Hand-off tags (manual tasks only)"),
                    ("acceptance", "array", "Acceptance lines"),
                    ("owned_paths", "array", "Owned path globs"),
                    ("deps", "array", "Task uuids this one waits on"),
                    ("resources", "array", "Named resources (item 3 leases them)"),
                    ("lane_title", "string", "Sets the assignee's objective"),
                ]),
            tool("relay_merge_task",
                "Merge an approved task: stamps completion, records the merge. Coordinator only.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("task_id", "string", "Task uuid"),
                    ("into", "string", "Where it merged"),
                    ("note", "string", "The ≤600-char merge note"),
                ],
                &[
                    ("commits", "array", "Merged shas (empty means nothing to merge)"),
                    ("gates", "array", "[{cmd, exit, counts?}] re-run on the merged tree"),
                ]),
            tool("relay_cancel_task",
                "Cancel a task the crew no longer needs: unassigned work, or a task whose holder is gone. A live holder is a 409; cancelled tasks never re-offer. Coordinator only.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("task_id", "string", "Task uuid"),
                ],
                &[]),
            tool("relay_handover_task",
                "Pull a working/in_review/rework task off its holder onto another lane: the task lands assigned with a fresh round, the brief frozen from the prior brief plus a handoff note. Interrupted stays the sweeper's job; a dead, foreign, busy, or reviewing destination is a 409. Coordinator only.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("task_id", "string", "Task uuid"),
                    ("to_lane", "string", "Destination lane uuid (live lease, same crew, not the reviewer)"),
                ],
                &[
                    ("note", "string", "The ≤600-char handoff note (else the move itself)"),
                ]),
            tool("relay_post_step",
                "Post a checklist-step update on the held task: open → done, or skipped with a reason. Done/skipped never reopen. Working/rework turns only; holder only.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("task_id", "string", "Task uuid"),
                    ("key", "string", "Step key, stable within the task (upserts by this)"),
                    ("title", "string", "Step title, ≤600 chars"),
                    ("state", "string", "open | done | skipped"),
                ],
                &[
                    ("reason", "string", "Required on skipped, forbidden elsewhere; ≤600 chars"),
                ]),
            tool("relay_limit_pause",
                "Report quota exhaustion: the lane pauses (daily/weekly/other, with the warning's resume time when known) while its lease stays live; the sweep suspends its held task for re-offer elsewhere without expiring the lane. Beating at or past resumes_at resumes.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("scope", "string", "Which quota ran out: daily, weekly, or other"),
                ],
                &[
                    ("resumes_at", "string", "Quota-reset instant, RFC 3339 (null/unknown: any beat resumes)"),
                    ("note", "string", "The ≤600-char note on the pause"),
                ]),
            tool("relay_close_crew",
                "Close the crew when no other lane holds a live lease (the caller unregisters after). Lanes with no live lease do not block: close releases them (their held task is interrupted) and names them in `released`. Closed crews refuse register/reregister/plan/assign. Coordinator only.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("crew_id", "string", "Crew uuid"),
                ],
                &[]),
            tool("relay_request_resource",
                "Request a machine-wide resource slot (rust-build, e2e): grants when free and the floors pass, queues behind the holder, refuses below the floors.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("resource", "string", "The slot to request"),
                ],
                &[]),
            tool("relay_release_resource",
                "Release a held resource slot; the next queued waiter auto-grants. Holder only.",
                &[
                    ("lane_id", "string", "The lane's uuid"),
                    ("lane_token", "string", "The register-minted token"),
                    ("resource", "string", "The slot to release"),
                ],
                &[]),
        ]
    })
}

pub fn tool(
    name: &str,
    description: &str,
    required: &[(&str, &str, &str)],
    optional: &[(&str, &str, &str)],
) -> Value {
    let mut properties = serde_json::Map::new();
    let mut req_names = Vec::new();

    for (pname, ptype, pdesc) in required {
        properties.insert(pname.to_string(), json!({"type": ptype, "description": pdesc}));
        req_names.push(pname.to_string());
    }
    for (pname, ptype, pdesc) in optional {
        properties.insert(pname.to_string(), json!({"type": ptype, "description": pdesc}));
    }

    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": req_names,
        }
    })
}

/// Pure: build the params object forwarded to the daemon's `/api/mcp/call`.
/// Forwards every caller arg, injects the resolved `repoId`, derives the search
/// term (`query` → else `name` → else `pattern`) and mirrors it to both `query`
/// and `q` (different daemon handlers read different keys), and renames
/// `pattern` → `tag` (the daemon's tag-filter key).
pub fn build_daemon_params(args: &Value, repo_id: &str) -> Value {
    let query =
        args["query"].as_str().or(args["name"].as_str()).or(args["pattern"].as_str()).unwrap_or("");

    let mut daemon_params = args.clone();
    if let Some(obj) = daemon_params.as_object_mut() {
        obj.insert("repoId".into(), json!(repo_id));
        obj.insert("query".into(), json!(query));
        if let Some(pattern) = obj.remove("pattern") {
            obj.insert("tag".into(), pattern);
        }
        obj.insert("q".into(), json!(query));
    }
    daemon_params
}

/// Pure: pick the query param the daemon's `GET /api/knowledge/context`
/// accepts for the resolved workspace. An explicit `workspace_id` (a UUID the
/// caller passed) is forwarded as `workspace_id`; otherwise the resolved workspace
/// **name** is sent as `workspace` (the daemon resolves names → UUIDs, mirroring
/// `get_commands`). Returns `None` when neither is known.
///
/// The original bug lived here: the name was sent as `workspace_id`, which the
/// daemon's uuid-only handler rejected with HTTP 400.
pub fn context_workspace_param<'a>(
    explicit_pid: &'a str,
    repo_id: &'a str,
) -> Option<(&'static str, &'a str)> {
    if !explicit_pid.is_empty() {
        Some(("workspace_id", explicit_pid))
    } else if !repo_id.is_empty() {
        Some(("workspace", repo_id))
    } else {
        None
    }
}

/// Pure: pick the query param the daemon's `GET /api/knowledge/rules` accepts.
/// Prefer the cwd-matched folder's abs_path (`folder`) — exact even when
/// same-named repos merged into one workspace (#541). Fall back to the resolved
/// workspace **name** (`workspace`) when there was no cwd match (pin / explicit
/// name); fall back to `folder=<cwd>` only when nothing resolved at all. The
/// original bug always sent the MCP process's own `cwd`, which is not the repo
/// path.
pub fn rules_query_param<'a>(
    repo_id: &'a str,
    cwd: &'a str,
    cwd_folder: &'a str,
) -> (&'static str, &'a str) {
    if !cwd_folder.is_empty() {
        ("folder", cwd_folder)
    } else if !repo_id.is_empty() {
        ("workspace", repo_id)
    } else {
        ("folder", cwd)
    }
}

/// Pure: map an MCP tool name to the daemon's internal tool name. Most pass
/// through unchanged; `get_patterns` is the daemon's `get_file_tags`.
pub fn map_daemon_tool(tool_name: &str) -> &str {
    match tool_name {
        "get_patterns" => "get_file_tags",
        other => other,
    }
}

// ── Active-workspace pin (in-memory, session-scoped) ───────────────────────────
//
// The MCP server process's cwd is fixed at launch and is usually NOT the repo,
// so cwd-based resolution can say "no workspace resolved". `use_workspace` sets an
// IN-MEMORY pin (`ACTIVE_PIN` in the binary) so a chosen workspace survives across
// every subsequent tool call regardless of cwd; the default resolver
// (`resolve_default_workspace`) consults it after an explicit `workspace=` arg and
// cwd. The pin is NOT persisted to a file — it lives only for this session (the
// MCP is one stdio process per session), so it can never leak across
// sessions/repos: the #109 stale-pin misroute is unrepresentable by design.

/// The pinned active workspace (`{id, name}`), held in memory for the session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveWorkspace {
    pub id: String,
    pub name: String,
}

/// The default-workspace decision for a workspace-scoped tool (no explicit `workspace=`).
#[derive(Debug, Clone, PartialEq)]
pub enum WorkspaceResolution {
    /// A workspace was chosen. `source` is how it was picked (`"explicit"` | `"cwd"` | `"pin"`);
    /// `note` carries a stale-pin warning when a resolved cwd overrode a *conflicting* pin —
    /// surfaced to the caller so a mis-resolution is never silent.
    Resolved { name: String, source: &'static str, note: Option<String> },
    /// No explicit arg, no cwd match, no pin — the caller must name the workspace.
    Unresolved,
}

/// Pure: choose the default workspace for a workspace-scoped tool. Precedence:
///   1. **explicit** — a non-empty `workspace=` arg (strongest; a per-call override).
///   2. **cwd** — the workspace the WORKING DIR resolves to. This **beats the session `pin`** when
///      they disagree: being *in* a repo is the strongest current signal. (The pin is now an
///      in-memory *session* value, so it can no longer be *stale across sessions*; respecting cwd
///      on a conflict still keeps a mid-session `use_workspace` from masking the repo you're in.)
///      The override is carried in `note`, never applied silently.
///   3. **pin** — the fallback when the cwd resolves nothing (e.g. launched from a container dir
///      that is not itself a workspace); this is what `use_workspace` exists for.
///   4. otherwise **Unresolved** — the caller must pass `workspace=` or run `use_workspace`.
pub fn resolve_default_workspace(
    explicit: Option<&str>,
    pin: Option<&ActiveWorkspace>,
    cwd_name: &str,
) -> WorkspaceResolution {
    if let Some(e) = explicit.filter(|s| !s.is_empty()) {
        return WorkspaceResolution::Resolved {
            name: e.to_string(),
            source: "explicit",
            note: None,
        };
    }
    let cwd = (!cwd_name.trim().is_empty()).then_some(cwd_name);
    let pin_name = pin.map(|p| p.name.as_str()).filter(|n| !n.is_empty());
    match (cwd, pin_name) {
        (Some(c), Some(p)) if c != p => WorkspaceResolution::Resolved {
            name: c.to_string(),
            source: "cwd",
            note: Some(format!(
                "working dir resolves to '{c}' but the pinned workspace is '{p}' — using '{c}'. \
                 Run use_workspace to update the pin, or pass workspace= to override."
            )),
        },
        (Some(c), _) => {
            WorkspaceResolution::Resolved { name: c.to_string(), source: "cwd", note: None }
        }
        (None, Some(p)) => {
            WorkspaceResolution::Resolved { name: p.to_string(), source: "pin", note: None }
        }
        (None, None) => WorkspaceResolution::Unresolved,
    }
}

/// Pure: find the workspace row matching `hint` among `/api/workspaces` rows.
/// Matching order:
///   1. Exact `id` (UUID) match
///   2. Exact `name` match (case-insensitive)
///   3. Partial `name` match (`contains`, case-insensitive)
///
/// Shared by the name-only [`resolve_workspace_in`] and the `{id,name}`
/// [`resolve_active_workspace_in`] so the match order is defined exactly once.
fn find_workspace<'a>(workspaces: &'a [Value], hint: &str) -> Option<&'a Value> {
    let hint_lower = hint.to_lowercase();

    // 1. Exact id match
    if let Some(p) = workspaces.iter().find(|p| p["id"].as_str() == Some(hint)) {
        return Some(p);
    }
    // 2. Exact name match (case-insensitive)
    if let Some(p) = workspaces
        .iter()
        .find(|p| p["name"].as_str().map(|n| n.to_lowercase()) == Some(hint_lower.clone()))
    {
        return Some(p);
    }
    // 3. Partial name match
    workspaces
        .iter()
        .find(|p| p["name"].as_str().map(|n| n.to_lowercase().contains(&hint_lower)) == Some(true))
}

/// Pure function: resolve a workspace hint to a workspace **name** from a slice of
/// `/api/workspaces` rows (see [`find_workspace`] for the match order). Returns
/// `None` when nothing matches.
pub fn resolve_workspace_in(workspaces: &[Value], hint: &str) -> Option<String> {
    find_workspace(workspaces, hint).and_then(|p| p["name"].as_str().map(str::to_string))
}

/// Pure function: resolve a hint to the matching workspace's `{id, name}` — what
/// `use_workspace` pins. Same match order as [`resolve_workspace_in`]. Returns
/// `None` when nothing matches or the row has no `name`.
pub fn resolve_active_workspace_in(workspaces: &[Value], hint: &str) -> Option<ActiveWorkspace> {
    let p = find_workspace(workspaces, hint)?;
    let name = p["name"].as_str()?.to_string();
    let id = p["id"].as_str().unwrap_or_default().to_string();
    Some(ActiveWorkspace { id, name })
}

/// Pure function: resolve a workspace (name, folder) from `cwd` by matching
/// against each workspace's `folders[].abs_path` (repo roots only — the
/// daemon's `?folders=roots` list). The folder is the matched root's abs_path;
/// "" when the cwd matched no single folder. #541 needs BOTH: rules resolve
/// per folder, and the workspace NAME is ambiguous once same-named repos have
/// merged into one workspace — the folder is exact.
pub fn resolve_cwd_match_in(workspaces: &[Value], cwd: &str) -> (String, String) {
    let mut best_name = String::default();
    let mut best_folder = String::default();
    let mut best_len = 0usize;

    for p in workspaces {
        if let Some(folders) = p["folders"].as_array() {
            for folder in folders {
                if let Some(abs_path) = folder["abs_path"].as_str()
                    && cwd.starts_with(abs_path)
                    && abs_path.len() > best_len
                {
                    best_len = abs_path.len();
                    best_name = p["name"].as_str().unwrap_or("").to_string();
                    best_folder = abs_path.to_string();
                }
            }
        }
    }

    // #109: cwd sits ABOVE the repos (a container/parent dir) → no prefix match.
    // If EXACTLY ONE registered repo is under cwd, that's unambiguous → pick it.
    // If several are, it's genuinely ambiguous → leave empty so the caller falls
    // back to the pin / an explicit workspace= (never guess a wrong workspace).
    // The folder follows the same rule at FOLDER grain: one workspace with two
    // folders under cwd still resolves the NAME while the folder stays empty.
    if best_name.is_empty() && !cwd.trim().is_empty() {
        let prefix = if cwd.ends_with('/') { cwd.to_string() } else { format!("{cwd}/") };
        let mut under: Vec<String> = workspaces
            .iter()
            .filter(|p| {
                p["folders"].as_array().is_some_and(|fs| {
                    fs.iter()
                        .any(|f| f["abs_path"].as_str().is_some_and(|a| a.starts_with(&prefix)))
                })
            })
            .filter_map(|p| p["name"].as_str().map(str::to_string))
            .collect();
        under.sort_unstable();
        under.dedup();
        if under.len() == 1 {
            best_name = under.remove(0);
        }
        let mut under_folders: Vec<String> = workspaces
            .iter()
            .filter_map(|p| p["folders"].as_array())
            .flat_map(|fs| fs.iter().filter_map(|f| f["abs_path"].as_str()))
            .filter(|a| a.starts_with(&prefix))
            .map(str::to_string)
            .collect();
        under_folders.sort_unstable();
        under_folders.dedup();
        if under_folders.len() == 1 {
            best_folder = under_folders.remove(0);
        }
    }

    (best_name, best_folder)
}

/// Pure function: resolve a workspace name from `cwd` (see
/// [`resolve_cwd_match_in`]). Returns "" if no match.
pub fn resolve_from_cwd_in(workspaces: &[Value], cwd: &str) -> String {
    resolve_cwd_match_in(workspaces, cwd).0
}

/// Pure function: resolve the cwd-matched repo-root folder's abs_path (see
/// [`resolve_cwd_match_in`]). Returns "" if no single folder matched.
pub fn resolve_folder_from_cwd_in(workspaces: &[Value], cwd: &str) -> String {
    resolve_cwd_match_in(workspaces, cwd).1
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Vec<serde_json::Value> {
        vec![json!({
            "id": "11111111-1111-1111-1111-111111111111",
            "name": "sensei",
            "folders": [
                {"abs_path": "/Users/x/dev/sensei", "name": "sensei"},
                {"abs_path": "/Users/x/dev/sensei/crates/senseid", "name": "senseid"}
            ]
        })]
    }

    #[test]
    fn resolve_workspace_matches_by_name_not_empty() {
        assert_eq!(resolve_workspace_in(&sample(), "sensei"), Some("sensei".into()));
        assert_eq!(resolve_workspace_in(&sample(), "SENSEI"), Some("sensei".into()));
        assert_eq!(resolve_workspace_in(&sample(), "sens"), Some("sensei".into())); // partial
        assert_eq!(
            resolve_workspace_in(&sample(), "11111111-1111-1111-1111-111111111111"),
            Some("sensei".into())
        ); // by id
        assert_eq!(resolve_workspace_in(&sample(), "nope"), None);
    }

    #[test]
    fn resolve_from_cwd_matches_longest_folder_prefix() {
        // deeper path → senseid folder wins, but both belong to same workspace "sensei"
        assert_eq!(
            resolve_from_cwd_in(&sample(), "/Users/x/dev/sensei/crates/senseid/src"),
            "sensei".to_string()
        );
        assert_eq!(resolve_from_cwd_in(&sample(), "/elsewhere/other"), "".to_string());
    }

    #[test]
    fn resolve_from_cwd_auto_picks_single_repo_under_parent_else_ambiguous() {
        // #109: cwd is the PARENT of exactly one repo → unambiguous → auto-pick it.
        let one = vec![
            json!({"id":"a","name":"only","folders":[{"abs_path":"/wrap/only","name":"only"}]}),
        ];
        assert_eq!(resolve_from_cwd_in(&one, "/wrap"), "only", "single repo under cwd → auto-pick");
        // Deep cwd INSIDE the repo still resolves via longest-prefix (unchanged).
        assert_eq!(resolve_from_cwd_in(&one, "/wrap/only/src"), "only");
        // cwd is the parent of MANY repos → genuinely ambiguous → empty (never guess).
        let many = vec![
            json!({"id":"a","name":"one","folders":[{"abs_path":"/wrap/one"}]}),
            json!({"id":"b","name":"two","folders":[{"abs_path":"/wrap/two"}]}),
        ];
        assert_eq!(
            resolve_from_cwd_in(&many, "/wrap"),
            "",
            "ambiguous parent → no guess (pass workspace=/pin)"
        );
    }

    #[test]
    fn resolve_workspace_exact_name_wins_over_partial() {
        let workspaces = vec![
            json!({ "id": "a", "name": "sensei-web", "folders": [] }),
            json!({ "id": "b", "name": "sensei",     "folders": [] }),
        ];
        // Exact "sensei" must return "sensei", not the partial-matching "sensei-web".
        assert_eq!(resolve_workspace_in(&workspaces, "sensei"), Some("sensei".into()));
    }

    #[test]
    fn resolve_from_cwd_no_folders_is_empty() {
        let workspaces = vec![json!({ "id": "a", "name": "x" })]; // no folders key
        assert_eq!(resolve_from_cwd_in(&workspaces, "/anywhere"), "".to_string());
    }

    #[test]
    fn resolve_from_cwd_with_root_folders_only() {
        // The daemon now sends only repo-root folders (kind git|standalone) on
        // the `?under=` find_workspaces path — the nested `kind:'folder'`
        // descendants (e.g. `.../crates/senseid`) are dropped to stay under the
        // MCP client's token cap. cwd→workspace resolution must still work off the
        // repo root alone: a deep cwd `starts_with` the root, so longest-prefix
        // still lands the workspace.
        let workspaces = vec![json!({
            "id": "11111111-1111-1111-1111-111111111111",
            "name": "sensei",
            // Only the repo root — NO descendant folder rows.
            "folders": [
                {"abs_path": "/Users/x/dev/sensei", "kind": "git", "name": "sensei"}
            ]
        })];
        assert_eq!(
            resolve_from_cwd_in(&workspaces, "/Users/x/dev/sensei/crates/senseid/src/api"),
            "sensei".to_string(),
            "a deep cwd must still resolve to the workspace via its repo-root folder alone",
        );
        assert_eq!(
            resolve_from_cwd_in(&workspaces, "/Users/x/dev/sensei"),
            "sensei".to_string(),
            "the repo root itself must resolve",
        );
        assert_eq!(
            resolve_from_cwd_in(&workspaces, "/Users/x/dev/other"),
            "".to_string(),
            "a cwd outside the root must not resolve",
        );
    }

    #[test]
    fn resolve_folder_from_cwd_returns_the_matched_root() {
        // #541: the daemon resolves rules per FOLDER, so the MCP must forward
        // the matched root's abs_path — not just the workspace name (which is
        // ambiguous when same-named repos merged into one workspace).
        let workspaces = vec![json!({
            "id": "11111111-1111-1111-1111-111111111111",
            "name": "sensei",
            "folders": [
                {"abs_path": "/Users/x/dev/sensei", "kind": "git", "name": "sensei"}
            ]
        })];
        assert_eq!(
            resolve_folder_from_cwd_in(&workspaces, "/Users/x/dev/sensei/crates/senseid/src/api"),
            "/Users/x/dev/sensei".to_string(),
            "a deep cwd resolves to its repo-root folder",
        );
        assert_eq!(
            resolve_folder_from_cwd_in(&workspaces, "/Users/x/dev/sensei"),
            "/Users/x/dev/sensei".to_string(),
            "the repo root itself resolves",
        );
        assert_eq!(
            resolve_folder_from_cwd_in(&workspaces, "/Users/x/dev/other"),
            "".to_string(),
            "a cwd outside every root matches no folder",
        );
        let no_folders = vec![json!({ "id": "a", "name": "x" })];
        assert_eq!(
            resolve_folder_from_cwd_in(&no_folders, "/anywhere"),
            "".to_string(),
            "a workspace with no folders matches no folder",
        );
    }

    #[test]
    fn resolve_folder_from_cwd_auto_picks_single_repo_under_parent() {
        // #109 meets #541: cwd is the PARENT of exactly one repo → that repo's
        // abs_path (never the cwd itself — the parent is not an indexed folder).
        let one = vec![
            json!({"id":"a","name":"only","folders":[{"abs_path":"/wrap/only","name":"only"}]}),
        ];
        assert_eq!(resolve_folder_from_cwd_in(&one, "/wrap"), "/wrap/only");
        // Ambiguous parent (several repos under cwd) → no folder (never guess).
        let many = vec![
            json!({"id":"a","name":"one","folders":[{"abs_path":"/wrap/one"}]}),
            json!({"id":"b","name":"two","folders":[{"abs_path":"/wrap/two"}]}),
        ];
        assert_eq!(resolve_folder_from_cwd_in(&many, "/wrap"), "");
        // One workspace but TWO folders under cwd: the NAME still resolves (the
        // #109 contract) while the folder stays empty (ambiguous).
        let two_folders = vec![json!({"id":"a","name":"only","folders":[
            {"abs_path":"/wrap/first"}, {"abs_path":"/wrap/second"}
        ]})];
        assert_eq!(resolve_from_cwd_in(&two_folders, "/wrap"), "only");
        assert_eq!(
            resolve_folder_from_cwd_in(&two_folders, "/wrap"),
            "",
            "two folders under cwd → folder ambiguous even though the name resolves",
        );
    }

    // ── MCP↔daemon seam: the knowledge params the proxy sends ─────────────
    // These pin the request SHAPE that the (fixed) daemon accepts. They go RED
    // on the original bug, which sent the workspace NAME as `workspace_id` (context)
    // and the process `cwd` as `folder` (rules).

    #[test]
    fn context_param_sends_workspace_name_not_workspace_id() {
        // Resolved-from-cwd/hint: `repo_id` is a NAME → send it as `workspace`
        // (the daemon resolves names). Sending it as the id was the bug.
        assert_eq!(context_workspace_param("", "sensei"), Some(("workspace", "sensei")));
        // An explicit uuid passes straight through as `workspace_id`.
        assert_eq!(
            context_workspace_param("11111111-1111-1111-1111-111111111111", "sensei"),
            Some(("workspace_id", "11111111-1111-1111-1111-111111111111")),
        );
        // Nothing resolved → caller returns a "no workspace" error.
        assert_eq!(context_workspace_param("", ""), None);
    }

    #[test]
    fn rules_param_prefers_cwd_folder_then_workspace_name() {
        // #541: the cwd matched a folder → send its abs_path, even when a
        // workspace name also resolved (the name is ambiguous across merged
        // same-named repos; the folder is exact).
        assert_eq!(
            rules_query_param("sensei", "/mcp/proc/cwd", "/repo/sensei"),
            ("folder", "/repo/sensei")
        );
        // No cwd match (pin / explicit name) → the workspace NAME.
        assert_eq!(rules_query_param("sensei", "/mcp/proc/cwd", ""), ("workspace", "sensei"));
        // Fall back to folder=cwd ONLY when nothing resolved at all.
        assert_eq!(rules_query_param("", "/mcp/proc/cwd", ""), ("folder", "/mcp/proc/cwd"));
    }

    // ── Tool catalog contract ────────────────────────────────────────────

    /// Every tool the daemon's mcp_call_tool / direct endpoints dispatch on.
    /// Keep in sync with handle_list_tools — a missing entry means the tool is
    /// advertised but untested, an extra entry means it's tested but unadvertised.
    const EXPECTED_TOOLS: &[&str] = &[
        "search",
        "context_pack",
        "get_callers",
        "get_callees",
        "get_impact",
        "get_workspace_summary",
        "get_lib_docs",
        "search_lib_docs",
        "list_library_skills",
        "get_library_skill",
        "list_library_agents",
        "get_communities",
        "get_patterns",
        "list_workspaces",
        "find_workspaces",
        "get_user_for_workspace",
        "set_stance",
        "use_workspace",
        "use_checkout",
        "create_session",
        "update_session",
        "add_library",
        "update_phase",
        "get_workflow_state",
        "match_pattern",
        "get_pattern_for",
        "get_duplicates",
        "get_workspace_conventions",
        "resolve_risk_class",
        "get_rules",
        "get_commands",
        "infer",
        "embed",
        "gateway_status",
        "consensus",
        "generate_image",
        "log_event",
        "propose_memory",
        "save_memory",
        "promote_memory",
        "share_memory",
        "report_memory_use",
        "report_learning",
        "accept_proposal",
        "reject_proposal",
        "record_outcome",
        "get_layered_context",
        "plan",
        "run_checkers",
        "start_run",
        "run_status",
        "pause_run",
        "recommend_playbook",
        "get_intake_guide",
        "register_plan",
        "update_task_status",
        "report_run_outcome",
        "get_pending_nudges",
        "list_playbook_rule_proposals",
        "accept_playbook_rule",
        "get_ticket",
        "relay_register",
        "relay_heartbeat",
        "relay_reregister",
        "relay_unregister",
        "relay_get_tasks",
        "relay_wait_for_task",
        "relay_report_task",
        "relay_submit_review",
        "relay_ask_decision",
        "relay_answer_decision",
        "relay_send_message",
        "relay_plan_item",
        "relay_assign_task",
        "relay_merge_task",
        "relay_request_resource",
        "relay_release_resource",
        "relay_cancel_task",
        "relay_close_crew",
        // F1: force-handover.
        "relay_handover_task",
        // F8: step progress.
        "relay_post_step",
        "relay_limit_pause",
        // Queue cutover: the claim loop.
        "relay_claim_next",
        "relay_claim_task",
        "relay_claim_review",
        "relay_checkpoint_task",
        "relay_release_task",
        "relay_limit_resume",
        "relay_get_queue",
    ];

    fn tools() -> Vec<Value> {
        handle_list_tools()["tools"].as_array().unwrap().clone()
    }

    #[test]
    fn tools_map_to_modules() {
        assert_eq!(super::tool_module("relay_claim_task"), Some("relay"));
        assert_eq!(super::tool_module("start_run"), Some("runs-planning"));
        assert_eq!(super::tool_module("recommend_playbook"), Some("runs-planning"));
        assert_eq!(super::tool_module("search"), Some("code-intelligence"));
        assert_eq!(super::tool_module("get_rules"), Some("governance-scopes"));
        assert_eq!(super::tool_module("relay_bogus_tool"), Some("relay"));
        assert_eq!(super::tool_module("definitely_not_a_tool"), None);
    }

    #[test]
    fn every_listed_tool_has_a_module() {
        for t in tools() {
            let name = t["name"].as_str().unwrap();
            assert!(super::tool_module(name).is_some(), "unmapped tool: {name}");
        }
    }

    #[test]
    fn listing_hides_off_module_tools() {
        use sensei_foundation::toggles::{ModuleState, ToggleManifest};
        let manifest = ToggleManifest {
            release: "v1".to_string(),
            modules: [("relay".to_string(), ModuleState { state: "off".to_string() })]
                .into_iter()
                .collect(),
        };
        let listed = super::handle_list_tools_with(&manifest);
        let names: Vec<&str> =
            listed["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
        assert!(!names.contains(&"relay_claim_task"));
        // Runs are the host's (runs-planning): turning relay off leaves them listed.
        assert!(names.contains(&"start_run"));
        assert!(names.contains(&"search"));
    }
    fn tool_named<'a>(ts: &'a [Value], name: &str) -> &'a Value {
        ts.iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("tool '{name}' not in catalog"))
    }

    #[test]
    fn catalog_exposes_exactly_the_expected_tools() {
        let ts = tools();
        let mut names: Vec<&str> = ts.iter().filter_map(|t| t["name"].as_str()).collect();
        for expected in EXPECTED_TOOLS {
            assert!(names.contains(expected), "catalog missing tool: {expected}");
        }
        // No duplicates, and nothing advertised that isn't in the expected set.
        names.sort();
        let mut deduped = names.clone();
        deduped.dedup();
        assert_eq!(deduped.len(), names.len(), "duplicate tool names in catalog");
        for name in &names {
            assert!(EXPECTED_TOOLS.contains(name), "undeclared tool advertised: {name}");
        }
    }

    /// #307 R3c (D12): sensei's grouping is a workspace. No tool is named for a
    /// "project", takes a `project` argument, or describes itself in that word.
    #[test]
    fn no_tool_says_project() {
        for t in tools() {
            let name = t["name"].as_str().unwrap_or("");
            assert!(!name.contains("project"), "tool name says project: {name}");
            let desc = t["description"].as_str().unwrap_or("").to_lowercase();
            assert!(!desc.contains("project"), "{name}'s description says project: {desc}");
            for (arg, schema) in t["inputSchema"]["properties"].as_object().unwrap() {
                assert!(!arg.contains("project"), "{name} takes a `{arg}` argument");
                let arg_desc = schema["description"].as_str().unwrap_or("").to_lowercase();
                assert!(!arg_desc.contains("project"), "{name}.{arg} says project: {arg_desc}");
            }
        }
    }

    #[test]
    fn every_tool_has_a_well_formed_schema() {
        for t in tools() {
            let name = t["name"].as_str().unwrap_or("");
            assert!(!name.is_empty(), "a tool is missing its name");
            assert!(
                t["description"].as_str().map(|d| d.len() > 10).unwrap_or(false),
                "{name}: description missing or too short"
            );
            assert_eq!(t["inputSchema"]["type"], "object", "{name}: schema not an object");
            assert!(t["inputSchema"]["properties"].is_object(), "{name}: no properties map");
            let required = t["inputSchema"]["required"]
                .as_array()
                .unwrap_or_else(|| panic!("{name}: required is not an array"));
            // Every required param must also be declared in properties.
            for r in required {
                let rn = r.as_str().unwrap();
                assert!(
                    t["inputSchema"]["properties"][rn].is_object(),
                    "{name}: required param '{rn}' absent from properties"
                );
            }
        }
    }

    #[test]
    fn lib_docs_tools_declare_their_documented_params() {
        let ts = tools();
        let gld = tool_named(&ts, "get_lib_docs");
        assert_eq!(gld["inputSchema"]["required"], json!(["name"]), "get_lib_docs requires name");
        assert!(
            gld["inputSchema"]["properties"]["component"].is_object(),
            "get_lib_docs must offer an optional 'component'"
        );
        let sld = tool_named(&ts, "search_lib_docs");
        assert_eq!(
            sld["inputSchema"]["required"],
            json!(["query"]),
            "search_lib_docs requires query"
        );
    }

    #[test]
    fn update_session_requires_session_id_and_outcome() {
        let ts = tools();
        let req = tool_named(&ts, "update_session")["inputSchema"]["required"].clone();
        assert_eq!(req, json!(["sessionId", "outcome"]));
    }

    /// A call missing an argument its tool declares required is refused with
    /// the names it lacks — never sent on as an empty value. `list_library_skills`
    /// without `name` asked the daemon for `/api/libs//skills` and answered `[]`,
    /// an empty list that reads as "this library provides nothing".
    #[test]
    fn a_call_missing_a_required_argument_names_what_it_lacks() {
        assert_eq!(missing_required("list_library_skills", &json!({})), vec!["name"]);
        assert_eq!(missing_required("list_library_skills", &json!({"name": ""})), vec!["name"]);
        assert_eq!(missing_required("list_library_skills", &json!({"name": null})), vec!["name"]);
        assert!(missing_required("list_library_skills", &json!({"name": "dbd"})).is_empty());
        assert_eq!(missing_required("get_library_skill", &json!({"name": "dbd"})), vec!["focus"]);
        assert!(missing_required("list_workspaces", &json!({})).is_empty(), "nothing required");
        assert!(missing_required("no_such_tool", &json!({})).is_empty());
    }

    #[test]
    fn tool_helper_lists_only_required_in_required_array() {
        let t = tool(
            "demo",
            "a demo tool description",
            &[("a", "string", "the a")],
            &[("b", "string", "the b")],
        );
        assert_eq!(t["name"], "demo");
        assert_eq!(t["inputSchema"]["properties"]["a"]["type"], "string");
        assert_eq!(t["inputSchema"]["properties"]["b"]["type"], "string");
        assert_eq!(t["inputSchema"]["required"], json!(["a"]), "optional must not be required");
    }

    #[test]
    fn initialize_reports_protocol_and_server_info() {
        let init = handle_initialize();
        assert_eq!(init["protocolVersion"], "2024-11-05");
        assert_eq!(init["serverInfo"]["name"], "sensei");
        assert!(init["capabilities"]["tools"].is_object());
    }

    // ── Daemon param building ────────────────────────────────────────────

    #[test]
    fn build_daemon_params_injects_repo_id_and_mirrors_query() {
        let p = build_daemon_params(&json!({ "query": "foo" }), "my-repo");
        assert_eq!(p["repoId"], "my-repo");
        assert_eq!(p["query"], "foo");
        assert_eq!(p["q"], "foo", "daemon search handlers read 'q'");
    }

    #[test]
    fn build_daemon_params_derives_query_from_name_then_pattern() {
        // name fills query when query is absent
        assert_eq!(build_daemon_params(&json!({ "name": "Foo" }), "r")["query"], "Foo");
        // explicit query wins over name
        assert_eq!(build_daemon_params(&json!({ "query": "q", "name": "n" }), "r")["query"], "q");
        // pattern is the last fallback
        assert_eq!(build_daemon_params(&json!({ "pattern": "hook" }), "r")["query"], "hook");
    }

    #[test]
    fn build_daemon_params_renames_pattern_to_tag() {
        let p = build_daemon_params(&json!({ "pattern": "hook" }), "r");
        assert_eq!(p["tag"], "hook", "pattern becomes the daemon 'tag' key");
        assert!(p.get("pattern").is_none(), "raw 'pattern' must be removed");
    }

    #[test]
    fn build_daemon_params_preserves_other_args_and_defaults_query_empty() {
        let p = build_daemon_params(&json!({ "task": "build X", "outcome": "completed" }), "r");
        assert_eq!(p["task"], "build X");
        assert_eq!(p["outcome"], "completed");
        assert_eq!(p["query"], "", "no query/name/pattern → empty search term");
        assert_eq!(p["q"], "");
    }

    #[test]
    fn get_lib_docs_defaults_the_asking_folder_to_cwd() {
        // S9 matches docs to the version the asking folder pins. Without a
        // folder the daemon serves the latest and cannot label a mismatch, so
        // an omitted folder is the difference between a right answer and a
        // confident wrong one.
        let r = daemon_request_for("get_lib_docs", &json!({ "name": "rokkit" }), "/repo/app", None)
            .unwrap();
        assert_eq!(r.body.as_ref().unwrap()["params"]["folder"], json!("/repo/app"));

        // An explicit folder is never overridden.
        let r2 = daemon_request_for(
            "get_lib_docs",
            &json!({ "name": "rokkit", "folder": "/elsewhere" }),
            "/repo/app",
            None,
        )
        .unwrap();
        assert_eq!(r2.body.as_ref().unwrap()["params"]["folder"], json!("/elsewhere"));

        // Other tools are untouched.
        let r3 = daemon_request_for("search", &json!({ "query": "x" }), "/repo/app", None).unwrap();
        assert!(r3.body.as_ref().unwrap()["params"].get("folder").is_none());
    }

    #[test]
    fn map_daemon_tool_aliases_get_patterns_and_passes_through() {
        assert_eq!(map_daemon_tool("get_patterns"), "get_file_tags");
        assert_eq!(map_daemon_tool("search"), "search");
        assert_eq!(map_daemon_tool("get_lib_docs"), "get_lib_docs");
    }

    // ── daemon_request_for: per-tool request SHAPE ───────────────────────
    // These pin what the proxy sends. A renamed path, a changed query key, or a
    // dropped tool trips these; the in-process contract test (crates/senseid/
    // tests/mcp_contract.rs) then proves the daemon actually accepts the shape.

    /// Convenience: find a query value by key.
    fn q<'a>(req: &'a DaemonRequest, key: &str) -> Option<&'a str> {
        req.query.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    #[test]
    fn gateway_and_noop_tools_are_handled_inline() {
        for t in ["infer", "embed", "gateway_status", "consensus", "generate_image", "log_event"] {
            assert_eq!(
                daemon_request_for(t, &json!({}), "/cwd", Some("sensei")),
                None,
                "{t} must be binary-handled (None), not shaped as a plain daemon request"
            );
        }
    }

    #[test]
    fn context_request_sends_workspace_name_as_workspace_query() {
        // The Chunk-A bug shape: proxy must send ?workspace=<name>, NOT ?workspace_id=<name>.
        let req =
            daemon_request_for("get_layered_context", &json!({}), "/cwd", Some("sensei")).unwrap();
        assert_eq!(req.method, HttpMethod::Get);
        assert_eq!(req.path, "/api/knowledge/context");
        assert_eq!(q(&req, "workspace"), Some("sensei"), "name must ride on ?workspace=");
        assert_eq!(
            q(&req, "workspace_id"),
            None,
            "name must NOT be sent as workspace_id (the bug)"
        );
    }

    #[test]
    fn context_request_forwards_explicit_uuid_limit_and_tags() {
        let req = daemon_request_for(
            "get_layered_context",
            &json!({ "workspace_id": "11111111-1111-1111-1111-111111111111", "limit": "50", "tags": "rust,api" }),
            "/cwd", Some("sensei"),
        ).unwrap();
        assert_eq!(
            q(&req, "workspace_id"),
            Some("11111111-1111-1111-1111-111111111111"),
            "explicit uuid overrides the resolved name"
        );
        assert_eq!(q(&req, "workspace"), None);
        assert_eq!(q(&req, "limit"), Some("50"));
        assert_eq!(q(&req, "tags"), Some("rust,api"));
    }

    #[test]
    fn context_request_forwards_slot_and_feature_when_present() {
        // slot hint threads onto the daemon request as query params; absent →
        // absent (zero behavior change for every existing get_layered_context call).
        let req = daemon_request_for(
            "get_layered_context",
            &json!({ "slot": "brief", "feature": "auth" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(q(&req, "slot"), Some("brief"));
        assert_eq!(q(&req, "feature"), Some("auth"));

        let no_slot =
            daemon_request_for("get_layered_context", &json!({}), "/cwd", Some("sensei")).unwrap();
        assert_eq!(q(&no_slot, "slot"), None, "no slot arg → no slot query param");
        assert_eq!(q(&no_slot, "feature"), None, "no feature arg → no feature query param");
    }

    /// get_duplicates asks for `limit` groups, as a number or a string.
    #[test]
    fn duplicates_forward_their_limit() {
        for limit in [json!(5), json!("5")] {
            let req = daemon_request_for(
                "get_duplicates",
                &json!({ "limit": limit }),
                "/cwd",
                Some("sensei"),
            )
            .unwrap();
            assert_eq!(q(&req, "limit"), Some("5"));
        }
        let req = daemon_request_for("get_duplicates", &json!({}), "/cwd", Some("sensei")).unwrap();
        assert_eq!(q(&req, "limit"), None);
    }

    /// A tool that names its workspace in the daemon path, with none resolved,
    /// is not sent as `/api/patterns//match` — the daemon read that as a
    /// workspace with nothing in it and answered an empty success.
    #[test]
    fn a_tool_that_needs_a_workspace_is_not_sent_without_one() {
        for t in NEEDS_WORKSPACE {
            assert_eq!(daemon_request_for(t, &json!({}), "/cwd", None), None, "{t}");
            assert!(daemon_request_for(t, &json!({}), "/cwd", Some("sensei")).is_some(), "{t}");
        }
        assert_eq!(
            NEEDS_WORKSPACE.iter().copied().collect::<std::collections::BTreeSet<_>>(),
            [
                "get_commands",
                "get_duplicates",
                "get_pattern_for",
                "get_workflow_state",
                "get_workspace_conventions",
                "match_pattern",
                "update_phase",
            ]
            .into_iter()
            .collect()
        );
    }

    #[test]
    fn context_request_none_when_no_workspace_resolvable() {
        // No explicit workspace_id, nothing resolved → binary returns a guidance error.
        assert_eq!(daemon_request_for("get_layered_context", &json!({}), "/cwd", None), None);
    }

    #[test]
    fn rules_request_sends_workspace_name_not_folder() {
        let req = daemon_request_for("get_rules", &json!({}), "/mcp/cwd", Some("sensei")).unwrap();
        assert_eq!(req.path, "/api/knowledge/rules");
        assert_eq!(q(&req, "workspace"), Some("sensei"), "resolved name rides on ?workspace=");
        assert_eq!(q(&req, "folder"), None);
        // Fallback: no workspace resolved → ?folder=<cwd> (the historical contract).
        let fb = daemon_request_for("get_rules", &json!({}), "/mcp/cwd", None).unwrap();
        assert_eq!(q(&fb, "folder"), Some("/mcp/cwd"));
        assert_eq!(q(&fb, "workspace"), None);
    }

    #[test]
    fn rules_request_sends_cwd_folder_when_cwd_matched() {
        // #541: the binary forwards the cwd-matched folder → ?folder=<abs_path>,
        // never the (possibly merged) workspace name.
        let req = daemon_request_for_cwd(
            "get_rules",
            &json!({}),
            "/mcp/cwd",
            Some("sensei"),
            "/repo/sensei",
        )
        .unwrap();
        assert_eq!(req.path, "/api/knowledge/rules");
        assert_eq!(q(&req, "folder"), Some("/repo/sensei"));
        assert_eq!(q(&req, "workspace"), None);
        // No cwd match (pin / explicit name) → the workspace name still rides.
        let named = daemon_request_for_cwd("get_rules", &json!({}), "/mcp/cwd", Some("sensei"), "")
            .unwrap();
        assert_eq!(q(&named, "workspace"), Some("sensei"));
        assert_eq!(q(&named, "folder"), None);
    }

    #[test]
    fn log_event_body_maps_capture_fields_for_any_assistant() {
        // Tool-call capture from a NON-Claude assistant → the hook-event shape the
        // ingest reads, tagged with its family, so the analyzer treats it like a hook.
        let b = build_log_event_body(
            &json!({
                "type": "PostToolUse", "family": "cursor", "tool_name": "Edit",
                "session_id": "s1", "success": "true", "data": "{\"file\":\"x.rs\"}"
            }),
            "/mcp/cwd",
        );
        assert_eq!(b["hook_event_name"], "PostToolUse");
        assert_eq!(b["assistant_family"], "cursor", "family carries through (was always 'claude')");
        assert_eq!(b["tool_name"], "Edit", "tool_name present → tally_tool_usage can count it");
        assert_eq!(b["session_id"], "s1");
        assert_eq!(b["exit_code"], 0, "success:true → exit_code 0 (hook_event_fields → success)");
        assert_eq!(b["file"], "x.rs", "data object is merged into the stored payload");
        assert_eq!(b["cwd"], "/mcp/cwd", "cwd falls back to the MCP working dir for attribution");

        // Workflow milestone with defaults: family→claude, explicit cwd, failure.
        let d = build_log_event_body(
            &json!({ "type": "phase_transition", "cwd": "/repo", "success": "false" }),
            "/mcp/cwd",
        );
        assert_eq!(d["assistant_family"], "claude");
        assert_eq!(d["hook_event_name"], "phase_transition");
        assert_eq!(d["cwd"], "/repo");
        assert_eq!(d["exit_code"], 1);
        assert!(d.get("session_id").is_none(), "no session_id key when absent");
        assert!(d.get("tool_name").is_none(), "no tool_name key when absent");
    }

    #[test]
    fn run_checkers_omits_cwd_folder_when_workspace_is_given() {
        // #109: an explicit workspace must NOT also carry folder=cwd — the daemon
        // prefers the folder, and the MCP cwd mis-resolves to the container.
        let req = daemon_request_for(
            "run_checkers",
            &json!({ "workspace": "sensei" }),
            "/mcp/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(req.path, "/api/checkers/run");
        let body = req.body.clone().unwrap();
        assert_eq!(body["workspace"], json!("sensei"));
        assert!(body.get("folder").is_none(), "no folder shadow when workspace is explicit");
        // No workspace → fall back to the cwd folder (historical contract).
        let fb =
            daemon_request_for("run_checkers", &json!({}), "/mcp/cwd", Some("sensei")).unwrap();
        let fbody = fb.body.clone().unwrap();
        assert_eq!(fbody["folder"], json!("/mcp/cwd"));
        assert!(fbody.get("workspace").is_none());
    }

    /// TG5 (D63): `get_ticket` fetches the ticket through the daemon and starts work
    /// on it — a POST carrying the caller's cwd (the repository the work is in) and,
    /// when given, the session to link. A key is a path segment, so `#12` is encoded.
    /// Each family dispatcher's tools, by the request they make: method, path and body.
    fn request(tool: &str, args: Value) -> DaemonRequest {
        daemon_request_for(tool, &args, "/repo/cwd", Some("sensei"))
            .unwrap_or_else(|| panic!("{tool}: a daemon call"))
    }

    #[test]
    fn code_lookups_shape_their_requests() {
        let risk = request("resolve_risk_class", json!({ "paths": ["a.rs"], "task": "t1" }));
        assert_eq!((risk.method, risk.path.as_str()), (HttpMethod::Post, "/api/review/risk-class"));
        assert_eq!(risk.body, Some(json!({ "paths": ["a.rs"], "task": "t1" })));
        // No paths: an empty list, and no task when none is given.
        assert_eq!(request("resolve_risk_class", json!({})).body, Some(json!({ "paths": [] })));

        assert_eq!(
            request("list_library_skills", json!({ "name": "rokkit" })).path,
            "/api/libs/rokkit/skills"
        );
        assert_eq!(
            request("get_library_skill", json!({ "name": "rokkit", "focus": "list" })).path,
            "/api/libs/rokkit/skills/list"
        );
        assert_eq!(
            request("list_library_agents", json!({ "name": "rokkit" })).path,
            "/api/libs/rokkit/agents"
        );
    }

    #[test]
    fn knowledge_writes_shape_their_requests() {
        let outcome =
            request("record_outcome", json!({ "outcomes": r#"[{"id":"m1","ok":true}]"# }));
        assert_eq!(
            (outcome.method, outcome.path.as_str()),
            (HttpMethod::Post, "/api/knowledge/outcomes")
        );
        assert_eq!(outcome.body, Some(json!({ "outcomes": [{ "id": "m1", "ok": true }] })));

        let plan = request("plan", json!({ "goal": "Ship it", "context": "issue #1" }));
        assert_eq!(plan.path, "/api/planner/generate");
        assert_eq!(plan.body, Some(json!({ "goal": "Ship it", "context": "issue #1" })));
        assert_eq!(
            request("plan", json!({ "goal": "Ship it" })).body,
            Some(json!({ "goal": "Ship it" }))
        );
    }

    #[test]
    fn register_plan_sends_the_graph_and_its_concurrency_cap() {
        let req = request(
            "register_plan",
            json!({ "goal": "g", "plan": r#"{"tasks":[]}"#, "plan_ref": "docs/plan.md", "max_concurrency": "3" }),
        );
        assert_eq!(req.path, "/api/runs/plan");
        assert_eq!(
            req.body,
            Some(
                json!({ "goal": "g", "plan": { "tasks": [] }, "workspace": "sensei", "plan_ref": "docs/plan.md", "max_concurrency": 3 })
            )
        );
        // A cap that is not a number is not sent (the daemon applies its own).
        let no_cap = request(
            "register_plan",
            json!({ "goal": "g", "plan": "{}", "max_concurrency": "many" }),
        );
        assert!(no_cap.body.unwrap().get("max_concurrency").is_none());
    }

    #[test]
    fn run_control_shapes_its_requests() {
        let status = request(
            "update_task_status",
            json!({ "run_id": "r1", "task_id": "t1", "state": "done", "note": "ok" }),
        );
        assert_eq!(
            (status.method, status.path.as_str()),
            (HttpMethod::Post, "/api/runs/r1/tasks/t1")
        );
        assert_eq!(status.body, Some(json!({ "state": "done", "note": "ok" })));

        let outcome = request(
            "report_run_outcome",
            json!({ "run_id": "r1", "outcome": "failed", "summary": "gate red" }),
        );
        assert_eq!(outcome.path, "/api/runs/r1/outcome");
        assert_eq!(outcome.body, Some(json!({ "outcome": "failed", "summary": "gate red" })));

        let nudges = request("get_pending_nudges", json!({ "run_id": "r1" }));
        assert_eq!((nudges.method, nudges.path.as_str()), (HttpMethod::Get, "/api/runs/r1/nudges"));
    }

    #[test]
    fn intake_and_playbook_shape_their_requests() {
        assert_eq!(request("get_intake_guide", json!({})).path, "/api/playbook/guide");
        let rec = request(
            "recommend_playbook",
            json!({ "lifecycle": "build", "intent": "fix", "risk": "low", "feature": "f1", "confirm": "" }),
        );
        assert_eq!(rec.path, "/api/playbook/recommend");
        // The cwd-resolved workspace rides along; an empty optional is not sent.
        assert_eq!(
            rec.body,
            Some(
                json!({ "lifecycle": "build", "intent": "fix", "risk": "low", "feature": "f1", "workspace": "sensei" })
            )
        );
        assert_eq!(
            request("list_playbook_rule_proposals", json!({})).path,
            "/api/playbook/rule-proposals"
        );
        let accept = request("accept_playbook_rule", json!({ "id": "p9" }));
        assert_eq!(
            (accept.method, accept.path.as_str()),
            (HttpMethod::Post, "/api/playbook/rule/p9/accept")
        );
    }

    #[test]
    fn log_event_data_that_is_not_an_object_is_kept_under_data() {
        // JSON that is not an object, and text that is not JSON, both stay whole.
        assert_eq!(build_log_event_body(&json!({ "data": "[1,2]" }), "/c")["data"], json!([1, 2]));
        assert_eq!(build_log_event_body(&json!({ "data": "not json" }), "/c")["data"], "not json");
    }

    #[test]
    fn get_ticket_shapes_a_post_with_the_cwd() {
        let req = daemon_request_for(
            "get_ticket",
            &json!({ "key": "AUTH-7", "session_id": "s-1" }),
            "/repo/cwd",
            None,
        )
        .expect("a daemon call");
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/tickets/AUTH-7/fetch");
        assert_eq!(req.body, Some(json!({ "folder": "/repo/cwd", "session_id": "s-1" })));

        let bare = daemon_request_for("get_ticket", &json!({ "key": "#12" }), "/repo/cwd", None)
            .expect("a daemon call");
        assert_eq!(bare.path, "/api/tickets/%2312/fetch");
        assert_eq!(bare.body, Some(json!({ "folder": "/repo/cwd" })), "no session: none sent");
        // No key: no daemon call — never the generic MCP proxy (the family split
        // turned a `?` here into "not this family" once; the proxy then answered).
        assert_eq!(daemon_request_for("get_ticket", &json!({}), "/repo/cwd", None), None);
    }

    /// TG5: `get_ticket` is advertised, needs its key, and says it starts the work.
    #[test]
    fn get_ticket_is_advertised_with_its_key() {
        let ts = tools();
        let t = tool_named(&ts, "get_ticket");
        assert_eq!(t["inputSchema"]["required"], json!(["key"]));
        assert!(t["inputSchema"]["properties"]["session_id"].is_object());
        let d = t["description"].as_str().unwrap();
        assert!(d.contains("start work"), "{d}");
        assert!(d.contains("sdd_framework"), "the pinned framework is advertised: {d}");
        // Targets reach the ticket with TG2–TG4; until then it promises none.
        assert!(!d.to_lowercase().contains("target"), "{d}");
    }

    #[test]
    fn commands_request_targets_workspace_path_with_optional_category() {
        let req = daemon_request_for("get_commands", &json!({}), "/cwd", Some("sensei")).unwrap();
        assert_eq!(req.method, HttpMethod::Get);
        assert_eq!(req.path, "/api/workspaces/sensei/commands");
        assert!(req.query.is_empty(), "no category → no query");
        let filtered = daemon_request_for(
            "get_commands",
            &json!({ "category": "test" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(q(&filtered, "category"), Some("test"));
    }

    #[test]
    fn start_run_posts_goal_with_resolved_workspace_and_optional_plan() {
        // workspace defaults to the resolved repo name (cwd→workspace convention).
        let req = daemon_request_for(
            "start_run",
            &json!({ "goal": "ship the relay engine" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/runs");
        let body = req.body.clone().unwrap();
        assert_eq!(body["goal"], "ship the relay engine");
        assert_eq!(body["workspace"], "sensei", "unset workspace defaults to the resolved repo");
        assert!(body.get("plan_ref").is_none(), "no plan_ref key when omitted");

        // An explicit workspace + plan_ref override / are forwarded.
        let full = daemon_request_for(
            "start_run",
            &json!({ "goal": "g", "workspace": "other", "plan_ref": "docs/plan/x.md" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        let fb = full.body.unwrap();
        assert_eq!(fb["workspace"], "other", "explicit workspace wins over the resolved repo");
        assert_eq!(fb["plan_ref"], "docs/plan/x.md");

        // No workspace resolvable and none given → no workspace key (daemon makes a
        // workspace-less run rather than a 400).
        let noproj =
            daemon_request_for("start_run", &json!({ "goal": "g" }), "/cwd", None).unwrap();
        assert!(
            noproj.body.unwrap().get("workspace").is_none(),
            "no workspace anywhere → omit the key"
        );
    }

    #[test]
    fn run_status_lists_all_or_one_by_id() {
        // No run_id → list active runs.
        let list = daemon_request_for("run_status", &json!({}), "/cwd", Some("sensei")).unwrap();
        assert_eq!(list.method, HttpMethod::Get);
        assert_eq!(list.path, "/api/runs");
        // A run_id → that run + its events.
        let one = daemon_request_for(
            "run_status",
            &json!({ "run_id": "44444444-0000-0000-0000-000000000004" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(one.path, "/api/runs/44444444-0000-0000-0000-000000000004");
        assert!(one.body.is_none(), "a status read is a plain GET");
    }

    #[test]
    fn register_plan_forwards_parsed_graph_with_resolved_workspace() {
        let plan = r#"{"phases":[{"title":"P","tasks":[{"id":"t1","title":"x","agent":"general-purpose","model":"sonnet"}]}]}"#;
        let req = daemon_request_for(
            "register_plan",
            &json!({ "goal": "ship it", "plan": plan, "plan_ref": "docs/plan/x/plan.md" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/runs/plan");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["goal"], "ship it");
        assert_eq!(body["workspace"], "sensei", "unset workspace defaults to the resolved repo");
        assert_eq!(body["plan_ref"], "docs/plan/x/plan.md");
        // The JSON-string plan is parsed into an object the daemon can validate.
        assert_eq!(body["plan"]["phases"][0]["tasks"][0]["id"], "t1");
        assert_eq!(body["plan"]["phases"][0]["tasks"][0]["model"], "sonnet");
    }

    #[test]
    fn task_status_outcome_and_nudges_target_run_subpaths() {
        // update_task_status → POST /api/runs/{id}/tasks/{task_id}
        let u = daemon_request_for(
            "update_task_status",
            &json!({ "run_id": "r1", "task_id": "t9", "state": "done", "note": "green" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(u.method, HttpMethod::Post);
        assert_eq!(u.path, "/api/runs/r1/tasks/t9");
        let ub = u.body.unwrap();
        assert_eq!(ub["state"], "done");
        assert_eq!(ub["note"], "green");

        // report_run_outcome → POST /api/runs/{id}/outcome
        let o = daemon_request_for(
            "report_run_outcome",
            &json!({ "run_id": "r1", "outcome": "failed", "summary": "gate red" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(o.path, "/api/runs/r1/outcome");
        assert_eq!(o.body.unwrap()["outcome"], "failed");

        // get_pending_nudges → GET /api/runs/{id}/nudges (read-only)
        let n = daemon_request_for(
            "get_pending_nudges",
            &json!({ "run_id": "r1" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(n.method, HttpMethod::Get);
        assert_eq!(n.path, "/api/runs/r1/nudges");
        assert!(n.body.is_none());
    }

    #[test]
    fn duplicates_and_conventions_target_pattern_endpoints() {
        let d = daemon_request_for("get_duplicates", &json!({}), "/cwd", Some("sensei")).unwrap();
        assert_eq!(d.path, "/api/patterns/sensei/duplicates");
        assert_eq!(d.method, HttpMethod::Get);
        let c = daemon_request_for("get_workspace_conventions", &json!({}), "/cwd", Some("sensei"))
            .unwrap();
        assert_eq!(c.path, "/api/patterns/sensei/conventions");
    }

    #[test]
    fn match_pattern_and_pattern_for_carry_their_args() {
        let m = daemon_request_for(
            "match_pattern",
            &json!({ "description": "add SQL parsing" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(m.path, "/api/patterns/sensei/match");
        assert_eq!(q(&m, "description"), Some("add SQL parsing"));
        let pf = daemon_request_for(
            "get_pattern_for",
            &json!({ "symbol": "SqlAdapter" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(pf.path, "/api/patterns/sensei/for/SqlAdapter");
    }

    #[test]
    fn workflow_state_get_and_put_target_state_endpoint() {
        let g =
            daemon_request_for("get_workflow_state", &json!({}), "/cwd", Some("sensei")).unwrap();
        assert_eq!(g.method, HttpMethod::Get);
        assert_eq!(g.path, "/api/state/sensei");
        let p = daemon_request_for(
            "update_phase",
            &json!({ "phase": "build", "task": "x", "issue": "42", "plan": "p", "checkpoint": "c" }),
            "/proj/cwd", Some("sensei"),
        ).unwrap();
        assert_eq!(p.method, HttpMethod::Put);
        assert_eq!(p.path, "/api/state/sensei");
        let body = p.body.unwrap();
        assert_eq!(body["active_phase"], "build");
        assert_eq!(body["active_issue"], 42, "issue string parses to an integer");
        assert_eq!(body["workspace_path"], "/proj/cwd", "cwd rides along as workspace_path");

        // An explicit `workspace` pins the state to that workspace (not the cwd-resolved
        // one) — the escape hatch against cross-session clobber when the cwd
        // mis-resolves (#109). Both verbs honour it.
        let pinned_get = daemon_request_for(
            "get_workflow_state",
            &json!({ "workspace": "torii" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(
            pinned_get.path, "/api/state/torii",
            "explicit workspace overrides the cwd repo"
        );
        let pinned_put = daemon_request_for(
            "update_phase",
            &json!({ "phase": "build", "workspace": "torii" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(pinned_put.path, "/api/state/torii", "update_phase honours explicit workspace");
    }

    /// Code-graph reads carry the repo root the cwd sits in, so the daemon can
    /// read a linked worktree instead of the main checkout (worktree overlay
    /// phase 2). An explicit `workspace=` wins and sends no checkout; a tool
    /// that does not read the code graph sends none either.
    ///
    /// Mutation that must break this test: drop the `checkout` param — a
    /// session in a worktree reads the main checkout's code.
    #[test]
    fn code_reads_send_the_cwd_and_whether_the_workspace_was_named() {
        for tool in sensei_bootstrap::tools::CODE_GRAPH_TOOLS {
            let req = daemon_request_for_cwd(
                tool,
                &json!({ "query": "foo" }),
                "/dev/lanes/wt/src",
                Some("sensei"),
                "/dev/lanes/wt",
            )
            .unwrap();
            let params = &req.body.as_ref().unwrap()["params"];
            assert_eq!(params["cwd"], "/dev/lanes/wt/src", "{tool}: the daemon finds the checkout");
            assert_eq!(params["named"], false, "{tool}");
        }

        // The checkout is still reported when a workspace is named: the daemon
        // serves the named workspace and says which checkout asked.
        let named = daemon_request_for_cwd(
            "search",
            &json!({ "query": "foo", "workspace": "torii" }),
            "/dev/lanes/wt/src",
            Some("torii"),
            "",
        )
        .unwrap();
        let params = &named.body.as_ref().unwrap()["params"];
        assert_eq!(params["cwd"], "/dev/lanes/wt/src");
        assert_eq!(params["named"], true);

        let other = daemon_request_for_cwd(
            "get_communities",
            &json!({}),
            "/dev/lanes/wt/src",
            Some("sensei"),
            "/dev/lanes/wt",
        )
        .unwrap();
        assert!(other.body.as_ref().unwrap()["params"].get("cwd").is_none(), "not a code read");
    }

    /// A model only uses what a tool's description tells it about.
    #[test]
    fn every_listed_code_read_documents_its_index_block_and_wait() {
        let tools = handle_list_tools();
        let listed: Vec<&Value> = tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| {
                sensei_bootstrap::tools::CODE_GRAPH_TOOLS.contains(&t["name"].as_str().unwrap())
            })
            .collect();
        assert!(listed.len() >= 5, "search, context_pack, callers, callees, impact");
        for t in listed {
            let name = &t["name"];
            assert!(t["description"].as_str().unwrap().contains("`index`"), "{name}");
            assert_eq!(t["inputSchema"]["properties"]["wait_ms"]["type"], "number", "{name}");
            assert_eq!(t["inputSchema"]["properties"]["path"]["type"], "string", "{name}");
            assert_eq!(t["inputSchema"]["properties"]["branch"]["type"], "string", "{name}");
        }
        let pin = tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "use_checkout")
            .expect("use_checkout is listed");
        assert_eq!(pin["inputSchema"]["properties"]["path"]["type"], "string");
        assert_eq!(pin["inputSchema"]["properties"]["branch"]["type"], "string");
        assert!(
            pin["inputSchema"]["required"].as_array().is_none_or(|r| r.is_empty()),
            "no arguments clears the pin"
        );
    }

    /// Where a code read reads: the call's `path` replaces the pin; a call's
    /// `branch` alone replaces only the pinned branch; then the pin; then the
    /// server's cwd.
    ///
    /// Breaking mutation: ignore the call's `path` when a pin is set — a
    /// session pinned on sensei can never read rokkit in one call.
    #[test]
    fn a_calls_location_beats_the_pin_and_the_pin_beats_the_cwd() {
        let q = json!({ "query": "q" });
        let pin = CheckoutPin { path: Some("/w/lane".into()), branch: Some("feat/x".into()) };

        let (args, cwd) = locate(&q, None, "/srv");
        assert_eq!(cwd, "/srv");
        assert!(args.get("branch").is_none());

        let (args, cwd) = locate(&q, Some(&pin), "/srv");
        assert_eq!((cwd.as_str(), &args["branch"]), ("/w/lane", &json!("feat/x")), "the pin");

        let call = json!({ "query": "q", "path": "/r/rokkit/src" });
        let (args, cwd) = locate(&call, Some(&pin), "/srv");
        assert_eq!(cwd, "/r/rokkit/src", "the call's path");
        assert!(args.get("branch").is_none(), "the pin's branch is another repository's");

        let call = json!({ "query": "q", "branch": "main" });
        let (args, cwd) = locate(&call, Some(&pin), "/srv");
        assert_eq!(
            (cwd.as_str(), &args["branch"]),
            ("/w/lane", &json!("main")),
            "the call's branch"
        );

        let blank = json!({ "query": "q", "path": "", "branch": "" });
        assert_eq!(locate(&blank, Some(&pin), "/srv").1, "/w/lane", "blank is not given");
    }

    /// `use_checkout` pins only what resolves to a checkout, and answers with
    /// what it resolved.
    ///
    /// Breaking mutation: pin whatever was asked — a branch nobody has checked
    /// out becomes the session's silent default.
    #[test]
    fn use_checkout_pins_what_resolves_and_says_what_it_did() {
        let ok = json!({ "scope": {
            "asked": "/w/lane", "checkout": "/w/lane", "branch": "feat/x", "served": "/w/lane",
            "match": true, "reason": null,
        }});
        let (pinned, text) = use_checkout_reply(&ok);
        assert!(pinned);
        assert!(text.contains("/w/lane") && text.contains("feat/x"), "{text}");

        let queued = json!({ "scope": {
            "asked": "/w/new", "checkout": "/w/main", "branch": "main", "match": false,
            "reason": "checkout_not_discovered", "fix": "a scan of this checkout is queued",
        }});
        let (pinned, text) = use_checkout_reply(&queued);
        assert!(pinned, "it will be indexed; the pin is right");
        assert!(text.contains("queued"), "{text}");

        let none = json!({ "scope": {
            "asked": "", "match": false, "reason": "branch_not_checked_out", "asked_branch": "nope",
            "fix": "no registered checkout has nope checked out",
            "checkouts": [{ "path": "/w/main", "branch": "main" }],
        }});
        let (pinned, text) = use_checkout_reply(&none);
        assert!(!pinned);
        assert!(text.contains("nope") && text.contains("/w/main (main)"), "{text}");
    }

    #[test]
    fn use_checkout_resolves_through_the_code_scope_route() {
        let r = code_scope_request("sensei", "/w/lane", "feat/x");
        assert_eq!((r.method, r.path.as_str()), (HttpMethod::Post, "/api/code-scope"));
        let body = r.body.unwrap();
        assert_eq!(body["repoId"], "sensei");
        assert_eq!(body["cwd"], "/w/lane");
        assert_eq!(body["branch"], "feat/x");
    }

    #[test]
    fn use_checkout_is_handled_inline() {
        assert_eq!(
            daemon_request_for("use_checkout", &json!({ "path": "/w" }), "/cwd", None),
            None
        );
    }

    /// Breaking mutation: render a branch miss as "your checkout is not
    /// indexed" — the agent re-indexes instead of picking a checkout.
    #[test]
    fn a_branch_miss_note_names_the_branch_and_the_fix() {
        let miss = json!({ "index": {
            "state": "complete",
            "scope": {
                "match": false, "asked": "/w/main", "checkout": "/w/main", "branch": "main",
                "reason": "branch_not_checked_out", "asked_branch": "nope",
                "fix": "pass `path` for one of `checkouts`",
                "checkouts": [{ "path": "/w/main", "branch": "main" }],
            },
        }});
        let note = index_notice(&miss).unwrap();
        assert!(note.contains("nope") && note.contains("/w/main (main)"), "{note}");
        assert!(!note.contains("is not indexed"), "{note}");
    }

    /// A model reads the first line. Breaking mutation: return `None` for a
    /// mismatch — main's answer reads as the worktree's again.
    #[test]
    fn an_incomplete_or_mismatched_read_gets_a_note_line() {
        let complete = json!({ "index": { "state": "complete", "scope": { "match": true } } });
        assert_eq!(index_notice(&complete), None);
        assert_eq!(index_notice(&json!({ "functions": [] })), None, "no index block");

        let indexing = json!({ "index": {
            "state": "indexing",
            "scope": { "match": true, "checkout": "/r/lane", "branch": "fix/x" },
            "pending": { "count": 2840 },
        }});
        let note = index_notice(&indexing).unwrap();
        assert!(
            note.starts_with("NOTE:") && note.contains("/r/lane (fix/x)") && note.contains("2840"),
            "{note}"
        );

        let mismatch = json!({ "index": {
            "state": "complete",
            "scope": {
                "match": false, "asked": "/r/fresh", "checkout": "/r/main", "branch": "main",
                "reason": "outside_watch_roots", "fix": "sensei watch /r/fresh",
            },
        }});
        let note = index_notice(&mismatch).unwrap();
        assert!(note.contains("/r/fresh") && note.contains("/r/main (main)"), "{note}");
        assert!(note.contains("sensei watch /r/fresh"), "{note}");

        let stale = json!({ "index": {
            "state": "stale",
            "scope": { "match": true, "checkout": "/r/lane", "branch": "fix/x" },
            "stale": [{ "file": "src/a.rs" }],
        }});
        assert!(index_notice(&stale).unwrap().contains("src/a.rs"));
    }

    /// Breaking mutation: render `no_checkout` as an ordinary mismatch — the
    /// line names an empty source and adds "  has no indexed files yet".
    #[test]
    fn a_read_from_no_checkout_says_nothing_was_searched() {
        let none = json!({ "index": {
            "state": "unindexed",
            "scope": {
                "match": false, "asked": "/r", "served": "", "checkout": null,
                "reason": "no_checkout", "fix": "work from a checkout, or name a workspace",
            },
        }});
        let note = index_notice(&none).unwrap();
        assert_eq!(note.lines().count(), 1, "{note}");
        assert!(note.contains("/r") && note.contains("nothing was searched"), "{note}");
        assert!(note.contains("name a workspace"), "{note}");
    }

    #[test]
    fn search_falls_through_to_the_mcp_proxy() {
        let req = daemon_request_for("search", &json!({ "query": "foo" }), "/cwd", Some("sensei"))
            .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/mcp/call");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["tool"], "search");
        assert_eq!(body["params"]["repoId"], "sensei", "resolved name injected as repoId");
        assert_eq!(body["params"]["q"], "foo");
    }

    #[test]
    fn get_patterns_proxy_aliases_to_get_file_tags_and_renames_pattern_to_tag() {
        let req = daemon_request_for(
            "get_patterns",
            &json!({ "pattern": "hook" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(req.path, "/api/mcp/call");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["tool"], "get_file_tags", "daemon-side tool name");
        assert_eq!(body["params"]["tag"], "hook", "pattern renamed to tag");
        assert_eq!(body["params"]["repoId"], "sensei");
    }

    #[test]
    fn get_workspace_summary_proxies_with_repo_id() {
        let req = daemon_request_for("get_workspace_summary", &json!({}), "/cwd", Some("sensei"))
            .unwrap();
        assert_eq!(req.path, "/api/mcp/call");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["tool"], "get_workspace_summary");
        assert_eq!(body["params"]["repoId"], "sensei");
    }

    #[test]
    fn memory_writes_target_the_right_endpoints_and_bodies() {
        // propose → proposals; save → memories. workspace scope + resolved name → workspace_id.
        let prop = daemon_request_for(
            "propose_memory",
            &json!({ "scope": "workspace", "type": "convention", "title": "t", "content": "c",
                     "triage_signal": "revert", "tags": "rust, api" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(prop.method, HttpMethod::Post);
        assert_eq!(prop.path, "/api/knowledge/proposals");
        let pb = prop.body.unwrap();
        assert_eq!(pb["scope"], "workspace", "the tool and the daemon both say workspace");
        assert_eq!(
            pb["workspace_id"], "sensei",
            "scope=workspace + resolved name → workspace_id=name"
        );
        assert_eq!(pb["triage_signal"], "revert");
        assert_eq!(pb["tags"], json!(["rust", "api"]), "csv tags split + trimmed");

        let save = daemon_request_for(
            "save_memory",
            &json!({ "scope": "global", "type": "decision", "title": "t", "content": "c" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(save.path, "/api/knowledge/memories");
        assert!(save.body.unwrap().get("workspace_id").is_none(), "global scope → no workspace_id");

        // explicit workspace_id wins over resolved name.
        let explicit = daemon_request_for(
            "save_memory",
            &json!({ "scope": "workspace", "type": "decision", "title": "t", "content": "c",
                     "workspace_id": "22222222-2222-2222-2222-222222222222" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(explicit.body.unwrap()["workspace_id"], "22222222-2222-2222-2222-222222222222");
    }

    /// #569 slice 2 (D65): one verb, Share — content shares (proposes),
    /// an id shares onward (promotes), always to the same daemon route.
    #[test]
    fn share_memory_routes_by_id_presence() {
        let propose = daemon_request_for(
            "share_memory",
            &json!({ "scope": "global", "type": "decision", "title": "t", "content": "c" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(propose.path, "/api/knowledge/memories/share");
        assert_eq!(propose.body.unwrap()["title"], "t");

        let promote = daemon_request_for(
            "share_memory",
            &json!({ "id": "11111111-2222-3333-4444-555555555555" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(promote.path, "/api/knowledge/memories/share");
        assert_eq!(promote.body.unwrap()["id"], "11111111-2222-3333-4444-555555555555");
    }

    /// #569 slice 3: the failure → lesson loop reports. `report_memory_use`
    /// carries the session-end self-report (followed/skipped/violated);
    /// `report_learning` flags a new learning with evidence.
    #[test]
    fn report_tools_shape_their_requests() {
        let use_ = daemon_request_for(
            "report_memory_use",
            &json!({ "session_id": "s1",
                     "followed": [{ "id": "a", "note": "n" }],
                     "skipped": [{ "id": "b", "reason": "r" }],
                     "violated": [{ "id": "c", "how": "h" }] }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(use_.path, "/api/knowledge/memories/use-reports");
        assert_eq!(use_.body.unwrap()["session_id"], "s1");

        let learn = daemon_request_for(
            "report_learning",
            &json!({ "session": "s1", "observation": "o", "evidence": "e" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(learn.path, "/api/knowledge/learnings");
        assert_eq!(learn.body.unwrap()["observation"], "o");
    }

    #[test]
    fn memory_write_attaches_governance_when_present() {
        let req = daemon_request_for(
            "save_memory",
            &json!({ "scope": "global", "type": "decision", "title": "t", "content": "c",
                     "gov_scope": "organization", "enforcement": "mandatory" }),
            "/proj/cwd",
            Some("sensei"),
        )
        .unwrap();
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["gov_scope"], "organization");
        assert_eq!(body["folder"], "/proj/cwd", "cwd forwarded as governing folder");
        assert_eq!(body["enforcement"], "mandatory");
    }

    #[test]
    fn memory_write_carries_spine_slot_and_feature_when_present() {
        // save_memory/propose_memory both route through build_memory_body; a
        // feature-scope slot (e.g. "brief") plus its feature must ride onto the
        // body unchanged so the daemon's insert_with_status can validate + persist
        // them (spine_slot/feature columns on sensei.memories).
        let req = daemon_request_for(
            "save_memory",
            &json!({ "scope": "workspace", "type": "decision", "title": "t", "content": "c",
                     "workspace_id": "sensei", "spine_slot": "brief", "feature": "auth" }),
            "/proj/cwd",
            Some("sensei"),
        )
        .unwrap();
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["spine_slot"], "brief");
        assert_eq!(body["feature"], "auth");

        // propose_memory carries the same fields.
        let prop = daemon_request_for(
            "propose_memory",
            &json!({ "scope": "global", "type": "decision", "title": "t", "content": "c",
                     "triage_signal": "revert", "spine_slot": "design" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        let pbody = prop.body.unwrap();
        assert_eq!(pbody["spine_slot"], "design");
        assert!(pbody.get("feature").is_none(), "no feature arg → no feature key");

        // Neither arg present → neither key present (zero behavior change).
        let plain = daemon_request_for(
            "save_memory",
            &json!({ "scope": "global", "type": "decision", "title": "t", "content": "c" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        let plain_body = plain.body.unwrap();
        assert!(plain_body.get("spine_slot").is_none(), "no spine_slot arg → no spine_slot key");
        assert!(plain_body.get("feature").is_none(), "no feature arg → no feature key");
    }

    #[test]
    fn proposal_lifecycle_requests_hit_id_scoped_endpoints() {
        let acc =
            daemon_request_for("accept_proposal", &json!({ "id": "abc" }), "/cwd", None).unwrap();
        assert_eq!(acc.path, "/api/knowledge/proposals/abc/accept");
        assert_eq!(acc.body, Some(json!({})));
        let rej = daemon_request_for(
            "reject_proposal",
            &json!({ "id": "abc", "reason": "dup" }),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(rej.path, "/api/knowledge/proposals/abc/reject");
        assert_eq!(rej.body.unwrap()["reason"], "dup");
        let prom = daemon_request_for(
            "promote_memory",
            &json!({ "id": "xyz", "gov_scope": "organization" }),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(prom.path, "/api/knowledge/memories/xyz/promote");
        assert_eq!(prom.body.unwrap()["gov_scope"], "organization");
    }

    #[test]
    fn promote_memory_prefers_workspace_over_cwd_folder() {
        // #109: an explicit workspace carries {workspace} into the gov overlay and NO
        // folder=cwd (which mis-resolved to the container → 400 "not an indexed repo").
        let req = daemon_request_for(
            "promote_memory",
            &json!({ "id": "m1", "gov_scope": "organization", "workspace": "sensei" }),
            "/mcp/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.path, "/api/knowledge/memories/m1/promote");
        let body = req.body.clone().unwrap();
        assert_eq!(body["workspace"], json!("sensei"));
        assert_eq!(body["gov_scope"], json!("organization"));
        assert!(body.get("folder").is_none(), "no cwd folder shadow when workspace is explicit");
        // No workspace → fall back to the cwd folder (historical contract).
        let fb = daemon_request_for(
            "promote_memory",
            &json!({ "id": "m1", "gov_scope": "organization" }),
            "/mcp/cwd",
            None,
        )
        .unwrap();
        let fbody = fb.body.clone().unwrap();
        assert_eq!(fbody["folder"], json!("/mcp/cwd"));
        assert!(fbody.get("workspace").is_none());
    }

    #[test]
    fn record_outcome_wraps_the_outcomes_array() {
        let req = daemon_request_for(
            "record_outcome",
            &json!({ "outcomes": "[{\"memory_id\":\"m1\",\"outcome\":\"applied\"}]" }),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.path, "/api/knowledge/outcomes");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["outcomes"][0]["memory_id"], "m1");
        assert_eq!(body["outcomes"][0]["outcome"], "applied");
    }

    /// Outcomes that cannot be read are refused with the reason — never sent as an
    /// empty list, which would read as "no outcomes" (no fabrication on a failure path).
    #[test]
    fn record_outcome_refuses_outcomes_it_cannot_read() {
        let refused = |args: Value| record_outcome_body(&args).expect_err("refused");
        assert!(refused(json!({})).contains("outcomes is required"), "missing");
        assert!(refused(json!({ "outcomes": "  " })).contains("outcomes is required"), "blank");
        assert!(refused(json!({ "outcomes": "[{oops" })).contains("not valid JSON"), "unparseable");
        assert!(
            refused(json!({ "outcomes": r#"{"memory_id":"m1"}"# })).contains("JSON array"),
            "an object"
        );
        // An empty array is a real (if idle) call, not a failure.
        assert_eq!(
            record_outcome_body(&json!({ "outcomes": "[]" })),
            Ok(json!({ "outcomes": [] }))
        );
        // No daemon call is shaped for a refusal: the binary answers it as an error.
        assert_eq!(
            daemon_request_for("record_outcome", &json!({ "outcomes": "[{oops" }), "/cwd", None),
            None
        );
    }

    #[test]
    fn unknown_tool_defaults_to_the_mcp_proxy() {
        // Behavior-preserving: an unrecognized tool still routes to /api/mcp/call
        // (the daemon returns its own "Unknown tool" error), never None.
        let req =
            daemon_request_for("totally_made_up", &json!({}), "/cwd", Some("sensei")).unwrap();
        assert_eq!(req.path, "/api/mcp/call");
        assert_eq!(req.body.unwrap()["tool"], "totally_made_up");
    }

    // ── Folder→workspace workflow: find_workspaces / use_workspace + the pin ───────

    #[test]
    fn find_workspaces_defaults_under_to_cwd() {
        // No `under` arg → scope to the MCP call's cwd (the whole point: the
        // assistant just wants "workspaces under here").
        let req = daemon_request_for("find_workspaces", &json!({}), "/my/cwd", None).unwrap();
        assert_eq!(req.method, HttpMethod::Get);
        assert_eq!(req.path, "/api/workspaces");
        assert_eq!(q(&req, "under"), Some("/my/cwd"), "no `under` arg → default to call cwd");
    }

    #[test]
    fn find_workspaces_uses_explicit_under_over_cwd() {
        let req = daemon_request_for(
            "find_workspaces",
            &json!({ "under": "/some/dir" }),
            "/my/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.path, "/api/workspaces");
        assert_eq!(q(&req, "under"), Some("/some/dir"), "explicit `under` overrides cwd");
    }

    #[test]
    fn pause_run_posts_until_and_defaults_workspace_to_cwd() {
        let req = daemon_request_for(
            "pause_run",
            &json!({ "until": "2026-07-25T11:30:00Z", "reason": "usage limit" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/runs/pause");
        let body = req.body.as_ref().expect("pause_run has a JSON body");
        assert_eq!(body["until"], "2026-07-25T11:30:00Z");
        assert_eq!(body["workspace"], "sensei", "workspace defaults to the pinned/cwd repo");
        assert_eq!(body["reason"], "usage limit");
    }

    #[test]
    fn get_user_for_workspace_defaults_under_to_cwd() {
        // No `under` → resolve identity for the MCP call's cwd (same
        // folder-scoping as find_workspaces), hitting the daemon's /api/user.
        let req =
            daemon_request_for("get_user_for_workspace", &json!({}), "/my/cwd", None).unwrap();
        assert_eq!(req.method, HttpMethod::Get);
        assert_eq!(req.path, "/api/user");
        assert_eq!(q(&req, "under"), Some("/my/cwd"), "no `under` arg → default to call cwd");
    }

    #[test]
    fn get_user_for_workspace_uses_explicit_under_over_cwd() {
        let req = daemon_request_for(
            "get_user_for_workspace",
            &json!({ "under": "/some/repo" }),
            "/my/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.path, "/api/user");
        assert_eq!(q(&req, "under"), Some("/some/repo"), "explicit `under` overrides cwd");
    }

    #[test]
    fn set_stance_posts_dials_and_defaults_under_to_cwd() {
        // Only-provided dials are sent; `under` defaults to cwd; no scope → default row.
        let req =
            daemon_request_for("set_stance", &json!({ "autonomy": "run_freely" }), "/my/cwd", None)
                .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/stance");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["under"], json!("/my/cwd"), "under defaults to cwd");
        assert_eq!(body["autonomy"], json!("run_freely"));
        assert!(
            body.get("sharing").is_none(),
            "omitted dials are not sent (daemon keeps stored default)"
        );
        assert!(body.get("scope").is_none(), "no scope → default row");
    }

    #[test]
    fn set_stance_forwards_scope_and_explicit_under() {
        let req = daemon_request_for(
            "set_stance",
            &json!({ "under": "/repo", "scope": "workspace", "review": "quorum" }),
            "/my/cwd",
            None,
        )
        .unwrap();
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["under"], json!("/repo"), "explicit under overrides cwd");
        assert_eq!(body["scope"], json!("workspace"));
        assert_eq!(body["review"], json!("quorum"));
    }

    #[test]
    fn use_workspace_is_handled_inline() {
        // The binary owns use_workspace (resolve + pin write); the lib shapes no
        // single daemon request, so daemon_request_for must return None.
        assert_eq!(
            daemon_request_for("use_workspace", &json!({ "workspace": "sensei" }), "/cwd", None),
            None
        );
    }

    #[test]
    fn resolve_active_workspace_returns_id_and_name() {
        let ap = resolve_active_workspace_in(&sample(), "sensei").unwrap();
        assert_eq!(ap.name, "sensei");
        assert_eq!(ap.id, "11111111-1111-1111-1111-111111111111");
        // by uuid resolves the same row
        assert_eq!(
            resolve_active_workspace_in(&sample(), "11111111-1111-1111-1111-111111111111")
                .unwrap()
                .name,
            "sensei"
        );
        assert!(resolve_active_workspace_in(&sample(), "nope").is_none());
    }

    #[test]
    fn default_workspace_explicit_then_cwd_beats_pin_then_pin_fallback_then_unresolved() {
        use WorkspaceResolution::*;
        let pin = ActiveWorkspace { id: "id".into(), name: "pinned".into() };
        let resolved = |r: WorkspaceResolution| match r {
            Resolved { name, source, note } => (name, source, note),
            Unresolved => ("<unresolved>".into(), "none", None),
        };

        // explicit wins over pin AND cwd.
        assert_eq!(
            resolved(resolve_default_workspace(Some("explicit"), Some(&pin), "cwdname")).0,
            "explicit"
        );

        // THE FIX: a resolved cwd beats a CONFLICTING pin (the stale cross-session pin that
        // returned sensei while working in torii) — and the override is surfaced in `note`,
        // never silent. (Old behaviour returned the pin here — that test codified the bug.)
        let (name, source, note) = resolved(resolve_default_workspace(None, Some(&pin), "torii"));
        assert_eq!((name.as_str(), source), ("torii", "cwd"));
        assert!(
            note.as_deref().unwrap().contains("pinned workspace is 'pinned'"),
            "stale-pin override is surfaced"
        );

        // cwd + pin AGREE → cwd, no note (nothing to warn about).
        let agree = ActiveWorkspace { id: "id".into(), name: "sensei".into() };
        assert_eq!(
            resolved(resolve_default_workspace(None, Some(&agree), "sensei")),
            ("sensei".into(), "cwd", None)
        );

        // pin is the fallback ONLY when the cwd resolves nothing (e.g. a container dir).
        assert_eq!(
            resolved(resolve_default_workspace(None, Some(&pin), "")),
            ("pinned".into(), "pin", None)
        );

        // cwd used when there's no pin at all.
        assert_eq!(
            resolved(resolve_default_workspace(None, None, "cwdname")),
            ("cwdname".into(), "cwd", None)
        );

        // nothing resolves → Unresolved (caller must pass workspace= / use_workspace).
        assert_eq!(resolve_default_workspace(None, None, "  "), WorkspaceResolution::Unresolved);

        // empty explicit + empty-name pin are treated as absent.
        let empty = ActiveWorkspace { id: "id".into(), name: String::default() };
        assert_eq!(
            resolved(resolve_default_workspace(Some(""), Some(&empty), "cwdname")),
            ("cwdname".into(), "cwd", None)
        );
    }

    // ── Relay lanes (slice 1, item 2) ───────────────────────────────────────
    // Phase A pins the shapes; the schemas, arms and sender loop are phase-B
    // implementation. Tool names carry the `relay_` prefix (no contract fixes
    // MCP names; the prefix avoids collisions with future unprefixed tools).
    // Q-marked tests encode a recommendation, not a settled reading.

    const RELAY_TOOLS: &[&str] = &[
        "relay_register",
        "relay_heartbeat",
        "relay_reregister",
        "relay_unregister",
        "relay_get_tasks",
        "relay_wait_for_task",
        "relay_report_task",
        "relay_submit_review",
        "relay_ask_decision",
        "relay_answer_decision",
        "relay_send_message",
        "relay_plan_item",
        "relay_assign_task",
        "relay_merge_task",
        "relay_request_resource",
        "relay_release_resource",
        "relay_cancel_task",
        "relay_close_crew",
        // F1: force-handover.
        "relay_handover_task",
        // F8: step progress.
        "relay_post_step",
        "relay_limit_pause",
        // Queue cutover: the claim loop.
        "relay_claim_next",
        "relay_claim_task",
        "relay_claim_review",
        "relay_checkpoint_task",
        "relay_release_task",
        "relay_limit_resume",
        "relay_get_queue",
    ];

    const LANE_ID: &str = "01938931-0000-7000-8000-000000000001";
    const TOKEN: &str = "tok-test-1";

    fn auth_header(token: &str) -> (String, String) {
        ("authorization".into(), ["Bearer", token].join(" "))
    }

    fn lane_args(extra: Value) -> Value {
        let mut obj = extra.as_object().cloned().unwrap_or_default();
        obj.insert("lane_id".into(), json!(LANE_ID));
        obj.insert("lane_token".into(), json!(TOKEN));
        Value::Object(obj)
    }

    /// The request carries the token ONLY in the headers — never the path,
    /// query or body (tokens must not land in access logs).
    fn assert_token_only_in_headers(req: &DaemonRequest, token: &str) {
        assert!(!req.path.contains(token), "token in path: {}", req.path);
        for (k, v) in &req.query {
            assert!(!k.contains(token) && !v.contains(token), "token in query: {k}={v}");
        }
        if let Some(body) = &req.body {
            assert!(!body.to_string().contains(token), "token in body: {body}");
        }
        assert!(req.headers.contains(&auth_header(token)), "no auth header: {req:?}");
    }

    /// #399: every field the broker caps at 600 chars says so in its own
    /// parameter description, and `relay_register` says the caps are spelled
    /// out in the guidance it answers — so an MCP lane learns the cap from the
    /// catalog, never from a 422.
    #[test]
    fn relay_tools_name_the_600_char_cap_on_every_capped_field() {
        let ts = tools();
        for (tool, param) in [
            ("relay_send_message", "text"),
            ("relay_assign_task", "brief"),
            ("relay_report_task", "summary"),
            ("relay_submit_review", "summary"),
            ("relay_ask_decision", "question"),
            ("relay_answer_decision", "note"),
            ("relay_merge_task", "note"),
            ("relay_handover_task", "note"),
            ("relay_limit_pause", "note"),
            ("relay_post_step", "title"),
            ("relay_post_step", "reason"),
        ] {
            let desc = tool_named(&ts, tool)["inputSchema"]["properties"][param]["description"]
                .as_str()
                .unwrap_or_else(|| panic!("{tool}.{param} has no description"));
            assert!(desc.contains("600"), "{tool}.{param} must name the 600-char cap: {desc}");
        }
        let register = tool_named(&ts, "relay_register")["description"].as_str().unwrap();
        assert!(
            register.contains("600"),
            "relay_register points a lane at the caps its guidance spells out: {register}"
        );
    }

    #[test]
    fn relay_tools_are_listed() {
        let tools = handle_list_tools();
        let names: Vec<&str> =
            tools["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
        for tool in RELAY_TOOLS {
            assert!(names.contains(tool), "{tool} is listed");
        }
    }

    #[test]
    fn relay_register_requires_family_only() {
        // Queue cutover (#402): role defaults to contributor and crew_id to
        // the single active crew — only the family is required.
        assert_eq!(missing_required("relay_register", &json!({})), vec!["family"]);
        assert!(missing_required("relay_register", &json!({"family": "x"})).is_empty());
        assert!(
            missing_required("relay_register", &json!({"role": "contributor", "family": "x"}))
                .is_empty()
        );
    }

    // ── Queue cutover (phase 3): the claim loop over MCP ──

    #[test]
    fn relay_tool_list_names_the_queue_tools() {
        let ts = tools();
        for tool in [
            "relay_claim_next",
            "relay_claim_task",
            "relay_claim_review",
            "relay_checkpoint_task",
            "relay_release_task",
            "relay_limit_resume",
            "relay_get_queue",
        ] {
            let missing = missing_required(tool, &json!({}));
            assert!(
                missing.starts_with(&["lane_id".to_string(), "lane_token".to_string()]),
                "{tool} is a lane call: {missing:?}"
            );
            assert!(
                !tool_named(&ts, tool)["description"].as_str().unwrap_or("").is_empty(),
                "{tool} says what it does"
            );
        }
        for tool in [
            "relay_claim_task",
            "relay_claim_review",
            "relay_checkpoint_task",
            "relay_release_task",
        ] {
            assert_eq!(missing_required(tool, &lane_args(json!({}))), vec!["task_id"], "{tool}");
        }
        // A run is the person's to create: not a lane tool.
        assert!(ts.iter().all(|t| t["name"] != "relay_create_run"));
        let claim = tool_named(&ts, "relay_claim_next")["description"].as_str().unwrap();
        assert!(claim.contains("review") && claim.contains("never your own"), "{claim}");
        let checkpoint = tool_named(&ts, "relay_checkpoint_task");
        for key in ["current_step", "notes", "steps"] {
            assert!(
                checkpoint["inputSchema"]["properties"][key].is_object(),
                "checkpoint takes {key}"
            );
        }
        let release = tool_named(&ts, "relay_release_task")["inputSchema"]["properties"]["reason"]
            ["description"]
            .as_str()
            .unwrap();
        assert!(release.contains("600"), "the release reason names the cap: {release}");
        // The older tools say what the daemon now does.
        let get_tasks = tool_named(&ts, "relay_get_tasks")["description"].as_str().unwrap();
        assert!(
            get_tasks.contains("never starts") && get_tasks.contains("relay_claim_next"),
            "{get_tasks}"
        );
        let report = tool_named(&ts, "relay_report_task")["description"].as_str().unwrap();
        assert!(
            report.contains("relay_upstream_deps_unmet") && report.contains("floats"),
            "{report}"
        );
        let review = tool_named(&ts, "relay_submit_review")["description"].as_str().unwrap();
        assert!(review.contains("gate"), "{review}");
        let register = tool_named(&ts, "relay_register");
        assert!(register["inputSchema"]["properties"]["suggested_name"].is_object());
        assert!(
            register["inputSchema"]["properties"]["host"].is_object(),
            "#396: the editor the session runs in"
        );
        assert!(
            register["inputSchema"]["properties"]["role"]["description"]
                .as_str()
                .unwrap()
                .contains("contributor"),
            "role documents its default"
        );
        let wait = tool_named(&ts, "relay_wait_for_task");
        assert!(wait["inputSchema"]["properties"]["timeout_seconds"].is_object());
    }

    #[test]
    fn claim_next_dispatch_posts_with_bearer_and_no_token_in_body() {
        let req =
            daemon_request_for("relay_claim_next", &lane_args(json!({})), "/cwd", None).unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/tasks/claim_next");
        assert_eq!(req.body.as_ref().unwrap(), &json!({"lane_id": LANE_ID}));
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn claim_release_checkpoint_dispatch_name_the_task_and_forward_their_fields() {
        let t = "01938931-0000-7000-8000-0000000000f9";
        for (tool, op) in [("relay_claim_task", "claim"), ("relay_claim_review", "claim_review")] {
            let req =
                daemon_request_for(tool, &lane_args(json!({"task_id": t})), "/cwd", None).unwrap();
            assert_eq!(req.method, HttpMethod::Post, "{tool}");
            assert_eq!(req.path, format!("/api/relay/tasks/{t}/{op}"), "{tool}");
            assert_eq!(req.body.as_ref().unwrap(), &json!({"lane_id": LANE_ID}), "{tool}");
            assert_token_only_in_headers(&req, TOKEN);
        }
        let req = daemon_request_for(
            "relay_checkpoint_task",
            &lane_args(json!({
                "task_id": t, "current_step": "clippy", "notes": "two left",
                "steps": [{"key": "ddl", "title": "Apply", "state": "done"}],
            })),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.path, format!("/api/relay/tasks/{t}/checkpoint"));
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["current_step"], "clippy");
        assert_eq!(body["notes"], "two left");
        assert_eq!(body["steps"][0]["key"], "ddl");
        assert!(body.get("reason").is_none(), "absent stays absent");
        assert_token_only_in_headers(&req, TOKEN);
        let req = daemon_request_for(
            "relay_release_task",
            &lane_args(json!({"task_id": t, "reason": "Blocked on the schema."})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.path, format!("/api/relay/tasks/{t}/release"));
        assert_eq!(
            req.body.as_ref().unwrap(),
            &json!({"lane_id": LANE_ID, "reason": "Blocked on the schema."})
        );
        let req = daemon_request_for(
            "relay_release_task",
            &lane_args(json!({"task_id": t})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.body.as_ref().unwrap(), &json!({"lane_id": LANE_ID}));
    }

    #[test]
    fn limit_resume_and_get_queue_dispatch() {
        let req =
            daemon_request_for("relay_limit_resume", &lane_args(json!({})), "/cwd", None).unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/limit_resume");
        assert_eq!(req.body.as_ref().unwrap(), &json!({"lane_id": LANE_ID}));
        assert_token_only_in_headers(&req, TOKEN);
        let req =
            daemon_request_for("relay_get_queue", &lane_args(json!({})), "/cwd", None).unwrap();
        assert_eq!(req.method, HttpMethod::Get);
        assert_eq!(req.path, "/api/relay/queue");
        assert!(req.query.contains(&("lane_id".to_string(), LANE_ID.to_string())));
        assert!(req.body.is_none());
        assert_token_only_in_headers(&req, TOKEN);
    }

    fn env(pairs: &[(&str, &str)]) -> std::collections::HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// #455 5.2: the client name names the editor first; the values are the ones
    /// this machine's clients sent (design.md, task 5.1).
    #[test]
    fn detect_host_reads_the_client_name_first() {
        let none = env(&[]);
        assert_eq!(detect_host(Some("cursor-vscode"), &none), Some("cursor"));
        assert_eq!(detect_host(Some("Cursor"), &none), Some("cursor"));
        assert_eq!(detect_host(Some("Zed"), &none), Some("zed"));
        assert_eq!(detect_host(Some("Visual Studio Code"), &none), Some("vscode"));
        assert_eq!(detect_host(Some("windsurf-client"), &none), Some("windsurf"));
        assert_eq!(detect_host(Some("Kiro"), &none), Some("kiro"));
        // The client name wins over the terminal it was started from.
        assert_eq!(detect_host(Some("Zed"), &env(&[("TERM_PROGRAM", "vscode")])), Some("zed"));
    }

    /// #455 5.2: an assistant client falls through to `TERM_PROGRAM`.
    #[test]
    fn detect_host_falls_back_to_the_terminal_program() {
        let claude = Some("claude-code");
        assert_eq!(detect_host(claude, &env(&[("TERM_PROGRAM", "zed")])), Some("zed"));
        assert_eq!(
            detect_host(claude, &env(&[("TERM_PROGRAM", "vscode"), ("CURSOR_TRACE_ID", "abc")])),
            Some("cursor")
        );
        assert_eq!(detect_host(claude, &env(&[("TERM_PROGRAM", "vscode")])), Some("vscode"));
        assert_eq!(
            detect_host(claude, &env(&[("TERM_PROGRAM", "vscode"), ("CURSOR_TRACE_ID", "")])),
            Some("vscode"),
            "a blank trace id is no trace id"
        );
        assert_eq!(detect_host(None, &env(&[("TERM_PROGRAM", "zed")])), Some("zed"));
    }

    /// #455 5.2: detection never guesses.
    #[test]
    fn detect_host_gives_none_for_a_terminal_or_an_unknown_client() {
        assert_eq!(
            detect_host(Some("claude-code"), &env(&[("TERM_PROGRAM", "Apple_Terminal")])),
            None
        );
        assert_eq!(detect_host(Some("muse"), &env(&[])), None);
        assert_eq!(detect_host(None, &env(&[])), None);
        assert_eq!(detect_host(Some("claude-code"), &env(&[("TERM_PROGRAM", "iTerm.app")])), None);
    }

    /// #455 5.2: the register body carries what the binary detected, omits it when
    /// nothing was, and still forwards the self-reported host. A `host_detected`
    /// the assistant passed itself is never forwarded: only the binary detects.
    #[test]
    fn register_body_carries_the_detected_host_beside_the_reported_one() {
        let args = json!({"family": "claude-code", "host": "cursor"});
        let req = daemon_request_for(
            "relay_register",
            &with_detected_host(&args, Some("zed")),
            "/cwd",
            None,
        )
        .unwrap();
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["host_detected"], "zed");
        assert_eq!(body["host"], "cursor");

        let req =
            daemon_request_for("relay_register", &with_detected_host(&args, None), "/cwd", None)
                .unwrap();
        let body = req.body.as_ref().unwrap();
        assert!(body.get("host_detected").is_none(), "nothing detected: the key is omitted");
        assert_eq!(body["host"], "cursor");

        let forged = json!({"family": "claude-code", "host_detected": "zed"});
        let req =
            daemon_request_for("relay_register", &with_detected_host(&forged, None), "/cwd", None)
                .unwrap();
        assert!(req.body.as_ref().unwrap().get("host_detected").is_none());
    }

    #[test]
    fn register_dispatch_forwards_suggested_name_and_omits_role_when_absent() {
        let req = daemon_request_for(
            "relay_register",
            &json!({"family": "claude-code", "suggested_name": "worker-alpha", "host": "cursor"}),
            "/cwd",
            None,
        )
        .unwrap();
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["suggested_name"], "worker-alpha");
        assert_eq!(body["host"], "cursor", "#396: the host rides register");
        assert!(
            body.get("role").is_none(),
            "absent stays absent: the daemon defaults to contributor"
        );
        assert!(
            body.get("crew_id").is_none(),
            "absent stays absent: the daemon joins the active crew"
        );
        assert!(req.headers.iter().all(|(k, _)| k != "authorization"), "register mints the token");
    }

    #[test]
    fn wait_request_carries_timeout_seconds_when_given() {
        let req = build_relay_wait_request(LANE_ID, TOKEN, None, Some(30));
        assert!(
            req.query.contains(&("timeout_seconds".to_string(), "30".to_string())),
            "{:?}",
            req.query
        );
        assert!(!req.query.iter().any(|(k, _)| k == "timeout_ms"));
        // Both given: both ride; the daemon reads timeout_ms first.
        let req = build_relay_wait_request(LANE_ID, TOKEN, Some(5_000), Some(30));
        assert!(req.query.contains(&("timeout_ms".to_string(), "5000".to_string())));
        assert!(req.query.contains(&("timeout_seconds".to_string(), "30".to_string())));
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_lane_calls_require_identity() {
        for tool in ["relay_heartbeat", "relay_get_tasks", "relay_report_task"] {
            assert_eq!(
                missing_required(tool, &json!({})),
                vec!["lane_id", "lane_token"],
                "{tool} requires identity"
            );
        }
    }

    #[test]
    fn relay_register_posts_lane_shape_unauthenticated() {
        // Register MINTS the token, so it carries no auth header (consistent
        // with the daemon's localhost trust: tokens bind lane identity, not
        // machine access).
        let req = daemon_request_for(
            "relay_register",
            &json!({"role": "contributor", "family": "claude-code",
                    "crew_id": "c1", "capabilities": ["rust"]}),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/register");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["role"], "contributor");
        assert_eq!(body["family"], "claude-code");
        assert_eq!(body["crew_id"], "c1");
        assert_eq!(body["capabilities"], json!(["rust"]));
        assert!(req.headers.is_empty());
    }

    #[test]
    fn relay_heartbeat_posts_with_auth() {
        let req =
            daemon_request_for("relay_heartbeat", &lane_args(json!({})), "/cwd", None).unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/heartbeat");
        assert_eq!(req.body.as_ref().unwrap()["lane_id"], LANE_ID);
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_get_tasks_gets_with_auth() {
        let req =
            daemon_request_for("relay_get_tasks", &lane_args(json!({})), "/cwd", None).unwrap();
        assert_eq!(req.method, HttpMethod::Get);
        assert_eq!(req.path, "/api/relay/tasks");
        assert!(req.query.contains(&("lane_id".to_string(), LANE_ID.to_string())));
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_wait_is_inline_for_the_long_hold() {
        // A hold of up to 50 s needs the binary's longer-timeout client, so
        // `daemon_request_for` returns None (the infer/embed pattern, Q10).
        assert!(
            daemon_request_for("relay_wait_for_task", &lane_args(json!({})), "/cwd", None)
                .is_none()
        );
    }

    #[test]
    fn relay_wait_builder_shapes_hold_open() {
        let req = build_relay_wait_request(LANE_ID, TOKEN, Some(5_000), None);
        assert_eq!(req.method, HttpMethod::Get);
        assert_eq!(req.path, "/api/relay/tasks/wait");
        assert!(req.query.contains(&("lane_id".to_string(), LANE_ID.to_string())));
        assert!(req.query.contains(&("timeout_ms".to_string(), "5000".to_string())));
        assert_token_only_in_headers(&req, TOKEN);
        // Omitted → the key is absent (never null-filled); the daemon
        // applies its default.
        let req = build_relay_wait_request(LANE_ID, TOKEN, None, None);
        assert!(!req.query.iter().any(|(k, _)| k == "timeout_ms"));
        assert!(!req.query.iter().any(|(k, _)| k == "timeout_seconds"));
    }

    #[test]
    fn relay_assign_splits_caller_and_assignee() {
        // Q13 settled: `lane_id` is the calling coordinator, `to_lane` the
        // assignee; both uuids (Q1 settled).
        let to_lane = "01938931-0000-7000-8000-000000000002";
        let req = daemon_request_for(
            "relay_assign_task",
            &lane_args(json!({"task_id": "t1", "to_lane": to_lane,
                              "title": "T", "phase": "tests"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/tasks/t1/assign");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["lane_id"], LANE_ID);
        assert_eq!(body["to_lane"], to_lane);
        assert_eq!(body["phase"], "tests");
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_report_forwards_turn_shape() {
        let req = daemon_request_for(
            "relay_report_task",
            &lane_args(json!({"task_id": "t1", "phase": "impl", "round": 2,
                              "summary": {"changed": "c", "look_at": "l", "flags": null},
                              "files": [{"path": "a", "added": 1, "removed": 0}]})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.path, "/api/relay/tasks/t1/report");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["phase"], "impl");
        assert_eq!(body["round"], 2);
        assert_eq!(body["summary"]["changed"], "c");
        assert_eq!(body["files"][0]["path"], "a");
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_report_forwards_partial_flag() {
        // F1: an explicit partial flag rides to the daemon; omitted it
        // stays absent (never null-filled) and the report is full.
        let req = daemon_request_for(
            "relay_report_task",
            &lane_args(json!({"task_id": "t1", "phase": "impl", "round": 1,
                              "summary": {"changed": "c"}, "partial": true})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.path, "/api/relay/tasks/t1/report");
        assert_eq!(req.body.as_ref().unwrap()["partial"].as_bool(), Some(true));
        let req = daemon_request_for(
            "relay_report_task",
            &lane_args(json!({"task_id": "t1", "phase": "impl", "round": 1,
                              "summary": {"changed": "c"}})),
            "/cwd",
            None,
        )
        .unwrap();
        assert!(req.body.as_ref().unwrap().get("partial").is_none());
    }

    #[test]
    fn relay_post_step_sends_step_with_auth() {
        // F8: a step update posts lane_id + key/title/state to the steps
        // route, the token riding the Authorization header only.
        let req = daemon_request_for(
            "relay_post_step",
            &lane_args(
                json!({"task_id": "t1", "key": "scaffold", "title": "Scaffold", "state": "open"}),
            ),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/tasks/t1/steps");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["lane_id"], LANE_ID);
        assert_eq!(body["key"], "scaffold");
        assert_eq!(body["state"], "open");
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_handover_posts_with_auth() {
        // F1: handover posts lane_id + to_lane to the task route, the
        // token riding the Authorization header only.
        let req = daemon_request_for(
            "relay_handover_task",
            &lane_args(json!({"task_id": "t1", "to_lane": LANE_ID})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/tasks/t1/handover");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["lane_id"], LANE_ID);
        assert_eq!(body["to_lane"], LANE_ID);
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_limit_pause_posts_with_auth() {
        // Limit exhaustion posts lane_id + scope (+ optional resumes_at /
        // note) to the pause route, the token on the header only; scope
        // is required.
        assert_eq!(missing_required("relay_limit_pause", &lane_args(json!({}))), vec!["scope"]);
        let req = daemon_request_for(
            "relay_limit_pause",
            &lane_args(json!({"scope": "weekly", "resumes_at": "2030-01-01T00:00:00Z"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/limit_pause");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["lane_id"], LANE_ID);
        assert_eq!(body["scope"], "weekly");
        assert_eq!(body["resumes_at"], "2030-01-01T00:00:00Z");
        assert!(body.get("note").is_none());
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_message_requires_to_and_text() {
        assert_eq!(
            missing_required("relay_send_message", &lane_args(json!({}))),
            vec!["to", "text"]
        );
        let req = daemon_request_for(
            "relay_send_message",
            &lane_args(json!({"to": {"kind": "everyone"}, "text": "hi"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/messages");
        assert_eq!(req.body.as_ref().unwrap()["text"], "hi");
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_lane_surface_daemon_set() {
        // Q12 settled: lanes omit `surface`; the daemon sets `lane`. The MCP
        // schema never requires it, and forwards it verbatim when given (the
        // daemon validates).
        assert!(
            missing_required(
                "relay_send_message",
                &lane_args(json!({"to": {"kind": "lane", "lane_id": LANE_ID}, "text": "hi"}))
            )
            .is_empty()
        );
        let req = daemon_request_for(
            "relay_send_message",
            &lane_args(json!({"to": {"kind": "everyone"}, "text": "hi", "surface": "desktop"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.body.as_ref().unwrap()["surface"], "desktop");
        let req = daemon_request_for(
            "relay_send_message",
            &lane_args(json!({"to": {"kind": "everyone"}, "text": "hi"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert!(req.body.as_ref().unwrap().get("surface").is_none());
    }

    #[test]
    fn relay_register_forwards_crew_mint_fields() {
        // Q6 settled: a coordinator's mint carries goal/repo_key/workspace_id.
        let req = daemon_request_for(
            "relay_register",
            &json!({"role": "coordinator", "family": "claude-code",
                    "goal": "Ship it", "repo_key": "github.com/o/r", "workspace_id": "w1"}),
            "/cwd",
            None,
        )
        .unwrap();
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["goal"], "Ship it");
        assert_eq!(body["repo_key"], "github.com/o/r");
        assert_eq!(body["workspace_id"], "w1");
    }

    // ── Part 2: the remaining tools' request shapes ──

    #[test]
    fn relay_reregister_and_unregister_post_with_auth() {
        for tool in ["relay_reregister", "relay_unregister"] {
            let req = daemon_request_for(tool, &lane_args(json!({})), "/cwd", None).unwrap();
            assert_eq!(req.method, HttpMethod::Post);
            assert_eq!(req.path, format!("/api/relay/{}", tool.strip_prefix("relay_").unwrap()));
            assert_eq!(req.body.as_ref().unwrap()["lane_id"], LANE_ID);
            assert_token_only_in_headers(&req, TOKEN);
        }
    }

    #[test]
    fn relay_submit_review_posts_turn_shape() {
        let req = daemon_request_for(
            "relay_submit_review",
            &lane_args(json!({"task_id": "t1", "verdict": "approved", "summary": "Clean."})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/tasks/t1/review");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["verdict"], "approved");
        assert_eq!(body["summary"], "Clean.");
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_ask_posts_decision_shape() {
        let req = daemon_request_for(
            "relay_ask_decision",
            &lane_args(json!({"question": "Where?",
                              "options": [{"id": "db", "label": "Db"}],
                              "blocks": ["t1"], "asked_of": "person"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/decisions");
        assert_eq!(req.body.as_ref().unwrap()["asked_of"], "person");
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_answer_posts_to_decision() {
        let req = daemon_request_for(
            "relay_answer_decision",
            &lane_args(json!({"decision_id": "d1", "option": "db"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/decisions/d1/answer");
        assert_eq!(req.body.as_ref().unwrap()["option"], "db");
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_ask_forwards_a_forms_fields_in_the_lanes_order_389() {
        // Without a layout, the order the lane wrote `properties` in is the
        // order the form shows; a sorted map would reorder it before the daemon.
        let args: Value = serde_json::from_str(
            r#"{"question": "Where?", "asked_of": "person", "response": {"schema": {
                "type": "object", "properties": {
                    "target": {"type": "string"}, "count": {"type": "integer"},
                    "ship": {"type": "boolean"}}}}}"#,
        )
        .unwrap();
        let req = daemon_request_for("relay_ask_decision", &lane_args(args), "/cwd", None).unwrap();
        let body = req.body.unwrap();
        let names: Vec<&str> = body["response"]["schema"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(names, ["target", "count", "ship"]);
    }

    #[test]
    fn relay_ask_and_answer_forward_a_form_389() {
        let response = json!({"schema": {"type": "object",
            "properties": {"path": {"type": "string"}}, "required": ["path"]}});
        let req = daemon_request_for(
            "relay_ask_decision",
            &lane_args(json!({"question": "Where?", "response": response, "asked_of": "person"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.body.as_ref().unwrap()["response"], response);
        let req = daemon_request_for(
            "relay_answer_decision",
            &lane_args(json!({"decision_id": "d1", "values": {"path": "src/"}})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.body.as_ref().unwrap()["values"], json!({"path": "src/"}));
        assert!(req.body.as_ref().unwrap().get("option").is_none());
    }

    #[test]
    fn relay_plan_posts_item_shape() {
        let req = daemon_request_for(
            "relay_plan_item",
            &lane_args(json!({"title": "T", "phase": "tests", "repo_key": "github.com/o/r"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/tasks/plan");
        assert_eq!(req.body.as_ref().unwrap()["phase"], "tests");
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_merge_posts_merge_shape() {
        let req = daemon_request_for(
            "relay_merge_task",
            &lane_args(json!({"task_id": "t1", "commits": ["abc"], "into": "develop"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/tasks/t1/merge");
        assert_eq!(req.body.as_ref().unwrap()["into"], "develop");
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_cancel_posts_cancel_shape() {
        let req = daemon_request_for(
            "relay_cancel_task",
            &lane_args(json!({"task_id": "t1"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/tasks/t1/cancel");
        assert_eq!(req.body.as_ref().unwrap()["lane_id"], LANE_ID);
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_close_posts_close_shape() {
        let req = daemon_request_for(
            "relay_close_crew",
            &lane_args(json!({"crew_id": "c1"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/crews/c1/close");
        assert_eq!(req.body.as_ref().unwrap()["lane_id"], LANE_ID);
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_cancel_close_require_ids() {
        assert!(
            missing_required("relay_cancel_task", &lane_args(json!({})))
                .contains(&"task_id".to_string())
        );
        assert!(
            missing_required("relay_close_crew", &lane_args(json!({})))
                .contains(&"crew_id".to_string())
        );
    }

    #[test]
    fn relay_required_args_per_tool() {
        // to_lane is required: unassigned tasks are plan's, not assign's.
        assert!(
            missing_required("relay_assign_task", &lane_args(json!({"task_id": "t1"})))
                .contains(&"to_lane".to_string())
        );
        assert_eq!(
            missing_required("relay_submit_review", &lane_args(json!({"task_id": "t1"}))),
            vec!["verdict", "summary"]
        );
        // #389: options or response, option or values — the daemon enforces one-of.
        assert_eq!(
            missing_required("relay_ask_decision", &lane_args(json!({}))),
            vec!["question", "asked_of"]
        );
        assert_eq!(
            missing_required("relay_answer_decision", &lane_args(json!({}))),
            vec!["decision_id"]
        );
    }

    #[test]
    fn relay_existing_tools_unaffected() {
        // Guard: the phase-B match insertion must not move existing arms.
        let req = daemon_request_for(
            "update_phase",
            &json!({ "phase": "build", "workspace": "torii" }),
            "/cwd",
            Some("sensei"),
        )
        .unwrap();
        assert_eq!(req.path, "/api/state/torii");
        let req = daemon_request_for("search", &json!({ "query": "foo" }), "/cwd", Some("sensei"))
            .unwrap();
        assert_eq!(req.path, "/api/mcp/call");
    }

    #[test]
    fn relay_resource_tools_are_listed() {
        let tools = handle_list_tools();
        let names: Vec<&str> =
            tools["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
        for tool in ["relay_request_resource", "relay_release_resource"] {
            assert!(names.contains(&tool), "{tool} is listed");
        }
    }

    #[test]
    fn relay_request_resource_posts_shape() {
        assert_eq!(
            missing_required("relay_request_resource", &lane_args(json!({}))),
            vec!["resource"]
        );
        let req = daemon_request_for(
            "relay_request_resource",
            &lane_args(json!({"resource": "rust-build"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/resources/request");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["lane_id"], LANE_ID);
        assert_eq!(body["resource"], "rust-build");
        assert_token_only_in_headers(&req, TOKEN);
    }

    #[test]
    fn relay_release_resource_posts_shape() {
        assert_eq!(
            missing_required("relay_release_resource", &lane_args(json!({}))),
            vec!["resource"]
        );
        let req = daemon_request_for(
            "relay_release_resource",
            &lane_args(json!({"resource": "rust-build"})),
            "/cwd",
            None,
        )
        .unwrap();
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.path, "/api/relay/resources/release");
        let body = req.body.as_ref().unwrap();
        assert_eq!(body["lane_id"], LANE_ID);
        assert_eq!(body["resource"], "rust-build");
        assert_token_only_in_headers(&req, TOKEN);
    }
}
