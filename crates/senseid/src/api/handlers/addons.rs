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
    let dir = svc::services_dir(&sensei_foundation::config().sensei_dir());
    let registry = svc::load(&dir).map_err(|e| {
        tracing::error!(dir = %dir.display(), error = %e, "add-on services unreadable");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    for rejected in &registry.rejected {
        tracing::warn!(path = %rejected.path.display(), reason = %rejected.reason, "add-on manifest rejected");
    }
    Ok(axum::Json(nav_entries(&registry, |m| state.toggles.is_on(m))))
}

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
}
