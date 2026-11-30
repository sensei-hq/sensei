//! Sign-in to dōjō from the daemon — the two legs of the PKCE flow.
//!
//! `POST /api/auth/signin` returns a URL for the user to open; the browser lands
//! back on `GET /api/auth/callback`, which exchanges the code and stores the
//! refresh token in the Keychain.
//!
//! ## Why the verifier is held in memory
//!
//! It must survive between the two legs but must NOT be persisted: it is the
//! secret half of the exchange, and writing it anywhere durable would leave a
//! replayable credential behind after a flow that may never complete. Process
//! memory is exactly the right lifetime — a daemon restart mid-sign-in fails the
//! flow, which is the correct outcome.

use axum::{
    extract::{Query, State},
    response::Json,
};
use serde::Deserialize;
use std::sync::Mutex;

use crate::api::state::AppState;
use crate::db::pg_store::ForgeTokenRow;
use crate::dojo_client::forge_token::{ForgeTokenAction, forge_token_action, token_state_of};
use crate::dojo_client::{dojo_auth, pkce, session};

/// One sign-in in flight: the persona slot, the PKCE verifier, and the GitHub
/// login it is expected to come back as (`None` for a first connect; the
/// callback refuses the wrong account with it, #300).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PendingFlow {
    pub(crate) persona: String,
    pub(crate) verifier: String,
    pub(crate) expected_login: Option<String>,
}

/// How long a started sign-in waits for its callback before it is dropped.
pub(crate) const PENDING_FLOW_TTL: std::time::Duration = std::time::Duration::from_secs(15 * 60);

/// The sign-ins in flight, by flow id (#294).
///
/// One slot used to hold the only pending flow: a second sign-in (another
/// persona, or a retry) overwrote the first, and the first callback to arrive
/// took the slot even when its code belonged to the other flow, so both failed.
/// Each flow now has an id that rides through dōjō and back on the callback, and
/// a callback finishes only its own flow, once. Abandoned flows expire.
#[derive(Debug, Default)]
pub(crate) struct PendingFlows {
    flows: std::collections::HashMap<String, (PendingFlow, std::time::Instant)>,
}

impl PendingFlows {
    /// Start a flow under a fresh id; returns the id.
    #[cfg(test)]
    pub(crate) fn start(&mut self, flow: PendingFlow, now: std::time::Instant) -> String {
        let id = new_flow_id();
        self.insert(id.clone(), flow, now);
        id
    }

    /// Record a flow under an id minted beforehand, pruning expired ones.
    pub(crate) fn insert(&mut self, id: String, flow: PendingFlow, now: std::time::Instant) {
        self.flows.retain(|_, (_, at)| now.duration_since(*at) < PENDING_FLOW_TTL);
        self.flows.insert(id, (flow, now));
    }

    /// Finish the flow `id`: once, and only while it has not expired.
    pub(crate) fn take(&mut self, id: &str, now: std::time::Instant) -> Option<PendingFlow> {
        let (flow, at) = self.flows.remove(id)?;
        (now.duration_since(at) < PENDING_FLOW_TTL).then_some(flow)
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.flows.len()
    }
}

/// A flow id: random, and a plain token dōjō accepts as a path segment.
pub(crate) fn new_flow_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// The verifiers live in process memory only (see the module docs).
static PENDING: std::sync::LazyLock<Mutex<PendingFlows>> =
    std::sync::LazyLock::new(|| Mutex::new(PendingFlows::default()));

/// Which persona a sign-in is for. Defaults to the label the user is most likely
/// to mean on a single-identity install.
#[derive(Deserialize)]
pub(crate) struct PersonaQuery {
    /// The keychain slot. Absent = the machine's DEFAULT identity, resolved from
    /// the global git email (#296) — never the literal `default` slot, which only
    /// ever meant "whoever signed in first without naming a persona".
    #[serde(default)]
    persona: Option<String>,
    /// Which GitHub account to suggest. Without it the browser's existing
    /// session is reused, so connecting a SECOND persona quietly links the
    /// first account again — a success as the wrong person.
    #[serde(default)]
    github_login: Option<String>,
}

use crate::dojo_client::settings::dojo_url;

fn callback_url() -> String {
    format!(
        "http://127.0.0.1:{}/api/auth/callback",
        sensei_bootstrap::SenseiConfig::from_env().daemon_port
    )
}

/// The machine's default identity (#296).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DefaultPersona {
    pub label: String,
    /// What to address it by: its keychain slot, or its label when it has never
    /// signed in here (the label is what a first sign-in creates the slot from).
    pub slot: String,
}

