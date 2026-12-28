use super::routes::{create_degraded_router, create_router};
use super::state::SharedState;
use axum::http::Method;
use sensei_engine::tasks::executor::{TaskContext, spawn_workers};
use sensei_engine::tasks::queue::TaskQueue;
use std::sync::Arc;
use tower_http::cors::{AllowOrigin, CorsLayer};

/// How long shutdown waits for the connection pool to drain before giving up.
///
/// Long enough for an ordinary in-flight query, short enough that a stuck one
/// cannot make the daemon unkillable by `sensei stop` — which is what an
/// unbounded wait would do, since the SIGTERM handler is permanent and would
/// swallow the follow-up signal too.
const SHUTDOWN_POOL_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

/// Write a single-line startup error to `<sensei_dir>/startup-error.log` so
/// users can find it without scraping launchd / brew-services log paths.
fn write_startup_error(msg: &str) {
    sensei_bootstrap::startup_error::record(msg);
}

/// What to tell a user whose database exists and cannot be used.
///
/// Names `sensei doctor --fix` and NOTHING destructive. The earlier wording
/// offered `dbd reset` as a peer alternative, and `dbd reset` drops the
/// workspace's managed objects — a data-loss command one copy-paste away from a
/// daemon that has usually just lost a cold-boot race and will self-heal on its
/// own. The safe path is idempotent, so it is the only one worth naming.
/// (It previously named a `sensei bootstrap` subcommand that does not
/// exist — a dead end for exactly the users who needed recovery, #69.)
/// CORS for the app's own origins only (#334): a foreign page's preflight is
/// not granted, so its browser never sends the write.
///
/// WKWebView (Safari) does NOT honour `Access-Control-Allow-Methods: *` — it
/// requires an explicit method list, otherwise the preflight for any non-simple
/// request (PUT/DELETE/PATCH, or POST with JSON Content-Type) is treated as
/// blocked and the in-app fetch throws "Load failed" with no server hit. List the
/// methods we actually serve; same for headers.
pub(crate) fn with_cors(router: axum::Router) -> axum::Router {
    router.layer(
        CorsLayer::new()
            .allow_origin(AllowOrigin::predicate(|origin, _| {
                crate::api::origin_guard::cors_allows(origin)
            }))
            .allow_methods([
                Method::GET,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
                Method::OPTIONS,
                Method::HEAD,
            ])
            .allow_headers([
                axum::http::header::CONTENT_TYPE,
                axum::http::header::ACCEPT,
                axum::http::header::AUTHORIZATION,
            ]),
    )
}

/// Why the daemon cannot start when it cannot even say where its database is:
/// a bad `PGPORT`, or a `~/.sensei/.env` it cannot read.
fn db_url_startup_error(error: &str) -> String {
    format!(
        "[senseid] Cannot start: no database URL ({error}). Correct PGPORT in ~/.sensei/.env or the environment (or remove it for sensei's default port), then start the daemon again."
    )
}

fn degraded_startup_message(database_url: &str, error: &str) -> String {
    format!(
        "[senseid] Database connection failed after startup retries — daemon staying alive in degraded mode; it will self-heal automatically when the DB becomes reachable.\n  URL: {database_url}\n  Error: {error}\n  Hint: if it does not recover, run `sensei doctor --fix` to provision the database."
    )
}

/// What to say when the daemon's own provisioning attempt failed.
///
/// The wait is over: this is a fault, it names the cause, and it points at
/// `sensei doctor --fix` — the real provisioning path, which runs the same
/// `database::setup`. Never a destructive command.
fn provision_failure_message(db_name: &str, error: &str) -> String {
    format!(
        "[senseid] Database `{db_name}` does not exist yet and provisioning it failed: {error}\n  Hint: run `sensei doctor --fix` to provision the database."
    )
}

/// Provision a missing database in the background (#68).
///
/// Provisioning mode used to be a claim with no actor: the daemon announced
/// the database was "being provisioned" and the self-heal only reconnected,
/// so a CLI-only first install waited forever. This runs the same
/// `database::setup` the doctor resolver runs — create, pgvector, schema
/// deploy — off the async runtime. The reconnect loop running beside it
/// picks the database up and hot-swaps to full mode. A failure flips the
/// mode to degraded with the cause recorded, never a silent retry loop
/// re-announcing progress nobody observed.
fn spawn_provisioning(db_name: String) {
    tokio::spawn(async move {
        let for_message = db_name.clone();
        let result = tokio::task::spawn_blocking(move || {
            sensei_foundation::database::setup(&db_name, env!("CARGO_PKG_VERSION"))
        })
        .await;
        match result {
            Ok(Ok(())) => {
                tracing::info!(
                    "senseid: database `{for_message}` provisioned; self-heal switching to full mode"
                );
            }
            Ok(Err(e)) => {
                crate::api::resilience::mark_degraded();
                let msg = provision_failure_message(&for_message, &e);
                write_startup_error(&msg);
                tracing::warn!("senseid: database provisioning failed: {e}");
            }
            Err(join_error) => {
                crate::api::resilience::mark_degraded();
                let msg = provision_failure_message(&for_message, &join_error.to_string());
                write_startup_error(&msg);
                tracing::warn!("senseid: database provisioning task failed: {join_error}");
            }
        }
    });
}

/// What to say while the database is still being created.
///
/// Deliberately carries NO remedy: nothing is broken and there is nothing for
/// the user to do. Advice here would be advice to interrupt a working install.
fn provisioning_startup_message(db_name: &str) -> String {
    format!(
        "[senseid] Database `{db_name}` does not exist yet — it is being provisioned. The daemon is up and will switch to full mode as soon as the schema is in place."
    )
}

fn clear_startup_error() {
    sensei_bootstrap::startup_error::clear();
}

/// Never run fewer workers than this — preserves the historical baseline so a
/// small (1–2 core) machine sees no regression from the old hardcoded pool.
const WORKER_FLOOR: usize = 3;

/// Connections held back from the worker pool for the daemon's non-worker DB
/// users — the schedulers (metrics/analyzer/reconcile/pruners/advance_run/
/// watchdog/contribute), the relay loop, and transient HTTP handlers. The
/// worker cap is `DB_POOL_MAX_CONNECTIONS - WORKER_DB_RESERVE` so a saturated
/// pool always leaves this reserve for them.
const WORKER_DB_RESERVE: usize = 8;

/// Resolve the task-worker count from the detected core count and an optional
/// operator override (`SENSEI_WORKERS`). Pure and unit-testable — no env / core
/// reads happen here.
///
/// The pool can't serve more concurrent workers than
/// `DB_POOL_MAX_CONNECTIONS - WORKER_DB_RESERVE`, so that is the hard cap for
/// both the cores path and an operator override (an override still can't starve
/// the non-worker DB users). A positive `env` value is used, clamped to
/// `[WORKER_FLOOR, cap]`; a zero/invalid `env` falls back to the cores path,
/// which is likewise clamped to `[WORKER_FLOOR, cap]`.
fn resolve_worker_count(cores: usize, env: Option<String>) -> usize {
    let cap =
        (sensei_foundation::DB_POOL_MAX_CONNECTIONS as usize).saturating_sub(WORKER_DB_RESERVE);
    let requested =
        env.and_then(|s| s.trim().parse::<usize>().ok()).filter(|&n| n > 0).unwrap_or(cores);
    requested.clamp(WORKER_FLOOR, cap)
}

