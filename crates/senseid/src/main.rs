mod api;
#[cfg(test)]
mod shell_tests;
#[cfg(test)]
mod store_tests;

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::Command;

#[derive(Parser)]
#[command(name = "senseid", about = "Sensei indexer daemon")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Port to listen on (default: 7744)
    #[arg(long)]
    port: Option<u16>,

    /// Override the SENSEI_INSTANCE for this run. When set, derives DB
    /// name `sensei_<instance>` and data dir `~/.sensei-<instance>/`
    /// regardless of environment, and is propagated to the daemonized
    /// child by `start` / `restart`. Used by e2e tests to guarantee
    /// isolation without relying on env-var inheritance through
    /// brew/launchd respawns. CLI value beats env value.
    #[arg(long, global = true)]
    instance: Option<String>,
}

#[derive(Subcommand)]
enum Commands {
    /// Start daemon in background
    Start {
        #[arg(long)]
        port: Option<u16>,
    },
    /// Stop the running daemon
    Stop,
    /// Show daemon status
    Status,
    /// Restart the daemon (stop then start)
    Restart {
        #[arg(long)]
        port: Option<u16>,
    },
    /// Tail the daemon log
    Logs,
    /// Clear the log file
    ClearLogs,
}

fn sensei_dir() -> PathBuf {
    sensei_model::paths::sensei_dir()
}

/// What the daemon logs when `RUST_LOG` says nothing.
///
/// It ships under a launch agent that sets no `RUST_LOG`
/// (`homebrew.mxcl.sensei.plist` passes only `HOME` and `PATH`), so this
/// fallback is the filter it actually runs with — not a developer convenience.
///
/// It used to be `tracing_subscriber::fmt::init()`, whose filter is
/// `EnvFilter::from_default_env()` and whose default directive is ERROR. That
/// discarded every INFO and WARN the daemon emits: the shipped log held 1008
/// lines and NOT ONE came from `dojo_sync`, which has 9 `warn!`, 6 `info!` and
/// no `error!` at all. Every "not swallowed — it is logged" justification in the
/// sync cycle was void in production, so a failing sync showed a red chip in
/// Activity Logs and nothing whatsoever about the cause.
///
/// `senseid=info` for the daemon's own events; a bare `warn` floor so a
/// dependency can still report a problem without narrating its progress.
const DEFAULT_LOG_FILTER: &str = "senseid=info,sensei_bootstrap=warn,sensei_foundation=warn,warn";