/// The default identity: the one chosen in sensei (Make default), else the one
/// that owns the machine's global git email. No choice and no email, no owner,
/// or two owners is an ERROR naming what is missing — never the `default` slot,
/// which would silently answer for whoever signed in first.
pub(crate) fn resolve_default(
    chosen: Option<(String, Option<String>)>,
    global_email: Option<&str>,
    owners: &[(String, Option<String>)],
) -> Result<DefaultPersona, String> {
    if let Some((label, slot)) = chosen {
        let slot = slot.unwrap_or_else(|| label.clone());
        return Ok(DefaultPersona { label, slot });
    }
    let Some(email) = global_email else {
        return Err("no default identity: git has no global user.email \
                    (set one with `git config --global user.email …`, or name a persona)"
            .into());
    };
    match owners {
        [] => Err(format!(
            "no default identity: no identity on this machine owns {email}, the global git email"
        )),
        [(label, slot)] => Ok(DefaultPersona {
            label: label.clone(),
            slot: slot.clone().unwrap_or_else(|| label.clone()),
        }),
        many => Err(format!(
            "no default identity: {email} belongs to several identities ({}) — name one",
            many.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// Resolve the default identity against the live registry.
pub(crate) async fn default_persona(state: &AppState) -> Result<DefaultPersona, String> {
    let email = tokio::task::spawn_blocking(crate::git_identity::read_global_git_email)
        .await
        .map_err(|e| format!("reading the global git email panicked: {e}"))?;
    let owners = match email.as_deref() {
        Some(e) => state.pg.personas_owning_email(e).await?,
        None => Vec::new(),
    };
    resolve_default(state.pg.chosen_default_persona().await?, email.as_deref(), &owners)
}

/// `POST /api/auth/personas/{label}/default` — Make default: this identity is
/// the default from now on, over the git-email rule. 404 for an identity this
/// machine does not have.
pub(crate) async fn make_default(
    State(state): State<AppState>,
    axum::extract::Path(label): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, (axum::http::StatusCode, Json<serde_json::Value>)> {
    let fail =
        |status, msg: String| (status, Json(serde_json::json!({ "ok": false, "error": msg })));
    match state.pg.choose_default_persona(&label).await {
        Ok(true) => Ok(Json(serde_json::json!({ "ok": true, "default": label }))),
        Ok(false) => Err(fail(axum::http::StatusCode::NOT_FOUND, format!("no identity {label}"))),
        Err(e) => Err(fail(axum::http::StatusCode::INTERNAL_SERVER_ERROR, e)),
    }
}

/// The persona a request addresses: the one it names, or the default (#296).
async fn requested_persona(state: &AppState, named: Option<String>) -> Result<String, String> {
    match named {
        Some(p) => Ok(p),
        None => default_persona(state).await.map(|d| d.slot),
    }
}

/// The JSON a handler answers when the default cannot be resolved.
fn no_persona(error: String) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": false, "error": error }))
}

/// `POST /api/auth/signin` — begin sign-in.
///
/// Returns the URL to open rather than opening it here: the daemon may be
/// headless, and a caller (the desktop app, the CLI) knows better than it does
/// how to present a browser.
pub(crate) async fn signin(
    State(state): State<AppState>,
    Query(p): Query<PersonaQuery>,
) -> Json<serde_json::Value> {
    let persona = match requested_persona(&state, p.persona.clone()).await {
        Ok(persona) => persona,
        Err(e) => return no_persona(e),
    };
    let verifier = pkce::generate_verifier();
    // Check our own output before sending the user to a browser. A malformed
    // verifier is rejected at the TOKEN leg — after the user has signed in — with
    // an error that says nothing about length or alphabet, so catching it here
    // turns a baffling late failure into an obvious early one.
    if !pkce::is_valid_verifier(&verifier) {
        return Json(serde_json::json!({
            "ok": false,
            "error": "generated an RFC-invalid PKCE verifier — refusing to start sign-in",
        }));
    }
    let challenge = pkce::challenge_for(&verifier);
    let port = sensei_bootstrap::SenseiConfig::from_env().daemon_port;

    // dōjō builds the URL. That is the point of routing through it: the daemon
    // holds one setting — where dōjō is — and never learns which identity
    // provider sits behind it or what key talks to it.
    let flow = new_flow_id();
    let url =
        match dojo_auth::start(&dojo_url(), &challenge, port, p.github_login.as_deref(), &flow)
            .await
        {
            Ok(url) => url,
            Err(e) => return Json(serde_json::json!({ "ok": false, "error": e })),
        };

    // Held only once dōjō has accepted the challenge. Storing it before would
    // leave a stale pending flow behind a failed start, and the NEXT callback —
    // possibly from a different attempt — would try to use it.
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).insert(
        flow,
        PendingFlow { persona: persona.clone(), verifier, expected_login: p.github_login.clone() },
        std::time::Instant::now(),
    );
    Json(serde_json::json!({
        "authorizeUrl": url,
        "callback": callback_url(),
        "persona": persona,
        "dojo": dojo_url(),
        // The hint is not a guarantee — GitHub suggests the account rather than
        // forcing a re-auth — so the caller should show which identity is
        // expected and offer a private window as the certain path.
        "expectedLogin": p.github_login,
        "hint": "if the browser is already signed in to another GitHub account, use a private window",
    }))
}

/// May the GitHub account a sign-in came back as be stored under `slot` (#300)?
///
/// Two refusals, each naming what to do:
/// * the sign-in expected a login (renewing a known identity) and another
///   account answered — the browser was signed in to GitHub as someone else;
/// * the account already belongs to ANOTHER identity on this machine. Linking it
///   would re-point that identity's slot here (`resolve_persona_for_identity`
///   finds it by GitHub id), silently moving a working identity.
pub(crate) fn account_guard(
    slot: &str,
    expected_login: Option<&str>,
    login: &str,
    owner_slot: Option<&str>,
) -> Result<(), String> {
    if let Some(expected) = expected_login
        && !expected.eq_ignore_ascii_case(login)
    {
        return Err(format!(
            "this sign-in was for {expected}, but GitHub answered as {login}. Sign in to GitHub \
             as {expected} in your browser (a private window works), then try again."
        ));
    }
    if let Some(owner) = owner_slot
        && owner != slot
    {
        return Err(format!(
            "{login} is already connected on this machine as another identity. Use that \
             identity, or sign in to GitHub as a different account for this one."
        ));
    }
    Ok(())
}

/// What the browser should be told at the end of the redirect.
pub(crate) enum SignInPage {
    Success {
        login: String,
    },
    /// The credential stored and nothing will sync — see [`sign_in_will_sync`].
    /// Neither other page is honest about this.
    Partial {
        detail: String,
    },
    Failure {
        detail: String,
    },
}

// Text destined for the HTML page is escaped with `escape_markup`. Both
// interpolated values are external: the login comes from GitHub and the detail
// from the dōjō's error body. Interpolating either raw would make this page an
// injection sink reachable by anyone able to influence an OAuth error message —
// and it renders in a browser on the user's own machine, same origin as the
// daemon on localhost.
use sensei_bootstrap::util::escape_markup;

/// Whether this request came from a browser.
///
/// Content-negotiated rather than switched outright: the browser is the only
/// caller today, but a client that asked for JSON and received a document would
/// break with nothing explaining why. `*/*` — what curl sends — keeps the JSON.
fn wants_html(accept: Option<&str>) -> bool {
    accept.is_some_and(|a| a.contains("text/html"))
}

/// The page a human sees when the redirect lands.
///
/// This used to render the raw JSON body, which tells a person nothing and reads
/// as a crash at the end of a flow that actually succeeded.
///
/// Self-contained: no external stylesheet, font or script. The window may be an
/// incognito webview with no network beyond localhost by the time it renders.
fn sign_in_html(page: &SignInPage) -> String {
    let (heading, body, tone) = match page {
        SignInPage::Success { login } if login.is_empty() => (
            "Signed in".to_string(),
            "sensei has what it needs. You can close this window.".to_string(),
            "ok",
        ),
        SignInPage::Success { login } => (
            format!("Signed in as {}", escape_markup(login)),
            "sensei has what it needs. You can close this window.".to_string(),
            "ok",
        ),
        SignInPage::Partial { detail } => (
            "Signed in, but not linked".to_string(),
            format!(
                "{} — sensei will not sync until that is resolved. You can close this window.",
                escape_markup(detail)
            ),
            "warn",
        ),
        SignInPage::Failure { detail } => (
            "Sign-in did not complete".to_string(),
            format!("{} — you can close this window and try again.", escape_markup(detail)),
            "bad",
        ),
    };
    // Colours as literals because this document is served by the daemon and has
    // no access to the app's token pipeline. Kept to the same sumi palette.
    let accent = match tone {
        "ok" => "#3f6f5b",
        "warn" => "#8a6d3b",
        _ => "#8c4a4a",
    };
    format!(
        "<!doctype html>\n\
         <html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>sensei</title><style>\
         :root{{color-scheme:light dark}}\
         body{{margin:0;min-height:100vh;display:grid;place-items:center;\
         font:14px/1.6 ui-sans-serif,system-ui,-apple-system,sans-serif;\
         background:#faf9f7;color:#2b2a28}}\
         @media(prefers-color-scheme:dark){{body{{background:#1c1b1a;color:#e8e6e3}}}}\
         main{{max-width:26rem;padding:2rem;text-align:center}}\
         h1{{margin:0 0 .5rem;font-size:1.125rem;font-weight:600;color:{accent}}}\
         p{{margin:0;opacity:.8}}\
         </style></head><body><main><h1>{heading}</h1><p>{body}</p></main></body></html>"
    )
}

/// Which page a callback body calls for.
///
/// Reads the SAME body the JSON callers receive, so the page and the payload
/// cannot disagree — a page built from separate reasoning could congratulate a
/// user whose JSON said the sign-in did not link.
fn page_of(body: &serde_json::Value) -> SignInPage {
    let stored = body["signedIn"].as_bool() == Some(true);
    let will_sync = body["ok"].as_bool() == Some(true);
    let detail = || {
        body["error"]
            .as_str()
            .or_else(|| body["detail"].as_str())
            .unwrap_or("the sign-in could not be completed")
            .to_string()
    };
    match (stored, will_sync) {
        // The login is absent on a dōjō that returns no identity block. Reported
        // as an empty name, which the template drops — a placeholder would be a
        // fabricated identity on the one screen whose job is to name it.
        (true, true) => SignInPage::Success {
            login: body["identity"]["githubLogin"].as_str().unwrap_or_default().to_string(),
        },
        (true, false) => SignInPage::Partial { detail: detail() },
        _ => SignInPage::Failure { detail: detail() },
    }
}

#[derive(Deserialize)]
pub(crate) struct CallbackQuery {
    code: Option<String>,
    /// Which sign-in this is (#294): the id `signin` gave dōjō, forwarded back.
    flow: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// `GET /api/auth/callback` — finish sign-in.
///
/// Takes the verifier rather than cloning it: a code may be exchanged once, so
/// leaving the verifier in place would let a replayed callback attempt a second
/// exchange.
pub(crate) async fn callback(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Query(q): Query<CallbackQuery>,
) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    let body = callback_body(state, q).await;
    // A browser lands here at the end of the redirect and gets a page. Anything
    // else keeps the JSON it has always received.
    match wants_html(headers.get(axum::http::header::ACCEPT).and_then(|v| v.to_str().ok())) {
        true => axum::response::Html(sign_in_html(&page_of(&body))).into_response(),
        false => Json(body).into_response(),
    }
}

/// The callback's outcome as data, shared by both representations.
async fn callback_body(state: AppState, q: CallbackQuery) -> serde_json::Value {
    // The provider can redirect back with a refusal — a declined consent screen
    // is not an error to swallow, it is the answer.
    if let Some(err) = q.error {
        return serde_json::json!({
            "ok": false,
            "error": err,
            "detail": q.error_description,
        });
    }

    let Some(code) = q.code else {
        return serde_json::json!({ "ok": false, "error": "no code in callback" });
    };
    // Which sign-in this code belongs to. Without the id, guessing is what made
    // two sign-ins in flight clobber each other (#294); an older dōjō does not
    // forward it, and the answer is to update it, not to guess.
    let Some(flow) = q.flow.filter(|f| !f.is_empty()) else {
        return serde_json::json!({
            "ok": false,
            "error": "dōjō did not return this sign-in's flow id — update dōjō, then sign in again",
        });
    };
    let Some(PendingFlow { persona, verifier, expected_login }) =
        PENDING.lock().unwrap_or_else(|e| e.into_inner()).take(&flow, std::time::Instant::now())
    else {
        return serde_json::json!({
            "ok": false,
            "error": "no sign-in in progress with this id (it finished, expired, or the daemon restarted) — start with POST /api/auth/signin",
        });
    };

    // Read once: the exchange and the minter record below must agree on the
    // dōjō — a settings change between two reads would record the wrong one.
    let registry = dojo_url();
    match dojo_auth::exchange(&registry, &code, &verifier).await {
        Ok(tokens) => {
            // #300: the sign-in ran in the system browser, which may be signed in
            // to GitHub as someone else. Decide BEFORE anything is stored: a
            // wrong account must not land in this identity's keychain slot, nor
            // re-point another identity's slot here.
            if let Some((login, gh_id)) = tokens.user.as_ref().and_then(github_identity) {
                let owner = match state.pg.session_slot_of_github_account(gh_id).await {
                    Ok(owner) => owner,
                    // Fail closed: not knowing who holds the account is not
                    // permission to store it.
                    Err(e) => return serde_json::json!({ "ok": false, "error": e }),
                };
                if let Err(e) =
                    account_guard(&persona, expected_login.as_deref(), login, owner.as_deref())
                {
                    tracing::warn!(persona, login, "sign-in refused: {e}");
                    return serde_json::json!({ "ok": false, "error": e });
                }
            }
            // Blocking keychain write off the async runtime, as gateway_keys
            // documents.
            let refresh = tokens.refresh_token.clone();
            let who = persona.clone();
            // Capture GitHub's token NOW or lose it: GoTrue returns it only
            // at the exchange and prunes its flow_state row afterwards, so
            // there is no later query that recovers it. This is the token
            // read:org exists for — provisioning cannot list organisations
            // without it, and would report "none" rather than "never asked".
            let provider = tokens.provider_token.clone();
            // The dōjō that minted these tokens is the one we exchanged with
            // (`registry`, read once above): record it, so the session is
            // never presented anywhere else (M1).
            // The user just signed in, so a Keychain prompt has someone to
            // answer it (#283) — the only kind of call that may ask.
            let stored = tokio::task::spawn_blocking(move || {
                crate::gateway_keys::allow_prompt(|| {
                    if let Some(pt) = provider.as_deref() {
                        // Non-fatal: a failed provider-token write costs
                        // provisioning, not the sign-in itself.
                        if let Err(e) = session::store_provider_token(&who, pt) {
                            tracing::warn!(error = %e, "could not store the GitHub token");
                        }
                    }
                    // GitHub's refresh token is deliberately NOT kept. Spending it
                    // needs the App's client secret, which stays in Supabase alone
                    // — so this credential has no consumer here, and a 182-day
                    // grant at rest with no upside is exactly what the Keychain
                    // rules already exclude access tokens for. The delete also
                    // clears what earlier builds stored.
                    if let Err(e) = session::discard_provider_refresh_token(&who) {
                        tracing::warn!(error = %e, "could not discard the GitHub refresh token");
                    }
                    session::store_signed_in_session(&session::Keychain, &who, &refresh, &registry)
                })
            })
            .await;
            // Derive the identity from AUTH rather than leaving it a guess.
            // A persona discovered from git carries an inferred label — and
            // inference is wrong: `sensei-hq` came from an email domain when
            // the real login is `sensei-hq-org`. OAuth knows the answer, so
            // record it, along with the account's verified emails as claimed
            // aliases.
            let linked = match tokens.user.as_ref() {
                Some(u) => {
                    link_verified_identity(&state, &persona, u, tokens.provider_token.as_deref())
                        .await
                }
                None => serde_json::json!({
                        "verified": false, "reason": "the exchange returned no user" }),
            };

            match stored {
                Ok(Ok(())) => {
                    let will_sync = sign_in_will_sync(&linked);
                    if !will_sync {
                        tracing::error!(persona, identity = %linked,
                                        "sign-in stored a session the sync cycle cannot use — the persona was not linked");
                    }
                    // What we currently believe about the FORGE token — a
                    // different credential from the session above, with its own
                    // lifetime. Usually `unknown` at this instant: the sign-in
                    // that just completed is what `observe` learns from, and the
                    // org read that carries the expiry header has not happened
                    // yet. Reported anyway so the shape matches `status`.
                    let row = forge_row(&state, &persona).await;
                    let forge = forge_report(
                        row.as_ref().map(Option::as_ref).map_err(Clone::clone),
                        chrono::Utc::now().timestamp(),
                    );
                    serde_json::json!({
                        // NOT unconditionally true. The credential stored, but if
                        // the persona did not link there is no `session_slot`, so
                        // nothing will ever sync — see `sign_in_will_sync`.
                        "ok": will_sync,
                        // Still true, and deliberately separate: the session
                        // itself IS usable, which is why one boolean could not
                        // carry both facts.
                        "signedIn": true,
                        "willSync": will_sync,
                        "persona": persona,
                        "identity": linked,
                        // Whether org provisioning will be possible for this
                        // persona — surfaced so a missing token is visible now
                        // rather than as an empty org list later.
                        // A token is STORED. Deliberately NOT the same as one
                        // that WORKS: a dead credential is still `Some`, which is
                        // how this endpoint reported `signedIn: true` for a whole
                        // morning while every forge call 401'd. `forgeToken`
                        // below is the field that answers whether it works.
                        "canReadOrgs": tokens.provider_token.is_some(),
                        // The forge token's actual standing, recorded by the
                        // scheduled check and by any call that happened to learn
                        // something. `unknown` is real — see the column comment.
                        "forgeToken": forge.report,
                        // The one remedy that fixes a dead forge token. Surfaced
                        // as its own flag so the UI does not have to know that
                        // "dead" is unrecoverable without a sign-in.
                        "needsSignIn": forge.needs_sign_in,
                        "error": (!will_sync).then_some(
                            "signed in, but this persona is not linked — the sync cycle will not \
                             pick the session up until it is"),
                    })
                }
                Ok(Err(e)) => serde_json::json!({
                    "ok": false,
                    "error": format!("signed in, but the refresh token could not be stored: {e}"),
                }),
                Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }),
            }
        }
        // Surface dōjō's own message rather than a generic failure. "invalid
        // grant" with no context is the most confusing outcome in this flow, and
        // the body usually says which half is wrong.
        Err(e) => serde_json::json!({ "ok": false, "error": e }),
    }
}

/// What `status` says about the forge token.
pub(crate) struct ForgeReport {
    /// The `forgeToken` field: `{ state, expiresAt }`, plus `error` when the
    /// registry could not be read.
    pub report: serde_json::Value,
    /// Only a sign-in can fix this. The daemon cannot mint a forge token.
    pub needs_sign_in: bool,
    /// The token is alive but near expiry, and the app should re-authorize
    /// through the dōjō while it still can.
    ///
    /// The daemon cannot do this itself. Redeeming a refresh token requires the
    /// GitHub App's client secret, which lives in ONE place — Supabase's auth
    /// provider config — and stays there: a second copy in the dōjō would mean
    /// recreating the App credential in two dashboards, and the copy that got
    /// missed would fail silently, months later, as an unrenewable token.
    ///
    /// So renewal runs the authorize flow Supabase already owns. That needs a
    /// browser, which is why this is REPORTED rather than performed.
    pub renewal_due: bool,
}

/// The forge token's standing, as a status field.
///
/// Shared by [`status`] and the sign-in callback. They ask the same question and
/// must not answer it differently — the first version of this lived inline in
/// the callback ONLY, so `/api/auth/status` (the endpoint the UI actually polls)
/// never learned the token was dead.
///
/// Three inputs, three distinct answers, because they call for different things:
///
/// - **A row** — report it. `dead` is the only state that asks for a sign-in;
///   the daemon cannot mint a GitHub token, so nothing else it can do will fix
///   one. `active`, `absent` and `unknown` must not nag.
/// - **No row** — `unknown`, with no error. The check has not reached this
///   persona yet. Reporting `active` would fabricate a standing; reporting
///   `dead` would demand a sign-in nothing has established is needed.
/// - **A failed read** — `unknown` WITH the error. Both are genuinely unknown,
///   but "never checked" and "could not ask" call for different responses, and
///   collapsing them makes a broken registry look like a fresh persona. Never
///   `needsSignIn`: the remedy is to fix the daemon's database, not to make the
///   user re-authenticate a credential that is probably fine.
///
/// `renewal_due` is decided by [`forge_token_action`] — the SAME function the
/// scheduled check runs — so the UI and the worker cannot disagree about when a
/// token is near enough to expiry to act on.
fn forge_report(row: Result<Option<&ForgeTokenRow>, String>, now: i64) -> ForgeReport {
    match row {
        Ok(Some(r)) => ForgeReport {
            report: serde_json::json!({ "state": r.state, "expiresAt": r.expires_at }),
            needs_sign_in: r.state == "dead",
            renewal_due: matches!(
                forge_token_action(r.expires_at, now, token_state_of(&r.state)),
                ForgeTokenAction::Refresh
            ),
        },
        Ok(None) => ForgeReport {
            report: serde_json::json!({ "state": "unknown", "expiresAt": null }),
            needs_sign_in: false,
            renewal_due: false,
        },
        Err(e) => ForgeReport {
            report: serde_json::json!({ "state": "unknown", "expiresAt": null, "error": e }),
            needs_sign_in: false,
            renewal_due: false,
        },
    }
}

/// This persona's forge-token row, or why we could not read it.
///
/// Read-only: this lookup adds no forge call of its own.
///
/// That is a claim about THIS function, not about `status`. An earlier version
/// of this comment said opening the status page "cannot cost a GitHub call",
/// which was never true — `status` backfills the verified identity, and that
/// path has always read `/user/emails`. The honest statement is that the
/// standing is kept current by the scheduled check and by
/// [`crate::dojo_client::forge_token::observe`] riding on calls made for other
/// reasons, and that reading the row costs nothing extra.
async fn forge_row(state: &AppState, persona: &str) -> Result<Option<ForgeTokenRow>, String> {
    state
        .pg
        .forge_token_rows()
        .await
        .map(|rows| rows.into_iter().find(|r| r.session_slot == persona))
        .map_err(|e| e.to_string())
}

/// Whether a completed sign-in leaves a session the SYNC CYCLE will actually use.
///
/// A stored refresh token is not enough. `link_verified_identity` is what writes
/// `personas.session_slot`, and `signed_in_personas` enumerates on exactly that
/// column — so a sign-in whose identity did not link produces a usable
/// credential that no cycle will ever pick up. `tick` then returns `Ok(())` on
/// an empty persona list, `schedules.dojo_sync.last_ok` stays true, and nothing
/// syncs, forever, over a sign-in reported as successful.
///
/// Absence is NOT treated as success: this decides what the user is told.
fn sign_in_will_sync(linked: &serde_json::Value) -> bool {
    linked["verified"].as_bool() == Some(true)
}

/// `POST /api/auth/signout` — forget the stored session.
///
/// Sign-out has TWO halves, and having only the first is what made it a lie:
///
/// 1. **The Keychain.** [`session::clear_session`] removes every slot the
///    sign-in wrote. This used to clear one of three, leaving
///    `provider_token.<slot>` — a GitHub credential with `repo` and `read:org`,
///    verified live still able to read a private repository — at rest with no
///    code path anywhere that could remove it.
/// 2. **The registry.** `personas.session_slot` is what
///    [`crate::db::pg_store::PgStore::signed_in_personas`] enumerates. Leaving it
///    set meant the sync cycle kept selecting a persona with no credential:
///    every 60s it resolved `SignedOut`, and on a single-persona install that
///    made `tick` fail and pinned `schedules.dojo_sync.last_ok = false` forever.
///
/// Both are attempted even if the first fails, and both outcomes are reported.
/// A partial sign-out that answered `ok: true` would be the same class of lie.
pub(crate) async fn signout(
    State(state): State<AppState>,
    Query(p): Query<PersonaQuery>,
) -> Json<serde_json::Value> {
    let persona = match requested_persona(&state, p.persona.clone()).await {
        Ok(persona) => persona,
        Err(e) => return no_persona(e),
    };
    let who = persona.clone();
    // A sign-out the user asked for may prompt (#283).
    let keychain = match tokio::task::spawn_blocking(move || {
        crate::gateway_keys::allow_prompt(|| session::clear_session(&who))
    })
    .await
    {
        Ok(r) => r.map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    // Not short-circuited on a Keychain failure: a credential we could not delete
    // is all the more reason to stop the cycle from presenting it every cadence.
    let registry = state.pg.clear_persona_session(&persona).await;

    let errors: Vec<String> = [keychain.as_ref().err().cloned(), registry.as_ref().err().cloned()]
        .into_iter()
        .flatten()
        .collect();
    if !errors.is_empty() {
        tracing::error!(persona = %persona, errors = ?errors,
                        "sign-out did not complete — credentials may remain at rest");
    }

    Json(serde_json::json!({
        "ok": errors.is_empty(),
        // Only claimable when the Keychain actually gave the credentials up.
        "signedIn": keychain.is_err(),
        "persona": persona,
        // Which halves happened, rather than one boolean covering both. `false`
        // here means the registry held no such slot — not that it failed.
        "credentialsCleared": keychain.is_ok(),
        // `false` here is honest-empty ONLY because a failure is reported beside
        // it: `ok` is false and `errors` names it. Read alone it would be
        // indistinguishable from "no row held that slot".
        "registryReleased": registry.unwrap_or(false),
        "errors": errors,
    }))
}

/// `GET /api/auth/status` — is there a USABLE session?
///
/// Why a persona has no usable access token right now.
///
/// Six variants rather than one error string because they call for three
/// different responses: re-authenticate, wait, or nothing at all. An unattended
/// sync that cannot tell them apart either nags about a network blip or stays
/// quiet about a session that will never work again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AuthError {
    /// No stored session — never signed in, or signed out.
    SignedOut,
    /// The dōjō REJECTED the refresh token (401/403). Terminal, and the stored
    /// session has already been cleared.
    Rejected(String),
    /// The dōjō could not be reached, or failed — or the stored session could
    /// not be read (#283). Transient: the stored session was left alone.
    Unreachable(String),
    /// The stored session could not be read — the Keychain declined without
    /// asking (#283). The session is still there; nothing was cleared, and
    /// signing in again is not what it needs.
    CredentialUnreadable(String),
    /// The stored session was minted by ANOTHER dōjō — the token is never
    /// sent to this one. The stored session is left alone (it is valid,
    /// just elsewhere): the remedy is one fresh sign-in (sync-hardening M1).
    MintedElsewhere { minted: String, current: String },
    /// The stored session predates minter records, so it cannot be
    /// attributed to any dōjō and fails closed. The item is kept (there is
    /// no reason to clear it): the remedy is one fresh sign-in.
    Unattributed { current: String },
}

/// The detail, so callers can report the cause without destructuring.
///
/// Added because three call sites had each written the same match to pull the
/// String out — `dojo_sync`, the CLI, and the activation proxy.
impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SignedOut => write!(f, "no stored session"),
            Self::Rejected(d) | Self::Unreachable(d) | Self::CredentialUnreadable(d) => {
                write!(f, "{d}")
            }
            Self::MintedElsewhere { minted, current } => write!(
                f,
                "session was minted at {minted} but the dōjō is now {current} — sign in again"
            ),
            Self::Unattributed { current } => write!(
                f,
                "stored session predates minter records and cannot be attributed to {current} — sign in again"
            ),
        }
    }
}