/// Detect logical cores and the `SENSEI_WORKERS` override, then resolve the
/// worker count. Thin impure wrapper over [`resolve_worker_count`].
fn worker_count() -> usize {
    resolve_worker_count(
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(WORKER_FLOOR),
        std::env::var("SENSEI_WORKERS").ok(),
    )
}

/// Resolve the daemon's TCP bind host. **Loopback-only (`127.0.0.1`) by
/// default** — the daemon's control-plane routes (`/hook/*`, `/api/runs*`)
/// carry no auth, so a non-loopback bind would expose them to LAN-adjacent
/// hosts (spurious gate prompts / inert run rows — see
/// `docs/history/plan/decisions.md`). The app, CLI, and MCP all connect over loopback,
/// so this is transparent to them. `SENSEI_BIND_HOST` opts into a specific host
/// (e.g. `0.0.0.0`) for a deliberate non-loopback deployment — which MUST add
/// route auth first. Returns `(host, is_loopback)`.
fn resolve_bind_host(env_host: Option<String>) -> (String, bool) {
    let host = env_host
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let is_loopback = matches!(host.as_str(), "127.0.0.1" | "::1" | "localhost");
    (host, is_loopback)
}

pub async fn start_server(port: u16) -> std::io::Result<()> {
    super::handlers::health::init_uptime();

    // Bind the port FIRST. If the DB is down, we want the daemon to still
    // serve /api/health so the frontend can show the actual cause — old
    // behaviour was to exit, leaving the client to guess "connection
    // refused" with no diagnostic.
    let (bind_host, is_loopback) = resolve_bind_host(std::env::var("SENSEI_BIND_HOST").ok());
    if !is_loopback {
        tracing::warn!(
            "senseid binding non-loopback host '{bind_host}' (SENSEI_BIND_HOST) — /hook/* and /api/runs* have NO auth and are now network-exposed; add route auth before any real deployment (see docs/plan/decisions.md)"
        );
    }
    let listener = match tokio::net::TcpListener::bind(format!("{bind_host}:{port}")).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            let msg = format!(
                "[senseid] Port {0} is already in use. Another senseid process is likely running.\n  Investigate: lsof -i :{0}\n  If launchd / brew services restarts it: brew services stop sensei-dev (or sensei).\n  Or set a different port via env (e.g., SENSEI_PORT=...).",
                port
            );
            eprintln!("{}", msg);
            write_startup_error(&msg);
            return Err(e);
        }
        Err(e) => {
            let msg = format!("[senseid] Failed to bind to :{}: {}", port, e);
            eprintln!("{}", msg);
            write_startup_error(&msg);
            return Err(e);
        }
    };

    let cfg = sensei_foundation::SenseiConfig::from_env();
    let database_url = match cfg.db_url() {
        Ok(url) => url,
        Err(e) => {
            let msg = db_url_startup_error(&e);
            eprintln!("{}", msg);
            write_startup_error(&msg);
            return Err(std::io::Error::other(e));
        }
    };
    // Connect to the DB, retrying briefly so a cold-boot race — the daemon
    // coming up before Postgres accepts connections (both start together as
    // brew/launchd services) — is absorbed and we reach full mode without ever
    // serving degraded. Branch: full router on success; on a persistent failure
    // serve a hot-swappable degraded router and self-heal in the background
    // (no restart) once the DB returns. See `api::resilience`.
    // A handle for the shutdown path. `pg` is MOVED into `build_full_app`, so the
    // graceful block cannot reach it otherwise; `PgStore` is Clone over an
    // Arc-backed sqlx pool, so closing this clone closes the one shared pool.
    let mut pg_for_shutdown: Option<sensei_store::pg_store::PgStore> = None;
    let (app, watcher_queue): (axum::Router, Option<Arc<TaskQueue>>) =
        match crate::api::resilience::connect_with_retry(
            || {
                let url = database_url.clone();
                async move { sensei_store::pg_store::PgStore::connect(&url).await }
            },
            &crate::api::resilience::RetryPolicy::startup(),
        )
        .await
        {
            Ok(pg) => {
                clear_startup_error();
                crate::api::resilience::mark_full();
                tracing::info!("senseid listening on :{} (full mode)", port);
                pg_for_shutdown = Some(pg.clone());
                let (router, queue) = build_full_app(pg).await;
                (with_cors(router), Some(queue))
            }
            Err(e) => {
                // WHICH failure is this? A database that does not exist yet is
                // a first install still being built — a WAIT — and reporting it
                // as degraded told people their install had broken. Ask the
                // question the workspace already owns rather than reading the
                // connect error's text (see `resilience::mode_after_failed_connect`).
                let exists = sensei_foundation::database::database_exists(&cfg.db_name).ok();
                let mode = crate::api::resilience::mode_after_failed_connect(exists);
                let provisioning = mode == sensei_bootstrap::DaemonDbMode::Provisioning;
                let msg = if provisioning {
                    provisioning_startup_message(&cfg.db_name)
                } else {
                    degraded_startup_message(&database_url, &e)
                };
                eprintln!("{}", msg);
                // A startup-error file is for FAULTS. Provisioning is not one,
                // and leaving a file behind would make the app show an error
                // for an install that is working.
                if provisioning {
                    clear_startup_error();
                    crate::api::resilience::mark_provisioning();
                    tracing::info!(
                        "senseid listening on :{} (provisioning — database being created; self-heal armed)",
                        port
                    );
                    // The daemon is the provisioner (#68): without this
                    // spawn, provisioning mode waited on an actor that a
                    // CLI-only first install never sends.
                    spawn_provisioning(cfg.db_name.clone());
                } else {
                    write_startup_error(&msg);
                    crate::api::resilience::mark_degraded();
                    // Proactive notify, once: this branch runs a single time at
                    // boot, so no flap guard is needed. Provisioning stays
                    // silent — a wait is not news.
                    {
                        use sensei_engine::notifications::Notifier;
                        let (level, title, body) =
                            sensei_engine::notifications::degraded_note(&cfg.db_name);
                        sensei_engine::notifications::DesktopNotifier.notify(level, &title, &body);
                    }
                    tracing::warn!(
                        "senseid listening on :{} (degraded — DB unavailable; self-heal armed)",
                        port
                    );
                }

                // Serve the degraded router through a swappable handle so the
                // background task below can replace it in place once the DB is up.
                let handle = crate::api::resilience::RouterHandle::new(create_degraded_router(
                    database_url.clone(),
                    e.clone(),
                ));

                let bg_handle = handle.clone();
                let bg_url = database_url.clone();
                tokio::spawn(async move {
                    let upgraded = crate::api::resilience::reconnect_and_upgrade(
                        bg_handle,
                        || {
                            let url = bg_url.clone();
                            async move { sensei_store::pg_store::PgStore::connect(&url).await }
                        },
                        |pg| async move { build_full_app(pg).await.0 },
                        &crate::api::resilience::RetryPolicy::background(),
                    )
                    .await;
                    if upgraded {
                        clear_startup_error();
                        crate::api::resilience::mark_full();
                    }
                });

                (with_cors(handle.serving_router()), None)
            }
        };

    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            // SIGINT **or SIGTERM**. This used to await `ctrl_c()` alone, which
            // is SIGINT — and both real stop paths send SIGTERM, so the graceful
            // block never ran in normal operation and the daemon was killed
            // outright. Measured 2026-09-30: 56 orphaned Postgres backends, the
            // oldest nearly three hours, with no owning process alive.
            sensei_engine::shutdown::shutdown_signal().await;
            tracing::info!("Shutting down...");

            // ORDER IS THE DESIGN. Stop taking new work first, so nothing starts
            // that the remaining time cannot finish; then stop the watcher, which
            // is what enqueues more; only then release the database.
            if let Some(q) = &watcher_queue {
                q.begin_shutdown().await;
            }
            if let Some(q) = watcher_queue {
                let watcher = sensei_engine::watcher::root_watcher::RootWatcher::instance(q);
                if let Ok(mut w) = watcher.lock() {
                    w.stop();
                    tracing::info!("Watcher stopped");
                }
            }

            // BOUNDED, AND THAT IS NOT OPTIONAL. `Pool::close` completes only
            // once every checked-out connection is returned and carries no
            // timeout; a task stuck on a long query would hold shutdown open for
            // ever. Catching SIGTERM is process-wide and permanent, so a second
            // SIGTERM would be caught too and the daemon would be killable only
            // by SIGKILL — strictly worse than the bug this fixes. The timeout
            // degrades that case back to today's behaviour: we stop waiting and
            // let the process go.
            if let Some(pg) = pg_for_shutdown {
                match tokio::time::timeout(SHUTDOWN_POOL_GRACE, pg.close()).await {
                    Ok(()) => tracing::info!("Database pool closed"),
                    Err(_) => tracing::warn!(
                        grace_secs = SHUTDOWN_POOL_GRACE.as_secs(),
                        "pool did not drain in time — exiting with connections still open",
                    ),
                }
            }
            tracing::info!("Shutdown complete");
        })
        .await
}

