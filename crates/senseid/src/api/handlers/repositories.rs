//! Repository sync — the app's switch, carried to the dōjō that rules on it.
//!
//! D46: whether a repository syncs is the dōjō's to decide
//! (`dojo.all_my_repositories`): a person's own repositories are theirs to turn
//! off, an organisation's are its admin's. The daemon decides none of it and
//! keeps no copy. It reads the person's rulings (`configurable_by_me` is what
//! shows or hides the switch) and carries one election to the dōjō, as the
//! person, answering with the dōjō's verdict:
//!
//! | dōjō                     | daemon                                   |
//! |--------------------------|------------------------------------------|
//! | recorded                 | 200, the dōjō's answer                   |
//! | 401 session rejected     | 401 `session_rejected` — sign in again   |
//! | 403 not theirs to change | 409 `not_yours_to_change`, its reason    |
//! | 404 repository unknown   | 409 `not_registered`                     |
//! | 409 no authority yet     | 409 `not_decidable_yet`, its reason      |
//! | anything else            | 502 `dojo_unavailable`, the reason       |
//!
//! The local `sensei.repositories.visibility` gate is retired: nothing reads it
//! on the push path, and nothing here writes it (backlog: drop the column).

use axum::{
    Json,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
};

use crate::api::handlers::dojo::credential_status;
use crate::api::handlers::err;
use crate::api::origin_guard::origin_may_mutate;
use crate::api::state::AppState;
use sensei_engine::dojo_client::live_session::{LiveSessions, SessionTokens};
use sensei_engine::dojo_client::repository_rulings::{
    ElectionOutcome, ListFailure, RepositoryPlane,
};
use sensei_engine::dojo_client::user_plane::HttpUserPlane;

type ApiError = (StatusCode, Json<serde_json::Value>);

const PERSONA_REQUIRED: &str = "persona is required (the Keychain session slot)";

/// The dōjō this daemon is signed in to.
fn plane() -> HttpUserPlane {
    HttpUserPlane { dojo_url: sensei_engine::dojo_client::settings::dojo_url() }
}

/// 403 before anything else: the 404-vs-200 distinction is itself the inventory
/// oracle, so a foreign origin must not learn it either.
fn guard_origin(headers: &HeaderMap) -> Result<(), ApiError> {
    if origin_may_mutate(headers) {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "this origin may not read or change repository sync"))
    }
}

/// The persona's bearer, or the status `credential_status` gives its absence.
async fn bearer(tokens: &dyn SessionTokens, persona: &str) -> Result<String, ApiError> {
    tokens
        .token(persona)
        .await
        .map_err(|e| (credential_status(&e), Json(serde_json::json!({ "error": e.to_string() }))))
}

/// `PATCH /api/repositories/{repo_key}` — turn one repository's sync on or off,
/// in the dōjō. `{ "persona": "<session slot>", "elected": true | false }`
///
/// The `repo_key` is the durable cross-install identity (`host/org/repo`).
pub(crate) async fn patch_repository(
    State(state): State<AppState>,
    Path(repo_key): Path<String>,
    headers: HeaderMap,
    Json(body): Json<serde_json::Value>,
) -> Result<Json<serde_json::Value>, ApiError> {
    patch_repository_with(&state, &repo_key, &headers, &body, &LiveSessions, &plane()).await
}

/// [`patch_repository`] with its seams: the origin guard, the `{persona,
/// elected}` body, the person's session, then [`elect`]. A session that cannot be
/// had answers as `credential_status` does, and the dōjō is not asked.
pub(crate) async fn patch_repository_with(
    state: &AppState,
    repo_key: &str,
    headers: &HeaderMap,
    body: &serde_json::Value,
    tokens: &dyn SessionTokens,
    plane: &dyn RepositoryPlane,
) -> Result<Json<serde_json::Value>, ApiError> {
    guard_origin(headers)?;
    let persona = body
        .get("persona")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, PERSONA_REQUIRED))?;
    // Strictly a boolean: `"false"` coerced would turn sharing ON — the wrong
    // direction to fail in for a disclosure switch.
    let elected = body
        .get("elected")
        .and_then(|v| v.as_bool())
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, "elected must be true or false"))?;
    let token = bearer(tokens, persona).await?;
    elect(&state.pg, plane, &token, repo_key, elected).await
}