impl AuthError {
    /// Whether the user has to sign in again, as opposed to just waiting.
    pub(crate) fn needs_sign_in(&self) -> bool {
        matches!(
            self,
            Self::SignedOut
                | Self::Rejected(_)
                | Self::MintedElsewhere { .. }
                | Self::Unattributed { .. }
        )
    }
}

/// What `GET /api/auth/status` says went wrong, one line per kind of failure.
fn status_error(e: &AuthError) -> &'static str {
    match e {
        AuthError::SignedOut => "no stored session — sign in",
        AuthError::Rejected(_) => "stored session was rejected — sign in again",
        AuthError::Unreachable(_) => "could not reach dōjō — the stored session was left alone",
        AuthError::CredentialUnreadable(_) => {
            "could not read the stored session — the keychain needs approval"
        }
        AuthError::MintedElsewhere { .. } => {
            "stored session was minted at another dōjō — sign in again"
        }
        AuthError::Unattributed { .. } => "stored session predates minter records — sign in again",
    }
}

/// Classify a failed refresh: does it destroy the stored session or not?
///
/// Split out from the I/O so the decision can be tested without a dōjō. Only a
/// dead token is terminal — a 401/403, or Supabase's 400 for a refresh token it
/// has no record of ([`dojo_auth::is_dead_session`]); everything else — a 5xx,
/// any other 400, a DNS failure, a timeout — leaves the credential in place,
/// because clearing on those signs the user out for an outage they did not cause.
fn refresh_failure(e: &str) -> AuthError {
    match dojo_auth::is_dead_session(e) {
        true => AuthError::Rejected(e.to_string()),
        false => AuthError::Unreachable(e.to_string()),
    }
}

/// A persona's session, refreshed and re-stored.
pub(crate) struct LiveSession {
    pub tokens: session::TokenResponse,
    pub session: session::Session,
}

/// The stored credential, or why there is none. Only a miss is `SignedOut`:
/// a Keychain that would not answer (#283) says nothing about the session, and
/// reporting "signed out" for it sends the user to sign in over a session that
/// is still there.
fn stored_session<T>(read: Result<T, crate::gateway_keys::KeychainError>) -> Result<T, AuthError> {
    read.map_err(|e| match e {
        crate::gateway_keys::KeychainError::NotFound => AuthError::SignedOut,
        other => AuthError::CredentialUnreadable(other.to_string()),
    })
}

