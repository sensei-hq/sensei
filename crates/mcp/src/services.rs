//! Add-on MCP tools (relay spec E2): the server lists the tools each
//! registered service offers and forwards their calls to it.
//!
//! The contract an add-on implements, on its loopback `base_url`:
//! - `GET /mcp/tools` → `{"tools": [{"name", "description", "inputSchema", "timeout_secs"?}]}`
//! - `POST /mcp/call` with `{"name", "arguments", "context": {"cwd", "host"}}` → an MCP
//!   tool result (`{"content": [...], "isError"?}`).
//!
//! Host tools always win: a service tool that shadows one is dropped, and a
//! name two services claim is dropped from both. Under a verified toggle
//! manifest a service lists only with its module `on`; with none, as the
//! daemon's nav does. The add-on verifies its own entitlement (E8).
//! The daemon's credentials are never sent to a service.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use sensei_foundation::services::{Capability, ServiceManifest, ServiceRegistry};
use sensei_foundation::toggles::ToggleManifest;
use serde_json::{Value, json};

/// A call's timeout when the service names none.
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;
/// The longest hold a service may ask for.
pub const MAX_TIMEOUT_SECS: u64 = 300;
/// How long a listing may take before the service's tools are left out.
pub const LIST_TIMEOUT: Duration = Duration::from_secs(3);

/// One tool a service offers, with where and how long to call it.
#[derive(Debug, Clone, PartialEq)]
pub struct ServiceTool {
    pub service: String,
    pub base_url: String,
    pub name: String,
    /// The tool as `tools/list` shows it (name, description, inputSchema).
    pub definition: Value,
    pub timeout: Duration,
}

/// The services whose tools may be listed: those offering MCP tools whose
/// module the verified manifest has `on`. With no manifest (a fresh install)
/// every module is on, the daemon's own rule, so the nav and the tools agree.
pub fn listed_services<'a>(
    registry: &'a ServiceRegistry,
    toggles: Option<&ToggleManifest>,
) -> Vec<&'a ServiceManifest> {
    registry
        .services
        .iter()
        .filter(|s| s.has(Capability::McpTools))
        .filter(|s| {
            toggles.is_none_or(|t| t.modules.get(&s.module).is_some_and(|m| m.state == "on"))
        })
        .collect()
}

/// The tools in one service's listing, and the problems that left any out.
pub fn tools_from_listing(
    service: &ServiceManifest,
    listing: &Value,
    host_names: &HashSet<String>,
) -> (Vec<ServiceTool>, Vec<String>) {
    let Some(entries) = listing.get("tools").and_then(Value::as_array) else {
        return (
            vec![],
            vec![format!("service `{}`: its tool listing has no `tools` array", service.name)],
        );
    };
    let mut tools = Vec::new();
    let mut problems = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let Some(name) = entry.get("name").and_then(Value::as_str).filter(|n| is_tool_name(n))
        else {
            problems.push(format!(
                "service `{}`: tool #{i} has no valid name (lowercase letters, digits, `_`) — dropped",
                service.name
            ));
            continue;
        };
        if host_names.contains(name) {
            problems.push(format!(
                "service `{}`: tool `{name}` shadows a host tool — dropped",
                service.name
            ));
            continue;
        }
        let secs = entry
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .map_or(DEFAULT_TIMEOUT_SECS, |s| s.clamp(1, MAX_TIMEOUT_SECS));
        let mut definition = entry.clone();
        if let Some(fields) = definition.as_object_mut() {
            fields.remove("timeout_secs");
        }
        tools.push(ServiceTool {
            service: service.name.clone(),
            base_url: service.base_url.clone(),
            name: name.to_string(),
            definition,
            timeout: Duration::from_secs(secs),
        });
    }
    (tools, problems)
}

fn is_tool_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Every service's tools together, a name two services claim dropped from both.
pub fn merge(per_service: Vec<Vec<ServiceTool>>) -> (Vec<ServiceTool>, Vec<String>) {
    let all: Vec<ServiceTool> = per_service.into_iter().flatten().collect();
    let mut owners: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for tool in &all {
        owners.entry(tool.name.as_str()).or_default().push(tool.service.as_str());
    }
    let problems = owners
        .iter()
        .filter(|(_, services)| services.len() > 1)
        .map(|(name, services)| {
            let services: Vec<String> = services.iter().map(|s| format!("`{s}`")).collect();
            format!(
                "tool `{name}` is offered by services {} — dropped from all",
                services.join(", ")
            )
        })
        .collect();
    let kept = all.iter().filter(|t| owners[t.name.as_str()].len() == 1).cloned().collect();
    (kept, problems)
}

