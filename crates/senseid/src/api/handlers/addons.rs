//! `GET /api/addons` (relay spec E3): the installed add-on services the app's
//! nav shows — those with a UI entry whose module is on, by the same toggle
//! state `/api/toggles/effective` serves. An absent add-on is simply not
//! listed; the host names none.

use axum::http::StatusCode;
use sensei_foundation::services::{self as svc, ServiceRegistry};
use serde_json::{Value, json};

/// The nav entries for the registry's services, `is_on` deciding entitlement.
pub fn nav_entries(registry: &ServiceRegistry, is_on: impl Fn(&str) -> bool) -> Value {
    let addons: Vec<Value> = registry
        .services
        .iter()
        .filter(|s| is_on(&s.module))
        .filter_map(|s| {
            let ui = s.ui.as_ref()?;
            Some(json!({
                "name": s.name,
                "module": s.module,
                "url": svc::join_url(&s.base_url, &ui.path),
                "title": ui.nav_title,
                "glyph": ui.glyph,
            }))
        })
        .collect();
    json!({ "addons": addons })
}

/// `GET /api/addons`. A manifest the registry rejected is logged; a services
/// directory that cannot be read is a 500, never an empty list.
pub async fn list(
    axum::extract::State(state): axum::extract::State<crate::api::state::AppState>,
) -> Result<axum::Json<Value>, StatusCode> {
    let registry = load_registry().map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(axum::Json(nav_entries(&registry, |m| state.toggles.is_on(m))))
}

/// The installed add-ons. A rejected manifest is logged; an unreadable
/// services directory is logged and returned as the error it is.
pub fn load_registry() -> std::io::Result<ServiceRegistry> {
    let dir = svc::services_dir(&sensei_foundation::config().sensei_dir());
    let registry = svc::load(&dir).inspect_err(|e| {
        tracing::error!(dir = %dir.display(), error = %e, "add-on services unreadable");
    })?;
    for rejected in &registry.rejected {
        tracing::warn!(path = %rejected.path.display(), reason = %rejected.reason, "add-on manifest rejected");
    }
    Ok(registry)
}

/// `/hook/gate`'s question to the add-ons: the strictest entitled decider's
/// answer, or `None` when none is installed, none answers, or the registry
/// cannot be read (the gate fails open; each case is logged).
pub async fn decide_by_addons(
    state: &crate::api::state::AppState,
    payload: &Value,
    timeout: std::time::Duration,
) -> Option<ServiceDecision> {
    let registry = load_registry().ok()?;
    let services =
        entitled(&registry, svc::Capability::PreToolDecision, |m| state.toggles.is_on(m));
    if services.is_empty() {
        return None;
    }
    ask_deciders(&reqwest::Client::new(), &services, payload, timeout).await
}

// ── Pre-tool decisions (relay spec E6) ──────────────────────────────────────
//
// `/hook/gate` asks every entitled service declaring `pre_tool_decision`:
// `POST {base}/hook/decision` with the PreToolUse payload, answered with
// `{"decision": "allow" | "ask" | "deny", "reason"}`. The strictest answer
// wins. A service that is unreachable, slow, failing or unreadable has given
// no answer: the gate fails open on it, and says so in the log.

/// A service's answer, ordered by strictness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Decision {
    Allow,
    Ask,
    Deny,
}

impl Decision {
    /// As the PreToolUse hook spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Decision::Allow => "allow",
            Decision::Ask => "ask",
            Decision::Deny => "deny",
        }
    }
}

/// One service's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceDecision {
    pub service: String,
    pub decision: Decision,
    pub reason: String,
}

/// The services declaring `capability` whose module is on.
pub fn entitled(
    registry: &ServiceRegistry,
    capability: svc::Capability,
    is_on: impl Fn(&str) -> bool,
) -> Vec<&svc::ServiceManifest> {
    registry.services.iter().filter(|s| s.has(capability)).filter(|s| is_on(&s.module)).collect()
}

