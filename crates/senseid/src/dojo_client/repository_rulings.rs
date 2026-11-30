//! The person's repository rulings, and their sync election — the two dōjō calls
//! behind the app's sync toggle (WP8, D46).
//!
//!   GET   /v1/you/repositories           every repository the person can see, as
//!                                        `dojo.all_my_repositories` rules on it
//!                                        (`elected`, `sync_enabled`, `configurable_by_me`, …)
//!   PATCH /v1/you/repositories/election  `{repo_key, elected}` — choose whether one syncs
//!
//! The dōjō decides who may change what; the daemon carries the click and the
//! answer. Unlike the sync cycle's calls (`user_plane::send`, which folds every
//! failure into one string), the status is kept here: the app has to tell "sign in
//! again" (401) from "not yours to change" (403) from "the dōjō does not know this
//! repository" (404) from "the dōjō cannot decide it yet" (409) from an outage.

/// What the dōjō answered an election.
#[derive(Debug, Clone, PartialEq)]
pub enum ElectionOutcome {
    /// Recorded: the dōjō's own answer (`elected`, `sync_enabled`, …).
    Recorded(serde_json::Value),
    /// 403 — not this person's to change (an organisation's repository, and not
    /// its admin): the dōjō's reason.
    Refused(String),
    /// 404 — the dōjō does not know the repository (not registered there).
    NotRegistered(String),
    /// 409 — the dōjō cannot decide it yet (no authority: its forge visibility is
    /// not captured): the dōjō's reason.
    NotDecidable(String),
    /// 401 — the dōjō rejected the person's session: sign in again.
    SessionRejected(String),
    /// The dōjō could not be asked, or failed: the reason.
    Unavailable(String),
}

/// Why the dōjō's rulings could not be read.
#[derive(Debug, Clone, PartialEq)]
pub enum ListFailure {
    /// 401 — sign in again.
    SessionRejected(String),
    /// Anything else, with the reason.
    Unavailable(String),
}

/// The two calls, behind a trait so a test can script the dōjō.
#[allow(clippy::double_must_use)] // see `user_plane::UserPlane`: the attribute is async_trait's
#[async_trait::async_trait]
pub trait RepositoryPlane: Send + Sync {
    /// The person's repositories as the dōjō rules on them.
    async fn list(&self, token: &str) -> Result<Vec<serde_json::Value>, ListFailure>;
    /// Record one election.
    async fn set_election(&self, token: &str, repo_key: &str, elected: bool) -> ElectionOutcome;
}

/// The dōjō's HTTP status and body, as an election outcome.
pub fn classify_election(_status: u16, _body: &str) -> ElectionOutcome {
    ElectionOutcome::Unavailable("pending: wp8-daemon".into())
}

/// The dōjō's HTTP status and body, as the person's repository rulings.
pub fn classify_list(_status: u16, _body: &str) -> Result<Vec<serde_json::Value>, ListFailure> {
    Err(ListFailure::Unavailable("pending: wp8-daemon".into()))
}

/// The election request: `PATCH {dojo_url}/v1/you/repositories/election`.
pub fn election_request(
    client: &reqwest::Client,
    _dojo_url: &str,
    _token: &str,
    _repo_key: &str,
    _elected: bool,
) -> reqwest::Result<reqwest::Request> {
    client.get("http://pending.invalid/wp8-daemon").build()
}