#[tokio::main]
async fn main() {
    let cli = Cli::parse();

    // The core stamps "this sensei version" (an assistant's configuration) with
    // the product's version, which since the split is not the core's own.
    if let Err(e) = sensei_foundation::product::record_version(env!("CARGO_PKG_VERSION")) {
        eprintln!("senseid: {e}");
        std::process::exit(1);
    }

    // `--instance` overrides any SENSEI_INSTANCE inherited from env. Set
    // the env var BEFORE any `SenseiConfig::from_env()` call (which
    // happens immediately below) so every subsequent reader — including
    // crates that read the env independently — sees the same value.
    // SAFETY: this runs at process start, before any thread that could
    // observe a torn read on the global env table.
    if let Some(inst) = &cli.instance {
        unsafe {
            std::env::set_var("SENSEI_INSTANCE", inst);
        }
    }
    // Database credentials from `~/.sensei/.env` (#505), under the same
    // contract: before the log writer's thread starts. Reported once logging
    // is up.
    // SAFETY: as above — no thread that reads the environment is running yet.
    let credentials = unsafe { sensei_foundation::credentials::load_into_env() };

    // LOGGING IS INSTALLED HERE, NOT AT THE TOP OF `main`, and the ordering is
    // load-bearing: the log directory hangs off the instance's data dir, and
    // `--instance` is only applied to the environment just above. Installing
    // before that point sends an `--instance` run's logs into the REAL install's
    // directory, where its retention would then prune the user's own history.
    // The cost is that `Cli::parse` runs unlogged, which emits nothing anyway.
    //
    // The guard must outlive every log call, so it is bound for the whole of
    // `main` — dropping it stops the writer thread and the daemon goes silent.
    let retention = sensei_foundation::config::positive_or(
        std::env::var("SENSEI_LOG_RETENTION_DAYS").ok(),
        sensei_foundation::config::DEFAULT_LOG_RETENTION_DAYS,
    );
    let _log_guard = sensei_bootstrap::tracing_init::install_daemon_rolling(
        sensei_bootstrap::tracing_init::daemon_log_dir(),
        DEFAULT_LOG_FILTER,
        retention as usize,
    );
    if _log_guard.is_none() {
        // Never leave the daemon silent: an unwritable log directory costs the
        // rolling file, not the log itself.
        sensei_bootstrap::tracing_init::install_daemon_console(DEFAULT_LOG_FILTER);
    }

    if let Err(e) = credentials {
        tracing::error!(error = %e, "could not read the database credentials file");
    }

    let startup_cfg = sensei_foundation::SenseiConfig::from_env();
    let default_port = startup_cfg.daemon_port;

    match cli.command {
        Some(Commands::Start { port }) => {
            let p = port.unwrap_or(default_port);
            start_daemon(p);
        }
        Some(Commands::Stop) => {
            stop_daemon(cli.port.unwrap_or(default_port)).await;
        }
        Some(Commands::Status) => {
            check_status(cli.port.unwrap_or(default_port)).await;
        }
        Some(Commands::Restart { port }) => {
            let p = port.unwrap_or(default_port);
            stop_daemon(p).await;
            // Brief pause so the port is released before re-binding
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            start_daemon(p);
        }
        Some(Commands::Logs) => {
            tail_logs();
        }
        Some(Commands::ClearLogs) => {
            clear_logs();
        }
        None => {
            run_foreground(cli.port.unwrap_or(default_port)).await;
        }
    }
}

/// Exit before binding, leaving the reason where it can be read (#179): printed,
/// and recorded in `startup-error.log`, which `senseid status` shows. stderr
/// alone was lost under launchd, where nobody reads it.
fn fail_start(msg: &str) -> ! {
    sensei_bootstrap::startup_error::record(msg);
    eprintln!("{msg}");
    std::process::exit(1);
}

fn start_daemon(port: u16) {
    // Check if already running
    let pid_path = sensei_dir().join("serve.pid");
    if pid_path.exists()
        && let Ok(pid_str) = std::fs::read_to_string(&pid_path)
        && let Ok(pid) = pid_str.trim().parse::<u32>()
    {
        if sensei_foundation::util::pid_alive(pid) {
            fail_start(&format!("senseid: already running (pid {pid})"));
        }
        // Stale PID file — clean up and continue
        std::fs::remove_file(&pid_path).ok();
    }

    if let Err(e) = std::fs::create_dir_all(sensei_dir()) {
        fail_start(&format!("senseid: cannot create {}: {e}", sensei_dir().display()));
    }
    let log_path = sensei_dir().join("senseid.log");
    let log_file =
        std::fs::OpenOptions::new().create(true).append(true).open(&log_path).unwrap_or_else(|e| {
            fail_start(&format!("senseid: cannot open {}: {e}", log_path.display()))
        });
    let log_err = log_file
        .try_clone()
        .unwrap_or_else(|e| fail_start(&format!("senseid: cannot clone the log handle: {e}")));

    let exe = std::env::current_exe()
        .unwrap_or_else(|e| fail_start(&format!("senseid: cannot resolve its own path: {e}")));
    let mut cmd = Command::new(exe);
    cmd.args(["--port", &port.to_string()]);

    // Propagate the instance explicitly via CLI as well as inherited env.
    // Belt-and-suspenders against env-loss through any future shim that
    // might re-exec without forwarding the parent's env table.
    if let Ok(inst) = std::env::var("SENSEI_INSTANCE")
        && !inst.is_empty()
    {
        cmd.args(["--instance", &inst]);
    }
    detach_from_console(&mut cmd);

    let mut child = cmd
        .stdout(log_file)
        .stderr(log_err)
        .stdin(std::process::Stdio::null())
        .spawn()
        .unwrap_or_else(|e| fail_start(&format!("senseid: failed to spawn the daemon: {e}")));

    let pid = child.id();
    // Detach: we don't wait — the daemon runs independently.
    // Reap to avoid zombie; the daemon re-parents to init/launchd.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    println!("senseid: started (pid {})", pid);
}

