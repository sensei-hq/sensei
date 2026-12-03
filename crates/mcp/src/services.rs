//! Add-on MCP tools (relay spec E2): the server lists the tools each
//! registered service offers and forwards their calls to it.
//!
//! The contract an add-on implements, on its loopback `base_url`:
//! - `GET /mcp/tools` → `{"tools": [{"name", "description", "inputSchema", "timeout_secs"?}]}`
//! - `POST /mcp/call` with `{"name", "arguments", "context": {"cwd", "host"}}` → an MCP
//!   tool result (`{"content": [...], "isError"?}`).
//!
//! Host tools always win: a service tool that shadows one is dropped, and a
//! name two services claim is dropped from both. A paid add-on fails closed:
//! its tools list only under a verified toggle manifest with its module `on`.
//! The daemon's credentials are never sent to a service.

use std::collections::HashSet;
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
/// module the verified manifest has `on`.
pub fn listed_services<'a>(
    registry: &'a ServiceRegistry,
    toggles: &ToggleManifest,
) -> Vec<&'a ServiceManifest> {
    let _ = (registry, toggles, Capability::McpTools);
    vec![]
}

/// The tools in one service's listing, and the problems that left any out.
pub fn tools_from_listing(
    service: &ServiceManifest,
    listing: &Value,
    host_names: &HashSet<String>,
) -> (Vec<ServiceTool>, Vec<String>) {
    let _ = (service, listing, host_names);
    (vec![], vec![])
}

/// Every service's tools together, a name two services claim dropped from both.
pub fn merge(per_service: Vec<Vec<ServiceTool>>) -> (Vec<ServiceTool>, Vec<String>) {
    let _ = per_service;
    (vec![], vec![])
}

/// `base_url` joined with an endpoint path.
pub fn endpoint(base_url: &str, path: &str) -> String {
    let _ = (base_url, path);
    String::new()
}

/// Ask each listed service for its tools.
pub fn fetch_tools(
    client: &reqwest::blocking::Client,
    services: &[&ServiceManifest],
    host_names: &HashSet<String>,
) -> (Vec<ServiceTool>, Vec<String>) {
    let _ = (client, services, host_names);
    (vec![], vec![])
}

/// Forward one call to the service that offers the tool.
pub fn call(
    client: &reqwest::blocking::Client,
    tool: &ServiceTool,
    arguments: &Value,
    cwd: &str,
    host: Option<&str>,
) -> Value {
    let _ = (client, tool, arguments, cwd, host);
    json!({})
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
            listed_services(&registry, &t).iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["on"]);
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
