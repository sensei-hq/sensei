//! `sensei auth-mode` — list assistant/gateway auth modes, or transition
//! one surface between `api-key` and `subscription` through the daemon's
//! transition endpoints (openspec assistant-auth-modes). The daemon owns
//! validation, the config flip, and the history row; this verb only
//! asks and reports — including refusals with their remedy.

use serde_json::Value;

/// Which kind of surface a transition targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceKind {
    Router,
    Assistant,
}

/// Parse `router:<id>` / `assistant:<id>`; anything else is usage error,
/// never a guess at which surface was meant.
pub fn parse_surface(surface: &str) -> Option<(SurfaceKind, String)> {
    let (kind, id) = surface.split_once(':')?;
    if id.is_empty() {
        return None;
    }
    let kind = match kind {
        "router" => SurfaceKind::Router,
        "assistant" => SurfaceKind::Assistant,
        _ => return None,
    };
    Some((kind, id.to_string()))
}

/// Parse a mode argument; `api-key` and `api_key` both name the kind,
/// the wire value is always the database spelling.
pub fn parse_mode(mode: &str) -> Option<&'static str> {
    match mode {
        "subscription" => Some("subscription"),
        "api-key" | "api_key" => Some("api_key"),
        _ => None,
    }
}

/// One line for a transition reply: what committed, what was already
/// so, or why it was refused.
pub fn outcome_line(reply: &Value) -> String {
    match reply["outcome"].as_str() {
        Some("committed") => format!(
            "committed: {} -> {}",
            reply["from"].as_str().unwrap_or("?"),
            reply["to"].as_str().unwrap_or("?")
        ),
        Some("noop") => format!("already {} (no change)", reply["mode"].as_str().unwrap_or("?")),
        Some("refused") => {
            format!("refused: {}", reply["error"].as_str().unwrap_or("no reason given"))
        }
        _ => format!("unexpected daemon reply: {reply}"),
    }
}

/// `sensei auth-mode` with no arguments: every surface's current mode,
/// drift, and failing auth checks. Exit 1 when the daemon cannot be
/// asked or answers without the list.
pub fn run_list() -> i32 {
    let base = crate::daemon_url();
    let client = crate::client_with_timeout(45);
    let assistants: Value = match client
        .get(format!("{base}/api/assistants/auth"))
        .send()
        .and_then(reqwest::blocking::Response::json)
    {
        Ok(v) => v,
        Err(e) => {
            eprintln!("could not reach the daemon at {base}: {e}");
            return 1;
        }
    };
    let routers: Value = match client
        .get(format!("{base}/api/gateway/routers"))
        .send()
        .and_then(reqwest::blocking::Response::json)
    {
        Ok(v) => v,
        Err(e) => {
            eprintln!("could not reach the daemon at {base}: {e}");
            return 1;
        }
    };

    let mut pressure = 0;
    if let Some(list) = assistants["assistants"].as_array() {
        for a in list {
            let id = a["id"].as_str().unwrap_or("?");
            let mode = a["mode"].as_str().unwrap_or("?");
            let drift = if a["drift"].as_bool() == Some(true) {
                pressure = 1;
                "  DRIFT"
            } else {
                ""
            };
            println!("assistant {id}: {mode}{drift}");
            if let Some(checks) = a["checks"].as_array() {
                for c in checks {
                    if c["status"].as_str() == Some("fail") {
                        pressure = 1;
                        println!(
                            "  ✗ {}: {}",
                            c["label"].as_str().unwrap_or("?"),
                            c["detail"].as_str().unwrap_or("")
                        );
                    }
                }
            }
        }
    }
    if let Some(list) = routers["routers"].as_array() {
        for r in list {
            println!(
                "router {}: {}",
                r["id"].as_str().unwrap_or("?"),
                r["auth_mode"].as_str().unwrap_or("?")
            );
        }
    }
    pressure
}

/// `sensei auth-mode <surface> <mode>`: ask the daemon to transition.
/// Prints the outcome line; exit 0 on committed/no-op, 1 on refusal or
/// an unreachable daemon, 2 on a malformed surface/mode argument.
pub fn run_transition(surface: &str, mode: &str, reason: Option<&str>) -> i32 {
    let Some((kind, id)) = parse_surface(surface) else {
        eprintln!(
            "usage: sensei auth-mode [router:<id>|assistant:<id> <subscription|api-key>] [--reason <text>]"
        );
        return 2;
    };
    let Some(mode) = parse_mode(mode) else {
        eprintln!("unknown mode {mode:?} — use subscription or api-key");
        return 2;
    };
    let base = crate::daemon_url();
    let (path, body) = match kind {
        SurfaceKind::Router => (
            format!("/api/gateway/routers/{id}/auth-mode"),
            serde_json::json!({ "mode": mode, "reason": reason }),
        ),
        SurfaceKind::Assistant => (
            "/api/assistants/auth-mode".to_string(),
            serde_json::json!({ "assistant_id": id, "mode": mode, "reason": reason }),
        ),
    };
    let reply: Value = match crate::client_with_timeout(60)
        .post(format!("{base}{path}"))
        .json(&body)
        .send()
        .and_then(reqwest::blocking::Response::json)
    {
        Ok(v) => v,
        Err(e) => {
            eprintln!("could not reach the daemon at {base}: {e}");
            return 1;
        }
    };
    let line = outcome_line(&reply);
    match reply["outcome"].as_str() {
        Some("committed" | "noop") => {
            println!("{line}");
            0
        }
        _ => {
            eprintln!("{line}");
            1
        }
    }
}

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
        let committed =
            serde_json::json!({ "outcome": "committed", "from": "api_key", "to": "subscription" });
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