/// Build the full-mode router and supporting infrastructure (task queue,
/// workers, progress emitter, root watchers). Only called once the DB
/// Read the `scan.*` override keys and install the process-wide scan rules.
///
/// Non-fatal by construction: a missing key, an unreadable config table, or a
/// malformed value all degrade to the built-in defaults rather than blocking
/// boot — the daemon scanning with default lists is always better than not
/// scanning. See [`sensei_model::classifiers::ScanRules`] for the add/remove semantics.
async fn init_scan_rules_from_config(pg: &sensei_store::pg_store::PgStore) {
    use sensei_model::classifiers::{SCAN_RULE_CONFIG_KEYS, ScanRuleOverrides, init_scan_rules};

    let mut values: std::collections::HashMap<&str, Option<String>> =
        std::collections::HashMap::new();
    for key in SCAN_RULE_CONFIG_KEYS {
        match pg.get_config(key).await {
            Ok(v) => {
                values.insert(key, v);
            }
            Err(e) => {
                tracing::warn!(config_key = %key, error = %e,
                    "scan rules: config read failed — using the built-in default for this list");
                values.insert(key, None);
            }
        }
    }

    let overrides = ScanRuleOverrides::from_config(|k| values.get(k).cloned().flatten());
    let customised = !overrides.is_empty();
    if !init_scan_rules(&overrides) {
        tracing::warn!("scan rules were already resolved — operator overrides NOT applied");
        return;
    }
    if customised {
        tracing::info!(
            binary_add = overrides.binary_add.len(),
            binary_remove = overrides.binary_remove.len(),
            source_add = overrides.source_add.len(),
            source_remove = overrides.source_remove.len(),
            exclude_add = overrides.exclude_add.len(),
            exclude_remove = overrides.exclude_remove.len(),
            "scan rules: applied operator overrides from sensei.config",
        );
    } else {
        tracing::info!("scan rules: using built-in defaults (no scan.* overrides set)");
    }
}