/// The rulings request: `GET {dojo_url}/v1/you/repositories`.
pub fn list_request(
    client: &reqwest::Client,
    _dojo_url: &str,
    _token: &str,
) -> reqwest::Result<reqwest::Request> {
    client.get("http://pending.invalid/wp8-daemon").build()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dōjō's status decides the outcome; the body's reason is carried, and a
    /// refusal is never reasonless.
    #[test]
    fn the_dojo_s_status_decides_the_election_outcome() {
        let ok = classify_election(200, r#"{"repo_key":"k","elected":true,"sync_enabled":true}"#);
        assert_eq!(
            ok,
            ElectionOutcome::Recorded(
                serde_json::json!({"repo_key":"k","elected":true,"sync_enabled":true})
            )
        );
        assert_eq!(
            classify_election(403, r#"{"error":"only an admin may change this"}"#),
            ElectionOutcome::Refused("only an admin may change this".into())
        );
        match classify_election(403, "{}") {
            ElectionOutcome::Refused(r) => {
                assert!(!r.trim().is_empty(), "a refusal carries a reason")
            }
            other => panic!("403 is a refusal, got {other:?}"),
        }
        assert_eq!(
            classify_election(404, r#"{"error":"unknown repository"}"#),
            ElectionOutcome::NotRegistered("unknown repository".into())
        );
        assert_eq!(
            classify_election(409, r#"{"error":"k has no authority yet: not captured"}"#),
            ElectionOutcome::NotDecidable("k has no authority yet: not captured".into())
        );
        assert_eq!(
            classify_election(401, r#"{"error":"token expired"}"#),
            ElectionOutcome::SessionRejected("token expired".into())
        );
        assert!(matches!(classify_election(500, "boom"), ElectionOutcome::Unavailable(_)));
        assert!(
            matches!(classify_election(200, "not json"), ElectionOutcome::Unavailable(_)),
            "an unreadable 200 is not a recorded election"
        );
        assert!(
            matches!(classify_election(200, "[1]"), ElectionOutcome::Unavailable(_)),
            "a 200 that is not an election object is not a recorded election"
        );
    }

    /// The rulings read: the dōjō's `{repositories}` as given; a rejected session
    /// is a sign-in failure; anything else, or a body it cannot read, is unavailable.
    #[test]
    fn the_dojo_s_status_decides_the_rulings_read() {
        let rows = serde_json::json!([{"repo_key": "k", "elected": true, "sync_enabled": true, "configurable_by_me": true}]);
        assert_eq!(
            classify_list(200, &serde_json::json!({ "repositories": rows }).to_string()),
            Ok(rows.as_array().unwrap().clone())
        );
        assert_eq!(
            classify_list(200, r#"{"repositories":[]}"#),
            Ok(vec![]),
            "a genuinely empty list is empty"
        );
        assert_eq!(
            classify_list(401, r#"{"error":"token expired"}"#),
            Err(ListFailure::SessionRejected("token expired".into()))
        );
        assert!(matches!(classify_list(500, "boom"), Err(ListFailure::Unavailable(_))));
        assert!(
            matches!(classify_list(200, "{}"), Err(ListFailure::Unavailable(_))),
            "no list is not an empty list"
        );
        assert!(matches!(classify_list(200, "not json"), Err(ListFailure::Unavailable(_))));
    }

    /// The person's session goes to its own dōjō only (review r2 MED-2): the
    /// requests address `{dojo_url}/v1/you/repositories[/election]` and carry the
    /// bearer, with the election's body exactly `{repo_key, elected}`.
    #[test]
    fn the_requests_go_to_the_person_s_own_dojo_with_their_bearer() {
        let client = reqwest::Client::new();
        let r = election_request(
            &client,
            "https://dojo.example",
            "TOKEN",
            "github.com/me/notes",
            false,
        )
        .unwrap();
        assert_eq!(r.method(), reqwest::Method::PATCH);
        assert_eq!(r.url().as_str(), "https://dojo.example/v1/you/repositories/election");
        assert_eq!(r.headers().get("authorization").unwrap(), "Bearer TOKEN");
        let body: serde_json::Value =
            serde_json::from_slice(r.body().and_then(|b| b.as_bytes()).expect("a JSON body"))
                .unwrap();
        assert_eq!(body, serde_json::json!({"repo_key": "github.com/me/notes", "elected": false}));

        let l = list_request(&client, "https://dojo.example", "TOKEN").unwrap();
        assert_eq!(l.method(), reqwest::Method::GET);
        assert_eq!(l.url().as_str(), "https://dojo.example/v1/you/repositories");
        assert_eq!(l.headers().get("authorization").unwrap(), "Bearer TOKEN");
    }
}