/// On Windows the daemon gets no console window, and its own process group so
/// a Ctrl+C in the console that ran `senseid start` does not reach it. On Unix
/// it already outlives that terminal: its output goes to the log file.
fn detach_from_console(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    let _ = cmd;
}

async fn run_foreground(port: u16) {
    let db_dir = sensei_dir();
    if let Err(e) = std::fs::create_dir_all(&db_dir) {
        tracing::warn!(error = %e, dir = %db_dir.display(), "run_foreground: failed to create data dir");
    }

    let pid_path = db_dir.join("serve.pid");
    if let Err(e) = std::fs::write(&pid_path, std::process::id().to_string()) {
        tracing::warn!(error = %e, path = %pid_path.display(), "run_foreground: failed to write PID file");
    }

    println!("[senseid] Listening on :{}", port);

    sensei_engine::engine_boot::spawn();

    if let Err(e) = api::start_server(port).await {
        // Recorded as well as printed: under launchd nobody reads stderr (#179).
        let msg = format!("[senseid] Server error: {e}");
        sensei_bootstrap::startup_error::record(&msg);
        eprintln!("{msg}");
    }
    std::fs::remove_file(&pid_path).ok();
}

fn pid_file_pid() -> Option<u32> {
    if let Ok(pid_str) = std::fs::read_to_string(sensei_dir().join("serve.pid"))
        && let Ok(pid) = pid_str.trim().parse::<u32>()
    {
        Some(pid)
    } else {
        None
    }
}

/// The pid `stop` may signal. A live answer's own pid wins over the pid
/// file: a stale file can name a recycled pid belonging to an unrelated
/// process, and a signal must never go there when the daemon itself has
/// just told us who it is (#72).
fn stop_pid(live_pid: Option<u32>, file_pid: Option<u32>) -> Option<u32> {
    live_pid.or(file_pid)
}