/// connect has succeeded — every component below assumes `PgStore` works.
async fn build_full_app(pg: sensei_store::pg_store::PgStore) -> (axum::Router, Arc<TaskQueue>) {
    let task_queue = Arc::new(TaskQueue::new());

    if let Ok(Some(max_str)) = pg.get_config("max_concurrent_repos").await
        && let Ok(max) = max_str.parse::<usize>()
    {
        task_queue.set_max_concurrent_repos(max);
    }

    // Resolve the operator-tunable scan lists (binary extensions, fallback source
    // extensions, exclude globs) BEFORE anything scans. These were code-bound
    // constants, so adding an opaque format meant a release; they are now
    // add/remove overlays on the built-in defaults, read from `sensei.config`.
    // Must happen before `spawn_workers` / the schedulers below, because
    // `init_scan_rules` refuses to swap the lists out once resolved.
    init_scan_rules_from_config(&pg).await;

    // Table-driven gateway config (#76): load routers/models/chains from the
    // `gateway.*` tables. A load error is logged and degrades to the in-code
    // baseline rather than failing daemon startup.
    let (db_config, router_kinds) =
        match sensei_engine::gateway_setup::config_loader::load_gateway_config(&pg).await {
            Ok(loaded) => match loaded.config {
                Some(cfg) => {
                    tracing::info!(
                        "Gateway: loaded table-driven config ({} routers, {} models, {} chains)",
                        cfg.routers.len(),
                        cfg.models.len(),
                        cfg.chains.len()
                    );
                    (Some(cfg), loaded.router_kinds)
                }
                None => {
                    tracing::info!("Gateway: no chains in DB — falling back to baseline config");
                    (None, loaded.router_kinds)
                }
            },
            Err(e) => {
                tracing::warn!("Gateway: failed to load table-driven config ({e}); using baseline");
                (None, std::collections::HashMap::new())
            }
        };
    let (gateway, provisioning) =
        sensei_engine::gateway_setup::init::init_gateway(db_config, &router_kinds).await;

    // One toggle-config read at boot. A read FAILURE is not absence: it is
    // said (warn) and the manifest stands for that layer — never a silent
    // default (D83).
    async fn boot_toggle_config(pg: &sensei_store::pg_store::PgStore, key: &str) -> Option<String> {
        match pg.get_config(key).await {
            Ok(v) => v,
            Err(e) => boot_config_skip(key, e),
        }
    }
    fn boot_config_skip(key: &str, e: String) -> Option<String> {
        tracing::warn!(key, error = %e, "toggles: config read failed — manifest stands");
        None
    }

    let (event_tx, _) = tokio::sync::broadcast::channel(1024);
    // Release toggles (#549): the signed manifest, then the stored
    // push-down (offline last-known-good) and the explicit local overrides
    // on top. Every skip is logged inside the restore; the manifest stands
    // alone when both are absent or rejected.
    // Bound once: every `release_pubkey` use site dangles in the indexer
    // (a re-export it cannot follow), so two calls would spend the
    // dangling-references ratchet for nothing.
    let release_key = sensei_engine::toggles::release_pubkey();
    let toggles = sensei_engine::toggles::ToggleState::load(
        &sensei_engine::toggles::manifest_path(),
        &release_key,
    );
    let pushed = boot_toggle_config(&pg, sensei_engine::toggles::PUSHED_OVERRIDES_KEY).await;
    let local = boot_toggle_config(&pg, sensei_engine::toggles::LOCAL_OVERRIDES_KEY).await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    toggles.restore_overrides(pushed.as_deref(), local.as_deref(), &release_key, now);
    let state = Arc::new(SharedState {
        pg,
        task_queue: task_queue.clone(),
        gateway,
        event_tx,
        breaker: std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
        provisioning,
        diagrams: std::sync::Arc::new(crate::api::diagram_cache::DiagramCache::new(
            crate::api::diagram_cache::DIAGRAM_CACHE_ENTRIES,
        )),
        trackers: Default::default(),
        streams: crate::api::stream::StreamHub::new(),
        toggles: std::sync::Arc::new(toggles),
    });
    // Dev-key loudness lives at the callers (bootstrap holds no logger).
    if sensei_engine::toggles::using_dev_key() {
        tracing::warn!(
            "toggles: SENSEI_RELEASE_PUBKEY unset — using the DEV key; release builds must set it"
        );
    }

    let task_logger = sensei_logger::Logger::new(
        sensei_logger::LogWriter::pg(state.pg.pool().clone()),
        sensei_logger::LogLevel::Info,
        "daemon",
        "tasks",
    );
    let task_ctx = Arc::new(TaskContext {
        queue: task_queue.clone(),
        store: state.pg.clone(),
        gateway: state.gateway.clone(),
        event_tx: state.event_tx.clone(),
        trackers: state.trackers.clone(),
        _graph_path: None,
        logger: task_logger,
        notifier: Arc::new(sensei_engine::notifications::DesktopNotifier),
    });
    // The router needs only `state`, so it serves while boot runs. Boot's steps
    // wait on the database (schema deploy, startup reconciles, the version
    // rescan, scan resume), and any of them can stall behind another session's
    // locks; awaited here, they held `axum::serve` — every request, `/health`
    // included — for as long (40+ minutes on 2026-11-27).
    //
    // A request stranded on a statement the database took with it when it
    // restarted (a host sleep, sensei-core #35) answers 503 once the server is
    // back, instead of holding its pool slot forever.
    let (restarts_tx, restarts) = tokio::sync::watch::channel(0u64);
    tokio::spawn(sensei_engine::tasks::ticker::watch_db_restarts(
        Arc::new(state.pg.clone()),
        restarts_tx,
    ));
    let router = create_router(state.clone()).layer(axum::middleware::from_fn(move |req, next| {
        crate::api::db_restart::abandon_on_db_restart(restarts.clone(), req, next)
    }));
    tokio::spawn(boot(state, task_queue.clone(), task_ctx));
    (router, task_queue)
}