/// Read one service's answer.
pub fn parse_decision(service: &str, body: &Value) -> Result<ServiceDecision, String> {
    let decision = match body.get("decision").and_then(Value::as_str) {
        Some("allow") => Decision::Allow,
        Some("ask") => Decision::Ask,
        Some("deny") => Decision::Deny,
        other => {
            return Err(format!(
                "service `{service}`: `decision` is {other:?}, not allow, ask or deny"
            ));
        }
    };
    let reason = body.get("reason").and_then(Value::as_str).unwrap_or_default().to_string();
    Ok(ServiceDecision { service: service.to_string(), decision, reason })
}

/// The strictest of the answers, or `None` when there are none.
pub fn strictest(answers: Vec<ServiceDecision>) -> Option<ServiceDecision> {
    answers.into_iter().max_by_key(|a| a.decision)
}

/// Ask every decider at once, each bounded by `timeout`; the strictest answer.
pub async fn ask_deciders(
    client: &reqwest::Client,
    services: &[&sensei_foundation::services::ServiceManifest],
    payload: &Value,
    timeout: std::time::Duration,
) -> Option<ServiceDecision> {
    let mut asks = tokio::task::JoinSet::new();
    for service in services {
        let (client, payload) = (client.clone(), payload.clone());
        let (name, url) =
            (service.name.clone(), svc::join_url(&service.base_url, "/hook/decision"));
        asks.spawn(async move {
            let answer = ask_one(&client, &name, &url, &payload, timeout).await;
            (name, answer)
        });
    }
    let mut answers = Vec::new();
    while let Some(joined) = asks.join_next().await {
        match joined {
            Ok((_, Ok(answer))) => answers.push(answer),
            Ok((name, Err(why))) => {
                tracing::warn!(service = %name, %why, "hook_gate: add-on gave no decision — failing open on it")
            }
            Err(e) => {
                tracing::warn!(error = %e, "hook_gate: an add-on decision task failed — failing open on it")
            }
        }
    }
    strictest(answers)
}

async fn ask_one(
    client: &reqwest::Client,
    service: &str,
    url: &str,
    payload: &Value,
    timeout: std::time::Duration,
) -> Result<ServiceDecision, String> {
    let resp = client
        .post(url)
        .timeout(timeout)
        .json(payload)
        .send()
        .await
        .map_err(|e| format!("unreachable or slow at {url}: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("{url} answered {status}"));
    }
    let body: Value =
        resp.json().await.map_err(|e| format!("{url} answered unreadable JSON: {e}"))?;
    parse_decision(service, &body)
}

// ── Run nudges (relay spec E7) ──────────────────────────────────────────────
//
// `/api/runs/{id}/nudges` merges every entitled service declaring
// `run_nudges`: `GET {base}/runs/{id}/nudges` answered with
// `{"nudges": [{"id", "kind", "text", "answered_at"}]}`. Each is tagged with its
// `source` service. A provider that cannot answer is logged and left out.

/// One provider's nudges, each tagged with the provider as its `source`.
pub fn parse_nudges(service: &str, body: &Value) -> Result<Vec<Value>, String> {
    let entries = body
        .get("nudges")
        .and_then(Value::as_array)
        .ok_or_else(|| format!("service `{service}`: its answer has no `nudges` array"))?;
    entries
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let (Some(id), Some(text)) =
                (n.get("id").and_then(Value::as_str), n.get("text").and_then(Value::as_str))
            else {
                return Err(format!(
                    "service `{service}`: nudge #{i} has no string `id` and `text`"
                ));
            };
            Ok(json!({
                "id": id,
                "kind": n.get("kind").cloned().unwrap_or(Value::Null),
                "text": text,
                "answered_at": n.get("answered_at").cloned().unwrap_or(Value::Null),
                "source": service,
            }))
        })
        .collect()
}

