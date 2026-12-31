//! The route table against the toggles' module map: every API route is either
//! mapped to a module or explicitly core plumbing. It reads `routes.rs`, so it
//! lives beside it (moved from `toggles`, architecture step 9c).

/// Every API/hook route in routes.rs is either module-mapped or
/// explicitly ungated (core plumbing). A new route fails this test
/// until it gets a mapping decision — the table cannot silently rot.
#[test]
fn every_api_route_has_a_module() {
    let src = include_str!("routes.rs");
    let mut unmapped = Vec::new();
    for lit in extract_route_literals(src) {
        // Test-only URIs (fixtures, not routes).
        if lit.contains("_test") || lit.contains("not-a-uuid") || lit.contains("no-such-write") {
            continue;
        }
        let path = lit.split('?').next().unwrap_or(lit.as_str());
        if sensei_engine::toggles::module_for_path(path).is_none() && !is_core_plumbing(path) {
            unmapped.push(lit);
        }
    }
    assert!(unmapped.is_empty(), "routes without a module mapping: {unmapped:?}");
}

/// Core plumbing, deliberately ungated — must match the `None` arms of
/// `module_for_path` (anything here that gains a mapping fails open in
/// the wrong direction, loudly, via this test's sibling assertions).
fn is_core_plumbing(path: &str) -> bool {
    path == "/health"
        || path.starts_with("/api/auth")
        || path.starts_with("/api/user")
        || path.starts_with("/api/config")
        || path.starts_with("/api/remove")
        || path.starts_with("/api/mcp")
        || path.starts_with("/api/state")
        || path.starts_with("/api/toggles")
        // The nav's add-on list: entitlement is per entry, by module (relay spec E3).
        || path == "/api/addons"
        // Builds-volume status (core #30): read-only disk diagnosis, like /health.
        || path.starts_with("/api/builds")
        // Workflow transport (#41/#42): config resolution + gated runs +
        // approvals + atomic actions — daemon core plumbing like /api/state.
        || path.starts_with("/api/workflow")
        || path.starts_with("/hook/")
}

fn extract_route_literals(src: &str) -> Vec<String> {
    // Route registrations look like .route("/api/...") or .route("/hook/...")
    // (also "/health"). Tests use the same shape; fixtures filter above.
    let mut out = Vec::new();
    for part in src.split(".route(\"") {
        let Some(end) = part.find('"') else { continue };
        let lit = &part[..end];
        if lit.starts_with("/api/") || lit.starts_with("/hook/") || lit == "/health" {
            out.push(lit.to_string());
        }
    }
    out.sort();
    out.dedup();
    out
}
