//! `sensei auth-mode` — list assistant/gateway auth modes, or transition
//! one surface between `api-key` and `subscription` through the daemon's
//! transition endpoints (openspec assistant-auth-modes). The daemon owns
//! validation, the config flip, and the history row; this verb only
//! asks and reports — including refusals with their remedy.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_arg_parses_router_and_assistant() {
        assert_eq!(
            parse_surface("router:anthropic"),
            Some((SurfaceKind::Router, "anthropic".to_string()))
        );
        assert_eq!(
            parse_surface("assistant:claude-code"),
            Some((SurfaceKind::Assistant, "claude-code".to_string()))
        );
        assert_eq!(parse_surface("anthropic"), None);
        assert_eq!(parse_surface("router:"), None);
        assert_eq!(parse_surface("bogus:anthropic"), None);
    }

    #[test]
    fn mode_arg_accepts_hyphen_and_underscore_spellings() {
        assert_eq!(parse_mode("subscription"), Some("subscription"));
        assert_eq!(parse_mode("api-key"), Some("api_key"));
        assert_eq!(parse_mode("api_key"), Some("api_key"));
        assert_eq!(parse_mode("bogus"), None);
    }

    #[test]
    fn outcome_line_renders_committed_noop_and_refused() {
        let committed = serde_json::json!({ "outcome": "committed", "from": "api_key", "to": "subscription" });
        assert_eq!(outcome_line(&committed), "committed: api_key -> subscription");
        let noop = serde_json::json!({ "outcome": "noop", "mode": "subscription" });
        assert_eq!(outcome_line(&noop), "already subscription (no change)");
        let refused = serde_json::json!({ "outcome": "refused", "error": "target subscription credential does not resolve" });
        assert_eq!(
            outcome_line(&refused),
            "refused: target subscription credential does not resolve"
        );
    }
}