/// Record `elected` for the local repository `repo_key` in the dōjō, through
/// `plane`, as the person `token` signs for. Nothing local is written.
///
/// A repository this database has never scanned is a 404, and the dōjō is not
/// asked.
pub(crate) async fn elect(
    pg: &sensei_store::pg_store::PgStore,
    plane: &dyn RepositoryPlane,
    token: &str,
    repo_key: &str,
    elected: bool,
) -> Result<Json<serde_json::Value>, ApiError> {
    let known = pg
        .has_repository_key(repo_key)
        .await
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    if !known {
        return Err(err(
            StatusCode::NOT_FOUND,
            format!("no repository with repo_key {repo_key:?}"),
        ));
    }
    let refused = |status: StatusCode, code: &str, reason: Option<String>| {
        let mut b = serde_json::json!({ "error": code, "repo_key": repo_key });
        if let Some(r) = reason {
            b["reason"] = serde_json::Value::String(r);
        }
        (status, Json(b))
    };
    match plane.set_election(token, repo_key, elected).await {
        ElectionOutcome::Recorded(answer) => Ok(Json(answer)),
        ElectionOutcome::Refused(r) => {
            Err(refused(StatusCode::CONFLICT, "not_yours_to_change", Some(r)))
        }
        ElectionOutcome::NotRegistered(_) => {
            Err(refused(StatusCode::CONFLICT, "not_registered", None))
        }
        ElectionOutcome::NotDecidable(r) => {
            Err(refused(StatusCode::CONFLICT, "not_decidable_yet", Some(r)))
        }
        ElectionOutcome::SessionRejected(r) => {
            Err(refused(StatusCode::UNAUTHORIZED, "session_rejected", Some(r)))
        }
        ElectionOutcome::Unavailable(r) => {
            Err(refused(StatusCode::BAD_GATEWAY, "dojo_unavailable", Some(r)))
        }
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct PersonaQuery {
    persona: Option<String>,
}

/// `GET /api/dojo/repositories?persona=` — the person's repositories as the dōjō
/// rules on them, for the app's sync switch (shown only where
/// `configurable_by_me`).
pub(crate) async fn dojo_repositories(
    headers: HeaderMap,
    Query(q): Query<PersonaQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    guard_origin(&headers)?;
    my_repositories_with(q.persona.as_deref(), &LiveSessions, &plane()).await
}

/// [`dojo_repositories`] with its seams: the persona (required), the person's
/// session, then [`my_repositories`].
pub(crate) async fn my_repositories_with(
    persona: Option<&str>,
    tokens: &dyn SessionTokens,
    plane: &dyn RepositoryPlane,
) -> Result<Json<serde_json::Value>, ApiError> {
    let persona = persona
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .ok_or_else(|| err(StatusCode::BAD_REQUEST, PERSONA_REQUIRED))?;
    let token = bearer(tokens, persona).await?;
    my_repositories(plane, &token).await
}

/// The person's repositories as the dōjō rules on them, as given. A list the dōjō
/// could not give is a 502, never `[]` — an empty list would read as "nothing is
/// yours to change" and hide every switch.
pub(crate) async fn my_repositories(
    plane: &dyn RepositoryPlane,
    token: &str,
) -> Result<Json<serde_json::Value>, ApiError> {
    match plane.list(token).await {
        Ok(rows) => Ok(Json(serde_json::json!({ "repositories": rows }))),
        Err(ListFailure::SessionRejected(r)) => Err((
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "session_rejected", "reason": r })),
        )),
        Err(ListFailure::Unavailable(r)) => Err((
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": "dojo_unavailable", "reason": r })),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(v: serde_json::Value) -> Json<serde_json::Value> {
        Json(v)
    }

    /// The shared `AppState` fixture. DB-backed: `make_ctx` connects to
    /// `sensei_test` and panics if it cannot, so these tests need the daemon
    /// database running — there is no graceful skip.
    async fn state() -> AppState {
        crate::api::test_support::make_state().await
    }

    fn origin(v: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(axum::http::header::ORIGIN, v.parse().unwrap());
        h
    }

    #[tokio::test]
    async fn a_foreign_origin_cannot_flip_the_sharing_gate() {
        // The whole daemon serves allow_origin(Any), so before this guard any page
        // the user visited could start sharing a repository's metrics and read the
        // reply. Verified live against the running daemon.
        let st = state().await;
        let key = format!("ztest-host/acme/{}", uuid::Uuid::new_v4());
        sqlx_core::query::query(
            "INSERT INTO sensei.repositories(repo_key, name) VALUES($1, 'ztest-repo')",
        )
        .bind(&key)
        .execute(st.pg.pool())
        .await
        .unwrap();

        let (status, _) = patch_repository(
            State(st.clone()),
            Path(key.clone()),
            origin("https://evil.example"),
            body(serde_json::json!({ "visibility": "shared" })),
        )
        .await
        .unwrap_err();
        let still: (String,) = sqlx_core::query_as::query_as(
            "SELECT visibility::text FROM sensei.repositories WHERE repo_key = $1",
        )
        .bind(&key)
        .fetch_one(st.pg.pool())
        .await
        .unwrap();

        sqlx_core::query::query("DELETE FROM sensei.repositories WHERE repo_key = $1")
            .bind(&key)
            .execute(st.pg.pool())
            .await
            .unwrap();

        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(still.0, "private", "a refused request must not have changed anything");
    }

    #[test]
    fn a_native_client_sends_no_origin_and_is_allowed() {
        // The CLI, the MCP server and hooks use reqwest/curl — no Origin at all.
        // Rejecting a missing Origin would break every non-browser caller, and
        // forging its absence buys nothing: the attack needs a browser.
        assert!(origin_may_mutate(&HeaderMap::new()));
        assert!(origin_may_mutate(&origin("tauri://localhost")), "the bundled app");
        assert!(origin_may_mutate(&origin("http://localhost:5173")), "the dev app");
        assert!(!origin_may_mutate(&origin("https://evil.example")));
        assert!(!origin_may_mutate(&origin("http://localhost:5174")), "a near-miss port");
    }

    // ── WP8 daemon side (spec: docs/plan/dojo-sync-handoff.md WP8; reviews
    // reviews/L3/wp8-tests-r1.md, reviews/L2/wp8-daemon-tests-r2.md + L0 rulings) ──

    use sensei_engine::dojo_client::live_session::AuthError;

    /// A scripted dōjō: answers every election with `answer` and every list with
    /// `listed`, and records each call.
    struct ScriptedPlane {
        answer: ElectionOutcome,
        listed: Result<Vec<serde_json::Value>, ListFailure>,
        calls: std::sync::Mutex<Vec<(String, String, bool)>>,
        lists: std::sync::Mutex<u32>,
    }

    impl ScriptedPlane {
        fn answering(answer: ElectionOutcome) -> Self {
            Self {
                answer,
                listed: Ok(vec![]),
                calls: Default::default(),
                lists: Default::default(),
            }
        }
        fn listing(listed: Result<Vec<serde_json::Value>, ListFailure>) -> Self {
            Self { listed, ..Self::answering(ElectionOutcome::Unavailable("not asked".into())) }
        }
        fn calls(&self) -> Vec<(String, String, bool)> {
            self.calls.lock().unwrap().clone()
        }
        fn lists(&self) -> u32 {
            *self.lists.lock().unwrap()
        }
    }

    #[async_trait::async_trait]
    impl RepositoryPlane for ScriptedPlane {
        async fn list(&self, _token: &str) -> Result<Vec<serde_json::Value>, ListFailure> {
            *self.lists.lock().unwrap() += 1;
            self.listed.clone()
        }
        async fn set_election(
            &self,
            token: &str,
            repo_key: &str,
            elected: bool,
        ) -> ElectionOutcome {
            self.calls.lock().unwrap().push((token.into(), repo_key.into(), elected));
            self.answer.clone()
        }
    }

    /// A session source: every persona gets the one answer.
    struct FakeTokens(Result<String, AuthError>);

    #[async_trait::async_trait]
    impl SessionTokens for FakeTokens {
        async fn token(&self, _persona: &str) -> Result<String, AuthError> {
            self.0.clone()
        }
    }

    /// A local repository row with `visibility` seeded; returns its key.
    async fn local_repo_with(pg: &sensei_store::pg_store::PgStore, visibility: &str) -> String {
        let key = format!("ztest-host/acme/{}", uuid::Uuid::new_v4());
        sqlx_core::query::query(
            "INSERT INTO sensei.repositories(repo_key, name, visibility)
             VALUES($1, 'ztest-repo', $2::sensei.repo_visibility)",
        )
        .bind(&key)
        .bind(visibility)
        .execute(pg.pool())
        .await
        .unwrap();
        key
    }

    async fn local_repo(pg: &sensei_store::pg_store::PgStore) -> String {
        local_repo_with(pg, "private").await
    }

    async fn local_visibility(pg: &sensei_store::pg_store::PgStore, key: &str) -> String {
        let (v,): (String,) = sqlx_core::query_as::query_as(
            "SELECT visibility::text FROM sensei.repositories WHERE repo_key = $1",
        )
        .bind(key)
        .fetch_one(pg.pool())
        .await
        .unwrap();
        v
    }

    /// The person may change it (their own repository, or an org's as its admin):
    /// the election goes to the dōjō with their session, the dōjō's answer comes
    /// back, and nothing local is written — in either direction (review r2 HIGH-1:
    /// electing `true` must not set the retired gate, electing `false` must not
    /// clear it).
    #[tokio::test]
    async fn patch_visibility_writes_the_election_where_the_person_may() {
        let st = state().await;
        for (seeded, elected) in [("private", true), ("shared", false)] {
            let key = local_repo_with(&st.pg, seeded).await;
            let plane = ScriptedPlane::answering(ElectionOutcome::Recorded(serde_json::json!({
                "repo_key": key, "elected": elected, "sync_enabled": elected,
            })));
            let Json(out) = elect(&st.pg, &plane, "TOKEN", &key, elected).await.expect("200");
            assert_eq!(plane.calls(), vec![("TOKEN".to_string(), key.clone(), elected)]);
            assert_eq!(out["repo_key"], serde_json::json!(key));
            assert_eq!(out["elected"], serde_json::json!(elected));
            assert_eq!(out["sync_enabled"], serde_json::json!(elected));
            assert_eq!(local_visibility(&st.pg, &key).await, seeded, "nothing local is written");
        }
    }

    /// An organisation's public repository is the organisation's (D46): a member
    /// who is not its admin is refused by the dōjō, and the daemon answers 409 with
    /// the dōjō's reason — never a 200, and nothing local changes.
    #[tokio::test]
    async fn patch_visibility_on_an_org_public_repo_is_refused() {
        let st = state().await;
        let key = local_repo_with(&st.pg, "shared").await;
        let plane = ScriptedPlane::answering(ElectionOutcome::Refused(
            "only the organisation's admin may change this".into(),
        ));
        let (status, Json(b)) = elect(&st.pg, &plane, "TOKEN", &key, false).await.expect_err("409");
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            b,
            serde_json::json!({
                "error": "not_yours_to_change", "repo_key": key,
                "reason": "only the organisation's admin may change this",
            })
        );
        assert_eq!(local_visibility(&st.pg, &key).await, "shared", "nothing local changes");
    }

    /// A repository the dōjō has not registered cannot be elected: 409 that says
    /// so, and nothing local is written.
    #[tokio::test]
    async fn a_repository_the_dojo_does_not_know_is_409_not_registered() {
        let st = state().await;
        let key = local_repo(&st.pg).await;
        let plane =
            ScriptedPlane::answering(ElectionOutcome::NotRegistered("unknown repository".into()));
        let (status, Json(b)) = elect(&st.pg, &plane, "TOKEN", &key, true).await.expect_err("409");
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(b, serde_json::json!({"error": "not_registered", "repo_key": key}));
        assert_eq!(local_visibility(&st.pg, &key).await, "private");
    }

    /// The dōjō cannot decide it yet — no authority until its forge visibility is
    /// captured (L0 ruling r2 MED-1): 409 `not_decidable_yet` with the dōjō's
    /// reason, never a 502 outage.
    #[tokio::test]
    async fn a_repository_the_dojo_cannot_decide_yet_is_409_not_decidable_yet() {
        let st = state().await;
        let key = local_repo(&st.pg).await;
        let reason = format!("{key} has no authority yet: forge visibility not captured");
        let plane = ScriptedPlane::answering(ElectionOutcome::NotDecidable(reason.clone()));
        let (status, Json(b)) = elect(&st.pg, &plane, "TOKEN", &key, true).await.expect_err("409");
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(
            b,
            serde_json::json!({"error": "not_decidable_yet", "repo_key": key, "reason": reason})
        );
        assert_eq!(local_visibility(&st.pg, &key).await, "private");
    }

    /// The dōjō rejected the person's session (its 401): the sign-in error, never
    /// a 502 (L0 ruling r2 MED-1).
    #[tokio::test]
    async fn a_session_the_dojo_rejects_is_401_sign_in_again() {
        let st = state().await;
        let key = local_repo(&st.pg).await;
        let plane =
            ScriptedPlane::answering(ElectionOutcome::SessionRejected("token expired".into()));
        let (status, Json(b)) = elect(&st.pg, &plane, "TOKEN", &key, true).await.expect_err("401");
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(
            b,
            serde_json::json!({"error": "session_rejected", "repo_key": key, "reason": "token expired"})
        );
    }

    /// The dōjō could not be asked: 502 with a code and the reason — never a 200
    /// that reads as "recorded", and nothing local is written.
    #[tokio::test]
    async fn an_unreachable_dojo_is_502() {
        let st = state().await;
        let key = local_repo(&st.pg).await;
        let plane =
            ScriptedPlane::answering(ElectionOutcome::Unavailable("connection refused".into()));
        let (status, Json(b)) = elect(&st.pg, &plane, "TOKEN", &key, true).await.expect_err("502");
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(
            b,
            serde_json::json!({"error": "dojo_unavailable", "repo_key": key, "reason": "connection refused"})
        );
        assert_eq!(local_visibility(&st.pg, &key).await, "private");
    }

    /// A repository this daemon has never seen is a 404, and the dōjō is not asked.
    #[tokio::test]
    async fn an_unknown_local_repository_is_404_and_asks_no_dojo() {
        let st = state().await;
        let plane = ScriptedPlane::answering(ElectionOutcome::Recorded(serde_json::json!({})));
        let key = format!("ztest-host/never/{}", uuid::Uuid::new_v4());
        let (status, _) = elect(&st.pg, &plane, "TOKEN", &key, true).await.expect_err("404");
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(plane.calls().is_empty(), "the dōjō was not asked");
    }

    /// The request body is `{persona, elected}`: `elected` strictly a boolean (a
    /// string "false" must not turn sharing on), `persona` required — and the old
    /// `{visibility}` body is refused, since the local gate is retired.
    #[tokio::test]
    async fn the_body_is_persona_and_a_strict_boolean() {
        let st = state().await;
        let key = local_repo(&st.pg).await;
        for bad in [
            serde_json::json!({"persona": "p", "elected": "false"}),
            serde_json::json!({"elected": true}),
            serde_json::json!({"visibility": "shared"}),
        ] {
            let (status, _) = patch_repository(
                State(st.clone()),
                Path(key.clone()),
                HeaderMap::new(),
                body(bad.clone()),
            )
            .await
            .expect_err("400");
            assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
        }
        assert_eq!(
            local_visibility(&st.pg, &key).await,
            "private",
            "a refused body writes nothing"
        );
    }

    /// A persona with no usable session (review r2 MED-2): signed out is 401,
    /// unreachable is 503 — as `credential_status` answers — and the dōjō is never
    /// asked.
    #[tokio::test]
    async fn a_persona_with_no_session_is_refused_and_the_dojo_is_not_asked() {
        let st = state().await;
        let key = local_repo(&st.pg).await;
        let ask = serde_json::json!({"persona": "slot-1", "elected": true});
        for (tokens, want) in [
            (FakeTokens(Err(AuthError::SignedOut)), StatusCode::UNAUTHORIZED),
            (
                FakeTokens(Err(AuthError::Unreachable("offline".into()))),
                StatusCode::SERVICE_UNAVAILABLE,
            ),
        ] {
            let plane = ScriptedPlane::answering(ElectionOutcome::Recorded(serde_json::json!({})));
            let (status, _) =
                patch_repository_with(&st, &key, &HeaderMap::new(), &ask, &tokens, &plane)
                    .await
                    .expect_err("no session");
            assert_eq!(status, want);
            assert!(plane.calls().is_empty(), "the dōjō was not asked");

            let lister = ScriptedPlane::listing(Ok(vec![]));
            let (status, _) = my_repositories_with(Some("slot-1"), &tokens, &lister)
                .await
                .expect_err("no session");
            assert_eq!(status, want);
            assert_eq!(lister.lists(), 0, "the dōjō was not asked");
        }
        let lister = ScriptedPlane::listing(Ok(vec![]));
        let (status, _) = my_repositories_with(None, &FakeTokens(Ok("T".into())), &lister)
            .await
            .expect_err("400");
        assert_eq!(status, StatusCode::BAD_REQUEST, "a persona is required");
        assert_eq!(lister.lists(), 0);
    }

    /// With a session, the handler's seams carry the persona's own bearer and the
    /// body's choice to the dōjō, and the dōjō's answer back; the rulings read
    /// likewise asks with that bearer.
    #[tokio::test]
    async fn a_persona_with_a_session_elects_and_lists_with_its_own_bearer() {
        let st = state().await;
        let key = local_repo(&st.pg).await;
        let tokens = FakeTokens(Ok("SLOT-1-TOKEN".into()));
        let plane = ScriptedPlane::answering(ElectionOutcome::Recorded(serde_json::json!({
            "repo_key": key, "elected": true, "sync_enabled": true,
        })));
        let ask = serde_json::json!({"persona": "slot-1", "elected": true});
        let Json(out) = patch_repository_with(&st, &key, &HeaderMap::new(), &ask, &tokens, &plane)
            .await
            .expect("200");
        assert_eq!(plane.calls(), vec![("SLOT-1-TOKEN".to_string(), key.clone(), true)]);
        assert_eq!(out["elected"], serde_json::json!(true));

        let rows = vec![serde_json::json!({"repo_key": key, "configurable_by_me": true})];
        let lister = ScriptedPlane::listing(Ok(rows.clone()));
        let Json(out) = my_repositories_with(Some("slot-1"), &tokens, &lister).await.expect("200");
        assert_eq!(out, serde_json::json!({ "repositories": rows }));
        assert_eq!(lister.lists(), 1);
    }

    /// A foreign origin is refused before the session is read or the dōjō asked:
    /// the 404-vs-200 distinction is itself an inventory oracle.
    #[tokio::test]
    async fn a_foreign_origin_cannot_elect() {
        let st = state().await;
        let key = local_repo(&st.pg).await;
        let plane = ScriptedPlane::answering(ElectionOutcome::Recorded(serde_json::json!({})));
        let ask = serde_json::json!({"persona": "slot-1", "elected": true});
        let (status, _) = patch_repository_with(
            &st,
            &key,
            &origin("https://evil.example"),
            &ask,
            &FakeTokens(Ok("T".into())),
            &plane,
        )
        .await
        .expect_err("403");
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(plane.calls().is_empty(), "the dōjō was not asked");
    }

    /// The person's repositories, as the dōjō rules on them, reach the app as they
    /// are — `configurable_by_me` included, which is what shows or hides the
    /// toggle (L0 ruling: the app toggle is L2's, inside WP8).
    #[tokio::test]
    async fn the_dojo_s_repositories_reach_the_app_with_who_may_change_them() {
        let rows = vec![
            serde_json::json!({"repo_key": "github.com/acme/web", "elected": true, "sync_enabled": true, "configurable_by_me": false}),
            serde_json::json!({"repo_key": "github.com/me/notes", "elected": false, "sync_enabled": false, "configurable_by_me": true}),
        ];
        let plane = ScriptedPlane::listing(Ok(rows.clone()));
        let Json(out) = my_repositories(&plane, "TOKEN").await.expect("200");
        assert_eq!(out, serde_json::json!({ "repositories": rows }));
    }

    /// A list the dōjō could not give is a 502 — never an empty list, which would
    /// read as "nothing to share" and hide every toggle; a rejected session is the
    /// sign-in error.
    #[tokio::test]
    async fn an_unreadable_repository_list_is_502_not_empty() {
        let plane =
            ScriptedPlane::listing(Err(ListFailure::Unavailable("dōjō returned 500".into())));
        let (status, Json(b)) = my_repositories(&plane, "TOKEN").await.expect_err("502");
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(
            b,
            serde_json::json!({"error": "dojo_unavailable", "reason": "dōjō returned 500"})
        );

        let plane =
            ScriptedPlane::listing(Err(ListFailure::SessionRejected("token expired".into())));
        let (status, Json(b)) = my_repositories(&plane, "TOKEN").await.expect_err("401");
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(b, serde_json::json!({"error": "session_rejected", "reason": "token expired"}));
    }
}