/// Every provider's nudges for `run_id`, asked at once, each bounded by `timeout`.
pub async fn fetch_nudges(
    client: &reqwest::Client,
    services: &[&svc::ServiceManifest],
    run_id: &str,
    timeout: std::time::Duration,
) -> Vec<Value> {
    let mut asks = tokio::task::JoinSet::new();
    for service in services {
        let client = client.clone();
        let name = service.name.clone();
        let url = svc::join_url(&service.base_url, &format!("/runs/{run_id}/nudges"));
        asks.spawn(async move {
            let answer = get_nudges(&client, &name, &url, timeout).await;
            (name, answer)
        });
    }
    let mut nudges: Vec<(String, Vec<Value>)> = Vec::new();
    while let Some(joined) = asks.join_next().await {
        match joined {
            Ok((name, Ok(found))) => nudges.push((name, found)),
            Ok((name, Err(why))) => {
                tracing::warn!(service = %name, %why, "run nudges: add-on gave none — left out")
            }
            Err(e) => tracing::warn!(error = %e, "run nudges: an add-on task failed — left out"),
        }
    }
    // By service name, so the order does not depend on which answered first.
    nudges.sort_by(|a, b| a.0.cmp(&b.0));
    nudges.into_iter().flat_map(|(_, found)| found).collect()
}