/// Refresh one persona's stored session and hand back a usable one.
///
/// The single implementation of "get me a working credential for this persona".
/// [`status`] renders it for a human and the dōjō sync cycle uses it unattended;
/// before this existed only `status` had it, so the sync path would have grown a
/// second copy that drifted — starting with the rotation below, which is easy to
/// leave out and fails a whole session later.
///
/// Four obligations, all of which have bitten:
/// - **Rotate.** The dōjō issues a new refresh token on every use. Keeping the
///   old one invalidates the session on the NEXT call, which reads as a random
///   sign-out.
/// - **Clear only on rejection.** See [`refresh_failure`].
/// - **Never fabricate.** A persona that cannot be refreshed returns `Err`; it
///   never yields an empty or stale token that a caller would send as a bearer.
/// - **Refuse foreign.** A token minted by another dōjō — or by none on
///   record — is refused before any refresh, with the stored session left
///   alone. A refusal is not a rejection.
pub(crate) async fn live_session(persona: &str) -> Result<LiveSession, AuthError> {
    let who = persona.to_string();
    let creds = match tokio::task::spawn_blocking(move || session::load_credentials(&who)).await {
        Ok(read) => stored_session(read)?,
        Err(e) => return Err(AuthError::Unreachable(format!("session read panicked: {e}"))),
    };
    // One read serves both: the refresh token and the registry that minted
    // it. A missing refresh is a sign-out exactly as before — the minted
    // check below only ever sees a session that has a token.
    let refresh = match creds.refresh_token {
        Some(r) => r,
        None => return Err(AuthError::SignedOut),
    };
    // M1: a refresh token is never sent to a registry that did not mint it.
    // Refuse BEFORE any refresh, with the stored session left alone — a
    // refusal is not a rejection, and the session may be perfectly valid
    // at the dōjō that minted it.
    let current = dojo_url();
    match creds.minted_registry {
        None => return Err(AuthError::Unattributed { current }),
        Some(minter) => {
            if !crate::dojo_client::settings::same_registry(&minter, &current) {
                return Err(AuthError::MintedElsewhere { minted: minter, current });
            }
        }
    }

    // The refusal above and this request agree on the dōjō by construction:
    // both use the value that was checked, not a second read.
    let tokens = match dojo_auth::refresh(&current, &refresh).await {
        Ok(t) => t,
        Err(e) => {
            let verdict = refresh_failure(&e);
            if matches!(verdict, AuthError::Rejected(_)) {
                let who = persona.to_string();
                let cleared =
                    tokio::task::spawn_blocking(move || session::clear_refresh_token(&who)).await;
                // `Rejected`'s own contract says "the stored session has already
                // been cleared". If the clear FAILED that is untrue: the dead token
                // stays in the Keychain, every cadence hits the same 401 forever, and
                // `signout`'s stated purpose is silently defeated. Report what
                // actually happened rather than asserting a cleanup that did not.
                let clear_err = match cleared {
                    Err(join) => Some(join.to_string()),
                    Ok(Err(e)) => Some(e.to_string()),
                    Ok(Ok(())) => None,
                };
                if let Some(why) = clear_err {
                    tracing::error!(persona, error = %why,
                                    "a REJECTED session could not be cleared — it will keep failing");
                    return Err(AuthError::Unreachable(format!(
                        "session was rejected but could not be cleared: {why}"
                    )));
                }
            }
            return Err(verdict);
        }
    };

    let now = chrono::Utc::now().timestamp();
    let sess = session::Session::from_response(&tokens, now);
    let rotated = tokens.refresh_token.clone();
    let who = persona.to_string();
    let stored =
        tokio::task::spawn_blocking(move || session::store_refresh_token(&who, &rotated)).await;
    // NOT discarded. The dōjō has ALREADY rotated, so the token still sitting in the
    // Keychain is dead: if this write failed, the next cadence gets a 401, clears the
    // session, and the user is signed out — with nothing anywhere explaining that a
    // healthy session was destroyed by a silent write failure. A session whose
    // rotation was not persisted must not be handed out as live.
    match stored {
        Err(e) => {
            tracing::error!(persona, error = %e, "rotated refresh token could not be stored — this session is now dead");
            return Err(AuthError::Unreachable(format!("could not store the rotated token: {e}")));
        }
        Ok(Err(e)) => {
            tracing::error!(persona, error = %e, "rotated refresh token could not be stored — this session is now dead");
            return Err(AuthError::Unreachable(format!("could not store the rotated token: {e}")));
        }
        Ok(Ok(())) => {}
    }

    Ok(LiveSession { tokens, session: sess })
}

/// A bearer token for `persona`, for callers that need only that.
///
/// Thin wrapper over [`live_session`], so the refresh, the rotation and the
/// clear-on-rejection rule cannot drift from what [`status`] reports.
pub(crate) async fn live_access_token(persona: &str) -> Result<String, AuthError> {
    live_session(persona).await.map(|s| s.tokens.access_token)
}

/// Where a handler gets a persona's bearer — a seam, so a test can sign out
/// without a Keychain. The real one is [`LiveSessions`].
#[allow(clippy::double_must_use)] // see `user_plane::UserPlane`: the attribute is async_trait's
#[async_trait::async_trait]
pub(crate) trait SessionTokens: Send + Sync {
    async fn token(&self, persona: &str) -> Result<String, AuthError>;
}

/// The Keychain's sessions, refreshed: [`live_access_token`].
pub(crate) struct LiveSessions;

#[allow(clippy::double_must_use)] // see `user_plane::UserPlane`: the attribute is async_trait's
#[async_trait::async_trait]
impl SessionTokens for LiveSessions {
    async fn token(&self, persona: &str) -> Result<String, AuthError> {
        live_access_token(persona).await
    }
}

/// Reports whether the stored token still works, not merely that one exists. A
/// revoked or expired refresh token sits in the Keychain looking healthy, so
/// "signedIn: true" based on presence alone would be a lie the caller only
/// discovers when a sync fails.
///
/// Never reports the token itself.
pub(crate) async fn status(
    State(state): State<AppState>,
    Query(p): Query<PersonaQuery>,
) -> Json<serde_json::Value> {
    let persona = match requested_persona(&state, p.persona.clone()).await {
        Ok(persona) => persona,
        Err(e) => return no_persona(e),
    };
    // The refresh, the rotation and the clear-on-rejection rule all live in
    // `live_session` now, so the sync cycle runs exactly what this reports.
    let (tokens, sess) = match live_session(&persona).await {
        Ok(live) => (live.tokens, live.session),
        Err(AuthError::SignedOut) => {
            return Json(serde_json::json!({
                "signedIn": false,
                "persona": persona,
                // No credential at all, so signing in is both necessary and
                // sufficient. Stated as a field for the same reason the forge
                // token states it: a caller must not infer the remedy from the
                // ABSENCE of a session, because an unreachable dōjō produces
                // the same `signedIn: false`.
                "needsSignIn": true,
                "dojo": dojo_url(),
            }));
        }
        Err(e) => {
            let detail = e.to_string();
            return Json(serde_json::json!({
                "signedIn": false,
                "persona": persona,
                // The distinction `AuthError` has drawn since it was written,
                // finally on the wire. Without it every `signedIn: false` looks
                // alike, and `sensei auth renew-if-needed` opened a browser for
                // a GoTrue 504 — telling a signed-in user to re-authenticate
                // over an outage that had nothing to do with their credential.
                "needsSignIn": e.needs_sign_in(),
                "error": status_error(&e),
                "detail": detail,
                "dojo": dojo_url(),
            }));
        }
    };
    let now = chrono::Utc::now().timestamp();

    // Prove the ACCESS token authenticates, not merely that the refresh did.
    // "signedIn" on the strength of a refresh alone is the lie this endpoint
    // exists to prevent — the caller would otherwise discover it at the next sync.
    let usable = dojo_auth::whoami(&dojo_url(), &tokens.access_token).await;
    let auth_user_id = usable.as_ref().ok().and_then(|v| v["userId"].as_str().map(String::from));
    let email = usable.as_ref().ok().and_then(|v| v["email"].as_str().map(String::from));

    // Backfill the verified identity for a persona connected before this
    // existed, so an established session need not be re-signed just to learn a
    // login the provider already told us. The GitHub token was captured at the
    // exchange and kept, because it is returned exactly once.
    let linked = match tokens.user.as_ref() {
        Some(u) => {
            let who4 = persona.clone();
            let pt = tokio::task::spawn_blocking(move || session::load_provider_token(&who4))
                .await
                .ok()
                .and_then(|r| r.ok());
            Some(link_verified_identity(&state, &persona, u, pt.as_deref()).await)
        }
        None => None,
    };

    // The FORGE token — a second credential with its own lifetime, and the one
    // this endpoint was silent about. Everything above concerns the dōjō session:
    // it can refresh cleanly and report `signedIn: true` while every GitHub call
    // 401s, which is exactly what happened for a whole morning.
    let row = forge_row(&state, &persona).await;
    let forge = forge_report(row.as_ref().map(Option::as_ref).map_err(Clone::clone), now);

    Json(serde_json::json!({
        "signedIn": auth_user_id.is_some(),
        "persona": persona,
        "authUserId": auth_user_id,
        "email": email,
        "identity": linked,
        // The DŌJŌ session's expiry and refresh need. Named without a prefix for
        // compatibility; `forgeToken.expiresAt` is the other credential's.
        "expiresAt": sess.expires_at,
        "needsRefresh": sess.needs_refresh(now),
        // Whether forge-backed work — org provisioning, repository capture,
        // visibility — will actually succeed right now.
        "forgeToken": forge.report,
        // The one remedy that fixes a dead forge token. Its own flag so the UI
        // need not know that `dead` is the state no daemon action can recover.
        "needsSignIn": forge.needs_sign_in,
        // Alive, but near enough to expiry that the app should re-authorize now
        // — through `POST /api/auth/signin`, whose authorize flow Supabase
        // performs with the client secret it already holds. The daemon reports
        // this rather than acting because the flow needs a browser.
        "renewalDue": forge.renewal_due,
        "dojo": dojo_url(),
        // Present only when the token could NOT be used — an unusable session is
        // reported as such rather than as a bare signedIn:false.
        "error": usable.as_ref().err(),
    }))
}