async fn stop_daemon(port: u16) {
    let pid_path = sensei_dir().join("serve.pid");
    match probe_live(port, std::time::Duration::from_secs(3)).await {
        LiveVerdict::Running(info) => {
            // The daemon answered: it is running, whatever the pid file
            // says — never report "not running" from here (#72). Ask it
            // to stop first (full mode honours /stop; degraded mode
            // answers 503), then end the pid it reported.
            let client = reqwest::Client::new();
            let stopped = if let Ok(resp) = client
                .post(format!("http://127.0.0.1:{port}/stop"))
                .timeout(std::time::Duration::from_secs(3))
                .send()
                .await
            {
                resp.status().is_success()
            } else {
                false
            };
            if stopped {
                println!("senseid: stopped.");
                std::fs::remove_file(&pid_path).ok();
                return;
            }
            match stop_pid(info.pid, pid_file_pid()) {
                Some(pid) => match sensei_foundation::util::terminate(pid) {
                    Ok(()) => {
                        println!("senseid: did not answer /stop; ended pid {pid}");
                        std::fs::remove_file(&pid_path).ok();
                    }
                    Err(e) => {
                        eprintln!(
                            "senseid: running on :{port} but could not be ended ({e}); daemon left running — end it with: kill {pid}"
                        );
                        std::process::exit(1);
                    }
                },
                None => {
                    eprintln!(
                        "senseid: running on :{port} but no pid is known (pid file {} missing or unreadable); daemon left running",
                        pid_path.display()
                    );
                    std::process::exit(1);
                }
            }
        }
        LiveVerdict::NotAnswering => {
            // Too slow to answer even /live: possibly alive, possibly
            // wedged. The pid file is the only lead — use it, but never
            // report "not running" over a probe that merely timed out.
            match pid_file_pid() {
                Some(pid) => match sensei_foundation::util::terminate(pid) {
                    Ok(()) => {
                        println!("senseid: was not answering; ended pid {pid}");
                        std::fs::remove_file(&pid_path).ok();
                    }
                    Err(e) => {
                        eprintln!(
                            "senseid: not answering on :{port} and pid {pid} could not be ended ({e}); daemon may still be running"
                        );
                        std::process::exit(1);
                    }
                },
                None => {
                    eprintln!(
                        "senseid: not answering on :{port} and no usable pid file ({}); cannot confirm it is stopped — see `senseid logs`",
                        pid_path.display()
                    );
                    std::process::exit(1);
                }
            }
        }
        LiveVerdict::NotRunning => {
            // Nothing listening: the daemon is not running. Clean a stale
            // pid file whose process is gone; leave one naming a live
            // process in place and say so.
            match pid_file_pid() {
                Some(pid) if sensei_foundation::util::pid_alive(pid) => {
                    eprintln!(
                        "senseid: not running on :{port} (nothing answers, but pid {pid} from {} still exists)",
                        pid_path.display()
                    );
                }
                Some(_) => {
                    std::fs::remove_file(&pid_path).ok();
                    println!("senseid: not running (cleaned stale PID)");
                }
                None => {
                    if pid_path.exists() {
                        std::fs::remove_file(&pid_path).ok();
                        println!("senseid: not running (cleaned stale PID)");
                    } else {
                        eprintln!("senseid: not running");
                    }
                }
            }
            std::process::exit(1);
        }
    }
}

/// What a `/live` answer carries (#102, pid #72). Version is display-only;
/// pid is the daemon's own identity — the one `stop` may signal.
#[derive(Debug, PartialEq)]
struct LiveInfo {
    version: Option<String>,
    pid: Option<u32>,
}

/// Outcome of one `/live` probe (#102). Only `NotRunning` — a refused
/// connection, proof nothing is listening — may delete the PID file; a
/// daemon too slow to answer is `NotAnswering` and keeps it.
#[derive(Debug, PartialEq)]
enum LiveVerdict {
    Running(LiveInfo),
    NotRunning,
    NotAnswering,
}

async fn probe_live(port: u16, timeout: std::time::Duration) -> LiveVerdict {
    let client = reqwest::Client::new();
    match client.get(format!("http://127.0.0.1:{port}/live")).timeout(timeout).send().await {
        Ok(resp) if resp.status().is_success() => {
            let info = match resp.json::<serde_json::Value>().await {
                Ok(v) => LiveInfo {
                    version: v.get("version").and_then(|v| v.as_str()).map(str::to_string),
                    pid: v.get("pid").and_then(|p| p.as_u64()).and_then(|n| u32::try_from(n).ok()),
                },
                Err(_) => LiveInfo { version: None, pid: None },
            };
            LiveVerdict::Running(info)
        }
        Ok(_) => LiveVerdict::NotAnswering,
        // A timeout is never proof of death — the pre-#102 probe ran the
        // full component check, which legitimately exceeds 3 s on Windows.
        Err(e) if e.is_timeout() => LiveVerdict::NotAnswering,
        Err(e) if e.is_connect() => LiveVerdict::NotRunning,
        Err(_) => LiveVerdict::NotAnswering,
    }
}