async fn get_nudges(
    client: &reqwest::Client,
    service: &str,
    url: &str,
    timeout: std::time::Duration,
) -> Result<Vec<Value>, String> {
    let resp = client
        .get(url)
        .timeout(timeout)
        .send()
        .await
        .map_err(|e| format!("unreachable or slow at {url}: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("{url} answered {status}"));
    }
    let body: Value =
        resp.json().await.map_err(|e| format!("{url} answered unreadable JSON: {e}"))?;
    parse_nudges(service, &body)
}

/// The run's nudges from installed providers; none when the registry cannot be
/// read (logged) or no provider is installed.
pub async fn addon_nudges(state: &crate::api::state::AppState, run_id: &str) -> Vec<Value> {
    let Ok(registry) = load_registry() else { return Vec::new() };
    let services = entitled(&registry, svc::Capability::RunNudges, |m| state.toggles.is_on(m));
    if services.is_empty() {
        return Vec::new();
    }
    fetch_nudges(&reqwest::Client::new(), &services, run_id, NUDGE_TIMEOUT).await
}

/// How long a nudge provider may take before it is left out.
const NUDGE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

#[cfg(test)]
mod tests {
    use super::*;
    use sensei_foundation::services::{Capability, ServiceManifest, ServiceUi};

    fn service(name: &str, module: &str, ui: bool) -> ServiceManifest {
        ServiceManifest {
            name: name.into(),
            base_url: "http://127.0.0.1:7799/".into(),
            module: module.into(),
            ui: ui.then(|| ServiceUi {
                path: "/ui".into(),
                nav_title: format!("{name} title"),
                glyph: "継".into(),
            }),
            capabilities: vec![Capability::McpTools],
        }
    }

    #[test]
    fn only_an_entitled_service_with_a_ui_has_a_nav_entry() {
        let registry = ServiceRegistry {
            services: vec![
                service("shown", "paid", true),
                service("off", "paid-off", true),
                service("headless", "paid", false),
            ],
            rejected: vec![],
        };
        let got = nav_entries(&registry, |m| m == "paid");
        assert_eq!(
            got,
            json!({"addons": [{
                "name": "shown",
                "module": "paid",
                "url": "http://127.0.0.1:7799/ui",
                "title": "shown title",
                "glyph": "継",
            }]})
        );
    }

    #[test]
    fn no_service_is_an_empty_list() {
        assert_eq!(nav_entries(&ServiceRegistry::default(), |_| true), json!({"addons": []}));
    }

    // ── Pre-tool decisions (E6) ──

    fn decider(name: &str, module: &str, base_url: &str) -> ServiceManifest {
        ServiceManifest {
            name: name.into(),
            base_url: base_url.into(),
            module: module.into(),
            ui: None,
            capabilities: vec![Capability::PreToolDecision],
        }
    }

    fn answer(service: &str, decision: Decision) -> ServiceDecision {
        ServiceDecision { service: service.into(), decision, reason: format!("{service} says") }
    }

    #[test]
    fn only_an_entitled_service_declaring_pre_tool_decision_is_asked() {
        let registry = ServiceRegistry {
            services: vec![
                decider("asked", "paid", "http://127.0.0.1:1"),
                decider("off", "paid-off", "http://127.0.0.1:2"),
                service("tools-only", "paid", false),
            ],
            rejected: vec![],
        };
        let names: Vec<_> = entitled(&registry, Capability::PreToolDecision, |m| m == "paid")
            .iter()
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(names, ["asked"]);
    }

    #[test]
    fn an_answer_names_one_of_three_decisions() {
        let got =
            parse_decision("fake", &json!({"decision": "deny", "reason": "main branch"})).unwrap();
        assert_eq!(
            got,
            ServiceDecision {
                service: "fake".into(),
                decision: Decision::Deny,
                reason: "main branch".into()
            }
        );
        let got = parse_decision("fake", &json!({"decision": "allow"})).unwrap();
        assert_eq!((got.decision, got.reason.as_str()), (Decision::Allow, ""));
        for bad in [json!({"decision": "maybe"}), json!({"reason": "x"}), json!([])] {
            let err = parse_decision("fake", &bad).unwrap_err();
            assert!(err.contains("fake"), "{bad}: {err}");
        }
    }

    #[test]
    fn the_strictest_answer_wins() {
        assert_eq!(strictest(vec![]), None);
        let got = strictest(vec![
            answer("a", Decision::Allow),
            answer("b", Decision::Deny),
            answer("c", Decision::Ask),
        ]);
        assert_eq!(got, Some(answer("b", Decision::Deny)));
        let got = strictest(vec![answer("a", Decision::Allow), answer("c", Decision::Ask)]);
        assert_eq!(got, Some(answer("c", Decision::Ask)));
    }

    /// A fake decider on a free port answering `/hook/decision` with `status` and
    /// `body` after `delay`, recording each payload it was sent.
    async fn fake_decider(
        status: u16,
        body: Value,
        delay: std::time::Duration,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<Value>>>) {
        use axum::routing::post;
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        let app = axum::Router::new().route(
            "/hook/decision",
            post(move |axum::Json(payload): axum::Json<Value>| {
                let (log, body) = (log.clone(), body.clone());
                async move {
                    log.lock().unwrap().push(payload);
                    tokio::time::sleep(delay).await;
                    (StatusCode::from_u16(status).unwrap(), axum::Json(body))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    fn closed_port() -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", l.local_addr().unwrap())
    }

    const SHORT: std::time::Duration = std::time::Duration::from_millis(500);

    #[tokio::test]
    async fn every_decider_is_asked_with_the_payload_and_the_strictest_answer_wins() {
        let zero = std::time::Duration::ZERO;
        let (a, seen_a) =
            fake_decider(200, json!({"decision": "ask", "reason": "a person decides"}), zero).await;
        let (b, _) =
            fake_decider(200, json!({"decision": "deny", "reason": "main branch"}), zero).await;
        let (sa, sb) = (decider("a", "m", &a), decider("b", "m", &b));
        let payload =
            json!({"tool_name": "Bash", "tool_input": {"command": "git push origin main"}});
        let got = ask_deciders(&reqwest::Client::new(), &[&sa, &sb], &payload, SHORT).await;
        assert_eq!(
            got,
            Some(ServiceDecision {
                service: "b".into(),
                decision: Decision::Deny,
                reason: "main branch".into()
            })
        );
        assert_eq!(seen_a.lock().unwrap().as_slice(), [payload]);
    }

    #[tokio::test]
    async fn a_decider_that_cannot_answer_is_no_answer_and_the_gate_fails_open() {
        let zero = std::time::Duration::ZERO;
        let (failing, _) = fake_decider(500, json!({"error": "boom"}), zero).await;
        let (garbled, _) = fake_decider(200, json!({"decision": "perhaps"}), zero).await;
        let (slow, _) =
            fake_decider(200, json!({"decision": "deny"}), std::time::Duration::from_secs(5)).await;
        let (allow, _) = fake_decider(200, json!({"decision": "allow"}), zero).await;
        let services = [
            decider("down", "m", &closed_port()),
            decider("failing", "m", &failing),
            decider("garbled", "m", &garbled),
            decider("slow", "m", &slow),
            decider("allow", "m", &allow),
        ];
        let refs: Vec<_> = services.iter().collect();
        let got = ask_deciders(&reqwest::Client::new(), &refs, &json!({}), SHORT).await;
        assert_eq!(
            got.map(|d| (d.service, d.decision)),
            Some(("allow".to_string(), Decision::Allow))
        );
        // With no decider answering at all, there is no answer.
        let got = ask_deciders(&reqwest::Client::new(), &refs[..4], &json!({}), SHORT).await;
        assert_eq!(got, None);
    }

    // ── Run nudges (E7) ──

    #[test]
    fn a_provider_s_nudges_are_read_and_tagged_with_it() {
        let body = json!({"nudges": [
            {"id": "n1", "kind": "steer", "text": "use the other branch", "answered_at": null},
        ]});
        assert_eq!(
            parse_nudges("fake", &body).unwrap(),
            vec![
                json!({"id": "n1", "kind": "steer", "text": "use the other branch", "answered_at": null, "source": "fake"})
            ]
        );
        assert_eq!(parse_nudges("fake", &json!({"nudges": []})).unwrap(), Vec::<Value>::new());
        for bad in [
            json!({}),
            json!({"nudges": [{"kind": "steer"}]}),
            json!({"nudges": [{"id": 1, "text": "x"}]}),
        ] {
            let err = parse_nudges("fake", &bad).unwrap_err();
            assert!(err.contains("fake"), "{bad}: {err}");
        }
    }

    /// A fake nudge provider answering `GET /runs/{id}/nudges` with `status` and `body`.
    async fn fake_provider(
        status: u16,
        body: Value,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use axum::routing::get;
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        let app = axum::Router::new().route(
            "/runs/{id}/nudges",
            get(move |axum::extract::Path(id): axum::extract::Path<String>| {
                let (log, body) = (log.clone(), body.clone());
                async move {
                    log.lock().unwrap().push(id);
                    (StatusCode::from_u16(status).unwrap(), axum::Json(body))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), seen)
    }

    fn provider(name: &str, base_url: &str) -> ServiceManifest {
        ServiceManifest {
            name: name.into(),
            base_url: base_url.into(),
            module: "m".into(),
            ui: None,
            capabilities: vec![Capability::RunNudges],
        }
    }

    #[tokio::test]
    async fn every_provider_s_nudges_are_merged_and_a_failing_one_left_out() {
        let (ok, seen) = fake_provider(
            200,
            json!({"nudges": [{"id": "n1", "kind": "steer", "text": "hi", "answered_at": null}]}),
        )
        .await;
        let (failing, _) = fake_provider(500, json!({"error": "boom"})).await;
        let (garbled, _) = fake_provider(200, json!({"nope": true})).await;
        let services = [
            provider("ok", &ok),
            provider("failing", &failing),
            provider("garbled", &garbled),
            provider("down", &closed_port()),
        ];
        let refs: Vec<_> = services.iter().collect();
        let got = fetch_nudges(&reqwest::Client::new(), &refs, "run-1", SHORT).await;
        assert_eq!(
            got,
            vec![
                json!({"id": "n1", "kind": "steer", "text": "hi", "answered_at": null, "source": "ok"})
            ]
        );
        assert_eq!(seen.lock().unwrap().as_slice(), ["run-1"]);
    }
}