/// Boot's ordered work: schema, startup reconciles, task workers, schedulers,
/// the version rescan and scan resume. Runs in its own task, off the serving
/// path (see [`build_full_app`]); its steps keep their order.
async fn boot(state: Arc<SharedState>, task_queue: Arc<TaskQueue>, task_ctx: Arc<TaskContext>) {
    // Schema first (#260): a new binary deploys its release's schema before any
    // worker touches the database — `brew upgrade` neither deploys nor restarts.
    sensei_engine::tasks::schema_deploy::on_boot(&state.pg).await;

    // First run (#455): a machine that skipped the setup wizard still gets its
    // installs. Detected once, when no install row exists; never on every boot
    // (configure/remove/upgrade and "Detect again" keep the rows current).
    {
        let pg = state.pg.clone();
        tokio::spawn(async move {
            match pg.assistant_installs_empty().await {
                Ok(true) => match sensei_engine::assistants::sync_installs(&pg, &[]).await {
                    Ok(rows) => {
                        tracing::info!(stored = rows.len(), "startup: detected assistant installs")
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "startup: assistant install detection failed")
                    }
                },
                Ok(false) => {}
                Err(e) => tracing::warn!(error = %e, "startup: reading assistant installs failed"),
            }
        });
    }

    // Boot reconcile (D6b/W2): before any worker can create a new
    // task_execution row, terminate rows left `running` by a dead prior
    // session — their in-memory tasks vanished with the process, so they can
    // never complete. `task_id` resets per session, so every `running` row
    // that predates this session start is orphaned. Runs BEFORE spawn_workers
    // so this session's own in-flight rows (all started >= session_start) are
    // never swept. Non-fatal: a failure here must not block startup.
    let session_start = chrono::Utc::now();
    match state.pg.reconcile_orphaned_task_executions(session_start).await {
        Ok(0) => {}
        Ok(n) => tracing::info!(
            "startup: reconciled {n} orphaned task execution(s) from a prior session"
        ),
        Err(e) => tracing::warn!(error = %e, "startup: reconcile_orphaned_task_executions failed"),
    }
    // Same crash, the wave half: rows left open by a dead session can never
    // terminal — their dispatcher died with the process — so they read
    // abandoned instead of lingering open. Non-fatal like the orphan sweep.
    match state.pg.abandon_open_wave_runs(session_start).await {
        Ok(0) => {}
        Ok(n) => tracing::info!("startup: abandoned {n} wave run(s) from a prior session"),
        Err(e) => tracing::warn!(error = %e, "startup: abandon_open_wave_runs failed"),
    }

    // Scale the worker pool to the machine's logical cores (bounded by the DB
    // pool headroom), rather than the old hardcoded 3 — on a many-core host the
    // metric backfill/index lane was starving behind a 3-wide pool with 1500+
    // pending. `SENSEI_WORKERS` overrides, still clamped to the pool headroom.
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(WORKER_FLOOR);
    let n = worker_count();
    tracing::info!(workers = n, cores, "spawning task workers");
    spawn_workers(task_ctx, n);

    sensei_engine::tasks::progress_emitter::spawn(
        task_queue.sender().subscribe(),
        state.event_tx.clone(),
        Arc::new(state.pg.clone()),
    );

    // Uniform SSE frames: stamp + ring + re-broadcast behind both channels.
    crate::api::stream::spawn_frame_loggers(
        &state.streams,
        state.event_tx.subscribe(),
        task_queue.sender().subscribe(),
    );

    // Version-change rebuild (D2): if this binary differs from the one that
    // last scanned the DB, re-scan all indexed roots (rebuilds the code graph
    // under the new binary) and clear the analyzer full-refresh watermark so
    // the scheduler re-analyzes every workspace. Runs BEFORE the scheduler spawns
    // so the cleared watermark is observed on its first (immediate) tick.
    // Non-fatal: internal failures are logged, never propagated.
    //
    // Crash-safe through the cleared per-file gate; the version is recorded as
    // soon as every root is cleared and queued (#544).
    sensei_engine::tasks::version_rescan::maybe_rescan_on_version_change(
        &state.pg,
        &task_queue,
        env!("CARGO_PKG_VERSION"),
    )
    .await;

    // Periodically enrich/analyze workspaces whose sessions changed (#67). First
    // tick fires immediately, so a freshly-started daemon backfills enrichment.
    sensei_engine::tasks::analyzer_scheduler::spawn(task_queue.clone(), Arc::new(state.pg.clone()));

    // Metrics pipeline (Phase 4): once-daily (watermarked), enqueue the active
    // metric registry per workspace — one ComputeGroupMetrics per base group + a
    // ComputeHealth barrier. Mirrors the analyzer scheduler's spawn/watermark
    // pattern; the first tick backfills if a day has elapsed since the last run.
    sensei_engine::tasks::metrics_scheduler::spawn(task_queue.clone(), Arc::new(state.pg.clone()));

    // First-install / boot metric-history recovery. Two complementary triggers,
    // because they cover different boot shapes:
    //   1. Dispatch the transcript importer (first install = full history; forward =
    //      new transcripts, smart-skipped) so day-keyed sources exist, then re-attach
    //      orphaned sessions. FRESHLY-synthesized sessions become measurable after the
    //      analyzer runs, and each `AnalyzeWorkspace` success enqueues an
    //      overlap-guarded `ComputeWorkspaceMetrics` for its workspace (the synthesizer →
    //      analyzer → ComputeWorkspaceMetrics chain).
    //   2. UNCONDITIONALLY enqueue the per-workspace metric plan on boot
    //      (`enqueue_backfill_all`). This is the trigger for a PERSIST-boot: when the
    //      daemon restarts and its sessions already exist AND are already analyzed
    //      (measurable), nothing re-synthesizes, so the analysis-completion hook never
    //      fires — without this the historical days would never be planned. Overlap-
    //      guarded (`has_pending_kind`) so it never stacks with the daily scheduler,
    //      idempotent (per-day upserts), and the metric-lane priority lets these
    //      preempt the boot re-index instead of starving behind it. No fixed sleep —
    //      persist-boot data is already measurable, and fresh-synthesis days are
    //      caught by trigger #1's hook.
    // Runs from a spawn so the initial scan + transcript ingestion don't block boot.
    {
        let pg = state.pg.clone();
        let queue = task_queue.clone();
        tokio::spawn(async move {
            // THE TRANSCRIPT BACKFILL ENQUEUE STOOD HERE, and standing here was
            // the whole defect: boot was the only thing that ever asked for it,
            // so transcript ingestion ran once per daemon start and never again
            // — measured, every watermark and every turn frozen thirteen
            // seconds after boot. It now lives with its cadence in
            // `tasks::transcript_scheduler`, which owns its own boot pass the
            // way `reconcile_scheduler` does, so there is ONE place that knows
            // when this work happens rather than a schedule here and a cadence
            // there to keep in step.
            //
            // Persist-boot trigger: plan the per-day metric backfill for every workspace
            // (guarded + idempotent). On a fresh install this runs before synthesis
            // completes and finds little — trigger #1's analysis hook re-plans as
            // sessions become measurable; on a persist-boot the sessions are already
            // measurable, so THIS is what backfills their history.
            match sensei_engine::tasks::metrics_scheduler::enqueue_backfill_all(&queue, &pg).await {
                Ok(0) => tracing::debug!(
                    "startup: metric backfill skipped (a plan wave is already in flight)"
                ),
                Ok(n) => tracing::info!(
                    workspaces = n,
                    "startup: enqueued metric backfill (ComputeWorkspaceMetrics per workspace)"
                ),
                Err(e) => tracing::warn!(error = %e, "startup: metric backfill enqueue failed"),
            }
        });
    }

    // The run watchdog: on the `watchdog` schedule it marks a running run that
    // stopped progressing as stalled (surfaced, nudgeable). Tolerates a
    // not-yet-deployed runs table (warn, never fatal).
    sensei_engine::tasks::watchdog_scheduler::spawn(Arc::new(state.pg.clone()));
    // Forge-token standing. Cheap (one GET /user per signed-in persona, only when
    // the decision says asking is worth it) and the only thing that turns a
    // silently-dead token into a fact the UI can act on.
    sensei_engine::tasks::forge_token_check::spawn(Arc::new(state.pg.clone()));
    // Tracker integrations: mirror connected boards, drain removed credentials.
    sensei_engine::tasks::tracker_sync::spawn(Arc::new(state.pg.clone()), state.trackers.clone());

    // Watcher safety net: frequently (boot + the `reconcile` schedule,
    // default 300s) re-scan every watch root so the index converges even when
    // the fs-watcher misses events (daemon restarts / stale FSEvents gaps).
    // Reuses the self-healing scan pipeline — re-absorbs mis-scoped roots
    // (Bug 3) + prunes orphan nodes (Bug 2). The two-tier mtime gate makes a
    // no-op re-scan stat-only, so this is cheap to run often. The boot reconcile
    // ALWAYS runs (drift-safety); overlap-guarded so reconciles never stack.
    sensei_engine::tasks::reconcile_scheduler::spawn(
        task_queue.clone(),
        Arc::new(state.pg.clone()),
    );

    // Index integrity self-audit (P2): a conservative (daily, watermark-gated)
    // sweep that GENERALIZES the point-fix self-heals into one continuous
    // invariant checker + repairer — orphan nodes, ghost folders, nested
    // standalone roots, duplicate-name phantoms. It stats every indexed
    // file/folder (heavier than the reconcile), so it runs on its own
    // `audit.last_run` cadence, NOT every reconcile tick. Read-only twin behind
    // `GET /api/index/doctor` / `sensei index doctor`.
    sensei_engine::tasks::index_audit::spawn(Arc::new(state.pg.clone()));

    // Log retention (#74): periodically prune `public.logs` older than the
    // configured window (default 30d, daily). First tick prunes on startup.
    sensei_engine::tasks::log_pruner::spawn(Arc::new(state.pg.clone()));
    // Workstream F: daily library-update detection → 'library_update' recommendations.
    sensei_engine::tasks::library_update_scheduler::spawn(
        task_queue.clone(),
        Arc::new(state.pg.clone()),
    );

    // Activity-data retention (#74): periodically prune raw activity older
    // than `activity.retention_days` (default 30d, daily), guarded by
    // `analyzed_at IS NOT NULL` so the pruner never drops a session before
    // the analyzer has derived its insights.
    sensei_engine::tasks::activity_pruner::spawn(Arc::new(state.pg.clone()));
    // Git-history retention (#224) — the only thing that deletes a commit.
    sensei_engine::tasks::git_history_pruner::spawn(Arc::new(state.pg.clone()));
    // Builds-volume reclaim (sensei-core #30 phase 3): fails open when there
    // is no builds volume on this machine; removes only stale `.stale-*`
    // set-asides past `builds_volume.keep_days`.
    sensei_engine::tasks::builds_reclaim::spawn(Arc::new(state.pg.clone()));
    // Builds-volume report warm-up (#30): the cold report walks the
    // volume's folder sizes (minutes on a populated volume); compute it
    // at boot so the first /api/builds call serves the cache.
    {
        let warm_state = state.clone();
        tokio::spawn(async move {
            crate::api::handlers::builds::warm(warm_state).await;
        });
    }
    // Builds-volume linking (sensei-core #30 phase 2): silently links new
    // workspaces and repairs broken links once the volume exists; opted
    // out per watch-root exclusions. Never creates the volume.
    sensei_engine::tasks::builds_link::spawn(Arc::new(state.pg.clone()));

    // Capture-spool drain: hook events that failed to reach the daemon (daemon
    // down, or a POST slower than the hook's 2s budget) are dead-lettered to
    // ~/.sensei/events.jsonl by the hook fallback. Import them into
    // activity.assistant_events so analysis isn't missing them; runs on boot +
    // every tick of the `capture_drain` schedule (seeded 300s).
    sensei_engine::tasks::capture_drain::spawn(
        Arc::new(state.pg.clone()),
        sensei_model::paths::sensei_dir(),
    );
    sensei_engine::tasks::session_signals::spawn(Arc::new(state.pg.clone()));

    // Transcript ingestion: a boot pass, then the `ingest_captures` cadence.
    // Beside capture_drain because the two are halves of one story — that one
    // drains the hook-event spool, this one ingests the transcripts those
    // events belong to — and only one of them had a schedule.
    sensei_engine::tasks::transcript_scheduler::spawn(
        task_queue.clone(),
        Arc::new(state.pg.clone()),
    );

    // Re-enqueue tasks for folders left in a non-terminal state by a
    // previous daemon session. Must run after workers and the progress
    // emitter are live so resumed tasks get picked up immediately and
    // their progress is broadcast to subscribers.
    let resumed = sensei_engine::tasks::resume::resume_pending_scans(&task_queue, &state.pg).await;
    if resumed > 0 {
        tracing::info!("startup: resumed {} pending folder scan(s)", resumed);
    }

    // Orphan sweep LAST: crash-orphaned one-offs return here, after every
    // fan-out (wave re-drive, folder resume) had its chance — `enqueue_unique`
    // dedups whatever they already covered, so the sweep is strictly the
    // catch-all and nothing runs twice.
    let orphans = sensei_engine::tasks::resume::resume_orphaned_tasks(&task_queue, &state.pg).await;
    if orphans > 0 {
        tracing::info!("startup: re-queued {} crash-orphaned task(s)", orphans);
    }

    spawn_root_watchers(&state, task_queue.clone()).await;

    // Materialize the global rules file (~/.sensei/rules.md) from the governance
    // plane on startup so the session-start hook injects a fresh, resolved set.
    // Also upsert a durable managed-block pointer into ~/.claude/CLAUDE.md so
    // Claude Code post-compaction states + non-Claude ACPs that read CLAUDE.md
    // see where the resolved global rules live (#13).
    {
        let pg = state.pg.clone();
        tokio::spawn(async move {
            let sensei_dir = sensei_model::paths::sensei_dir();
            match crate::api::handlers::knowledge::materialize_global_rules(&pg, &sensei_dir).await
            {
                Ok((rules_path, n)) => {
                    tracing::info!(
                        "startup: materialized {n} global rule(s) → {}",
                        rules_path.display()
                    );
                    let claude_md = sensei_model::paths::home().join(".claude/CLAUDE.md");
                    if !crate::api::handlers::knowledge::writes_user_claude_md(
                        sensei_foundation::SenseiConfig::from_env().is_isolated_instance(),
                    ) {
                        tracing::info!(
                            "startup: isolated instance — leaving {} alone (#248)",
                            claude_md.display()
                        );
                        return;
                    }
                    match crate::api::handlers::knowledge::upsert_pointer_in_claude_md(
                        &claude_md,
                        &rules_path,
                    ) {
                        Ok(None) => tracing::debug!(
                            "startup: {} not present, skipping CLAUDE.md pointer",
                            claude_md.display()
                        ),
                        Ok(Some((path, true))) => tracing::info!(
                            "startup: updated CLAUDE.md pointer → {}",
                            path.display()
                        ),
                        Ok(Some((_, false))) => {
                            tracing::debug!("startup: CLAUDE.md pointer already current")
                        }
                        Err(e) => tracing::warn!("startup: CLAUDE.md pointer upsert failed: {e}"),
                    }
                }
                Err(e) => tracing::warn!("startup: global rules materialize failed: {e}"),
            }
        });
    }

    // Tool capture — discover each ACP's MCP servers (incl. Claude Code plugin
    // MCPs), probe them, and rebuild the unified `sensei.assistant_tools`
    // inventory (MCP tools + built-in catalog) so the Instruments · Health share
    // grid (#84) has day-one data without a manual refresh. Runs after the
    // workspaces table is populated (needs workspace roots), so it fires from a
    // spawn with a small delay rather than blocking boot.
    {
        let pg = state.pg.clone();
        tokio::spawn(async move {
            // Small delay so the initial scan queue drains and any
            // fresh-boot workspace rows land first.
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            match sensei_engine::tool_discovery::run_capture(&pg).await {
                Ok(c) => tracing::info!(
                    "startup: tool capture — {} servers, {} builtins, probed_ok {}, probed_err {}",
                    c.discovered,
                    c.builtins,
                    c.probed_ok,
                    c.probed_err
                ),
                Err(e) => tracing::warn!("startup: tool capture failed: {e}"),
            }
        });
    }

    // Log retention: prune public.logs rows older than 30 days, on startup and
    // then daily. The task logger writes two rows per task, so large scans add
    // hundreds of thousands of rows; this keeps the table bounded.
    {
        let pg = state.pg.clone();
        tokio::spawn(async move {
            const RETENTION_DAYS: i32 = 30;
            loop {
                match pg.prune_logs(RETENTION_DAYS).await {
                    Ok(n) if n > 0 => tracing::info!(
                        "log retention: pruned {n} log rows older than {RETENTION_DAYS}d"
                    ),
                    Err(e) => tracing::warn!("log retention prune failed: {e}"),
                    _ => {}
                }
                tokio::time::sleep(std::time::Duration::from_secs(24 * 3600)).await;
            }
        });
    }

    // Assistant-event enrichment (base-insert + post-update): derive the analyzable
    // attributes (repository_id, plugin, method, tool_kind, call_info) for un-enriched
    // `activity.assistant_events` from each row's own tool_name + payload->tool_input +
    // cwd. Drains the whole backlog on boot in bounded batches (the historical rows on
    // first install + any freshly-captured events), then tops up every 5 min. Keeps the
    // hot capture path raw + fast; the derivation is re-runnable and never blocks a hook.
    {
        let pg = state.pg.clone();
        tokio::spawn(async move {
            const BATCH: i64 = 2000;
            loop {
                loop {
                    match pg.enrich_assistant_events(BATCH).await {
                        Ok(0) => break,
                        Ok(n) => tracing::debug!("assistant-event enrich: {n} rows derived"),
                        Err(e) => {
                            tracing::warn!("assistant-event enrich failed: {e}");
                            break;
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_secs(300)).await;
            }
        });
    }

    // Federation: poll registered Dōjō rules sources for applicable rule deltas,
    // hourly. Every 5 minutes was ~1,150 dōjō pulls a day, each several Supabase
    // log lines, for rules that change a few times a week (2026-12-09); a source
    // can still be pulled on demand (`POST /api/knowledge/sources/{id}/sync`).
    const FEDERATION_PULL_SECS: u64 = 3600;
    sensei_engine::tasks::federation_pull::run_pull_loop(state.pg.clone(), FEDERATION_PULL_SECS);

    // Dōjō upstream contribute cadence (R1): the upstream twin of the pull loop
    // above. On the user's configured cadence (PAUSED by default) it PREPARES an
    // approved memory-share batch into the durable outbox as `pending`, running
    // the same strict anonymise + confidentiality gate as the manual publish.
    // STAGE-ONLY — it never publishes / egresses; the outbox→dojo send stays the
    // explicit manual C6 step. No-op until the user sets a daily/weekly cadence.
    sensei_engine::tasks::contribute_scheduler::spawn(
        Arc::new(state.pg.clone()),
        state.gateway.clone(),
    );

    // Dōjō sync: establishes repository IDENTITY (which tenant) and ENTITLEMENT
    // (what may sync) for every signed-in persona. Pushes no metrics yet — see
    // the module docs for why that is a separate slice.
    sensei_engine::tasks::dojo_sync::spawn(
        Arc::new(state.pg.clone()),
        state.trackers.clone(),
        task_queue.clone(),
        state.toggles.clone(),
        sensei_engine::toggles::release_pubkey(),
    );

    // Capture watchdog: hourly sweep over configured ACP adapters. Auto-resolves
    // config-side failures (reinstall), trips a per-adapter breaker on give-up,
    // and notifies the user (the only signal once an adapter is suspended).
    {
        let pg = state.pg.clone();
        let breaker = state.breaker.clone();
        let notifier: std::sync::Arc<dyn sensei_engine::notifications::Notifier> =
            std::sync::Arc::new(sensei_engine::notifications::DesktopNotifier);
        // DB audit logger (writes to public.logs), mirrors the task_logger above.
        let watchdog_logger = sensei_logger::Logger::new(
            sensei_logger::LogWriter::pg(state.pg.pool().clone()),
            sensei_logger::LogLevel::Info,
            "daemon",
            "watchdog",
        );
        tokio::spawn(async move {
            // Small initial delay so startup churn settles before the first sweep.
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            loop {
                let now_ms = chrono::Utc::now().timestamp_millis();
                sensei_engine::assistants::run_sweep(
                    &pg,
                    &notifier,
                    &breaker,
                    &watchdog_logger,
                    now_ms,
                )
                .await;
                tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
            }
        });
    }
}

/// Start root watchers for persisted scanned roots.
async fn spawn_root_watchers(state: &Arc<SharedState>, queue: Arc<TaskQueue>) {
    // Transcript watches first: consent-gated, independent of code roots, so
    // a transcript-only install still starts its thread below.
    sensei_engine::tasks::handlers::transcript::sync_transcript_watches(
        &state.pg,
        &state.task_queue,
    )
    .await;
    // Get all watch roots from PgStore — (id, path) for roots that still exist
    // on disk (skip stale rows pointing at deleted dirs).
    let roots = state.pg.list_watch_roots_to_sync().await.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "spawn_root_watchers: list_watch_roots failed; no roots will be watched");
        Vec::new()
    });
    let live: Vec<(uuid::Uuid, String)> = roots
        .iter()
        .filter_map(|r| {
            let path = r["path"].as_str()?.to_string();
            let id = sensei_model::util::json_uuid(&r["id"])?;
            Some((id, path))
        })
        .filter(|(_, p)| std::path::Path::new(p).exists())
        .collect();

    if live.is_empty() {
        return;
    }

    // Register + start inside the lock; capture whether the watcher is live.
    // (Don't hold the std Mutex across an await.)
    let started = {
        let watcher = sensei_engine::watcher::root_watcher::RootWatcher::instance(queue);
        match watcher.lock() {
            Ok(mut w) => {
                for (_, root) in &live {
                    w.register(std::path::PathBuf::from(root), vec![]);
                    tracing::info!("Root watcher: registered {}", root);
                }
                w.start().is_ok()
                    && *w.status() == sensei_engine::watcher::root_watcher::WatcherStatus::Watching
            }
            Err(_) => false,
        }
    };

    // Reflect the live watcher state in folders_to_watch so the DB/UI shows
    // 'watching' instead of being stuck at 'scanning' (the restart-watch gap).
    if started {
        for (id, _) in &live {
            if let Err(e) = state.pg.update_watch_status(id, "watching").await {
                tracing::warn!(error = %e, %id, "failed to update watch status to 'watching'");
            }
        }
    }
}