async fn check_status(port: u16) {
    match probe_live(port, std::time::Duration::from_secs(3)).await {
        LiveVerdict::Running(info) => {
            println!("senseid: running on :{port}");
            if let Some(v) = info.version {
                println!("  version: {v}");
            }
            // The live pid is the daemon's own; the file is only a fallback
            // for a daemon too old to report one (#72).
            match info.pid {
                Some(pid) => println!("  pid: {pid}"),
                None => {
                    if let Ok(pid) = std::fs::read_to_string(sensei_dir().join("serve.pid")) {
                        println!("  pid: {}", pid.trim());
                    }
                }
            }
        }
        LiveVerdict::NotAnswering => {
            // Something may well be listening — it is too slow to answer
            // even the cheap probe. That is not "not running", and a live
            // daemon's PID file is never deleted over it (#102).
            println!(
                "senseid: not answering on :{port} (still starting, or stuck — pid file left in place)"
            );
            if let Ok(pid) = std::fs::read_to_string(sensei_dir().join("serve.pid")) {
                println!("  pid: {}", pid.trim());
            }
        }
        LiveVerdict::NotRunning => {
            let pid_path = sensei_dir().join("serve.pid");
            if pid_path.exists() {
                std::fs::remove_file(&pid_path).ok();
                println!("senseid: not running (cleaned stale PID)");
            } else {
                println!("senseid: not running");
            }
            // Why, when the last start failed — the only place the reason
            // survives a daemon started by launchd (#179).
            if let Some(reason) = sensei_bootstrap::startup_error::last() {
                println!("  last start failed: {reason}");
            }
        }
    }
}

#[cfg(test)]
mod status_tests {
    use super::{LiveInfo, LiveVerdict, probe_live, stop_pid};
    use std::io::{Read, Write};
    use std::time::Duration;

    /// One-shot loopback server: accepts a single connection and writes
    /// `response`. An empty response holds the socket open without
    /// answering — a probe against it must time out, not refuse.
    fn serve_once(response: String) -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                if response.is_empty() {
                    std::thread::sleep(Duration::from_secs(2));
                } else {
                    // Consume the request first: closing a socket with
                    // unread client bytes RSTs the connection and can
                    // discard this response before the client reads it.
                    let mut request = [0u8; 4096];
                    let _ = stream.read(&mut request);
                    let _ = stream.write_all(response.as_bytes());
                    let _ = stream.flush();
                }
            }
        });
        port
    }

    fn http_response(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        )
    }

    /// Nothing listening: the only verdict allowed to delete the PID file.
    #[tokio::test]
    async fn a_refused_probe_is_not_running() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        assert_eq!(probe_live(port, Duration::from_secs(1)).await, LiveVerdict::NotRunning);
    }

    /// A daemon too slow to answer is "not answering", never "not running"
    /// — and `check_status` leaves its PID file in place for exactly this
    /// verdict (#102).
    #[tokio::test]
    async fn a_timed_out_probe_is_not_answering() {
        let port = serve_once(String::new());
        assert_eq!(probe_live(port, Duration::from_millis(50)).await, LiveVerdict::NotAnswering);
    }

    #[tokio::test]
    async fn an_answered_probe_is_running_with_its_version_and_pid() {
        let port = serve_once(http_response(
            "200 OK",
            r#"{"ok":true,"version":"9.9.9","uptime_seconds":3,"pid":4242}"#,
        ));
        assert_eq!(
            probe_live(port, Duration::from_secs(2)).await,
            LiveVerdict::Running(LiveInfo { version: Some("9.9.9".to_string()), pid: Some(4242) })
        );
    }

    /// A daemon too old to report a pid still answers Running; pid stays
    /// unknown and `stop` falls back to the pid file for that case only.
    #[tokio::test]
    async fn an_answered_probe_without_a_pid_reports_none() {
        let port = serve_once(http_response(
            "200 OK",
            r#"{"ok":true,"version":"9.9.9","uptime_seconds":3}"#,
        ));
        assert_eq!(
            probe_live(port, Duration::from_secs(2)).await,
            LiveVerdict::Running(LiveInfo { version: Some("9.9.9".to_string()), pid: None })
        );
    }

    /// The live pid wins over a differing pid file: the file may name a
    /// recycled pid, and `stop` must signal the daemon that answered (#72).
    #[test]
    fn stop_signals_the_live_pid_over_the_file() {
        assert_eq!(stop_pid(Some(7), Some(9)), Some(7));
        assert_eq!(stop_pid(Some(7), None), Some(7));
        assert_eq!(stop_pid(None, Some(9)), Some(9));
        assert_eq!(stop_pid(None, None), None);
    }

    #[tokio::test]
    async fn an_error_response_is_not_answering() {
        let port = serve_once(http_response("503 Service Unavailable", "nope"));
        assert_eq!(probe_live(port, Duration::from_secs(2)).await, LiveVerdict::NotAnswering);
    }
}