/// `GET /api/auth/personas` — every identity, and what each one needs.
///
/// The sign-in surface reads this. It lists personas that have NEVER been
/// connected as well as connected ones: sensei infers identities from commit
/// authorship, so a fresh install has several, and those are exactly the rows a
/// "connect an identity" list exists to offer.
///
/// READ-ONLY, and it does not probe the forge. The standing comes from what the
/// scheduled check and `observe` have already recorded, so opening the list
/// costs nothing.
///
/// A failed read is a 500, not an empty list. `[]` would read as "you have no
/// identities" — and the remedy a user would reach for is to connect one, which
/// is the wrong action against a database that is merely unreachable.
pub(crate) async fn personas(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, axum::http::StatusCode> {
    let rows = state.pg.persona_rows().await.map_err(|e| {
        tracing::error!(error = %e, "personas: could not read the registry");
        axum::http::StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let now = chrono::Utc::now().timestamp();
    // One quiet read per connected persona: a millisecond, and it cannot prompt.
    // What the Keychain SAID is reported as a fact; the identity state in the app
    // decides what it means beside the expiry (user, 2026-10-28).
    let slots: Vec<Option<String>> =
        rows.iter().map(|r| r.session_slot.clone().filter(|_| r.verified)).collect();
    let sessions = tokio::task::spawn_blocking(move || {
        slots
            .iter()
            .map(|slot| slot.as_deref().map(|s| session::load_refresh_token(s).map(|_| ())))
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|e| {
        tracing::error!(error = %e, "personas: the session reads panicked");
        axum::http::StatusCode::INTERNAL_SERVER_ERROR
    })?;
    // Which identity is the machine's default (#296). An unresolvable default
    // is reported, never papered over with the `default` slot.
    let default = default_persona(&state).await;
    let default_label = default.as_ref().ok().map(|d| d.label.clone());
    let list: Vec<serde_json::Value> = rows
        .iter()
        .zip(&sessions)
        .map(|(r, session)| {
            serde_json::json!({
                "label": r.label,
                // The DISPLAY label is rewritten to the verified login on
                // sign-in, so for a connected persona these usually match. For
                // an inferred one the login is null — it has never been asked.
                "githubLogin": r.github_login,
                // What the Keychain slot is called. Carried so the caller can
                // address the right credential: the label is NOT the slot, and
                // signing in against the label silently skips the persona.
                "sessionSlot": r.session_slot,
                "connected": r.session_slot.is_some() && r.verified,
                "forgeToken": { "state": r.state, "expiresAt": r.expires_at },
                // Facts, not a decision: the app's identity state decides the
                // status from these and the clock.
                "renewalDue": renewal_due(&r.state, r.expires_at, now),
                "keychain": keychain_wire(session.as_ref()),
                "isDefault": default_label.as_deref() == Some(r.label.as_str()),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({
        "personas": list,
        "default": default_label,
        "defaultError": default.err(),
    })))
}

/// What the Keychain said about a persona's stored session, as a wire name.
/// `needsApproval` is the user's to grant (#283) — the daemon never prompts.
/// `None` when nothing was read (the persona is not connected).
fn keychain_wire(
    session: Option<&Result<(), crate::gateway_keys::KeychainError>>,
) -> Option<&'static str> {
    use crate::gateway_keys::KeychainError;
    match session? {
        Ok(()) => Some("readable"),
        Err(KeychainError::NeedsApproval) => Some("needsApproval"),
        Err(_) => Some("missing"),
    }
}

/// Whether a renewal is due, by the scheduler's own rule (`forge_token_action`),
/// so the margin lives in one place.
fn renewal_due(state: &str, expires_at: Option<i64>, now: i64) -> bool {
    use crate::dojo_client::forge_token::{ForgeTokenAction, forge_token_action, token_state_of};
    forge_token_action(expires_at, now, token_state_of(state)) == ForgeTokenAction::Refresh
}

/// What approving a persona's Keychain item came to (#283). The refresh token
/// is the session; the GitHub token is optional, since a sign-in may not have
/// captured one. One read, so one prompt (#302).
fn approval(
    read: Result<session::Credentials, crate::gateway_keys::KeychainError>,
) -> Result<(), String> {
    use crate::gateway_keys::KeychainError;
    match read {
        Ok(c) if c.refresh_token.is_some() => Ok(()),
        Ok(_) | Err(KeychainError::NotFound) => {
            Err("no stored session for this persona — sign in".into())
        }
        Err(e) => Err(e.to_string()),
    }
}

/// `POST /api/auth/keychain/approve?persona=<slot>` — the one place a Keychain
/// read may prompt for a session the daemon already holds (#283). The user
/// clicked, so the dialog has someone to answer it; "Always Allow" there is what
/// lets the quiet background reads succeed afterwards.
pub(crate) async fn approve_keychain(
    State(state): State<AppState>,
    Query(p): Query<PersonaQuery>,
) -> Json<serde_json::Value> {
    let persona = match requested_persona(&state, p.persona.clone()).await {
        Ok(persona) => persona,
        Err(e) => return no_persona(e),
    };
    let who = persona.clone();
    let read = tokio::task::spawn_blocking(move || {
        crate::gateway_keys::allow_prompt(|| approval(session::load_credentials(&who)))
    })
    .await
    .unwrap_or_else(|e| Err(format!("keychain read panicked: {e}")));
    match read {
        Ok(()) => Json(serde_json::json!({ "ok": true, "persona": persona })),
        Err(error) => Json(serde_json::json!({ "ok": false, "persona": persona, "error": error })),
    }
}

/// `GET /api/auth/orgs?persona=…` — the GitHub organisations this persona can see.
///
/// The first step of provisioning: an org becomes a tenant. Reads GitHub
/// directly with the stored provider token, because Supabase records the user's
/// PROFILE but never calls `/user/orgs` — the `read:org` scope grants the right
/// to ask, it does not fetch anything.
///
/// Fails loudly when the token is missing rather than returning an empty list. A
/// bare `[]` is indistinguishable from "this user belongs to no organisations",
/// which is the wrong conclusion to hand a provisioning step that would then
/// create nothing and report success.
pub(crate) async fn orgs(
    State(state): State<AppState>,
    Query(p): Query<PersonaQuery>,
) -> Json<serde_json::Value> {
    let persona = match requested_persona(&state, p.persona.clone()).await {
        Ok(persona) => persona,
        Err(e) => return no_persona(e),
    };
    let who = persona.clone();
    let token = match tokio::task::spawn_blocking(move || session::load_provider_token(&who)).await
    {
        Ok(Ok(t)) => t,
        _ => {
            return Json(serde_json::json!({
                "ok": false,
                "persona": persona,
                "error": "no GitHub token stored for this persona — sign in again to capture one",
                "detail": "the provider token is returned only at the exchange; a session created before it was captured has none",
            }));
        }
    };

    let resp = crate::federation::http_client()
        .get("https://api.github.com/user/orgs")
        .header("Authorization", format!("Bearer {token}"))
        .header("Accept", "application/vnd.github+json")
        // GitHub rejects requests without one.
        .header("User-Agent", "sensei")
        .send()
        .await;

    // Learn what this call implies about the token, before consuming the body.
    // The response is here anyway; not reading it would mean waiting up to a
    // scheduling interval to discover a deadline GitHub just told us.
    if let Ok(r) = resp.as_ref() {
        let status = r.status().as_u16();
        let exp = r
            .headers()
            .get(crate::dojo_client::forge_token::EXPIRY_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        crate::dojo_client::forge_token::observe(&state.pg, &persona, Some(status), exp.as_deref())
            .await;
    }

    match resp {
        Ok(r) if r.status().is_success() => {
            let body: serde_json::Value = r.json().await.unwrap_or_default();
            let orgs: Vec<serde_json::Value> = body
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|o| {
                            serde_json::json!({
                                // `login` is the durable natural key an org is
                                // known by — the tenant key is built from it, so
                                // both sides converge without sharing a uuid.
                                "login": o["login"],
                                "githubId": o["id"],
                                "tenantKey": format!("github/{}", o["login"].as_str().unwrap_or_default()),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Json(serde_json::json!({ "ok": true, "persona": persona, "orgs": orgs }))
        }
        Ok(r) => {
            let status = r.status().as_u16();
            let body = r.text().await.unwrap_or_default();
            // 403 here usually means the org enforces SSO or the token lacks
            // read:org — worth saying, because the symptom is an empty list.
            Json(serde_json::json!({
                "ok": false, "persona": persona,
                "error": "GitHub rejected the org request", "status": status, "detail": body,
            }))
        }
        Err(e) => {
            Json(serde_json::json!({ "ok": false, "persona": persona, "error": e.to_string() }))
        }
    }
}

/// Record the verified GitHub identity for a persona, and adopt the account's
/// emails as claimed aliases.
///
/// Takes the user object the caller already holds rather than re-fetching it:
/// both sign-in and status read it as part of their own work, and a second call
/// could in principle answer for a different session.
///
/// Best-effort by design: the session is already usable by the time this runs, so
/// a failure here degrades the persona to "connected but unverified" rather than
/// discarding a working session. The outcome is returned so the caller can say
/// which it is instead of showing a confident label that was never proven.
async fn link_verified_identity(
    state: &AppState,
    persona: &str,
    user: &serde_json::Value,
    provider_token: Option<&str>,
) -> serde_json::Value {
    let Some((login, gh_id)) = github_identity(user) else {
        return serde_json::json!({ "verified": false, "reason": "no github identity on this account" });
    };

    // The account's identifying address — what resolution matches an existing
    // persona on.
    let primary = user["email"].as_str();

    // All verified addresses, not just the primary: the point of aliases is that
    // one human commits under several, and only GitHub knows the full set.
    let mut emails: Vec<String> = primary.map(|e| vec![e.to_string()]).unwrap_or_default();
    if let Some(pt) = provider_token {
        let seen = github_verified_emails(pt).await;
        // The first forge call after a sign-in, so it is also the first chance
        // to learn the NEW token's deadline. Without this a renewal recorded
        // the previous token's expiry and kept reporting `renewalDue`, which
        // makes `renew-if-needed` authorize on every run — verified by watching
        // it stay "expires soon" seconds after a renewal that worked.
        //
        // Best-effort by construction: `observe` writes nothing when the call
        // did not reach the forge, and never changes this function's outcome.
        crate::dojo_client::forge_token::observe(
            &state.pg,
            persona,
            seen.status,
            seen.expiry_header.as_deref(),
        )
        .await;
        emails.extend(seen.emails);
    }
    emails.sort();
    emails.dedup();

    match state
        .pg
        .link_persona_identity(&crate::db::pg_store::PersonaIdentityRow {
            persona_hint: persona,
            github_login: login,
            github_user_id: gh_id,
            primary_email: primary,
            verified_emails: &emails,
        })
        .await
    {
        Ok(id) => serde_json::json!({
            "verified": true,
            "personaId": id,
            "githubLogin": login,
            "githubUserId": gh_id,
            "claimedEmails": emails,
        }),
        Err(e) => serde_json::json!({ "verified": false, "reason": e }),
    }
}

/// The GitHub login and numeric id from a GoTrue user object.
///
/// An account can hold several linked identities (Supabase links them
/// automatically when the email matches), so the github one is SELECTED rather
/// than assumed to be first — taking `identities[0]` would read a Google or
/// email identity's fields and find neither.
fn github_identity(user: &serde_json::Value) -> Option<(&str, i64)> {
    let i =
        user["identities"].as_array()?.iter().find(|i| i["provider"].as_str() == Some("github"))?;
    let login = i["identity_data"]["user_name"].as_str()?;
    // GitHub's id arrives as a JSON string from some GoTrue versions and a
    // number from others; both name the same account, and accepting only one
    // form would silently leave the persona unverified against the other.
    let v = &i["identity_data"]["provider_id"];
    let id = v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))?;
    Some((login, id))
}

/// The account's VERIFIED email addresses from GitHub.
///
/// Unverified addresses are skipped: anyone can add any address to a GitHub
/// account and leave it unconfirmed, so an unverified one asserts nothing and
/// would let a stranger's commits be attributed to this persona.
///
/// An empty result on failure is correct here and not a masked error — the
/// caller treats these as ADDITIONS to the primary address, so "none found"
/// simply links fewer aliases rather than fabricating any.
/// Verified emails, and what the call revealed about the token.
///
/// The second half exists because this is the FIRST forge call after a sign-in.
/// Its response carries the expiry header, and discarding it left a freshly
/// minted token recorded with whatever deadline the previous one had — so a
/// renewal that WORKED still read as `renewalDue`, and `renew-if-needed` would
/// authorize again on every invocation. Observed exactly that.
struct VerifiedEmails {
    emails: Vec<String>,
    /// `None` when no response arrived — which says nothing, and must not be
    /// recorded as anything.
    status: Option<u16>,
    expiry_header: Option<String>,
}

async fn github_verified_emails(provider_token: &str) -> VerifiedEmails {
    let none = |status| VerifiedEmails { emails: Vec::new(), status, expiry_header: None };
    let Ok(r) = crate::federation::http_client()
        .get("https://api.github.com/user/emails")
        .header("Authorization", format!("Bearer {provider_token}"))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "sensei")
        .send()
        .await
    else {
        return none(None);
    };
    let status = r.status().as_u16();
    let expiry_header = r
        .headers()
        .get(crate::dojo_client::forge_token::EXPIRY_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if !r.status().is_success() {
        // A 401 here is exactly how a dead token announces itself, and the
        // caller records it — so the status is carried out even on failure.
        return VerifiedEmails { emails: Vec::new(), status: Some(status), expiry_header };
    }
    let list: serde_json::Value = r.json().await.unwrap_or_default();
    let emails = list
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|e| e["verified"].as_bool() == Some(true))
                .filter_map(|e| e["email"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    VerifiedEmails { emails, status: Some(status), expiry_header }
}

#[cfg(test)]
mod default_persona_tests {
    use super::{DefaultPersona, resolve_default};

    // #296: "default" was a keychain slot NAME — whoever signed in first without
    // naming a persona owned it. The default is now RESOLVED: the identity that
    // owns the machine's global git email. Anything else is said, not guessed.
    fn owner(label: &str, slot: Option<&str>) -> (String, Option<String>) {
        (label.to_string(), slot.map(str::to_string))
    }

    #[test]
    fn the_identity_owning_the_global_email_is_the_default() {
        let got = resolve_default(
            None,
            Some("dev@example.com"),
            &[owner("jerrythomas", Some("jerrythomas"))],
        );
        assert_eq!(
            got,
            Ok(DefaultPersona { label: "jerrythomas".into(), slot: "jerrythomas".into() })
        );
    }

    #[test]
    fn a_default_never_signed_in_here_is_addressed_by_its_label() {
        let got = resolve_default(None, Some("a@b.c"), &[owner("joel", None)]);
        assert_eq!(got, Ok(DefaultPersona { label: "joel".into(), slot: "joel".into() }));
    }

    #[test]
    fn no_global_email_is_an_error_not_the_default_slot() {
        let err = resolve_default(None, None, &[owner("x", Some("default"))]).unwrap_err();
        assert!(err.contains("user.email"), "{err}");
    }

    #[test]
    fn an_email_no_identity_owns_is_an_error_that_names_it() {
        let err = resolve_default(None, Some("nobody@x.y"), &[]).unwrap_err();
        assert!(err.contains("nobody@x.y"), "{err}");
    }

    #[test]
    fn an_email_two_identities_own_is_an_error_that_names_both() {
        let err = resolve_default(None, Some("a@b.c"), &[owner("one", None), owner("two", None)])
            .unwrap_err();
        assert!(err.contains("one") && err.contains("two"), "{err}");
    }

    /// A default chosen in sensei (Make default) is the default, whatever the
    /// git email says — and one is reported even with no email at all. With
    /// none chosen, the git-email rule decides (user, 2026-10-27).
    #[test]
    fn a_chosen_default_wins_over_the_git_email_rule() {
        let chosen = Some(owner("sensei-hq-org", Some("default")));
        assert_eq!(
            resolve_default(
                chosen.clone(),
                Some("dev@example.com"),
                &[owner("jerrythomas", Some("jerrythomas"))]
            ),
            Ok(DefaultPersona { label: "sensei-hq-org".into(), slot: "default".into() })
        );
        assert_eq!(
            resolve_default(chosen, None, &[]),
            Ok(DefaultPersona { label: "sensei-hq-org".into(), slot: "default".into() })
        );
    }
}

#[cfg(test)]
mod account_guard_tests {
    use super::account_guard;

    // #300: a sign-in now opens the system browser, which may already be signed
    // in to GitHub as someone else. The guard is what keeps the wrong account
    // from being stored under this identity.

    #[test]
    fn the_expected_account_is_accepted() {
        assert_eq!(account_guard("jerrythomas", Some("jerrythomas"), "jerrythomas", None), Ok(()));
    }

    #[test]
    fn logins_compare_without_case() {
        assert_eq!(account_guard("jerrythomas", Some("JerryThomas"), "jerrythomas", None), Ok(()));
    }

    #[test]
    fn a_different_account_than_expected_is_refused_and_names_both() {
        let err = account_guard("default", Some("sensei-hq-org"), "jerrythomas", None).unwrap_err();
        assert!(err.contains("jerrythomas") && err.contains("sensei-hq-org"), "{err}");
    }

    #[test]
    fn a_first_connect_accepts_an_account_no_identity_holds() {
        assert_eq!(account_guard("joelthomas8847", None, "joelthomas8847", None), Ok(()));
    }

    #[test]
    fn an_account_already_held_by_another_identity_is_refused() {
        // Without this, resolve_persona_for_identity finds the account's persona
        // by GitHub id and link_persona_identity re-points ITS slot here.
        let err =
            account_guard("joelthomas8847", None, "jerrythomas", Some("jerrythomas")).unwrap_err();
        assert!(err.contains("jerrythomas"), "{err}");
    }

    #[test]
    fn renewing_the_identity_that_holds_the_account_is_accepted() {
        assert_eq!(account_guard("jerrythomas", None, "jerrythomas", Some("jerrythomas")), Ok(()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serial_test::serial;

    // #294: two sign-ins in flight (two personas, or a retry) each keep their own
    // verifier and are finished by their own callback, in either order.
    fn flow(persona: &str) -> PendingFlow {
        PendingFlow {
            persona: persona.into(),
            verifier: format!("v-{persona}"),
            expected_login: None,
        }
    }

    #[test]
    fn two_sign_ins_in_flight_finish_in_either_order() {
        let mut flows = PendingFlows::default();
        let now = std::time::Instant::now();
        let a = flows.start(flow("alice"), now);
        let b = flows.start(flow("bob"), now);
        assert_ne!(a, b);
        assert_eq!(flows.take(&b, now).map(|f| f.verifier), Some("v-bob".to_string()));
        assert_eq!(flows.take(&a, now).map(|f| f.verifier), Some("v-alice".to_string()));
    }

    #[test]
    fn a_callback_finishes_only_its_own_flow_once() {
        let mut flows = PendingFlows::default();
        let now = std::time::Instant::now();
        let a = flows.start(flow("alice"), now);
        assert!(flows.take("not-a-flow-of-ours", now).is_none());
        assert!(flows.take(&a, now).is_some());
        assert!(flows.take(&a, now).is_none(), "a code is exchanged once");
    }

    #[test]
    fn an_abandoned_flow_expires() {
        let mut flows = PendingFlows::default();
        let then = std::time::Instant::now();
        let a = flows.start(flow("alice"), then);
        let later = then + PENDING_FLOW_TTL + std::time::Duration::from_secs(1);
        flows.start(flow("bob"), later);
        assert!(flows.take(&a, later).is_none());
        assert_eq!(flows.len(), 1, "starting a flow prunes the expired ones");
    }

    #[test]
    fn a_flow_id_is_a_path_safe_token_dojo_accepts() {
        let id = new_flow_id();
        assert!((16..=64).contains(&id.len()));
        assert!(id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }

    #[tokio::test]
    async fn a_callback_without_a_flow_id_is_refused_with_why() {
        // An older dōjō does not forward the flow id. Guessing which pending flow
        // a code belongs to is what made two sign-ins clobber each other.
        let state = crate::tasks::test_support::make_ctx().await.app_state.clone();
        let body = callback_body(
            state,
            CallbackQuery {
                code: Some("c".into()),
                flow: None,
                error: None,
                error_description: None,
            },
        )
        .await;
        assert_eq!(body["ok"], serde_json::json!(false));
        assert!(body["error"].as_str().unwrap_or_default().contains("update dōjō"), "{body}");
    }

    #[test]
    fn a_sign_in_whose_identity_did_not_link_is_not_reported_as_a_success() {
        // The callback answered `ok:true, signedIn:true` whenever the refresh
        // token stored, regardless of whether the persona was LINKED. But
        // `link_persona_identity` is what writes `personas.session_slot`, and
        // `signed_in_personas` enumerates on exactly that column — so an
        // unlinked sign-in leaves the cycle with nothing to iterate.
        //
        // The result was the quietest possible failure: `tick` returns Ok on an
        // empty persona list, `schedules.dojo_sync.last_ok` stays true, no
        // `sync_state` row is ever written, and not one row ever syncs — over a
        // sign-in the user was told had worked.
        for unlinked in [
            serde_json::json!({ "verified": false, "reason": "the exchange returned no user" }),
            serde_json::json!({ "verified": false, "reason": "no github identity on this account" }),
            serde_json::json!({ "verified": false, "reason": "some database error" }),
        ] {
            assert!(!sign_in_will_sync(&unlinked), "unlinked: {unlinked}");
        }
    }

    #[test]
    fn a_linked_sign_in_is_reported_as_one() {
        // The other half — a working sign-in must not be reported as broken, or
        // the field is noise and gets ignored.
        assert!(sign_in_will_sync(&serde_json::json!({
            "verified": true, "personaId": "abc", "githubLogin": "sensei-hq-org"
        })));
        // A shape with no `verified` key at all is NOT assumed good: this decides
        // whether the user is told their sign-in works.
        assert!(!sign_in_will_sync(&serde_json::json!({})));
    }

    /// A fixed "now" so margin arithmetic in these tests is readable.
    const NOW: i64 = 1_788_120_000;

    fn row(state: &str, expires_at: Option<i64>) -> ForgeTokenRow {
        ForgeTokenRow { session_slot: "default".into(), state: state.into(), expires_at }
    }

    #[test]
    fn a_dead_forge_token_is_the_one_state_that_asks_for_a_sign_in() {
        // The whole point of the field. `dead` is unrecoverable without the user
        // — the daemon cannot mint a GitHub token — and every other state is
        // either fine or merely not-yet-known, neither of which should nag.
        let r = forge_report(Ok(Some(&row("dead", Some(1_788_091_200)))), NOW);
        assert!(r.needs_sign_in);
        assert_eq!(r.report["state"], "dead");
        assert_eq!(r.report["expiresAt"], 1_788_091_200_i64);

        for alive in ["active", "unknown", "absent"] {
            assert!(
                !forge_report(Ok(Some(&row(alive, None))), NOW).needs_sign_in,
                "{alive} must not ask for a sign-in"
            );
        }
    }

    /// The text a person actually reads — everything inside `<main>`, tags
    /// stripped. Voice assertions belong here, not against the document.
    fn visible_text(html: &str) -> String {
        let inner = html
            .split_once("<main>")
            .and_then(|(_, rest)| rest.split_once("</main>"))
            .map(|(inner, _)| inner)
            .unwrap_or("");
        let mut out = String::new();
        let mut in_tag = false;
        for c in inner.chars() {
            match c {
                '<' => in_tag = true,
                '>' => in_tag = false,
                _ if !in_tag => out.push(c),
                _ => {}
            }
        }
        out
    }

    #[test]
    fn the_sign_in_page_names_who_signed_in_and_says_the_window_can_close() {
        // The browser lands here at the end of the OAuth redirect. It used to
        // render the raw JSON body, which tells a person nothing and looks like
        // a crash — Dev hit exactly that.
        let html = sign_in_html(&SignInPage::Success { login: "sensei-hq-org".into() });
        assert!(html.contains("sensei-hq-org"), "names the account: {html}");
        assert!(html.to_lowercase().contains("close"), "says the window can close");
        assert!(html.starts_with("<!doctype html>"), "a real document, not a fragment");
        // Voice rules apply to the PROSE, not the markup — `<!doctype>` and the
        // CSS are not sentences. Checked against the visible text only.
        let prose = visible_text(&html);
        assert!(!prose.contains('!'), "no exclamations: {prose}");
        assert!(!prose.contains("Sensei"), "lowercase sensei in prose: {prose}");
    }

    #[test]
    fn a_failed_sign_in_says_what_went_wrong_rather_than_congratulating() {
        // The redirect lands here on refusal too — a declined consent screen, a
        // bad code. Showing a success page would be a lie the user only
        // discovers when nothing syncs.
        let html = sign_in_html(&SignInPage::Failure { detail: "invalid grant".into() });
        assert!(html.contains("invalid grant"));
        assert!(!html.to_lowercase().contains("signed in as"), "not a success page: {html}");
    }

    #[test]
    fn a_stored_but_unlinked_sign_in_is_neither_success_nor_failure() {
        // The credential works and nothing will sync — `sign_in_will_sync`. The
        // page has to say so, because both other pages would mislead.
        let html =
            sign_in_html(&SignInPage::Partial { detail: "this persona is not linked".into() });
        assert!(html.contains("this persona is not linked"));
        assert!(html.to_lowercase().contains("close"));
    }

    #[test]
    fn untrusted_text_is_escaped_before_it_reaches_the_page() {
        // The login comes from GitHub and the detail from the dōjō's error body.
        // Interpolating either raw makes this page an injection sink reachable
        // by anyone who can influence an OAuth error message.
        let html = sign_in_html(&SignInPage::Failure {
            detail: "<img src=x onerror=alert(1)>&\"'".into(),
        });
        assert!(!html.contains("<img"), "tag not escaped: {html}");
        assert!(html.contains("&lt;img"), "escaped form missing: {html}");
        assert!(html.contains("&amp;"), "ampersand not escaped");
        assert!(html.contains("&quot;"), "quote not escaped");

        let html = sign_in_html(&SignInPage::Success { login: "<script>x</script>".into() });
        assert!(!html.contains("<script>x"), "login not escaped: {html}");
    }

    #[test]
    fn the_page_is_chosen_from_the_same_body_the_json_callers_get() {
        // One source of truth. If the page were built from separate reasoning it
        // could congratulate a user whose JSON said the sign-in did not link.
        let success = serde_json::json!({
            "ok": true, "signedIn": true,
            "identity": { "verified": true, "githubLogin": "sensei-hq-org" }
        });
        assert!(
            matches!(page_of(&success), SignInPage::Success { login } if login == "sensei-hq-org")
        );

        // Stored, but the persona did not link — `willSync` false. Neither a
        // success nor a failure, and the page has to say which.
        let partial = serde_json::json!({
            "ok": false, "signedIn": true,
            "error": "signed in, but this persona is not linked"
        });
        assert!(matches!(page_of(&partial), SignInPage::Partial { .. }));

        // The exchange itself failed: no credential stored at all.
        let failed = serde_json::json!({ "ok": false, "error": "invalid grant" });
        assert!(
            matches!(page_of(&failed), SignInPage::Failure { detail } if detail == "invalid grant")
        );
    }

    #[test]
    fn a_success_with_no_login_still_reports_success_without_inventing_a_name() {
        // The identity block can be absent on an older dōjō. Saying "signed in"
        // without a name is honest; printing a placeholder name is not.
        let body = serde_json::json!({ "ok": true, "signedIn": true });
        let page = page_of(&body);
        assert!(matches!(&page, SignInPage::Success { login } if login.is_empty()));
        // And the rendered heading must not read "Signed in as " with nothing.
        let html = sign_in_html(&page);
        assert!(!visible_text(&html).contains("as  "), "dangling name: {html}");
        assert!(!visible_text(&html).trim_end().ends_with("as"), "dangling name: {html}");
    }

    #[test]
    fn a_browser_gets_html_and_anything_else_gets_json() {
        // Content negotiation rather than a hard switch: the browser is the only
        // caller today, but a caller that asked for JSON and got a document
        // would break with no way to tell why.
        assert!(wants_html(Some("text/html,application/xhtml+xml,*/*;q=0.8")));
        assert!(wants_html(Some("text/html")));
        assert!(!wants_html(Some("application/json")));
        // curl sends `*/*`. It is not a browser, so it keeps the JSON.
        assert!(!wants_html(Some("*/*")));
        assert!(!wants_html(None));
    }

    /// The persona list reports what the Keychain SAID, not a decision (user,
    /// 2026-10-28: the identity state decides, the views render it). One wire
    /// name per answer; `null` when nothing was read.
    #[test]
    fn the_keychain_answer_is_reported_as_a_fact() {
        use crate::gateway_keys::KeychainError;
        assert_eq!(keychain_wire(Some(&Ok(()))), Some("readable"));
        assert_eq!(keychain_wire(Some(&Err(KeychainError::NeedsApproval))), Some("needsApproval"));
        assert_eq!(keychain_wire(Some(&Err(KeychainError::NotFound))), Some("missing"));
        assert_eq!(keychain_wire(None), None);
    }

    /// Renewal is due by the scheduler's own rule — the margin is not copied.
    #[test]
    fn renewal_is_due_by_the_schedulers_rule() {
        use crate::dojo_client::forge_token::REFRESH_MARGIN_SECS;
        let now = 1_788_120_000;
        assert!(renewal_due("active", Some(now + REFRESH_MARGIN_SECS - 1), now));
        assert!(!renewal_due("active", Some(now + REFRESH_MARGIN_SECS + 1), now));
        assert!(!renewal_due("active", Some(now - 1), now), "past expiry is not a renewal");
        assert!(!renewal_due("dead", Some(now + 60), now));
        assert!(!renewal_due("active", None, now));
    }

    #[test]
    fn approving_needs_the_session_and_tolerates_no_github_token() {
        use crate::gateway_keys::KeychainError;
        use session::Credentials;
        let creds = |rt: Option<&str>, gho: Option<&str>| {
            Ok(Credentials {
                refresh_token: rt.map(Into::into),
                provider_token: gho.map(Into::into),
                minted_registry: None,
            })
        };
        assert_eq!(approval(creds(Some("rt"), Some("gho"))), Ok(()));
        assert_eq!(approval(creds(Some("rt"), None)), Ok(()));
        assert!(approval(creds(None, Some("gho"))).unwrap_err().contains("sign in"));
        assert!(approval(Err(KeychainError::NotFound)).unwrap_err().contains("sign in"));
        assert_eq!(
            approval(Err(KeychainError::NeedsApproval)),
            Err("keychain access needs approval".into()),
            "declined at the dialog is still a refusal"
        );
    }

    /// #283: a Keychain refusal is not a sign-out.
    #[test]
    fn only_a_missing_session_reads_as_signed_out() {
        use crate::gateway_keys::KeychainError;
        assert!(matches!(
            stored_session::<String>(Err(KeychainError::NotFound)),
            Err(AuthError::SignedOut)
        ));
        match stored_session::<String>(Err(KeychainError::NeedsApproval)) {
            Err(e @ AuthError::CredentialUnreadable(_)) => {
                assert!(e.to_string().contains("needs approval"), "{e}");
                assert!(!e.needs_sign_in());
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(stored_session::<String>(Ok("rt".into())).ok().as_deref(), Some("rt"));
    }

    #[test]
    fn the_two_signed_out_reasons_carry_different_remedies() {
        // `AuthError` has always known the difference; `status` did not report
        // it, so every caller saw one undifferentiated `signedIn: false`.
        // Rejected means the credential is GONE (already cleared) and a sign-in
        // fixes it. Unreachable means it was deliberately left alone and a
        // sign-in fixes nothing — it just destroys a working session.
        assert!(AuthError::SignedOut.needs_sign_in());
        assert!(AuthError::Rejected("401".into()).needs_sign_in());
        assert!(!AuthError::Unreachable("504 request_timeout".into()).needs_sign_in());
    }

    #[test]
    fn renewal_becomes_due_inside_the_margin_and_not_before() {
        // The signal that replaced the refresh endpoint. The daemon cannot renew
        // a forge token unattended — redeeming needs the App's client secret,
        // which lives in Supabase and stays there — so it REPORTS that renewal
        // is due and the app runs the authorize flow Supabase already owns.
        let due = forge_report(Ok(Some(&row("active", Some(NOW + 600)))), NOW);
        assert!(due.renewal_due, "10 minutes from expiry is inside the margin");

        let not_yet = forge_report(Ok(Some(&row("active", Some(NOW + 6 * 3600)))), NOW);
        assert!(!not_yet.renewal_due, "6 hours out is not due");
    }

    #[test]
    fn a_dead_token_asks_for_a_sign_in_rather_than_a_renewal() {
        // Renewing a dead token cannot work: the authorize flow still needs the
        // user, and `needsSignIn` is already the field that says so. Reporting
        // both would have the UI offer two remedies for one problem.
        let r = forge_report(Ok(Some(&row("dead", Some(NOW - 60)))), NOW);
        assert!(r.needs_sign_in);
        assert!(!r.renewal_due, "a dead token needs a sign-in, not a renewal");
    }

    #[test]
    fn an_unknown_expiry_is_not_treated_as_due() {
        // No deadline recorded means we cannot tell. Claiming renewal is due
        // would make the app re-authorize on every poll forever.
        assert!(!forge_report(Ok(Some(&row("active", None))), NOW).renewal_due);
        assert!(!forge_report(Ok(None), NOW).renewal_due);
        assert!(!forge_report(Err("db down".into()), NOW).renewal_due);
    }

    #[test]
    fn no_row_reports_unknown_rather_than_inventing_a_standing() {
        // A persona the check has never reached has no recorded state. Reporting
        // `active` would be a fabricated standing; reporting `dead` would nag for
        // a sign-in nothing has established is needed.
        let ForgeReport { report, needs_sign_in, .. } = forge_report(Ok(None), NOW);
        assert_eq!(report["state"], "unknown");
        assert!(report["expiresAt"].is_null());
        assert!(!needs_sign_in);
        assert!(report.get("error").is_none(), "no row is not an error");
    }

    #[test]
    fn a_failed_read_is_distinguishable_from_a_missing_row() {
        // Both answer `unknown`, because both genuinely are. But "we have never
        // checked" and "we could not ask" call for different responses, and
        // collapsing them makes a broken registry look like a fresh persona.
        let ForgeReport { report, needs_sign_in, .. } =
            forge_report(Err("connection refused".into()), NOW);
        assert_eq!(report["state"], "unknown");
        assert_eq!(report["error"], "connection refused");
        // Never on a read failure: the remedy is to fix the daemon's database,
        // not to make the user re-authenticate a token that is probably fine.
        assert!(!needs_sign_in);
    }

    #[test]
    fn only_a_401_or_403_is_terminal_enough_to_destroy_the_stored_session() {
        // This classification decides whether a refresh token is DELETED. Get it
        // backwards and a dōjō that is briefly unreachable signs the user out of
        // every persona — recoverable only by a fresh browser sign-in.
        //
        // A 5xx is the case that matters: it comes back from the same code path
        // as a 401, looks equally like "the server said no", and is precisely the
        // failure a retry fixes.
        // A refresh token the dōjō has no record of is as dead as a 401 — the
        // session belongs to another dōjō, or was revoked. Supabase says so with
        // a 400 and an error_code (2026-11-03: a session from the local dev dōjō,
        // offered to production, was kept as "unreachable" every minute and the
        // app never offered Sign in).
        for terminal in [
            "dōjō returned 401: bad refresh",
            "dōjō returned 403",
            r#"dōjō returned 400: {"code":400,"error_code":"refresh_token_not_found","msg":"Invalid Refresh Token: Refresh Token Not Found"}"#,
            r#"dōjō returned 400: {"code":400,"error_code":"refresh_token_already_used","msg":"Invalid Refresh Token: Already Used"}"#,
        ] {
            assert!(
                matches!(refresh_failure(terminal), AuthError::Rejected(_)),
                "{terminal} must clear the session"
            );
        }
        for transient in [
            "dōjō returned 500: boom",
            "dōjō returned 502",
            // Any other 400 is a request the dōjō did not like, not a dead token.
            r#"dōjō returned 400: {"code":400,"error_code":"validation_failed"}"#,
            "dōjō returned 400: bad request",
            "error sending request: connection refused",
            "operation timed out",
        ] {
            assert!(
                matches!(refresh_failure(transient), AuthError::Unreachable(_)),
                "{transient} must LEAVE the session alone"
            );
        }
    }

    #[test]
    fn every_auth_error_says_whether_signing_in_again_is_required() {
        // The cycle skips a persona on any of these; only one of them is worth
        // telling the user about, so the variants must stay distinguishable
        // rather than collapsing into one "auth failed".
        assert!(AuthError::SignedOut.needs_sign_in());
        assert!(AuthError::Rejected("401".into()).needs_sign_in());
        assert!(
            !AuthError::Unreachable("timeout".into()).needs_sign_in(),
            "a network blip is not a sign-out"
        );
    }

    /// The shape GoTrue actually returned for the two live sign-ins.
    fn user_with(identities: serde_json::Value) -> serde_json::Value {
        serde_json::json!({ "id": "abc", "email": "dev@sensei-hq.com", "identities": identities })
    }

    #[test]
    fn the_github_login_and_id_are_read_from_the_identity() {
        let u = user_with(serde_json::json!([{
            "provider": "github",
            "identity_data": { "user_name": "sensei-hq-org", "provider_id": "293381742" }
        }]));
        assert_eq!(github_identity(&u), Some(("sensei-hq-org", 293381742)));
    }

    #[test]
    fn a_numeric_provider_id_is_accepted_too() {
        // GoTrue versions differ on whether this is a string or a number, and
        // accepting only one form leaves the persona silently unverified.
        let u = user_with(serde_json::json!([{
            "provider": "github",
            "identity_data": { "user_name": "devuser", "provider_id": 1749920 }
        }]));
        assert_eq!(github_identity(&u), Some(("devuser", 1749920)));
    }

    #[test]
    fn the_github_identity_is_selected_not_assumed_first() {
        // Supabase links identities automatically when the email matches, so
        // `identities[0]` may well be a different provider — reading it would
        // find no user_name and report "not verified" for a verified account.
        let u = user_with(serde_json::json!([
            { "provider": "email", "identity_data": { "email": "dev@sensei-hq.com" } },
            { "provider": "github",
              "identity_data": { "user_name": "sensei-hq-org", "provider_id": "293381742" } }
        ]));
        assert_eq!(github_identity(&u), Some(("sensei-hq-org", 293381742)));
    }

    #[test]
    fn an_account_without_a_github_identity_yields_nothing() {
        // Not an error: it means we cannot verify a GitHub login, and the
        // persona stays unverified rather than acquiring an invented one.
        let u = user_with(serde_json::json!([{ "provider": "email", "identity_data": {} }]));
        assert_eq!(github_identity(&u), None);
        assert_eq!(github_identity(&serde_json::json!({ "id": "abc" })), None);
    }

    // F2/M1: a refresh token is never sent to a registry that did not mint
    // it. Credentials minted at A while the dōjō is now B fail BEFORE any
    // refresh request — with a distinct sign-in-needed error, and the stored
    // session left alone (a refusal is not a rejection: the session is valid,
    // just not for this dōjō). The stub proves no request went out, on
    // loopback, so the test never touches a real dōjō. Real keychain:
    // macOS-gated, uuid persona, cleared afterwards.
    #[tokio::test]
    #[cfg_attr(not(target_os = "macos"), ignore)]
    #[serial(dojo_url_env)]
    async fn a_refresh_token_is_never_sent_to_a_registry_that_did_not_mint_it() {
        use crate::dojo_client::dojo_auth::stub::{StubDojo, TestDojoUrl};
        // 500: an unwell dōjō, never a dead credential — so today this reads
        // Unreachable (transient), which is exactly the misclassification.
        let stub = StubDojo::start(500, r#"{"error":"stub"}"#);
        let _ambient = TestDojoUrl::set(&stub.url);
        let persona = uuid::Uuid::new_v4().to_string();
        session::store_test_credentials(
            &persona,
            "rt-fake-not-a-token",
            Some("https://minted.invalid"),
        )
        .unwrap();
        let err = live_access_token(&persona).await.unwrap_err();
        // Kept, not cleared: the session is good, only elsewhere.
        let kept = session::load_refresh_token(&persona);
        session::clear_session(&persona).unwrap();
        let msg = err.to_string();
        assert_eq!(stub.hits(), 0, "the refusal happens before any refresh");
        assert!(
            err.needs_sign_in(),
            "minted-elsewhere asks for a sign-in, never a retry, got: {msg}"
        );
        assert!(
            matches!(err, AuthError::MintedElsewhere { .. }),
            "the refusal is the distinct variant, got: {msg}"
        );
        assert!(
            msg.contains("https://minted.invalid") && msg.contains(&stub.url),
            "the refusal must name the minter AND the current dōjō, got: {msg}"
        );
        assert!(kept.is_ok(), "the stored session is left alone");
    }

    // F2/M1 legacy: credentials stored before registries were recorded fail
    // closed — a distinct sign-in-again error, never a refresh attempt, and
    // the item kept (there is no reason to clear it). Real keychain:
    // macOS-gated, uuid persona, cleared afterwards.
    #[tokio::test]
    #[cfg_attr(not(target_os = "macos"), ignore)]
    #[serial(dojo_url_env)]
    async fn legacy_credentials_without_a_minter_ask_for_a_fresh_sign_in() {
        use crate::dojo_client::dojo_auth::stub::{StubDojo, TestDojoUrl};
        let stub = StubDojo::start(500, r#"{"error":"stub"}"#);
        let _ambient = TestDojoUrl::set(&stub.url);
        let persona = uuid::Uuid::new_v4().to_string();
        session::store_test_credentials(&persona, "rt-fake-not-a-token", None).unwrap();
        let err = live_access_token(&persona).await.unwrap_err();
        let kept = session::load_refresh_token(&persona);
        session::clear_session(&persona).unwrap();
        let msg = err.to_string();
        assert_eq!(stub.hits(), 0, "the refusal happens before any refresh");
        assert!(err.needs_sign_in(), "legacy credentials fail closed with a sign-in, got: {msg}");
        assert!(
            matches!(err, AuthError::Unattributed { .. }),
            "the refusal is the distinct variant, got: {msg}"
        );
        assert!(msg.contains("sign in"), "the remedy is one fresh sign-in, got: {msg}");
        assert!(kept.is_ok(), "the legacy item is kept, not cleared");
    }

    // F-B status pin: `GET /api/auth/status` reports the refusal as
    // needs-sign-in with the remedy, naming the current dōjō — the daemon
    // half of "Settings · Dōjō says so" (the screen itself is Design's).
    // State construction mirrors tasks::handlers::scan::make_ctx.
    async fn status_state() -> AppState {
        use crate::api::state::SharedState;
        let (event_tx, _) = tokio::sync::broadcast::channel(16);
        std::sync::Arc::new(SharedState {
            task_queue: std::sync::Arc::new(crate::tasks::queue::TaskQueue::new()),
            pg: crate::db::pg_store::PgStore::connect_test().await.unwrap(),
            gateway: crate::api::gateway_init::init_gateway_test().await,
            event_tx,
            breaker: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            toggles: std::sync::Arc::new(crate::toggles::ToggleState::all_on_for_tests()),
            provisioning: None,
            diagrams: std::sync::Arc::new(crate::api::diagram_cache::DiagramCache::new(
                crate::api::diagram_cache::DIAGRAM_CACHE_ENTRIES,
            )),
            trackers: Default::default(),
            streams: crate::api::stream::StreamHub::new(),
        })
    }

    #[tokio::test]
    #[cfg_attr(not(target_os = "macos"), ignore)]
    #[serial(dojo_url_env)]
    async fn status_reports_a_minted_elsewhere_session_as_needs_sign_in() {
        use crate::dojo_client::dojo_auth::stub::{StubDojo, TestDojoUrl};
        let stub = StubDojo::start(500, r#"{"error":"stub"}"#);
        let _ambient = TestDojoUrl::set(&stub.url);
        let persona = uuid::Uuid::new_v4().to_string();
        session::store_test_credentials(
            &persona,
            "rt-fake-not-a-token",
            Some("https://minted.invalid"),
        )
        .unwrap();
        let state = status_state().await;
        let got = status(
            State(state),
            Query(PersonaQuery { persona: Some(persona.clone()), github_login: None }),
        )
        .await
        .0;
        session::clear_session(&persona).unwrap();
        assert_eq!(stub.hits(), 0, "status must not send the token elsewhere either");
        assert_eq!(
            got["needsSignIn"],
            serde_json::json!(true),
            "status asks for a sign-in, got: {got}"
        );
        assert!(
            got["error"].as_str().unwrap_or_default().contains("sign in"),
            "status names the remedy, got: {got}"
        );
        assert_eq!(got["dojo"], serde_json::json!(stub.url), "status names the current dōjō");
    }

    #[tokio::test]
    #[cfg_attr(not(target_os = "macos"), ignore)]
    #[serial(dojo_url_env)]
    async fn status_reports_legacy_credentials_as_needs_sign_in() {
        use crate::dojo_client::dojo_auth::stub::{StubDojo, TestDojoUrl};
        let stub = StubDojo::start(500, r#"{"error":"stub"}"#);
        let _ambient = TestDojoUrl::set(&stub.url);
        let persona = uuid::Uuid::new_v4().to_string();
        session::store_test_credentials(&persona, "rt-fake-not-a-token", None).unwrap();
        let state = status_state().await;
        let got = status(
            State(state),
            Query(PersonaQuery { persona: Some(persona.clone()), github_login: None }),
        )
        .await
        .0;
        session::clear_session(&persona).unwrap();
        assert_eq!(stub.hits(), 0, "status must not send the token elsewhere either");
        assert_eq!(
            got["needsSignIn"],
            serde_json::json!(true),
            "status asks for a sign-in, got: {got}"
        );
        assert!(
            got["error"].as_str().unwrap_or_default().contains("sign in"),
            "status names the remedy, got: {got}"
        );
        assert_eq!(got["dojo"], serde_json::json!(stub.url), "status names the current dōjō");
    }

    // T1: the sign-in records the dōjō it exchanged with. The seam tests pin
    // `store_signed_in_session`, but nothing drove the callback — a sign-in
    // that went back to `store_refresh_token` passed the whole suite, and in
    // production every fresh sign-in would be `Unattributed`: a total sync
    // outage. Drives the real callback against the loopback stub (nothing
    // leaves loopback; no user in the body, so the GitHub guard is skipped).
    // Real keychain: macOS-gated, uuid persona, cleared afterwards.
    #[tokio::test]
    #[cfg_attr(not(target_os = "macos"), ignore)]
    #[serial(dojo_url_env)]
    async fn a_sign_in_records_the_dojo_it_exchanged_with() {
        use crate::dojo_client::dojo_auth::stub::{StubDojo, TestDojoUrl};
        let stub = StubDojo::start(
            200,
            r#"{"access_token":"at-T1","refresh_token":"rt-T1","expires_in":3600}"#,
        );
        let _ambient = TestDojoUrl::set(&stub.url);
        let persona = uuid::Uuid::new_v4().to_string();
        let flow = PENDING.lock().unwrap_or_else(|e| e.into_inner()).start(
            PendingFlow { persona: persona.clone(), verifier: "v".into(), expected_login: None },
            std::time::Instant::now(),
        );
        let state = status_state().await;
        let body = callback_body(
            state,
            CallbackQuery {
                code: Some("c".into()),
                flow: Some(flow),
                error: None,
                error_description: None,
            },
        )
        .await;
        let creds = session::load_credentials(&persona);
        let _ = session::clear_session(&persona);
        let creds = creds.unwrap_or_else(|e| panic!("nothing stored ({e}): {body}"));
        assert!(stub.hits() >= 1, "the exchange went to the stub");
        assert_eq!(creds.refresh_token.as_deref(), Some("rt-T1"));
        assert_eq!(creds.minted_registry.as_deref(), Some(stub.url.as_str()), "{body}");
    }
}