#[cfg(test)]
mod bind_host_tests {
    use super::resolve_bind_host;

    #[test]
    fn defaults_to_loopback_when_unset_or_blank() {
        assert_eq!(resolve_bind_host(None), ("127.0.0.1".to_string(), true));
        assert_eq!(resolve_bind_host(Some(String::new())), ("127.0.0.1".to_string(), true));
        assert_eq!(resolve_bind_host(Some("   ".to_string())), ("127.0.0.1".to_string(), true));
    }

    #[test]
    fn loopback_aliases_are_flagged_loopback() {
        assert!(resolve_bind_host(Some("127.0.0.1".to_string())).1);
        assert!(resolve_bind_host(Some("::1".to_string())).1);
        assert!(resolve_bind_host(Some("localhost".to_string())).1);
    }

    #[test]
    fn non_loopback_override_is_used_and_flagged() {
        assert_eq!(resolve_bind_host(Some("0.0.0.0".to_string())), ("0.0.0.0".to_string(), false));
        let (host, is_loopback) = resolve_bind_host(Some(" 192.168.1.5 ".to_string()));
        assert_eq!(host, "192.168.1.5");
        assert!(!is_loopback, "a LAN host must be flagged non-loopback so the warning fires");
    }
}

#[cfg(test)]
mod worker_count_tests {
    use super::{
        WORKER_DB_RESERVE, WORKER_FLOOR, db_url_startup_error, degraded_startup_message,
        provision_failure_message, provisioning_startup_message, resolve_worker_count,
    };