fn tail_logs() {
    let log_path = sensei_dir().join("senseid.log");
    if !log_path.exists() {
        eprintln!("senseid: no log file at {}", log_path.display());
        std::process::exit(1);
    }
    let status = std::process::Command::new("tail")
        .args(["-f", "-n", "50"])
        .arg(&log_path)
        .status()
        .expect("failed to run tail");
    std::process::exit(sensei_foundation::util::exit_code(status));
}

fn clear_logs() {
    let log_path = sensei_dir().join("senseid.log");
    match std::fs::write(&log_path, "") {
        Ok(_) => println!("senseid: logs cleared"),
        Err(_) => eprintln!("senseid: no log file to clear"),
    }
}

#[cfg(test)]
mod logging_tests {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::layer::SubscriberExt;

    /// A writer that keeps what the subscriber emitted, so a test can assert on
    /// the lines that actually survived filtering rather than on the filter's
    /// own opinion of itself.
    #[derive(Clone, Default)]
    struct Capture(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Capture {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
        type Writer = Capture;
        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    /// Emit the three lines the sync cycle relies on, under `filter`, and return
    /// what a console attached to this daemon would have shown.
    fn emitted_under(filter: EnvFilter) -> String {
        let cap = Capture::default();
        let subscriber = tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::fmt::layer().with_writer(cap.clone()).with_ansi(false));
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!("dojo_sync: cycle complete");
            tracing::warn!("scheduled: tick failed");
            tracing::error!("a real error");
        });
        let bytes = cap.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        String::from_utf8(bytes).expect("utf8")
    }

    #[test]
    fn the_default_filter_keeps_the_lines_that_explain_a_failed_sync() {
        // The whole cycle justifies its error handling with "not swallowed — it
        // is logged": `dojo_sync` has 9 warn! and 6 info! and NO error! at all.
        // Under a filter that admits only ERROR every one of those is discarded,
        // and the operator is left with a "failing" chip and no cause.
        let out = emitted_under(EnvFilter::new(super::DEFAULT_LOG_FILTER));
        assert!(
            out.contains("dojo_sync: cycle complete"),
            "INFO from the daemon's own crate must survive the default filter, got: {out:?}"
        );
        assert!(
            out.contains("scheduled: tick failed"),
            "WARN is how a failed tick explains itself, got: {out:?}"
        );
    }

    #[test]
    fn the_library_default_would_have_discarded_them() {
        // Regression documentation. `tracing_subscriber::fmt::init()` resolves to
        // `EnvFilter::from_default_env()`, whose default directive is ERROR, and
        // the launch agent sets no RUST_LOG. This is what the daemon shipped:
        // 1008 log lines, ZERO of them from dojo_sync.
        let shipped = EnvFilter::builder()
            .with_default_directive(tracing_subscriber::filter::LevelFilter::ERROR.into())
            .parse_lossy("");
        let out = emitted_under(shipped);
        assert!(!out.contains("dojo_sync"), "this is the defect being fixed");
        assert!(out.contains("a real error"), "only ERROR got through");
    }
}