/// The service tool a call names, if a service offers it. Host tools never
/// reach here: a listing drops a service tool that shadows one.
pub fn route<'a>(name: &str, routes: &'a [ServiceTool]) -> Option<&'a ServiceTool> {
    routes.iter().find(|t| t.name == name)
}

/// `base_url` joined with an endpoint path.
pub fn endpoint(base_url: &str, path: &str) -> String {
    format!("{}{path}", base_url.trim_end_matches('/'))
}

/// Ask each listed service for its tools.
pub fn fetch_tools(
    client: &reqwest::blocking::Client,
    services: &[&ServiceManifest],
    host_names: &HashSet<String>,
) -> (Vec<ServiceTool>, Vec<String>) {
    let mut per_service = Vec::new();
    let mut problems = Vec::new();
    for service in services {
        match fetch_listing(client, service) {
            Ok(listing) => {
                let (tools, found) = tools_from_listing(service, &listing, host_names);
                per_service.push(tools);
                problems.extend(found);
            }
            Err(e) => problems.push(format!("service `{}`: tools not listed: {e}", service.name)),
        }
    }
    let (tools, clashes) = merge(per_service);
    problems.extend(clashes);
    (tools, problems)
}

fn fetch_listing(
    client: &reqwest::blocking::Client,
    service: &ServiceManifest,
) -> Result<Value, String> {
    let url = endpoint(&service.base_url, "/mcp/tools");
    let resp = client
        .get(&url)
        .timeout(LIST_TIMEOUT)
        .send()
        .map_err(|e| format!("unreachable at {url}: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("{url} answered {status}"));
    }
    resp.json::<Value>().map_err(|e| format!("{url} answered unreadable JSON: {e}"))
}

/// Forward one call to the service that offers the tool.
pub fn call(
    client: &reqwest::blocking::Client,
    tool: &ServiceTool,
    arguments: &Value,
    cwd: &str,
    host: Option<&str>,
) -> Value {
    let url = endpoint(&tool.base_url, "/mcp/call");
    let body = json!({
        "name": tool.name,
        "arguments": arguments,
        "context": {"cwd": cwd, "host": host},
    });
    let failed = |why: String| {
        json!({
            "content": [{"type": "text", "text": format!("{}: service `{}` {why}", tool.name, tool.service)}],
            "isError": true
        })
    };
    let resp = match client.post(&url).timeout(tool.timeout).json(&body).send() {
        Ok(resp) => resp,
        Err(e) => return failed(format!("is unreachable at {url}: {e}")),
    };
    let status = resp.status();
    let text = match resp.text() {
        Ok(text) => text,
        Err(e) => return failed(format!("answered {status} with an unreadable body: {e}")),
    };
    if !status.is_success() {
        return failed(format!("answered {status}: {text}"));
    }
    match serde_json::from_str::<Value>(&text) {
        Ok(result) if result.get("content").is_some_and(Value::is_array) => result,
        Ok(_) => failed(format!("answered {status} with no tool result (`content` array): {text}")),
        Err(e) => failed(format!("answered {status} with unreadable JSON: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sensei_foundation::toggles::ModuleState;

    fn service(name: &str, module: &str, caps: &[Capability]) -> ServiceManifest {
        ServiceManifest {
            name: name.into(),
            base_url: "http://127.0.0.1:7799".into(),
            module: module.into(),
            ui: None,
            capabilities: caps.to_vec(),
        }
    }

    fn toggles(modules: &[(&str, &str)]) -> ToggleManifest {
        ToggleManifest {
            release: "test".into(),
            modules: modules
                .iter()
                .map(|(m, s)| (m.to_string(), ModuleState { state: s.to_string() }))
                .collect(),
        }
    }

    fn host(names: &[&str]) -> HashSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn only_entitled_services_offering_tools_are_listed() {
        let registry = ServiceRegistry {
            services: vec![
                service("on", "paid", &[Capability::McpTools]),
                service("off", "paid-off", &[Capability::McpTools]),
                service("unknown", "not-in-manifest", &[Capability::McpTools]),
                service("odd", "odd", &[Capability::McpTools]),
                service("notools", "paid", &[Capability::RunNudges]),
            ],
            rejected: vec![],
        };
        let t = toggles(&[("paid", "on"), ("paid-off", "off"), ("odd", "maybe")]);
        let names: Vec<_> =
            listed_services(&registry, Some(&t)).iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["on"]);
    }

    #[test]
    fn without_a_manifest_every_service_offering_tools_is_listed() {
        // The daemon's rule for a fresh install (no manifest = all on), so the
        // nav and the tools agree; the add-on verifies its entitlement itself (E8).
        let registry = ServiceRegistry {
            services: vec![
                service("a", "paid", &[Capability::McpTools]),
                service("notools", "paid", &[Capability::RunNudges]),
            ],
            rejected: vec![],
        };
        let names: Vec<_> =
            listed_services(&registry, None).iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["a"]);
    }

    #[test]
    fn a_listing_yields_its_tools_with_their_timeouts() {
        let s = service("fake", "fake", &[Capability::McpTools]);
        let listing = json!({"tools": [
            {"name": "fake_ping", "description": "Ping.", "inputSchema": {"type": "object"}},
            {"name": "fake_hold", "description": "Hold.", "inputSchema": {"type": "object"}, "timeout_secs": 90},
            {"name": "fake_forever", "description": "Too long.", "inputSchema": {"type": "object"}, "timeout_secs": 100000},
        ]});
        let (tools, problems) = tools_from_listing(&s, &listing, &host(&["search"]));
        assert_eq!(problems, Vec::<String>::new());
        let got: Vec<_> = tools.iter().map(|t| (t.name.as_str(), t.timeout.as_secs())).collect();
        assert_eq!(got, [("fake_ping", 30), ("fake_hold", 90), ("fake_forever", MAX_TIMEOUT_SECS)]);
        assert_eq!(tools[0].service, "fake");
        assert_eq!(tools[0].base_url, "http://127.0.0.1:7799");
        // What tools/list shows carries no routing detail.
        assert_eq!(
            tools[1].definition,
            json!({"name": "fake_hold", "description": "Hold.", "inputSchema": {"type": "object"}})
        );
    }

    #[test]
    fn a_tool_shadowing_a_host_tool_or_without_a_name_is_dropped_and_said() {
        let s = service("fake", "fake", &[Capability::McpTools]);
        let listing = json!({"tools": [
            {"name": "search", "description": "Mine now.", "inputSchema": {}},
            {"description": "Nameless.", "inputSchema": {}},
            {"name": "Bad Name", "description": "x", "inputSchema": {}},
            {"name": "fake_ok", "description": "Fine.", "inputSchema": {}},
        ]});
        let (tools, problems) = tools_from_listing(&s, &listing, &host(&["search"]));
        let names: Vec<_> = tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["fake_ok"]);
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].contains("search") && problems[0].contains("fake"), "{problems:?}");
    }

    #[test]
    fn a_listing_without_a_tools_array_is_a_problem() {
        let s = service("fake", "fake", &[Capability::McpTools]);
        let (tools, problems) = tools_from_listing(&s, &json!({"nope": 1}), &host(&[]));
        assert!(tools.is_empty());
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("fake"));
    }

    #[test]
    fn a_name_two_services_claim_is_dropped_from_both() {
        let tool = |svc: &str, name: &str| ServiceTool {
            service: svc.into(),
            base_url: "http://127.0.0.1:1".into(),
            name: name.into(),
            definition: json!({"name": name}),
            timeout: Duration::from_secs(30),
        };
        let (tools, problems) = merge(vec![
            vec![tool("a", "shared"), tool("a", "a_only")],
            vec![tool("b", "shared"), tool("b", "b_only")],
        ]);
        let names: Vec<_> = tools.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["a_only", "b_only"]);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("shared"));
    }

    #[test]
    fn an_endpoint_joins_the_base_url() {
        assert_eq!(
            endpoint("http://127.0.0.1:7799", "/mcp/tools"),
            "http://127.0.0.1:7799/mcp/tools"
        );
        assert_eq!(
            endpoint("http://127.0.0.1:7799/", "/mcp/call"),
            "http://127.0.0.1:7799/mcp/call"
        );
        assert_eq!(
            endpoint("http://127.0.0.1:7799/api", "/mcp/call"),
            "http://127.0.0.1:7799/api/mcp/call"
        );
    }
}