    /// The cap is derived from the DB pool size, not hardcoded — assert it so a
    /// future change to `DB_POOL_MAX_CONNECTIONS` (or the reserve) is caught here
    /// instead of silently letting workers exhaust the pool.
    fn cap() -> usize {
        (sensei_foundation::DB_POOL_MAX_CONNECTIONS as usize) - WORKER_DB_RESERVE
    }

    #[test]
    fn cap_tracks_the_pool_size_minus_reserve() {
        assert_eq!(cap(), 16, "cap = pool 24 − reserve 8; update if the pool changes");
    }

    #[test]
    fn small_machine_holds_the_floor() {
        // A 1-core host must not regress below the historical baseline of 3.
        assert_eq!(resolve_worker_count(1, None), WORKER_FLOOR);
        assert_eq!(resolve_worker_count(1, None), 3);
        assert_eq!(resolve_worker_count(2, None), 3, "2 cores still clamps up to the floor");
    }

    #[test]
    fn mid_range_cores_pass_through_untouched() {
        assert_eq!(resolve_worker_count(8, None), 8, "under the cap → use the core count");
    }

    #[test]
    fn many_cores_are_clamped_to_the_pool_cap() {
        assert_eq!(resolve_worker_count(64, None), cap());
        assert_eq!(resolve_worker_count(64, None), 16);
    }

    #[test]
    fn valid_env_override_is_honoured() {
        assert_eq!(resolve_worker_count(8, Some("12".to_string())), 12);
    }

    #[test]
    fn env_override_is_still_clamped_to_the_cap() {
        // An operator override can't exceed the pool headroom.
        assert_eq!(resolve_worker_count(8, Some("999".to_string())), cap());
        assert_eq!(resolve_worker_count(8, Some("999".to_string())), 16);
    }

    #[test]
    fn env_override_below_floor_is_clamped_up() {
        assert_eq!(resolve_worker_count(8, Some("1".to_string())), WORKER_FLOOR);
    }

    #[test]
    fn zero_or_invalid_env_falls_back_to_cores() {
        // A zero/garbage override is ignored and the cores path (clamped) is used.
        assert_eq!(resolve_worker_count(8, Some("0".to_string())), 8);
        assert_eq!(resolve_worker_count(8, Some("nope".to_string())), 8);
        assert_eq!(resolve_worker_count(64, Some("0".to_string())), cap());
        assert_eq!(resolve_worker_count(1, Some("nope".to_string())), WORKER_FLOOR);
    }

    /// **NEVER RECOMMEND A DESTRUCTIVE COMMAND TO SOMEBODY WHOSE PROBLEM MIGHT
    /// BE THAT THEIR DATABASE IS STILL BEING BUILT.**
    ///
    /// The degraded message used to end *"run `sensei bootstrap` (or
    /// `dbd reset`) to (re)provision the database"*. `dbd reset` DROPS the
    /// workspace's managed objects. Offering it as a peer alternative to
    /// `sensei doctor --fix` — the safe, idempotent path — puts data loss
    /// one copy-paste away from a daemon that may simply have lost a cold-boot
    /// race, and the daemon self-heals from that without anyone typing
    /// anything. (`sensei bootstrap` never existed as a subcommand; naming
    /// it was a dead end at the exact moment of recovery, #69.)
    ///
    /// MUTATION: put any of the named commands back and this goes red.
    #[test]
    fn a_daemon_with_no_database_url_names_the_setting_and_its_file() {
        let msg = db_url_startup_error("PGPORT=abc is not a port number (1-65535)");
        assert!(msg.contains("PGPORT=abc is not a port number"), "{msg}");
        assert!(msg.contains(".sensei"), "names the file to fix: {msg}");
    }

    #[test]
    fn the_degraded_advice_never_proposes_dropping_the_database() {
        let msg = degraded_startup_message("postgres://localhost/sensei", "connection refused");
        for destructive in ["dbd reset", "dropdb", "DROP DATABASE", "TRUNCATE", "sensei bootstrap"]
        {
            assert!(
                !msg.contains(destructive),
                "degraded advice must not mention `{destructive}`:\n{msg}"
            );
        }
        assert!(msg.contains("sensei doctor --fix"), "it should name the real SAFE path");
        // The cause is still reported — dropping the advice must not drop the
        // diagnosis with it.
        assert!(msg.contains("connection refused"), "the error must survive");
    }

    /// When the daemon's own provisioning attempt fails, the wait is over:
    /// it is a fault, it names the cause, and it points at the real
    /// provisioning path (`sensei doctor --fix` runs the same setup) —
    /// never a destructive command, never the nonexistent
    /// `sensei bootstrap` (#68).
    #[test]
    fn a_failed_provisioning_names_the_doctor_fix() {
        let msg = provision_failure_message("sensei_e2e", "connection refused");
        assert!(msg.contains("sensei_e2e"), "name the database: {msg}");
        assert!(msg.contains("connection refused"), "the cause must survive: {msg}");
        assert!(msg.contains("sensei doctor --fix"), "names the real path: {msg}");
        for destructive in ["dbd reset", "dropdb", "DROP DATABASE", "TRUNCATE", "sensei bootstrap"]
        {
            assert!(
                !msg.contains(destructive),
                "provisioning advice must not mention `{destructive}`:\n{msg}"
            );
        }
    }

    /// A database that does not exist yet is a WAIT, not a fault — so its
    /// message says so and offers no remedy at all, because there is nothing
    /// for the user to fix.
    #[test]
    fn the_provisioning_message_asks_for_patience_not_action() {
        let msg = provisioning_startup_message("sensei_e2e");
        assert!(msg.contains("sensei_e2e"), "name the database being built");
        for remedy in ["dbd reset", "dropdb", "sensei bootstrap"] {
            assert!(!msg.contains(remedy), "provisioning is not actionable: `{remedy}`");
        }
    }
}

#[cfg(test)]
mod serve_while_booting_tests {
    use tower::ServiceExt;

    /// The HTTP surface answers while boot's database work is still blocked.
    ///
    /// On 2026-11-27 boot's version rescan waited 40+ minutes on another
    /// session's locks, and because `axum::serve` only started after
    /// `build_full_app` returned, every request — `/health` included — hung
    /// for as long. Here a held lock on `activity.task_executions` (written by
    /// boot's orphan reconcile) stands in for that contention.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_router_is_ready_while_boot_waits_on_a_lock() {
        use sqlx_core::connection::Connection;
        let pg = sensei_store::pg_store::PgStore::test_store().await;
        let mut locker = pg.pool().acquire().await.unwrap().detach();
        sqlx_core::query::query("begin").execute(&mut locker).await.unwrap();
        sqlx_core::query::query("lock table activity.task_executions in access exclusive mode")
            .execute(&mut locker)
            .await
            .unwrap();

        let built =
            tokio::time::timeout(std::time::Duration::from_secs(30), super::build_full_app(pg))
                .await;

        sqlx_core::query::query("rollback").execute(&mut locker).await.unwrap();
        let _ = locker.close().await;
        let (router, _queue) = built.expect("build_full_app waited on boot's database work");
        let res = router
            .oneshot(
                axum::http::Request::get("/health")
                    .header(axum::http::header::HOST, "127.0.0.1:7744")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), axum::http::StatusCode::OK);
    }
}
