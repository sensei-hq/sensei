use clap::{Parser, Subcommand};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sensei_foundation::{
    MCP_REGISTRY_KEY, SENSEI_BIN, SENSEI_MCP_BIN, SENSEID_BIN, SenseiConfig, SenseiLocalConfig,
};

mod auth;
mod auth_mode;
mod doctor;
mod managed;
mod release;
mod scaffold;
mod tracker;

fn cfg() -> &'static SenseiConfig {
    sensei_foundation::config()
}

/// Process-scoped daemon base URL, resolved once in `main()` from
/// `--daemon-url` > `SENSEI_DAEMON_URL` > default. A cell rather than a
/// threaded parameter: ~20 call sites across this binary (and `auth`) read
/// the base, and the CLI is a single-shot process — one command per
/// invocation — so process scope IS command scope, exactly like bootstrap's
/// `config()` singleton. Unit tests never set it (they don't run `main`),
/// so `daemon_url()` in tests is plain `sensei_foundation::daemon_url()`.
static DAEMON_BASE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn daemon_url() -> String {
    DAEMON_BASE.get().cloned().unwrap_or_else(sensei_foundation::daemon_url)
}

#[derive(Parser)]
#[command(name = SENSEI_BIN, about = "Sensei — AI coding companion", version)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,

    /// Upgrade sensei's integration for ALL detected assistants — a flag alias
    /// for the `upgrade` subcommand, so `sensei --upgrade` refreshes every ACP's
    /// plugin/MCP in one shot after a sensei upgrade.
    #[arg(long)]
    upgrade: bool,

    /// Daemon base URL — `host:port` or full `http://host:port`.
    /// Precedence: this flag > SENSEI_DAEMON_URL env > 127.0.0.1:7744.
    #[arg(long, value_name = "URL")]
    daemon_url: Option<String>,
}

#[derive(Subcommand)]
enum Commands {
    /// Forge credential — show its standing, or renew it in the browser
    Auth {
        #[command(subcommand)]
        cmd: Option<AuthCommands>,
    },

    /// Assistant/gateway auth modes: list current modes, or transition one
    /// surface between api-key and subscription (`router:<id>` /
    /// `assistant:<id>`). No arguments lists every surface's mode.
    AuthMode {
        /// Surface to transition, e.g. `router:anthropic` or `assistant:claude-code`.
        surface: Option<String>,
        /// Target mode: `subscription` or `api-key`.
        mode: Option<String>,
        /// Optional reason recorded with the transition.
        #[arg(long)]
        reason: Option<String>,
    },

    /// Initialize sensei for chosen assistants — first-time install of MCP,
    /// commands, skills, agents, mindsets (refresh an existing install with
    /// `upgrade`; diagnose/repair bootstrap state with `doctor --fix`)
    Init {
        /// Scope: user (global ~/.claude/) or project (repo .claude/)
        #[arg(long)]
        scope: Option<String>,

        /// Target ACP (default: auto-detect)
        #[arg(long)]
        acp: Option<String>,

        /// Skip interactive prompts — install recommended set
        #[arg(long)]
        recommended: bool,
    },

    /// Remove sensei configuration
    Remove {
        /// What to remove: "acp" or "all"
        target: String,
        /// For "acp" target: ACP name or ID (e.g. claude, cursor, windsurf) or "all"
        name: Option<String>,
        /// Also remove data (sessions, indexes, workspace artifacts)
        #[arg(long)]
        purge: bool,
    },

    /// Uninstall sensei: stop the daemon, restore assistant configs,
    /// remove the app and (via Homebrew, when brew-managed) the
    /// binaries. Data and prerequisites are kept unless asked.
    Uninstall {
        /// Also delete sensei data: daemon purge (sessions/indexes) and
        /// ~/.sensei. With --uninstall-prereqs, PostgreSQL data
        /// directories are deleted too.
        #[arg(long)]
        purge_data: bool,
        /// Also uninstall prerequisite formulas (postgresql*, pgvector,
        /// ollama) via Homebrew after stopping their services.
        #[arg(long)]
        uninstall_prereqs: bool,
        /// Keep assistant (ACP) configurations as sensei left them,
        /// instead of restoring them via `remove all`.
        #[arg(long)]
        keep_assistant_configs: bool,
        /// Skip the confirmation prompt.
        #[arg(short, long)]
        yes: bool,
    },

    /// Start the sensei daemon
    Start {
        /// Port (default: 7744 prod, 7745 dev — inferred from binary name)
        #[arg(long)]
        port: Option<u16>,
    },

    /// Stop the sensei daemon
    Stop,

    /// Restart the sensei daemon
    Restart {
        /// Port (default: 7744 prod, 7745 dev — inferred from binary name)
        #[arg(long)]
        port: Option<u16>,
    },

    /// Show daemon status
    Status,

    /// Issue-tracker connections (Jira, GitLab, GitHub) for a workspace
    Tracker {
        /// Workspace (uuid or exact name) — group-level, accepted before
        /// or after the subcommand (#86).
        #[arg(long, global = true)]
        workspace: Option<String>,

        #[command(subcommand)]
        cmd: tracker::TrackerCmd,
    },

    /// Scan a folder and index all repos
    Scan {
        /// Folder to scan
        path: String,
        /// Re-index every file, ignoring the mtime/content gate.
        ///
        /// Use after an indexer change: the gate is a cache, and a rebuilt
        /// indexer produces different facts from bytes that have not moved.
        /// Nothing is deleted — files are reopened for parsing and the writer
        /// replaces what it finds.
        #[arg(long)]
        force: bool,
    },

    /// Scaffold the canonical Sensei doc structure into a repository
    Scaffold {
        /// What to scaffold (default: the repository-level doc structure)
        #[command(subcommand)]
        what: Option<ScaffoldTarget>,
        /// Target directory (default: current directory)
        #[arg(long, global = true)]
        path: Option<String>,
    },

    /// Inspect the code index (read-only diagnostics)
    Index {
        #[command(subcommand)]
        cmd: IndexCommands,
    },

    /// Manage indexed folders (e.g. repair a rename the auto-detect missed)
    Folder {
        #[command(subcommand)]
        cmd: FolderCommands,
    },

    /// Manage local model provisioning — pull a chat model from Hugging Face on
    /// demand and check what's been pulled.
    Models {
        #[command(subcommand)]
        cmd: ModelsCommands,
    },

    /// Builds volume (the isolated build-output volume, e.g. /Volumes/Builds):
    /// report linked state, create the volume, or run a linking/reclaim
    /// pass now instead of waiting for the daemon's scheduled ticks.
    Builds {
        #[command(subcommand)]
        cmd: BuildsCommands,
    },

    /// Imported transcripts: list files gone from disk, or rebuild one as
    /// lossy JSONL from its kept turns.
    Transcript {
        #[command(subcommand)]
        cmd: TranscriptCommands,
    },

    /// Add an external library's documentation
    AddLib {
        /// Library name
        name: String,
        /// URL to llms.txt (auto-discovered if omitted)
        #[arg(long)]
        url: Option<String>,
    },

    /// Diagnose and repair bootstrap state — daemon, database, builds
    /// volume, engines, assistants — with full step-by-step trace output.
    /// Exits 0 only when everything is healthy. (First-time install:
    /// `init`; refresh after a sensei upgrade: `upgrade`.)
    Doctor {
        /// Attempt to auto-resolve failing adapters (reinstall plugin/marketplace).
        #[arg(long)]
        fix: bool,
    },

    /// Refresh assistant integrations after a sensei upgrade — advances each
    /// assistant's sensei plugin/MCP so a new sensei binary doesn't leave a
    /// stale plugin behind. Claude Code runs `claude plugin update sensei`;
    /// file-based MCP assistants re-read their config on their own restart.
    /// (First-time install: `init`; diagnose/repair: `doctor --fix`.)
    Upgrade {
        /// Target ACP (default: all detected). e.g. claude, cursor, zed
        #[arg(long)]
        acp: Option<String>,
    },

    /// Release tooling (signing lives here, never in the daemon)
    Release {
        #[command(subcommand)]
        cmd: ReleaseCommands,
    },
}

/// `sensei release <cmd>` — release pipeline helpers.
#[derive(Subcommand)]
enum ReleaseCommands {
    /// Sign an unsigned toggle manifest with a hex ed25519 secret key.
    /// The key NEVER lives in the repo — release CI holds it as a secret.
    SignManifest {
        /// Path to the file holding the 64-hex-char secret key.
        #[arg(long)]
        key_file: String,
        /// Unsigned manifest JSON (`{release, modules}`).
        #[arg(long)]
        unsigned: String,
        /// Where to write the signed manifest JSON.
        #[arg(long)]
        out: String,
        /// Key id recorded on the signature.
        #[arg(long)]
        key_id: String,
    },
}

/// `sensei auth <action>` subcommands (#86: real subcommands like every
/// sibling command, not a stringly-typed positional). Bare `sensei auth`
/// is `status` with no persona, as before.
#[derive(Subcommand, Debug, PartialEq)]
enum AuthCommands {
    /// Show credential standing (every identity without --persona)
    Status {
        /// Which persona's credential. Personas keep separate identities, and
        /// each has its own token with its own expiry. Without it, `status` lists
        /// every identity.
        #[arg(long)]
        persona: Option<String>,
    },
    /// Renew the credential in the browser (default identity without --persona)
    Renew {
        /// Which persona's credential (default: the identity owning the global git email)
        #[arg(long)]
        persona: Option<String>,
    },
    /// Renew only when the credential is expired or not signed in
    RenewIfNeeded {
        /// Which persona's credential (default: the identity owning the global git email)
        #[arg(long)]
        persona: Option<String>,
    },
    /// Approve the pending authorization in the browser
    Approve {
        /// Which persona's credential (default: the identity owning the global git email)
        #[arg(long)]
        persona: Option<String>,
    },
}

/// `sensei scaffold <what>` targets. Absent = the repository-level doc structure.
#[derive(Subcommand)]
enum ScaffoldTarget {
    /// Scaffold a per-feature dossier under docs/features/<name>/
    Feature {
        /// Feature name (a single path segment → docs/features/<name>/)
        name: String,
    },
    /// Scaffold the baseline capability contract (docs/baseline.md)
    Baseline {
        /// Repository kind — selects the adapter column
        #[arg(long, value_enum, default_value_t = scaffold::BaselineKind::Code)]
        kind: scaffold::BaselineKind,
    },
}

/// `sensei index <cmd>` — index diagnostics. Read-only; the daemon owns repair.
#[derive(Subcommand)]
enum IndexCommands {
    /// Report index integrity drift (orphan nodes, ghost folders, mis-scoped
    /// roots, duplicate-name workspaces) without repairing — read-only.
    Doctor,
}

/// `sensei folder <cmd>` — indexed-folder maintenance.
#[derive(Subcommand)]
enum FolderCommands {
    /// Re-point a renamed/moved repo's history onto its new path — the manual
    /// repair for a rename the scan's git-remote auto-detect couldn't catch.
    /// Aliases the old path forward and re-attaches sessions captured under it.
    Remap {
        /// The old (vanished) absolute path.
        old: String,
        /// The new absolute path — must already be indexed (scan it first).
        new: String,
    },
}

/// `sensei transcript <cmd>` — the lossy exporter reads kept turns through the
/// daemon; the daemon owns the database.
#[derive(Subcommand)]
enum TranscriptCommands {
    /// List transcript files gone from disk that still have kept turns.
    Missing,
    /// Rebuild a session's transcript as JSONL from its kept turns. Lossy by
    /// design (tool I/O, thinking, record boundaries and the uuid chain are
    /// unrecoverable); every line is marked `sensei_regenerated` and ingest
    /// skips marked lines, so an export can never degrade the rows it came from.
    Export {
        /// Session ids to export.
        sessions: Vec<String>,
        /// Also export every missing-file session (see `transcript missing`).
        #[arg(long)]
        missing: bool,
        /// Where to write: stdout for one session by default; a file for one
        /// session, or an existing directory (`<session>.jsonl` each) for many.
        #[arg(long)]
        out: Option<String>,
    },
}

/// `sensei models <cmd>` — on-demand local model provisioning via the daemon.
#[derive(Subcommand)]
enum ModelsCommands {
    /// Pull a model (from Hugging Face) and coldboot it behind the embedded
    /// router. Non-blocking — returns the initial phase; poll `models status`
    /// for progress.
    Pull {
        /// Model id to provision (e.g. `gemma2:2b`).
        id: String,
    },
    /// Show every model the daemon has (or is) provisioning, with its phase.
    Status,
}

/// `sensei builds <cmd>` — the isolated builds volume (sensei-core #30),
/// through the daemon. `setup` is the exception: creating the volume is
/// host onboarding (sudo diskutil), so it runs in-process exactly like
/// the `doctor --fix` builds section.
#[derive(Subcommand)]
enum BuildsCommands {
    /// Show the builds-volume report: volume, per-workspace linked
    /// state, and the reclaim plan (what a reclaim pass would clear).
    Status,
    /// Create the builds volume if it is missing (one-time approval;
    /// the same flow as `sensei doctor --fix`'s builds section).
    /// Afterwards the daemon links workspaces silently.
    Setup,
    /// Run one linking pass now — the scheduled builds_link tick, on
    /// demand: unlinked workspaces move to the volume and link back.
    Link,
    /// Run one reclaim pass now — the scheduled builds_reclaim tick, on
    /// demand: stale volume copies past the keep-days setting are
    /// deleted. Asks for confirmation first.
    Reclaim,
}

/// Daemon route the `upgrade` subcommand POSTs to. Kept as a const so the code
/// path and its parse/target test share one source of truth.
const UPGRADE_ENDPOINT: &str = "/api/assistants/upgrade";

fn main() -> ExitCode {
    // Database credentials from `~/.sensei/.env` (#505), for `doctor` and the
    // setup it runs. SAFETY: first thing in `main`; no other thread exists.
    if let Err(e) = unsafe { sensei_foundation::credentials::load_into_env() } {
        eprintln!("warning: could not read the database credentials: {e}");
    }
    let cli = Cli::parse();
    let _ = DAEMON_BASE.set(sensei_foundation::daemon_url_with_flag(cli.daemon_url.as_deref()));

    // `sensei --upgrade` (flag form) — refresh every detected assistant, the
    // same all-ACP fan-out as the `upgrade` subcommand with no --acp.
    if cli.upgrade && cli.command.is_none() {
        upgrade_cmd(None);
        return ExitCode::SUCCESS;
    }

    match cli.command {
        None => {
            // No subcommand and no --upgrade → show help rather than erroring.
            let _ = <Cli as clap::CommandFactory>::command().print_help();
            println!();
        }
        Some(Commands::AuthMode { surface, mode, reason }) => {
            let code = match (surface.as_deref(), mode.as_deref()) {
                (None, None) => auth_mode::run_list(),
                (Some(surface), Some(mode)) => {
                    auth_mode::run_transition(surface, mode, reason.as_deref())
                }
                _ => {
                    eprintln!(
                        "usage: sensei auth-mode [router:<id>|assistant:<id> <subscription|api-key>] [--reason <text>]"
                    );
                    2
                }
            };
            std::process::exit(code);
        }
        Some(Commands::Auth { cmd }) => {
            let code = match cmd {
                // Bare `sensei auth` is status with no persona, as before.
                None => auth::run_list(),
                // Every identity, not just the `default` slot (#295).
                Some(AuthCommands::Status { persona }) => match persona.as_deref() {
                    // No --persona: the daemon resolves the default identity (#296).
                    None => auth::run_list(),
                    p => auth::run(auth::AuthAction::Status, p),
                },
                Some(AuthCommands::Approve { persona }) => auth::run_approve(persona.as_deref()),
                Some(AuthCommands::Renew { persona }) => {
                    auth::run(auth::AuthAction::Renew, persona.as_deref())
                }
                Some(AuthCommands::RenewIfNeeded { persona }) => {
                    auth::run(auth::AuthAction::RenewIfNeeded, persona.as_deref())
                }
            };
            std::process::exit(code);
        }
        Some(Commands::Init { scope, acp, recommended }) => {
            init(scope.as_deref(), acp.as_deref(), recommended);
        }
        Some(Commands::Remove { target, name, purge }) => {
            remove_cmd(&target, name.as_deref(), purge)
        }
        Some(Commands::Uninstall {
            purge_data,
            uninstall_prereqs,
            keep_assistant_configs,
            yes,
        }) => uninstall_cmd(purge_data, uninstall_prereqs, keep_assistant_configs, yes),
        Some(Commands::Start { port }) => {
            let port = port.unwrap_or_else(|| cfg().daemon_port);
            // On Windows `sensei start` registers the logon task (#505 D2).
            // macOS and Linux keep the direct `senseid start`: brew services
            // cannot take `--port`.
            #[cfg(windows)]
            start_and_report(port);
            #[cfg(not(windows))]
            daemon_cmd("start", Some(port));
        }
        Some(Commands::Stop) => daemon_cmd("stop", None),
        Some(Commands::Restart { port }) => {
            restart_daemon(port.unwrap_or_else(|| cfg().daemon_port))
        }
        Some(Commands::Status) => daemon_cmd("status", None),
        Some(Commands::Tracker { workspace, cmd }) => {
            let Some(workspace) = workspace else {
                eprintln!(
                    "error: --workspace is required (pass it before or after the tracker subcommand)"
                );
                return ExitCode::from(2);
            };
            std::process::exit(tracker::run(cmd, &workspace))
        }
        Some(Commands::Scan { path, force }) => scan(&path, force),
        Some(Commands::Scaffold { what, path }) => scaffold_cmd(what, path.as_deref()),
        Some(Commands::Index { cmd }) => match cmd {
            IndexCommands::Doctor => index_doctor(),
        },
        Some(Commands::Folder { cmd }) => match cmd {
            FolderCommands::Remap { old, new } => folder_remap(&old, &new),
        },
        Some(Commands::Models { cmd }) => match cmd {
            ModelsCommands::Pull { id } => models_pull(&id),
            ModelsCommands::Status => models_status(),
        },
        Some(Commands::Builds { cmd }) => match cmd {
            BuildsCommands::Status => builds_status_cmd(),
            BuildsCommands::Setup => {
                return ExitCode::from(doctor::print_builds_section(true) as u8);
            }
            BuildsCommands::Link => builds_pass_cmd("link"),
            BuildsCommands::Reclaim => builds_reclaim_cmd(),
        },
        Some(Commands::Transcript { cmd }) => return transcript_cmd(cmd),
        Some(Commands::AddLib { name, url }) => add_lib(&name, url.as_deref()),
        Some(Commands::Doctor { fix }) => return ExitCode::from(doctor::run(fix) as u8),
        Some(Commands::Upgrade { acp }) => upgrade_cmd(acp.as_deref()),
        Some(Commands::Release { cmd }) => match cmd {
            ReleaseCommands::SignManifest { key_file, unsigned, out, key_id } => {
                return sign_manifest_cmd(&key_file, &unsigned, &out, &key_id);
            }
        },
    }
    ExitCode::SUCCESS
}

// ── Helpers ─────────────────────────────────────────────────────────────────

fn home() -> PathBuf {
    sensei_foundation::home_dir()
}

fn client() -> reqwest::blocking::Client {
    client_with_timeout(30)
}

fn client_with_timeout(secs: u64) -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(secs))
        .build()
        .unwrap()
}

fn daemon_available() -> bool {
    // /live, not /health: alive means answering, and the full component
    // check behind /health legitimately takes seconds on Windows (#102).
    client()
        .get(format!("{}/live", daemon_url()))
        .send()
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

fn daemon_bin() -> PathBuf {
    let name = cfg().daemon_binary();
    let exe_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
    resolve_daemon_bin(sensei_foundation::util::which_binary(name), exe_dir.as_deref(), name)
}

/// PATH (or brew-prefix) hit first; then the binary beside this
/// executable — the tarball layout, where `./sensei` runs from the
/// extracted folder with `senseid` next to it but nothing on PATH (#70).
/// Bare name last, so the spawn error still names what was missing.
fn resolve_daemon_bin(found: Option<String>, exe_dir: Option<&Path>, name: &str) -> PathBuf {
    if let Some(p) = found {
        return PathBuf::from(p);
    }
    if let Some(dir) = exe_dir {
        let sibling = dir.join(name);
        if sibling.exists() {
            return sibling;
        }
    }
    PathBuf::from(name)
}

const CLI_VERSION: &str = env!("CARGO_PKG_VERSION");

fn ensure_daemon() {
    if daemon_available() {
        check_daemon_version(true);
        return;
    }

    eprintln!("Daemon not running — starting...");
    start_daemon(cfg().daemon_port);

    if daemon_available() {
        check_daemon_version(true);
        return;
    }

    eprintln!("Could not start daemon. Run: {}", sensei_bootstrap::service::start_hint());
    std::process::exit(1);
}

/// `sensei start` on Windows: start through the logon task, and exit 0 only
/// once the daemon answers.
#[cfg(windows)]
fn start_and_report(port: u16) -> ! {
    start_daemon(port);
    if daemon_available() {
        std::process::exit(0);
    }
    eprintln!("Could not start daemon. Run: {SENSEID_BIN} start --port {port}");
    std::process::exit(1);
}

fn start_daemon(port: u16) {
    // Prefer the service manager — brew services (launchd's keep-alive
    // restarts the daemon after a crash) or the Windows logon task. Direct
    // spawn is the fallback when it isn't available.
    if let Err(e) = sensei_bootstrap::service::start(port) {
        eprintln!("Service start unavailable ({e}) — starting {SENSEID_BIN} directly.");
        let bin = daemon_bin();
        if let Err(e) =
            std::process::Command::new(&bin).args(["start", "--port", &port.to_string()]).spawn()
        {
            eprintln!("Failed to spawn daemon ({}): {}", bin.display(), e);
            eprintln!("Try: {}", sensei_bootstrap::service::start_hint());
            return;
        }
    }

    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        if daemon_available() {
            eprintln!("Daemon started.");
            return;
        }
    }
}

/// Check if daemon version matches CLI. If mismatched, restart once.
fn check_daemon_version(allow_restart: bool) {
    let daemon_version = get_daemon_version();

    if daemon_version == CLI_VERSION {
        if !allow_restart {
            // This is the post-restart verification — confirm it worked
            eprintln!("  ✓ Daemon version now matches: {}", daemon_version);
        }
        return;
    }

    if daemon_version.is_empty() {
        eprintln!("  Warning: daemon did not report version.");
        return;
    }

    eprintln!("  Version mismatch — CLI: {}, daemon: {}", CLI_VERSION, daemon_version);

    if allow_restart {
        eprintln!("  Restarting daemon...");
        let bin = daemon_bin();
        let _ = std::process::Command::new(&bin).arg("stop").status();
        std::thread::sleep(std::time::Duration::from_millis(500));

        start_daemon(cfg().daemon_port);
        check_daemon_version(false);
    } else {
        eprintln!("  ✗ Daemon still out of sync after restart.");
        eprintln!("  Update: brew upgrade sensei && brew services restart sensei");
        std::process::exit(1);
    }
}

fn get_daemon_version() -> String {
    // /live carries the version without running the component check (#102).
    client()
        .get(format!("{}/live", daemon_url()))
        .send()
        .ok()
        .and_then(|r| r.json::<serde_json::Value>().ok())
        .and_then(|v| v["version"].as_str().map(String::from))
        .unwrap_or_default()
}

/// Prompt user with [Y/n] — returns true if accepted.
fn confirm(prompt: &str, auto_yes: bool) -> bool {
    if auto_yes {
        return true;
    }
    print!("{} [Y/n] ", prompt);
    io::stdout().flush().ok();
    let mut input = String::new();
    io::stdin().read_line(&mut input).ok();
    let trimmed = input.trim().to_lowercase();
    trimmed.is_empty() || trimmed == "y" || trimmed == "yes"
}

/// Check if user-scope init has been done (MCP registered for at least one ACP).
fn is_user_scope_configured() -> bool {
    SenseiLocalConfig::load(&cfg().sensei_dir()).user_scope_configured
}

/// Mark user scope as configured.
fn mark_user_scope_configured() {
    if let Err(e) =
        SenseiLocalConfig::update(&cfg().sensei_dir(), |c| c.user_scope_configured = true)
    {
        eprintln!("Warning: failed to write sensei config: {e}");
    }
}

/// Add sensei's server to a project's `.mcp.json`, keeping every other server
/// (D83 batch A, audit rows 17-19). A file that cannot be read or parsed, or is
/// not the object `.mcp.json` must be, is refused and left as it is.
fn upsert_mcp_json(mcp_file: &std::path::Path) -> Result<(), String> {
    let existing = sensei_foundation::config::read_existing(mcp_file)
        .map_err(|e| format!("read {}: {e}", mcp_file.display()))?;
    let mut mcp_config: serde_json::Value = match existing {
        None => serde_json::json!({}),
        Some(s) => {
            serde_json::from_str(&s).map_err(|e| format!("parse {}: {e}", mcp_file.display()))?
        }
    };
    let servers = mcp_config
        .as_object_mut()
        .ok_or_else(|| format!("{} is not a JSON object", mcp_file.display()))?
        .entry("mcpServers")
        .or_insert(serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("{}: mcpServers is not an object", mcp_file.display()))?;
    servers.insert(MCP_REGISTRY_KEY.into(), serde_json::json!({"command": SENSEI_MCP_BIN}));
    let json = serde_json::to_string_pretty(&mcp_config).map_err(|e| e.to_string())?;
    fs::write(mcp_file, json).map_err(|e| e.to_string())
}

// ── Init ────────────────────────────────────────────────────────────────────

fn init(scope: Option<&str>, acp: Option<&str>, recommended: bool) {
    println!("=== sensei init ===\n");

    // Verify binaries
    if sensei_foundation::util::which_binary(SENSEID_BIN).is_none()
        || sensei_foundation::util::which_binary(SENSEI_MCP_BIN).is_none()
    {
        eprintln!("Missing binaries. Install: {}", cfg().brew_install_script());
        std::process::exit(1);
    }

    match scope {
        Some("user") => {
            init_user_scope(acp, recommended);
        }
        Some("project") => {
            init_project_scope(recommended);
        }
        Some(other) => {
            eprintln!("Unknown scope: {}. Use 'user' or 'project'.", other);
            std::process::exit(1);
        }
        None => {
            // Auto-detect: if user scope not configured, do both
            if !is_user_scope_configured() {
                println!("First-time setup detected — configuring user + project scope.\n");
                init_user_scope(acp, recommended);
                println!();
            }
            init_project_scope(recommended);
        }
    }

    println!("\n=== init complete ===");
}

// ── User scope ──────────────────────────────────────────────────────────────

fn init_user_scope(acp: Option<&str>, _recommended: bool) {
    println!("[user scope] Global setup — daemon, ACP registration\n");

    // 1. Daemon
    ensure_daemon();
    println!("  ✓ daemon running");

    // 2. Register with ACP(s) — handles plugin install (commands, skills, hooks, MCP)
    let acps: Vec<String> = if let Some(a) = acp {
        vec![a.to_string()]
    } else {
        let detected: Vec<serde_json::Value> = client()
            .get(format!("{}/api/assistants/detect", daemon_url()))
            .send()
            .ok()
            .and_then(|r| r.json().ok())
            .unwrap_or_default();

        let installed: Vec<String> = detected
            .iter()
            .filter(|a| a["installed"].as_bool() == Some(true))
            .filter_map(|a| a["id"].as_str().map(String::from))
            .collect();

        if installed.is_empty() {
            eprintln!("  No AI coding platforms detected.");
        } else {
            println!("  Detected: {}", installed.join(", "));
        }
        installed
    };

    let mut any_success = false;
    let mut all_errors: Vec<String> = Vec::new();

    for acp_id in &acps {
        // Don't pass local marketplace_path — the daemon uses the GitHub repo
        // by default (SENSEI_MARKETPLACE_REPO). Passing a local dev path causes
        // Claude Code to register a directory source that breaks on other machines.
        match client()
            .post(format!("{}/api/assistants/configure", daemon_url()))
            .json(&serde_json::json!({
                "acps": [acp_id],
            }))
            .send()
        {
            Ok(r) if r.status().is_success() => {
                // An unreadable 200 is NOT a success. Parsing it to `Null` used to
                // collapse to "no errors" → print "✓ registered", set any_success,
                // and persist user_scope_configured=true — so a broken/drifted
                // configure looked permanently healthy and later inits skipped setup.
                let body: serde_json::Value = match r.json() {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!(
                            "  ✗ {} — configure returned an unreadable response: {}",
                            acp_id, e
                        );
                        all_errors
                            .push(format!("{}: unreadable configure response: {}", acp_id, e));
                        continue;
                    }
                };
                let errors: Vec<String> = body["errors"]
                    .as_array()
                    .map(|arr| arr.iter().filter_map(|e| e.as_str().map(String::from)).collect())
                    .unwrap_or_default();

                let plugin_ok = body["plugin_installed"].as_bool() == Some(true);

                if errors.is_empty() {
                    if plugin_ok {
                        println!(
                            "  ✓ {} — plugin installed (commands, skills, hooks, MCP)",
                            acp_id
                        );
                    } else {
                        println!("  ✓ {} — MCP registered", acp_id);
                    }
                    any_success = true;
                } else {
                    // Partial success — configured but with warnings
                    if plugin_ok {
                        println!("  ~ {} — plugin installed with warnings:", acp_id);
                    } else {
                        println!("  ~ {} — MCP registered with warnings:", acp_id);
                    }
                    for msg in &errors {
                        eprintln!("    ⚠ {}", msg);
                    }
                    all_errors.extend(errors);
                    any_success = true;
                }
            }
            Ok(r) => {
                let status = r.status();
                let body: String = r.text().unwrap_or_default();
                eprintln!("  ✗ {} — configure failed (HTTP {}): {}", acp_id, status, body);
                all_errors.push(format!("{}: HTTP {}", acp_id, status));
            }
            Err(e) => {
                eprintln!("  ✗ {} — configure failed: {}", acp_id, e);
                all_errors.push(format!("{}: {}", acp_id, e));
            }
        }
    }

    if !all_errors.is_empty() {
        eprintln!(
            "\n  {} error(s) during user scope init. Run with RUST_LOG=debug for details.",
            all_errors.len()
        );
    }

    if any_success {
        mark_user_scope_configured();
    } else if !acps.is_empty() {
        eprintln!("  ✗ No ACPs configured successfully. User scope NOT marked as configured.");
    }
}

// ── Project scope ───────────────────────────────────────────────────────────

fn init_project_scope(_recommended: bool) {
    let repo_root = match std::env::current_dir() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Error: cannot determine current directory: {e}");
            std::process::exit(1);
        }
    };
    println!("[project scope] {}\n", repo_root.display());

    // 1. .sensei/ directory — mindsets, personas, rules
    let sensei_dir = repo_root.join(".sensei");
    fs::create_dir_all(&sensei_dir).ok();

    // Rules
    let rules_file = sensei_dir.join("rules.md");
    if !rules_file.exists() {
        let repo_name = repo_root.file_name().and_then(|n| n.to_str()).unwrap_or("repository");
        let today = format_date();
        fs::write(&rules_file, format!(
            "---\nname: Repository Rules — {}\nupdated: {}\nmindsets: .sensei/mindsets/\npersonas: .sensei/personas/\n---\n\n# Rules\n\n## Patterns\n\n<!-- Add repository patterns here -->\n\n## Quality\n\n- **Zero errors** — test suite must pass before and after every change\n\n## Process\n\n- **Design before code** — analyst mindset first\n- **One issue at a time** — complete, verify, close, then next\n",
            repo_name, today,
        )).ok();
        println!("  [created] .sensei/rules.md");
    } else {
        println!("  [exists]  .sensei/rules.md");
    }

    // Personas
    let personas_dir = sensei_dir.join("personas");
    if !personas_dir.exists() {
        fs::create_dir_all(&personas_dir).ok();
        println!("  [created] .sensei/personas/");
    } else {
        let count = count_md_files(&personas_dir);
        println!("  [exists]  .sensei/personas/ ({} personas)", count);
    }

    // Mindsets
    let mindsets_dst = sensei_dir.join("mindsets");
    fs::create_dir_all(&mindsets_dst).ok();

    // 2. .mcp.json — upsert sensei entry (for non-plugin ACPs)
    let mcp_file = repo_root.join(".mcp.json");
    match upsert_mcp_json(&mcp_file) {
        Ok(()) => println!("\n  [ok] .mcp.json"),
        Err(e) => eprintln!("\n  [failed]  .mcp.json — {e}"),
    }

    // 3. Clean up stale per-project hooks from .claude/settings.local.json
    //    Global plugin hooks handle all hook events — per-project hooks are redundant.
    let settings_local = repo_root.join(".claude/settings.local.json");
    if settings_local.exists()
        && let Ok(content) = fs::read_to_string(&settings_local)
        && let Ok(mut settings) = serde_json::from_str::<serde_json::Value>(&content)
        && settings.get("hooks").is_some()
    {
        settings.as_object_mut().unwrap().remove("hooks");
        if let Ok(json) = serde_json::to_string_pretty(&settings) {
            fs::write(&settings_local, json).ok();
            println!(
                "\n  [cleaned] .claude/settings.local.json — removed stale hooks (handled by global plugin)"
            );
        }
    }

    // 4. Managed "load governance first" directive (idempotent) into CLAUDE.md +
    //    AGENTS.md — the durable pull-first fallback to the SessionStart/PreCompact
    //    hooks, and the only governance signal non-Claude assistants get.
    println!();
    for name in ["CLAUDE.md", "AGENTS.md"] {
        match managed::write_directive(&repo_root.join(name)) {
            Ok(managed::Change::Created) => {
                println!("  [created] {name} — sensei governance directive")
            }
            Ok(managed::Change::Updated) => {
                println!("  [updated] {name} — sensei governance directive")
            }
            Ok(managed::Change::Unchanged) => {
                println!("  [ok]      {name} — governance directive current")
            }
            Err(e) => eprintln!("  [failed]  {name} — {e}"),
        }
    }

    // 4. Gate check
    println!("\n  --- gate check ---");
    if sensei_foundation::util::which_binary(SENSEID_BIN).is_some() {
        println!("  ✓ {SENSEID_BIN} on PATH");
    }
    if sensei_foundation::util::which_binary(SENSEI_MCP_BIN).is_some() {
        println!("  ✓ {SENSEI_MCP_BIN} on PATH");
    }
    println!("  ✓ mindsets/ ({} files)", count_md_files(&mindsets_dst));
    if rules_file.exists() {
        println!("  ✓ rules.md");
    }
    if repo_root.join("CLAUDE.md").exists() {
        println!("  ✓ CLAUDE.md");
    }
}

fn count_md_files(dir: &std::path::Path) -> usize {
    fs::read_dir(dir)
        .map(|rd| {
            rd.filter(|e| {
                e.as_ref().map(|e| e.path().extension().is_some_and(|x| x == "md")).unwrap_or(false)
            })
            .count()
        })
        .unwrap_or(0)
}

fn format_date() -> String {
    chrono::Utc::now().format("%Y-%m-%d").to_string()
}

// ── Remove ──────────────────────────────────────────────────────────────────

/// Resolve a user-supplied ACP name to a daemon ACP ID by querying
/// `/api/assistants/detect`. Returns `None` for "all" (remove everything).
/// Exits with an error if the name doesn't match any known ACP.
fn resolve_acp_id(name: &str) -> Option<String> {
    if name == "all" {
        return None;
    }

    let detected: Vec<serde_json::Value> = client()
        .get(format!("{}/api/assistants/detect", daemon_url()))
        .send()
        .ok()
        .and_then(|r| r.json().ok())
        .unwrap_or_default();

    let q = name.to_lowercase();
    let id = detected.iter().find_map(|a| {
        let id = a["id"].as_str()?;
        let display = a["name"].as_str().unwrap_or("").to_lowercase();
        // exact ID, word in ID (e.g. "desktop" → "claude-desktop"),
        // or display name starts with the query (e.g. "claude" → "Claude Code")
        if id == name || id.split('-').any(|w| w == q) || display.starts_with(&q) {
            Some(id.to_string())
        } else {
            None
        }
    });

    if id.is_none() {
        let available: Vec<&str> = detected.iter().filter_map(|a| a["id"].as_str()).collect();
        eprintln!(
            "Unknown ACP: '{}'. Available: {}",
            name,
            if available.is_empty() { "none detected".to_string() } else { available.join(", ") }
        );
        std::process::exit(1);
    }
    id
}

/// What an uninstall will do, one line per step — the plan the
/// confirmation shows and the summary repeats. Pure so the tier
/// combinations are unit-testable without touching the machine.
fn uninstall_plan(
    purge_data: bool,
    uninstall_prereqs: bool,
    keep_assistant_configs: bool,
) -> Vec<String> {
    let mut plan = vec!["Stop the sensei daemon (service + direct stop)".to_string()];
    if purge_data {
        plan.push("Purge sensei data via the daemon (sessions, indexes, artifacts)".into());
    }
    if !keep_assistant_configs {
        plan.push("Restore assistant (ACP) configurations via remove all".into());
    }
    plan.push("Remove /Applications/Sensei.app when present".into());
    if uninstall_prereqs {
        plan.push(
            "Uninstall prerequisite formulas via Homebrew (postgresql*, pgvector, ollama)".into(),
        );
        if purge_data {
            plan.push("Delete PostgreSQL data directories (var/postgresql*)".into());
        }
    }
    plan.push("Uninstall the sensei brew formula when brew-managed".into());
    if purge_data {
        plan.push(format!(
            "Delete {} (sensei config, logs, snapshots)",
            cfg().sensei_dir().display()
        ));
    } else {
        plan.push(format!(
            "Keep {} untouched (pass --purge-data to delete)",
            cfg().sensei_dir().display()
        ));
    }
    plan
}

fn run_capture(program: &str, args: &[&str]) -> (bool, String) {
    match std::process::Command::new(program).args(args).output() {
        Ok(out) => {
            let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
            text.push_str(&String::from_utf8_lossy(&out.stderr));
            (out.status.success(), text)
        }
        Err(e) => (false, e.to_string()),
    }
}

fn brew_prefix() -> Option<PathBuf> {
    let brew = sensei_foundation::util::which_binary("brew")?;
    let (ok, out) = run_capture(&brew, &["--prefix"]);
    if !ok {
        return None;
    }
    let prefix = out.trim().to_string();
    (!prefix.is_empty()).then(|| PathBuf::from(prefix))
}

/// Daemon-side removal while the daemon is still up: restore assistant
/// configs and/or purge data, exactly like `remove all` — minus its
/// own prompt (uninstall already confirmed). Skipped with a note when
/// no daemon answers (nothing to restore through; the ~/.sensei purge
/// below still applies when asked).
fn uninstall_daemon_remove(purge: bool) {
    if !daemon_available() {
        println!("  · daemon not running — assistant-config restore/purge skipped");
        return;
    }
    match client()
        .post(format!("{}/api/remove", daemon_url()))
        .json(&serde_json::json!({ "purge": purge }))
        .send()
    {
        Ok(r) if r.status().is_success() => match r.json::<serde_json::Value>() {
            Ok(result) => print_report_lines(remove_all_report_lines(&result)),
            Err(e) => eprintln!("  · daemon remove returned unreadable JSON ({e})"),
        },
        Ok(r) => eprintln!("  · daemon remove failed: HTTP {}", r.status()),
        Err(e) => eprintln!("  · daemon remove failed: {e}"),
    }
}

/// Stop the daemon for uninstall: service manager first (so autostart
/// stays in sync), then the binary directly — the uninstall-shaped
/// version of `daemon_cmd("stop")` without its process exit.
fn stop_daemon_for_uninstall() {
    use sensei_bootstrap::service::{Stopped, stop};
    match stop() {
        Ok(Stopped::Daemon) => {
            println!("  ✓ daemon stopped (service)");
            return;
        }
        Ok(Stopped::AutostartOnly) => {}
        Err(e) => eprintln!("  · service stop unavailable ({e}) — stopping directly"),
    }
    let bin = daemon_bin();
    match std::process::Command::new(&bin).arg("stop").status() {
        Ok(_) => println!("  ✓ daemon stopped"),
        Err(e) => eprintln!("  · could not stop the daemon ({e}) — it may already be stopped"),
    }
}

/// Stop + uninstall the prerequisite formulas (postgresql*, pgvector,
/// ollama). PostgreSQL gets a `pg_ctl stop` first: a postmaster whose
/// formula was removed out from under it keeps serving on :5432 from
/// the deleted keg and blocks the next install (learned the hard way).
fn uninstall_prereq_formulas(purge_data: bool) {
    let Some(brew) = sensei_foundation::util::which_binary("brew") else {
        println!("  · Homebrew not found — prerequisite formulas left untouched");
        return;
    };
    let Some(prefix) = brew_prefix() else {
        println!("  · could not resolve the Homebrew prefix — prerequisites left untouched");
        return;
    };
    let (ok, out) = run_capture(&brew, &["list", "--formula"]);
    if !ok {
        println!("  · `brew list --formula` failed — prerequisites left untouched");
        return;
    }
    let present: Vec<String> = out
        .lines()
        .map(str::trim)
        .filter(|f| f.starts_with("postgresql") || *f == "pgvector" || *f == "ollama")
        .map(str::to_string)
        .collect();
    if present.is_empty() {
        println!("  · no prerequisite formulas installed");
        return;
    }
    for formula in present.iter().filter(|f| f.starts_with("postgresql")) {
        let pg_ctl = prefix.join("opt").join(formula).join("bin/pg_ctl");
        let datadir = prefix.join("var").join(formula);
        if pg_ctl.exists() && datadir.exists() {
            let (stopped, _) = run_capture(
                pg_ctl.to_string_lossy().as_ref(),
                &["-D", &datadir.to_string_lossy(), "stop", "-m", "fast"],
            );
            if stopped {
                println!("  ✓ stopped {formula} postmaster");
            }
        }
        let _ = run_capture(&brew, &["services", "stop", formula]);
    }
    let _ = run_capture(&brew, &["services", "stop", "ollama"]);
    let args: Vec<&str> =
        std::iter::once("uninstall").chain(present.iter().map(String::as_str)).collect();
    let (ok, out) = run_capture(&brew, &args);
    if ok {
        println!("  ✓ uninstalled prerequisites: {}", present.join(", "));
    } else {
        eprintln!("  · `brew uninstall {}` failed:\n{}", present.join(" "), out.trim());
    }
    if purge_data && let Ok(entries) = std::fs::read_dir(prefix.join("var")) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("postgresql") {
                match std::fs::remove_dir_all(entry.path()) {
                    Ok(()) => println!("  ✓ deleted {}", entry.path().display()),
                    Err(e) => eprintln!("  · could not delete {}: {e}", entry.path().display()),
                }
            }
        }
    }
}

fn uninstall_cmd(
    purge_data: bool,
    uninstall_prereqs: bool,
    keep_assistant_configs: bool,
    yes: bool,
) {
    println!("=== sensei uninstall ===\n");
    for line in uninstall_plan(purge_data, uninstall_prereqs, keep_assistant_configs) {
        println!("  · {line}");
    }
    if !confirm("Uninstall sensei as listed above?", yes) {
        println!("Cancelled — nothing removed.");
        return;
    }

    if !keep_assistant_configs || purge_data {
        uninstall_daemon_remove(purge_data);
    }
    stop_daemon_for_uninstall();

    if std::env::consts::OS == "macos" {
        let app = PathBuf::from("/Applications/Sensei.app");
        if app.exists() {
            match std::fs::remove_dir_all(&app) {
                Ok(()) => println!("  ✓ removed {}", app.display()),
                Err(e) => {
                    eprintln!("  · could not remove {} ({e}) — remove it manually", app.display())
                }
            }
        }
    }

    if uninstall_prereqs {
        uninstall_prereq_formulas(purge_data);
    }

    if let Some(brew) = sensei_foundation::util::which_binary("brew") {
        let (installed, _) = run_capture(&brew, &["list", "--versions", "sensei"]);
        if installed {
            let (ok, out) = run_capture(&brew, &["uninstall", "sensei"]);
            if ok {
                println!("  ✓ brew uninstall sensei");
            } else {
                eprintln!("  · `brew uninstall sensei` failed:\n{}", out.trim());
            }
        }
    }

    if purge_data {
        let dir = cfg().sensei_dir();
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => println!("  ✓ deleted {}", dir.display()),
            Err(e) => eprintln!("  · could not delete {}: {e}", dir.display()),
        }
    }

    println!(
        "\nDone. Reinstall with `brew install sensei-hq/tap/sensei` (or `make install` from a checkout)."
    );
}

fn remove_cmd(target: &str, name: Option<&str>, purge: bool) {
    match target {
        "acp" => remove_acp(name.unwrap_or("all")),
        "all" => remove_all(purge),
        _ => {
            eprintln!("Unknown target: {target}. Usage:");
            eprintln!("  sensei remove acp <name|all>");
            eprintln!("  sensei remove all [--purge]");
            std::process::exit(1);
        }
    }
}

fn remove_acp(name: &str) {
    println!("=== sensei remove acp {} ===\n", name);

    // Daemon must be available before we can resolve the ACP ID.
    ensure_daemon();

    let acps: Vec<String> = match resolve_acp_id(name) {
        Some(id) => vec![id],
        None => vec![], // empty = remove all
    };

    match client()
        .post(format!("{}/api/assistants/remove", daemon_url()))
        .json(&serde_json::json!({"acps": acps}))
        .send()
    {
        Ok(r) if r.status().is_success() => {
            let result: serde_json::Value = r.json().unwrap_or_default();
            print_report_lines(remove_report_lines(&result));
        }
        Ok(r) => eprintln!("Remove failed: HTTP {}", r.status()),
        Err(e) => eprintln!("Remove failed: {}", e),
    }

    println!("\nRe-add with: sensei init --acp {}", name);
}

fn remove_all(purge: bool) {
    if purge {
        println!("=== sensei remove all --purge ===\n");
        println!(
            "This will remove ALL sensei data including sessions, indexes, and workspace artifacts."
        );
        if !confirm("Continue?", false) {
            println!("Cancelled.");
            return;
        }
    } else {
        println!("=== sensei remove all ===\n");
        println!("Removing ACPs and plugin artifacts. Data (sessions, indexes) will be preserved.");
    }

    ensure_daemon();

    match client()
        .post(format!("{}/api/remove", daemon_url()))
        .json(&serde_json::json!({"purge": purge}))
        .send()
    {
        Ok(r) if r.status().is_success() => {
            let result: serde_json::Value = r.json().unwrap_or_default();
            print_report_lines(remove_all_report_lines(&result));
        }
        Ok(r) => eprintln!("Remove failed: HTTP {}", r.status()),
        Err(e) => eprintln!("Remove failed: {}", e),
    }

    // Purge: stop daemon and delete data directory
    if purge {
        println!("\nStopping daemon...");
        let bin = daemon_bin();
        let _ = std::process::Command::new(&bin).arg("stop").status();

        let sensei_dir = home().join(".sensei");
        if sensei_dir.exists() {
            fs::remove_dir_all(&sensei_dir).ok();
            println!("  ✓ Data directory removed (~/.sensei/)");
        }

        // Note: pre-brew installs dropped binaries in ~/.local/bin/. We
        // intentionally don't reach into that directory here — brew is the
        // single source of truth and ~/.local/bin/ is now user-owned.

        println!(
            "\nSensei fully removed. To reinstall: {} && {SENSEI_BIN} init",
            cfg().brew_install_script()
        );
    } else {
        println!("\nData preserved. To reinstall: {SENSEI_BIN} init");
    }
}

// ── Release ───────────────────────────────────────────────────────────────

/// Sign an unsigned toggle manifest. Reads the secret key + unsigned JSON,
/// writes the signed manifest. Exits non-zero with the reason on stderr on
/// any failure — release CI must fail loudly, never ship unsigned.
fn sign_manifest_cmd(key_file: &str, unsigned: &str, out: &str, key_id: &str) -> ExitCode {
    let key = match std::fs::read_to_string(key_file) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("sign-manifest: cannot read key file: {e}");
            return ExitCode::from(2);
        }
    };
    let manifest = match std::fs::read_to_string(unsigned) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("sign-manifest: cannot read manifest: {e}");
            return ExitCode::from(2);
        }
    };
    let signed = match release::sign_text(&manifest, &key, key_id) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("sign-manifest: {e}");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = std::fs::write(out, signed) {
        eprintln!("sign-manifest: cannot write output: {e}");
        return ExitCode::from(2);
    }
    println!("signed {unsigned} -> {out} (key {key_id})");
    ExitCode::SUCCESS
}

// ── Upgrade ───────────────────────────────────────────────────────────────

/// Refresh assistant integrations after a sensei upgrade. POSTs
/// [`UPGRADE_ENDPOINT`] and prints one line per assistant (name → ok/failed +
/// message). With no `--acp`, the daemon targets every detected assistant.
fn upgrade_cmd(acp: Option<&str>) {
    println!("=== sensei upgrade ===\n");

    // Daemon must be available to resolve the ACP id and run the upgrade.
    ensure_daemon();

    let acps: Vec<String> = match acp {
        // resolve_acp_id exits on an unknown name and returns None for "all".
        Some(name) => resolve_acp_id(name).into_iter().collect(),
        None => vec![], // empty = all detected
    };

    match client()
        .post(format!("{}{}", daemon_url(), UPGRADE_ENDPOINT))
        .json(&serde_json::json!({ "acps": acps }))
        .send()
    {
        Ok(r) if r.status().is_success() => {
            let reports: Vec<serde_json::Value> = r.json().unwrap_or_default();
            print_report_lines(upgrade_report_lines(&reports));
        }
        Ok(r) => eprintln!("Upgrade failed: HTTP {}", r.status()),
        Err(e) => eprintln!("Upgrade failed: {}", e),
    }
}

/// Lines for the terminal: `(stdout, stderr)`.
type ReportLines = (Vec<String>, Vec<String>);

fn print_report_lines((out, err): ReportLines) {
    for l in out {
        println!("{l}");
    }
    for l in err {
        eprintln!("{l}");
    }
}

/// What `sensei remove acp` prints for the daemon's remove response.
fn remove_report_lines(result: &serde_json::Value) -> ReportLines {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let removed = result["assistants_removed"].as_array().cloned().unwrap_or_default();
    if removed.is_empty() {
        out.push("  No assistants to remove.".to_string());
    } else {
        for id in &removed {
            out.push(format!("  ✓ Removed {}", id.as_str().unwrap_or("?")));
        }
    }
    for e in result["errors"].as_array().unwrap_or(&vec![]) {
        err.push(format!("  ✗ {}", e.as_str().unwrap_or("?")));
    }
    push_warnings(&mut err, std::slice::from_ref(result));
    (out, err)
}

/// What `sensei remove all` prints for the daemon's `/api/remove` response.
fn remove_all_report_lines(result: &serde_json::Value) -> ReportLines {
    let mut out = vec!["\n--- removed ---".to_string()];
    let mut err = Vec::new();
    for id in result["acps_removed"].as_array().unwrap_or(&vec![]) {
        out.push(format!("  ✓ ACP removed: {}", id.as_str().unwrap_or("?")));
    }
    for (field, what) in [
        ("skills_removed", "skills"),
        ("commands_removed", "commands"),
        ("agents_removed", "agents"),
    ] {
        let n = result[field].as_u64().unwrap_or(0);
        if n > 0 {
            out.push(format!("  ✓ {n} {what} removed"));
        }
    }
    for (field, line) in [
        ("hooks_removed", "  ✓ Hooks removed"),
        ("plugin_removed", "  ✓ Plugin removed"),
        ("cache_cleared", "  ✓ Cache cleared"),
    ] {
        if result[field].as_bool() == Some(true) {
            out.push(line.to_string());
        }
    }
    for p in result["workspaces_cleaned"].as_array().unwrap_or(&vec![]) {
        out.push(format!("  ✓ Workspace cleaned: {}", p.as_str().unwrap_or("?")));
    }
    for e in result["errors"].as_array().unwrap_or(&vec![]) {
        err.push(format!("  ✗ {}", e.as_str().unwrap_or("?")));
    }
    push_warnings(&mut err, std::slice::from_ref(result));
    (out, err)
}

/// Each distinct warning across `results`, once, as a `!` line.
fn push_warnings(err: &mut Vec<String>, results: &[serde_json::Value]) {
    for r in results {
        for w in r["warnings"].as_array().into_iter().flatten().filter_map(|w| w.as_str()) {
            let line = format!("  ! {w}");
            if !err.contains(&line) {
                err.push(line);
            }
        }
    }
}

/// What `sensei upgrade` prints for the daemon's per-assistant reports.
fn upgrade_report_lines(reports: &[serde_json::Value]) -> ReportLines {
    let mut out = Vec::new();
    let mut err = Vec::new();
    if reports.is_empty() {
        out.push("  No assistants to upgrade.".to_string());
        return (out, err);
    }
    for rep in reports {
        let id = rep["adapter_id"].as_str().unwrap_or("?");
        if rep["ok"].as_bool() == Some(true) {
            let msg = join_strs(&rep["actions"]);
            out.push(format!("  ✓ {} — {}", id, if msg.is_empty() { "ok".into() } else { msg }));
        } else {
            let msg = join_strs(&rep["errors"]);
            err.push(format!(
                "  ✗ {} — {}",
                id,
                if msg.is_empty() { "failed".into() } else { msg }
            ));
        }
    }
    push_warnings(&mut err, reports);
    (out, err)
}

/// Join a JSON array of strings into a `; `-separated line (empty when the
/// value isn't an array of strings).
fn join_strs(v: &serde_json::Value) -> String {
    v.as_array()
        .map(|arr| arr.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("; "))
        .unwrap_or_default()
}

// ── Daemon / Scan / AddLib ──────────────────────────────────────────────────

fn restart_daemon(port: u16) {
    // Prefer the service manager for parity with start. Fall back to direct
    // binary stop+start when it isn't available.
    match sensei_bootstrap::service::restart(port) {
        Ok(()) => std::process::exit(0),
        Err(e) => {
            eprintln!("Service restart unavailable ({e}) — restarting {SENSEID_BIN} directly.")
        }
    }

    let bin = daemon_bin();
    let _ = std::process::Command::new(&bin).arg("stop").status();
    std::thread::sleep(std::time::Duration::from_millis(500));
    match std::process::Command::new(&bin).args(["start", "--port", &port.to_string()]).status() {
        Ok(s) => std::process::exit(sensei_foundation::util::exit_code(s)),
        Err(e) => {
            eprintln!("Failed to run {SENSEID_BIN}: {e}. Install: {}", cfg().brew_install_script());
            std::process::exit(1);
        }
    }
}

fn daemon_cmd(cmd: &str, port: Option<u16>) {
    // Stop goes through the service manager first, so its autostart stays in
    // sync with the daemon's actual state. Status stays a direct call — it's
    // an informational probe of the binary, not a lifecycle change.
    if cmd == "stop" {
        use sensei_bootstrap::service::{Stopped, stop};
        match stop() {
            Ok(Stopped::Daemon) => std::process::exit(0),
            // The Windows logon task is gone; `senseid stop` below ends the daemon.
            Ok(Stopped::AutostartOnly) => {}
            Err(e) => {
                eprintln!("Service stop unavailable ({e}) — stopping {SENSEID_BIN} directly.")
            }
        }
    }

    let bin = daemon_bin();
    let mut args = vec![cmd.to_string()];
    if let Some(p) = port {
        args.push("--port".into());
        args.push(p.to_string());
    }
    match std::process::Command::new(&bin).args(&args).status() {
        Ok(s) => std::process::exit(sensei_foundation::util::exit_code(s)),
        Err(e) => {
            eprintln!("Failed to run {SENSEID_BIN}: {e}. Install: {}", cfg().brew_install_script());
            std::process::exit(1);
        }
    }
}

fn scan(path: &str, force: bool) {
    ensure_daemon();
    match client()
        .post(format!("{}/api/scan", daemon_url()))
        .json(&serde_json::json!({"root": path, "max_depth": 4, "force": force}))
        .send()
    {
        // The daemon ECHOES `forced`, and this reads it back rather than
        // reprinting what was asked for. A daemon too old to know the flag
        // answers `false`, and the difference between "rebuilding" and
        // "rebuilding nothing" is the whole reason to ask.
        Ok(r) if r.status().is_success() => {
            let forced = r
                .json::<serde_json::Value>()
                .ok()
                .and_then(|b| b["forced"].as_bool())
                .unwrap_or(false);
            match (force, forced) {
                (true, true) => println!("Scanning {} (background, forced re-index)...", path),
                (true, false) => eprintln!(
                    "Scanning {} (background) — but the daemon did NOT accept --force. \
                     It is probably older than the flag; restart it after `make install-debug`.",
                    path
                ),
                _ => println!("Scanning {} (background)...", path),
            }
        }
        _ => eprintln!("Scan request failed"),
    }
}

/// `sensei scaffold` — materialize the canonical doc structure into `path`
/// (default: current directory). Prints a `[created]`/`[exists]` report per
/// path and exits non-zero if anything failed (no silent errors).
fn scaffold_cmd(what: Option<ScaffoldTarget>, path: Option<&str>) {
    let target = match path {
        Some(p) => PathBuf::from(p),
        None => match std::env::current_dir() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("Error: cannot determine current directory: {e}");
                std::process::exit(1);
            }
        },
    };
    let report = match what {
        Some(ScaffoldTarget::Feature { name }) => {
            println!("=== sensei scaffold feature {name} ===\n{}\n", target.display());
            match scaffold::run_feature(&target, &name) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some(ScaffoldTarget::Baseline { kind }) => {
            println!(
                "=== sensei scaffold baseline --kind {} ===\n{}\n",
                kind.slug(),
                target.display()
            );
            scaffold::run_baseline(&target, kind)
        }
        None => {
            println!("=== sensei scaffold ===\n{}\n", target.display());
            scaffold::run(&target)
        }
    };
    for p in &report.created {
        println!("  [created] {p}");
    }
    for p in &report.skipped {
        println!("  [exists]  {p}");
    }
    for (p, err) in &report.failed {
        eprintln!("  [failed]  {p} — {err}");
    }
    println!(
        "\n{} created, {} already present, {} failed.",
        report.created.len(),
        report.skipped.len(),
        report.failed.len()
    );
    if !report.failed.is_empty() {
        std::process::exit(1);
    }
}

/// `sensei index doctor` — GET the daemon's read-only index integrity report and
/// print per-class drift counts + a few samples. Read-only: the daemon's periodic
/// audit owns repair.
fn transcript_cmd(cmd: TranscriptCommands) -> ExitCode {
    match cmd {
        TranscriptCommands::Missing => transcript_missing(),
        TranscriptCommands::Export { sessions, missing, out } => {
            transcript_export(&sessions, missing, out.as_deref())
        }
    }
}

fn transcript_missing() -> ExitCode {
    ensure_daemon();
    match client().get(format!("{}/api/transcripts/missing", daemon_url())).send() {
        Ok(r) if r.status().is_success() => {
            let rows: Vec<serde_json::Value> = match r.json() {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("transcript missing failed: bad response: {e}");
                    return ExitCode::FAILURE;
                }
            };
            if rows.is_empty() {
                println!("No missing transcript files with kept turns.");
            }
            for row in rows {
                println!(
                    "{}\t{}\t{} turns\t{}",
                    row["session_id"].as_str().unwrap_or("?"),
                    row["source"].as_str().unwrap_or("?"),
                    row["turns"].as_i64().unwrap_or(0),
                    row["file_path"].as_str().unwrap_or("?"),
                );
            }
            ExitCode::SUCCESS
        }
        Ok(r) => {
            eprintln!("transcript missing failed: HTTP {}", r.status());
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("transcript missing failed: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Where one export run writes.
#[derive(Debug)]
enum ExportOut {
    Stdout,
    File(PathBuf),
    Dir(PathBuf),
}

/// Stdout for one session by default; a file for one session, an existing
/// directory (`<session>.jsonl` each) for many. Errors rather than guessing.
fn resolve_export_out(sessions: &[String], out: Option<&str>) -> Result<ExportOut, String> {
    if sessions.is_empty() {
        return Err("name a session id or pass --missing".to_string());
    }
    match out {
        None if sessions.len() == 1 => Ok(ExportOut::Stdout),
        None => Err(format!("{} sessions need --out <dir>", sessions.len())),
        Some(p) => {
            let path = PathBuf::from(p);
            if path.is_dir() {
                Ok(ExportOut::Dir(path))
            } else if sessions.len() == 1 {
                Ok(ExportOut::File(path))
            } else {
                Err("--out must be an existing directory for several sessions".to_string())
            }
        }
    }
}

fn fetch_export(session: &str) -> Result<String, String> {
    match client().get(format!("{}/api/transcripts/export/{session}", daemon_url())).send() {
        Ok(r) if r.status().is_success() => r.text().map_err(|e| e.to_string()),
        Ok(r) if r.status() == reqwest::StatusCode::NOT_FOUND => {
            Err("no kept turns for this session".to_string())
        }
        Ok(r) if r.status() == reqwest::StatusCode::UNPROCESSABLE_ENTITY => {
            Err("source not supported by the exporter yet".to_string())
        }
        Ok(r) if r.status() == reqwest::StatusCode::CONFLICT => {
            Err("transcript file still exists (or no watermark proves it gone) — not touching it"
                .to_string())
        }
        Ok(r) => Err(format!("HTTP {}", r.status())),
        Err(e) => Err(e.to_string()),
    }
}

fn transcript_export(sessions: &[String], missing: bool, out: Option<&str>) -> ExitCode {
    ensure_daemon();
    let mut ids: Vec<String> = sessions.to_vec();
    if missing {
        match client().get(format!("{}/api/transcripts/missing", daemon_url())).send() {
            Ok(r) if r.status().is_success() => {
                let rows: Vec<serde_json::Value> = match r.json() {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("transcript export: missing list unreadable: {e}");
                        return ExitCode::FAILURE;
                    }
                };
                for row in rows {
                    if let Some(s) = row["session_id"].as_str()
                        && !ids.iter().any(|id| id == s)
                    {
                        ids.push(s.to_string());
                    }
                }
            }
            Ok(r) => {
                eprintln!("transcript export: missing list failed: HTTP {}", r.status());
                return ExitCode::FAILURE;
            }
            Err(e) => {
                eprintln!("transcript export: missing list failed: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    let dest = match resolve_export_out(&ids, out) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("transcript export: {e}");
            return ExitCode::from(2);
        }
    };
    let mut failed = 0;
    for id in &ids {
        let body = match fetch_export(id) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{id}: {e}");
                failed += 1;
                continue;
            }
        };
        let written = match &dest {
            ExportOut::Stdout => {
                print!("{body}");
                io::stdout().flush().map_err(|e| e.to_string())
            }
            ExportOut::File(p) => fs::write(p, &body).map_err(|e| e.to_string()),
            ExportOut::Dir(d) => {
                fs::write(d.join(format!("{id}.jsonl")), &body).map_err(|e| e.to_string())
            }
        };
        if let Err(e) = written {
            eprintln!("{id}: write failed: {e}");
            failed += 1;
        }
    }
    if failed > 0 { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

fn index_doctor() {
    ensure_daemon();
    match client().get(format!("{}/api/index/doctor", daemon_url())).send() {
        Ok(r) if r.status().is_success() => {
            let report: serde_json::Value = r.json().unwrap_or_default();
            print_index_doctor(&report);
        }
        Ok(r) => eprintln!("index doctor failed: HTTP {}", r.status()),
        Err(e) => eprintln!("index doctor failed: {}", e),
    }
}

/// Render an index-doctor report. Kept separate from the HTTP call so the format
/// is pure over the JSON payload.
fn print_index_doctor(r: &serde_json::Value) {
    let n = |k: &str| r[k].as_u64().unwrap_or(0);
    println!("=== index doctor ===\n");
    println!(
        "roots: {} checked, {} present, {} absent (unmounted — skipped)\n",
        n("roots_checked"),
        n("roots_present"),
        n("roots_absent")
    );

    let classes = [
        ("orphan nodes (indexed file gone)", "orphan_files", "orphan_files"),
        ("ghost folders (directory gone)", "ghost_folders", "ghost_folders"),
        ("nested standalone (mis-scoped in a repo)", "nested_standalone", "nested_standalone"),
        ("duplicate-name workspaces", "duplicate_name_workspaces", "duplicate_name_workspaces"),
        (
            "merged workspaces (same-named repos sharing one)",
            "merged_workspaces",
            "merged_workspaces",
        ),
    ];
    let total: u64 = classes.iter().map(|(_, count_key, _)| n(count_key)).sum();
    // Advisory classes — surfaced separately below because the daemon does NOT
    // repair them, and saying otherwise would be a lie.
    let advisory = [
        ("one repository at several paths", "duplicate_repository_paths"),
        ("folder indexed twice (nested inside another)", "contained_duplicate_folders"),
    ];
    let advisory_total: u64 = advisory.iter().map(|(_, k)| n(k)).sum();

    if total == 0 && advisory_total == 0 {
        println!("index is invariant-clean — no drift detected.");
        return;
    }

    let samples_for = |key: &str| -> Vec<String> {
        r["samples"][key]
            .as_array()
            .map(|a| a.iter().filter_map(|s| s.as_str()).map(str::to_string).collect())
            .unwrap_or_default()
    };
    // Say when the sample list is SHORTER than the count. The daemon caps samples
    // per class, so a reader comparing "7" against five printed lines would
    // otherwise be left to guess whether two are missing or the count is wrong.
    let print_samples = |key: &str, count: u64| {
        let samples = samples_for(key);
        for s in &samples {
            println!("      - {s}");
        }
        if (samples.len() as u64) < count {
            println!("      … and {} more (sample capped)", count - samples.len() as u64);
        }
    };

    if total > 0 {
        println!("drift detected (repaired automatically by the daemon's periodic audit):");
        for (label, count_key, sample_key) in classes {
            let count = n(count_key);
            println!("  {:<42} {}", label, count);
            if count > 0 {
                print_samples(sample_key, count);
            }
        }
    }

    // Reported separately BECAUSE IT IS NOT REPAIRED. Both paths are real
    // directories the user may be working in, and the graph cannot know which is
    // canonical — so this asks rather than acts. Lumping it in above would have
    // told the user it was already handled.
    if advisory_total > 0 {
        if total > 0 {
            println!();
        }
        println!("needs your decision (NOT repaired automatically):");
        for (label, key) in advisory {
            let count = n(key);
            if count == 0 {
                continue;
            }
            println!("  {:<42} {}", label, count);
            print_samples(key, count);
        }
        println!(
            "\n  The same code is indexed once per path, so its symbols have twins and\n  \
             counts over it are doubled. Remove the copy you no longer work in, then\n  \
             re-scan its watch root. Not every case is a mistake: a nested checkout\n  \
             can be deliberate (a vendored dependency, a docs repo kept inside its\n  \
             product), which is why nothing here is removed for you."
        );
    }
}

/// `sensei folder remap <old> <new>` — POST the daemon's manual rename-repair
/// route and print what it did. `new` must already be an indexed folder.
fn folder_remap(old: &str, new: &str) {
    ensure_daemon();
    match client()
        .post(format!("{}/api/folders/remap", daemon_url()))
        .json(&serde_json::json!({"old": old, "new": new}))
        .send()
    {
        Ok(r) if r.status().is_success() => {
            let d: serde_json::Value = r.json().unwrap_or_default();
            let action = if d["remapped"].as_bool() == Some(true) {
                "re-pointed history and aliased"
            } else {
                "aliased"
            };
            println!(
                "Remapped {old} → {new}: {action}; {} session(s) re-attached.",
                d["sessions_repaired"].as_u64().unwrap_or(0)
            );
        }
        Ok(r) if r.status().as_u16() == 404 => {
            eprintln!(
                "remap failed: '{new}' is not an indexed folder — run `sensei scan` on it first."
            );
            std::process::exit(1);
        }
        Ok(r) => {
            eprintln!("remap failed: HTTP {}", r.status());
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("remap failed: {e}");
            std::process::exit(1);
        }
    }
}

fn add_lib(name: &str, url: Option<&str>) {
    ensure_daemon();
    let c = client_with_timeout(45);
    let mut body = serde_json::json!({"tool": "add_library", "params": {"name": name}});
    if let Some(u) = url {
        body["params"]["url"] = serde_json::json!(u);
    }
    match c.post(format!("{}/api/mcp/call", daemon_url())).json(&body).send() {
        Ok(r) if r.status().is_success() => {
            let d: serde_json::Value = r.json().unwrap_or_default();
            if d["ok"].as_bool() == Some(true) {
                println!(
                    "Indexed {} docs for {} from {}",
                    d["docsIndexed"],
                    name,
                    d["url"].as_str().unwrap_or("?")
                );
            } else {
                println!("{}", d["error"].as_str().unwrap_or("Failed"));
            }
        }
        _ => eprintln!("Request failed"),
    }
}

/// `sensei models pull <id>` — POST the daemon's provision route and print the
/// initial phase. Non-blocking on the daemon side; this just reports the phase
/// the pull started in (`queued`, or the live phase if already in flight/ready).
fn models_pull(id: &str) {
    ensure_daemon();
    let url = format!("{}/api/gateway/models/{}/provision", daemon_url(), id);
    match client().post(url).send() {
        Ok(r) if r.status().is_success() => {
            let d: serde_json::Value = r.json().unwrap_or_default();
            println!("{}  {}", id, format_phase(&d["phase"]));
            println!("Pull started in the background — track it with: sensei models status");
        }
        // The daemon returns 501 when built without the embedded engine; surface
        // its JSON `error` verbatim so the reason is actionable, not a bare code.
        Ok(r) => {
            let status = r.status();
            let d: serde_json::Value = r.json().unwrap_or_default();
            match d["error"].as_str() {
                Some(msg) => eprintln!("models pull failed: {msg}"),
                None => eprintln!("models pull failed: HTTP {status}"),
            }
        }
        Err(e) => eprintln!("models pull failed: {e}"),
    }
}

/// `sensei models status` — GET the daemon's provision-status snapshot and print
/// a small `id  phase` table (or a friendly note when nothing is tracked).
fn models_status() {
    ensure_daemon();
    match client().get(format!("{}/api/gateway/models/provision/status", daemon_url())).send() {
        Ok(r) if r.status().is_success() => {
            let d: serde_json::Value = r.json().unwrap_or_default();
            print_models_status(&d);
        }
        Ok(r) => eprintln!("models status failed: HTTP {}", r.status()),
        Err(e) => eprintln!("models status failed: {e}"),
    }
}

/// `sensei builds status` — GET the daemon's builds-volume report and
/// print its summary. The report's first cold compute walks the volume
/// (minutes on a large one), hence the long timeout; the daemon then
/// serves it from its stale-while-revalidate cache.
fn builds_status_cmd() {
    ensure_daemon();
    match client_with_timeout(300).get(format!("{}/api/builds", daemon_url())).send() {
        Ok(r) if r.status().is_success() => match r.json::<serde_json::Value>() {
            Ok(d) => {
                for line in builds_status_lines(&d) {
                    println!("{line}");
                }
            }
            Err(e) => eprintln!("builds status failed: daemon returned unreadable JSON ({e})"),
        },
        Ok(r) => eprintln!("builds status failed: HTTP {}", r.status()),
        Err(e) => eprintln!("builds status failed: {e}"),
    }
}

/// One linking/reclaim pass, on demand: POSTs to the daemon trigger
/// that runs the scheduled worker's own pass. A long timeout — a link
/// pass moves real gigabytes.
fn builds_pass_cmd(pass: &str) {
    ensure_daemon();
    match client_with_timeout(600).post(format!("{}/api/builds/{pass}", daemon_url())).send() {
        Ok(r) if r.status().is_success() => {
            println!("Builds {pass} pass complete — see `sensei builds status`.");
        }
        Ok(r) => {
            let status = r.status();
            match r.json::<serde_json::Value>() {
                Ok(d) if d["error"].as_str().is_some() => {
                    eprintln!("builds {pass} failed: {}", d["error"].as_str().unwrap_or_default());
                }
                _ => eprintln!("builds {pass} failed: HTTP {status}"),
            }
        }
        Err(e) => eprintln!("builds {pass} failed: {e}"),
    }
}

/// `sensei builds reclaim` — confirm first: a reclaim pass deletes
/// stale volume copies, unlike linking (a move + symlink back).
fn builds_reclaim_cmd() {
    if !confirm(
        "Reclaim stale build folders on the builds volume now? Copies past the keep-days setting are deleted.",
        false,
    ) {
        println!("skipped — nothing reclaimed");
        return;
    }
    builds_pass_cmd("reclaim");
}

/// The `builds status` summary lines over a `/api/builds` report.
/// Pure over the JSON so the tally format is unit-testable without a
/// daemon.
fn builds_status_lines(d: &serde_json::Value) -> Vec<String> {
    fn tally(items: &[serde_json::Value]) -> Vec<(String, usize)> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for item in items {
            let kind = item["state"]["kind"].as_str().unwrap_or("unknown").to_string();
            match counts.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, n)) => *n += 1,
                None => counts.push((kind, 1)),
            }
        }
        counts
    }
    fn section(label: &str, items: &[serde_json::Value]) -> String {
        let parts: Vec<String> = tally(items).iter().map(|(k, n)| format!("{n} {k}")).collect();
        format!("{label}: {} ({})", items.len(), parts.join(", "))
    }
    let items = |key: &str| d[key].as_array().cloned().unwrap_or_default();
    let volume = d["volume"].as_str().unwrap_or("?");
    let present = if d["volume_exists"].as_bool().unwrap_or(false) {
        "present".to_string()
    } else {
        "missing — run `sensei builds setup`".to_string()
    };
    vec![
        format!("Volume: {volume} ({present})"),
        section("Workspaces", &items("workspaces")),
        format!(
            "node_modules: {} (opted {}), jvm targets: {} (opted {})",
            items("node_modules").len(),
            if d["node_modules_opted_in"].as_bool().unwrap_or(false) { "in" } else { "out" },
            items("jvm_targets").len(),
            if d["jvm_target_opted_in"].as_bool().unwrap_or(false) { "in" } else { "out" },
        ),
        format!(
            "Reclaim: {} candidate(s), {} bytes reclaimable (keep {} day(s))",
            items("reclaim_candidates").len(),
            d["reclaimable_bytes"].as_u64().unwrap_or(0),
            d["keep_days"].as_u64().unwrap_or(0),
        ),
    ]
}

/// Render a provision-status payload. Kept pure over the JSON so the table
/// format is unit-testable without a daemon.
///
/// The status now lists the full provisionable catalog — every pullable model
/// with its current phase (`not pulled` before any pull, via `format_phase` of
/// `{"phase":"absent"}`). An empty list therefore means the daemon has no
/// catalog at all (built without the embedded engine), not "nothing pulled".
fn print_models_status(d: &serde_json::Value) {
    let models = d["models"].as_array().cloned().unwrap_or_default();
    if models.is_empty() {
        println!("No local models available — this build has no embedded runtime.");
        return;
    }
    println!("{:<24} PHASE", "MODEL");
    for m in &models {
        let id = m["id"].as_str().unwrap_or("?");
        println!("{:<24} {}", id, format_phase(&m["phase"]));
    }
}

/// Format a `ProvisionPhase` JSON value (`{"phase":"...", ...}`) as a compact,
/// human-readable string. Pure over the daemon's serde shape (kernel
/// `ProvisionPhase`, internally tagged `"phase"`, snake_case).
fn format_phase(phase: &serde_json::Value) -> String {
    match phase["phase"].as_str() {
        Some("downloading") => {
            let done = phase["done"].as_u64().unwrap_or(0);
            match phase["total"].as_u64() {
                Some(total) if total > 0 => {
                    let pct = (done as f64 / total as f64 * 100.0).round() as u64;
                    format!("downloading ({pct}%)")
                }
                _ => format!("downloading ({} bytes)", done),
            }
        }
        Some("failed") => match phase["error"].as_str() {
            Some(err) => format!("failed: {err}"),
            None => "failed".to_string(),
        },
        Some(other) => other.to_string(),
        None => "unknown".to_string(),
    }
}

#[cfg(test)]
mod tests {

    // ── D83 batch A: .mcp.json is never rewritten from a failed read ─────────

    #[test]
    fn a_corrupt_mcp_json_is_refused_and_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".mcp.json");
        std::fs::write(&path, "{ \"mcpServers\": { \"other\": {} }, oops").unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(super::upsert_mcp_json(&path).is_err(), "unparsable: refused");
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "and the user's servers left byte for byte"
        );
    }

    #[test]
    fn an_unreadable_mcp_json_is_refused_and_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".mcp.json");
        std::fs::write(&path, [b'{', 0xff, 0xfe, b'}']).unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(super::upsert_mcp_json(&path).is_err(), "not UTF-8: refused");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    /// Valid JSON of the wrong shape: today nothing is inserted, the file is
    /// written back, and `init` says `[ok]`.
    #[test]
    fn an_mcp_json_that_is_not_an_object_is_refused_and_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        for body in ["[]", r#"{ "mcpServers": [] }"#] {
            let path = dir.path().join(".mcp.json");
            std::fs::write(&path, body).unwrap();
            assert!(super::upsert_mcp_json(&path).is_err(), "{body}: refused");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), body);
        }
    }

    #[test]
    fn the_mcp_upsert_keeps_every_other_server_and_creates_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".mcp.json");
        std::fs::write(&path, r#"{ "mcpServers": { "other": { "command": "x" } } }"#).unwrap();
        super::upsert_mcp_json(&path).unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(
            v["mcpServers"]["other"].is_object() && v["mcpServers"][MCP_REGISTRY_KEY].is_object(),
            "{v}"
        );
        let fresh = dir.path().join("fresh.json");
        super::upsert_mcp_json(&fresh).unwrap();
        assert!(std::fs::read_to_string(&fresh).unwrap().contains(MCP_REGISTRY_KEY));
    }

    use super::*;

    #[test]
    fn upgrade_subcommand_parses_without_acp() {
        let cli = Cli::parse_from(["sensei", "upgrade"]);
        match cli.command {
            Some(Commands::Upgrade { acp }) => assert!(acp.is_none(), "no --acp → all detected"),
            _ => panic!("expected Upgrade command"),
        }
    }

    #[test]
    fn upgrade_subcommand_parses_with_acp() {
        let cli = Cli::parse_from(["sensei", "upgrade", "--acp", "claude"]);
        match cli.command {
            Some(Commands::Upgrade { acp }) => assert_eq!(acp.as_deref(), Some("claude")),
            _ => panic!("expected Upgrade command"),
        }
    }

    // #86 item 4: auth actions are real subcommands (like every sibling
    // command), not a stringly-typed positional.
    #[test]
    fn auth_subcommands_parse_with_persona() {
        let cli = Cli::parse_from(["sensei", "auth"]);
        match cli.command {
            Some(Commands::Auth { cmd: None }) => {}
            _ => panic!("bare auth keeps status default"),
        }
        let cli = Cli::parse_from(["sensei", "auth", "status", "--persona", "p1"]);
        match cli.command {
            Some(Commands::Auth { cmd: Some(AuthCommands::Status { persona }) }) => {
                assert_eq!(persona.as_deref(), Some("p1"))
            }
            _ => panic!("expected Auth status"),
        }
        let cli = Cli::parse_from(["sensei", "auth", "renew-if-needed"]);
        match cli.command {
            Some(Commands::Auth { cmd: Some(AuthCommands::RenewIfNeeded { .. }) }) => {}
            _ => panic!("expected Auth renew-if-needed"),
        }
        assert!(
            Cli::try_parse_from(["sensei", "auth", "bogus"]).is_err(),
            "unknown auth action is a clap error, not a manual exit-2 string match"
        );
    }

    // #86 item 5: --workspace is group-level on `tracker` (global), usable
    // before or after the subcommand, instead of repeated per-subcommand.
    #[test]
    fn tracker_workspace_is_group_global() {
        for argv in [
            vec!["sensei", "tracker", "--workspace", "p", "sync"],
            vec!["sensei", "tracker", "sync", "--workspace", "p"],
        ] {
            let cli = Cli::parse_from(&argv);
            match cli.command {
                Some(Commands::Tracker { workspace, .. }) => {
                    assert_eq!(workspace.as_deref(), Some("p"), "{argv:?}")
                }
                _ => panic!("expected Tracker with workspace"),
            }
        }
    }

    #[test]
    fn upgrade_flag_parses_as_all_acp_shortcut() {
        // `sensei --upgrade` (flag form Dev asked for) → no subcommand, flag
        // set → main dispatches upgrade_cmd(None) = all detected assistants.
        let cli = Cli::parse_from(["sensei", "--upgrade"]);
        assert!(cli.upgrade, "--upgrade flag set");
        assert!(cli.command.is_none(), "flag form carries no subcommand");
    }

    #[test]
    fn bare_invocation_has_no_command_and_no_upgrade() {
        // `sensei` alone → help path (command None, upgrade false), never a panic.
        let cli = Cli::parse_from(["sensei"]);
        assert!(cli.command.is_none());
        assert!(!cli.upgrade);
    }

    #[test]
    fn upgrade_targets_assistants_upgrade_endpoint() {
        // The subcommand must POST to the daemon's assistant-upgrade route.
        assert_eq!(UPGRADE_ENDPOINT, "/api/assistants/upgrade");
    }

    #[test]
    fn index_doctor_subcommand_parses_and_dispatches() {
        // `sensei index doctor` → Index { cmd: Doctor }. Unit-level: proves the
        // arg surface parses + routes to the doctor branch without a live daemon.
        let cli = Cli::parse_from(["sensei", "index", "doctor"]);
        match cli.command {
            Some(Commands::Index { cmd: IndexCommands::Doctor }) => {}
            other => panic!("expected Index doctor, got {:?}", other.is_some()),
        }
    }

    #[test]
    fn index_requires_a_subcommand() {
        // Bare `sensei index` must not parse (a subcommand is required), so the
        // command never silently no-ops.
        assert!(Cli::try_parse_from(["sensei", "index"]).is_err());
    }

    #[test]
    fn models_pull_subcommand_parses_the_id() {
        // `sensei models pull gemma2:2b` → Models { Pull { id } } with the id
        // carried through (including the `:` in the model id).
        let cli = Cli::parse_from(["sensei", "models", "pull", "gemma2:2b"]);
        match cli.command {
            Some(Commands::Models { cmd: ModelsCommands::Pull { id } }) => {
                assert_eq!(id, "gemma2:2b");
            }
            other => panic!("expected Models pull, got {:?}", other.is_some()),
        }
    }

    #[test]
    fn models_status_subcommand_parses() {
        let cli = Cli::parse_from(["sensei", "models", "status"]);
        assert!(matches!(cli.command, Some(Commands::Models { cmd: ModelsCommands::Status })));
    }

    #[test]
    fn models_requires_a_subcommand() {
        // Bare `sensei models` must not parse — a subcommand is required.
        assert!(Cli::try_parse_from(["sensei", "models"]).is_err());
    }

    #[test]
    fn builds_subcommands_parse() {
        for (argv, want) in [
            (vec!["sensei", "builds", "status"], "status"),
            (vec!["sensei", "builds", "setup"], "setup"),
            (vec!["sensei", "builds", "link"], "link"),
            (vec!["sensei", "builds", "reclaim"], "reclaim"),
        ] {
            let cli = Cli::parse_from(argv);
            match cli.command {
                Some(Commands::Builds { cmd }) => {
                    let got = match cmd {
                        BuildsCommands::Status => "status",
                        BuildsCommands::Setup => "setup",
                        BuildsCommands::Link => "link",
                        BuildsCommands::Reclaim => "reclaim",
                    };
                    assert_eq!(got, want);
                }
                other => panic!("expected Builds {want}, got {:?}", other.is_some()),
            }
        }
    }

    #[test]
    fn builds_requires_a_subcommand() {
        assert!(Cli::try_parse_from(["sensei", "builds"]).is_err());
    }

    #[test]
    fn builds_status_lines_tally_the_report() {
        let d = serde_json::json!({
            "volume": "/Volumes/Builds",
            "volume_exists": false,
            "workspaces": [
                {"state": {"kind": "linked"}},
                {"state": {"kind": "linked"}},
                {"state": {"kind": "unlinked"}},
            ],
            "node_modules_opted_in": true,
            "node_modules": [{"state": {"kind": "absent"}}],
            "jvm_target_opted_in": false,
            "jvm_targets": [],
            "reclaim_candidates": [{"path": "/Volumes/Builds/x"}],
            "reclaimable_bytes": 2048,
            "keep_days": 2,
        });
        let lines = builds_status_lines(&d);
        assert_eq!(lines[0], "Volume: /Volumes/Builds (missing — run `sensei builds setup`)");
        assert_eq!(lines[1], "Workspaces: 3 (2 linked, 1 unlinked)");
        assert_eq!(lines[2], "node_modules: 1 (opted in), jvm targets: 0 (opted out)");
        assert_eq!(lines[3], "Reclaim: 1 candidate(s), 2048 bytes reclaimable (keep 2 day(s))");
    }

    #[test]
    fn transcript_missing_subcommand_parses() {
        let cli = Cli::parse_from(["sensei", "transcript", "missing"]);
        assert!(matches!(
            cli.command,
            Some(Commands::Transcript { cmd: TranscriptCommands::Missing })
        ));
    }

    #[test]
    fn transcript_export_parses_sessions_missing_and_out() {
        let cli =
            Cli::parse_from(["sensei", "transcript", "export", "s1", "s2", "--out", "x.jsonl"]);
        match cli.command {
            Some(Commands::Transcript {
                cmd: TranscriptCommands::Export { sessions, missing, out },
            }) => {
                assert_eq!(sessions, ["s1", "s2"]);
                assert!(!missing);
                assert_eq!(out.as_deref(), Some("x.jsonl"));
            }
            other => panic!("expected Transcript export, got {:?}", other.is_some()),
        }
        let cli = Cli::parse_from(["sensei", "transcript", "export", "--missing"]);
        assert!(matches!(
            cli.command,
            Some(Commands::Transcript { cmd: TranscriptCommands::Export { missing: true, .. } })
        ));
    }

    #[test]
    fn transcript_requires_a_subcommand() {
        assert!(Cli::try_parse_from(["sensei", "transcript"]).is_err());
    }

    #[test]
    fn export_out_resolves_stdout_file_and_dir() {
        // One session, no --out → stdout.
        assert!(matches!(resolve_export_out(&["s1".to_string()], None), Ok(ExportOut::Stdout)));
        // No sessions at all is a usage error, not a silent no-op.
        assert!(resolve_export_out(&[], None).is_err());
        // Several sessions need a directory to land in.
        assert!(resolve_export_out(&["s1".to_string(), "s2".to_string()], None).is_err());
        let dir = tempfile::tempdir().unwrap();
        // An existing directory takes files however many sessions there are…
        match resolve_export_out(&["s1".to_string()], Some(dir.path().to_str().unwrap())) {
            Ok(ExportOut::Dir(_)) => {}
            other => panic!("expected Dir, got {other:?}"),
        }
        // …while a plain path is a file only for one session.
        let file = dir.path().join("one.jsonl");
        match resolve_export_out(&["s1".to_string()], Some(file.to_str().unwrap())) {
            Ok(ExportOut::File(_)) => {}
            other => panic!("expected File, got {other:?}"),
        }
        assert!(
            resolve_export_out(&["s1".to_string(), "s2".to_string()], Some(file.to_str().unwrap()))
                .is_err()
        );
    }

    #[test]
    fn format_phase_renders_each_kernel_phase_shape() {
        use serde_json::json;
        // Simple tagged phases render as their name.
        assert_eq!(format_phase(&json!({"phase": "queued"})), "queued");
        assert_eq!(format_phase(&json!({"phase": "ready"})), "ready");
        assert_eq!(format_phase(&json!({"phase": "verifying"})), "verifying");
        // Downloading with a known total → percentage.
        assert_eq!(
            format_phase(&json!({"phase": "downloading", "done": 50, "total": 100})),
            "downloading (50%)"
        );
        // Downloading with an unknown total → byte count (no divide-by-zero).
        assert_eq!(
            format_phase(&json!({"phase": "downloading", "done": 42, "total": null})),
            "downloading (42 bytes)"
        );
        // Failed carries the reason.
        assert_eq!(
            format_phase(&json!({"phase": "failed", "error": "disk full"})),
            "failed: disk full"
        );
        // Malformed / missing tag never panics.
        assert_eq!(format_phase(&json!({})), "unknown");
    }

    #[test]
    fn print_models_status_handles_empty_and_populated() {
        // Empty list → the daemon has no catalog (non-embedded build); prints
        // the "no embedded runtime" note (no panic).
        print_models_status(&serde_json::json!({"models": []}));
        // Populated catalog → renders the table (no panic) across phase shapes,
        // including a not-yet-pulled `absent` catalog row.
        print_models_status(&serde_json::json!({"models": [
            {"id": "gemma2:2b", "name": "Gemma 2 2B Instruct", "phase": {"phase": "absent"}},
            {"id": "downloading-one", "name": "DL", "phase": {"phase": "downloading", "done": 1, "total": 4}},
            {"id": "other", "name": "Other", "phase": {"phase": "ready"}},
        ]}));
    }

    #[test]
    fn format_phase_renders_absent_as_its_name() {
        // Catalog rows carry `absent` before any pull; format_phase falls
        // through to the raw phase name — never "unknown", never a panic.
        assert_eq!(format_phase(&serde_json::json!({"phase": "absent"})), "absent");
    }

    #[test]
    fn print_index_doctor_handles_clean_and_drift_reports() {
        // Clean report: zero counts → no panic (renders the clean line).
        print_index_doctor(&serde_json::json!({
            "roots_checked": 3, "roots_present": 3, "roots_absent": 0,
            "orphan_files": 0, "ghost_folders": 0, "nested_standalone": 0,
            "duplicate_name_workspaces": 0, "samples": {}
        }));
        // Drift report with samples → no panic (renders per-class + samples).
        print_index_doctor(&serde_json::json!({
            "roots_checked": 2, "roots_present": 1, "roots_absent": 1,
            "orphan_files": 2, "ghost_folders": 1, "nested_standalone": 0,
            "duplicate_name_workspaces": 0, "merged_workspaces": 1,
            "samples": {
                "orphan_files": ["/a/b.rs", "/a/c.rs"], "ghost_folders": ["/a/gone"],
                "merged_workspaces": ["website (4 repos)"]
            }
        }));
    }

    #[test]
    fn remove_reads_the_daemons_field_and_prints_its_warnings() {
        // The daemon answers `assistants_removed` (config.rs remove_response);
        // the CLI read `acps_removed` and always said nothing was removed. A
        // re-detect failure after the removal is a warning and is printed.
        let (out, err) = remove_report_lines(&serde_json::json!({
            "assistants_removed": ["claude-code"],
            "errors": [],
            "warnings": ["re-detect installs: boom"],
        }));
        assert_eq!(out, vec!["  ✓ Removed claude-code".to_string()]);
        assert_eq!(err, vec!["  ! re-detect installs: boom".to_string()]);
    }

    #[test]
    fn uninstall_parses_flags_and_plan_reflects_tiers() {
        let cli = Cli::parse_from(["sensei", "uninstall"]);
        assert!(matches!(
            cli.command,
            Some(Commands::Uninstall {
                purge_data: false,
                uninstall_prereqs: false,
                keep_assistant_configs: false,
                yes: false,
            })
        ));
        let cli = Cli::parse_from([
            "sensei",
            "uninstall",
            "--purge-data",
            "--uninstall-prereqs",
            "--keep-assistant-configs",
            "-y",
        ]);
        assert!(matches!(
            cli.command,
            Some(Commands::Uninstall {
                purge_data: true,
                uninstall_prereqs: true,
                keep_assistant_configs: true,
                yes: true,
            })
        ));
        let full = uninstall_plan(true, true, false).join("\n");
        assert!(full.contains("Purge sensei data"), "{full}");
        assert!(full.contains("Delete PostgreSQL data directories"), "{full}");
        assert!(full.contains("Restore assistant"), "{full}");
        let bare = uninstall_plan(false, false, true).join("\n");
        assert!(!bare.contains("Purge sensei data"), "{bare}");
        assert!(!bare.contains("Restore assistant"), "{bare}");
        assert!(bare.contains("Keep"), "{bare}");
    }

    #[test]
    fn remove_all_prints_what_went_and_its_warnings() {
        // `sensei remove all` re-detects the installs after the removal
        // (#455 review); a failed re-detect is a warning and is printed.
        let (out, err) = remove_all_report_lines(&serde_json::json!({
            "acps_removed": ["cursor"],
            "skills_removed": 2, "commands_removed": 0, "agents_removed": 0,
            "hooks_removed": true, "plugin_removed": false, "cache_cleared": true,
            "workspaces_cleaned": [],
            "errors": ["plugin dir: busy"],
            "warnings": ["re-detect installs: boom"],
        }));
        assert_eq!(
            out,
            vec![
                "\n--- removed ---".to_string(),
                "  ✓ ACP removed: cursor".to_string(),
                "  ✓ 2 skills removed".to_string(),
                "  ✓ Hooks removed".to_string(),
                "  ✓ Cache cleared".to_string(),
            ]
        );
        assert_eq!(
            err,
            vec!["  ✗ plugin dir: busy".to_string(), "  ! re-detect installs: boom".to_string()]
        );
    }

    #[test]
    fn upgrade_prints_a_landed_reports_warnings_once() {
        // The re-detect warning rides on every report; it is printed once.
        let (out, err) = upgrade_report_lines(&[
            serde_json::json!({"adapter_id": "claude-code", "ok": true,
                "actions": ["upgraded claude-code plugin"], "errors": [],
                "warnings": ["re-detect installs: boom"]}),
            serde_json::json!({"adapter_id": "cursor", "ok": true,
                "actions": [], "errors": [], "warnings": ["re-detect installs: boom"]}),
        ]);
        assert_eq!(
            out,
            vec![
                "  ✓ claude-code — upgraded claude-code plugin".to_string(),
                "  ✓ cursor — ok".to_string(),
            ]
        );
        assert_eq!(err, vec!["  ! re-detect installs: boom".to_string()]);
    }

    #[test]
    fn join_strs_joins_string_arrays_and_ignores_non_arrays() {
        assert_eq!(
            join_strs(&serde_json::json!(["upgraded claude-code plugin"])),
            "upgraded claude-code plugin"
        );
        assert_eq!(join_strs(&serde_json::json!(["a", "b"])), "a; b");
        assert_eq!(join_strs(&serde_json::json!([])), "");
        assert_eq!(join_strs(&serde_json::json!("not an array")), "");
    }

    #[test]
    fn scaffold_subcommand_parses_repository_form() {
        let bare = Cli::parse_from(["sensei", "scaffold"]);
        match bare.command {
            Some(Commands::Scaffold { what, path }) => {
                assert!(what.is_none());
                assert!(path.is_none());
            }
            _ => panic!("expected Scaffold command"),
        }
        let with = Cli::parse_from(["sensei", "scaffold", "--path", "/tmp/x"]);
        match with.command {
            Some(Commands::Scaffold { path, .. }) => assert_eq!(path.as_deref(), Some("/tmp/x")),
            _ => panic!("expected Scaffold command"),
        }
    }

    #[test]
    fn scaffold_feature_subcommand_parses() {
        let cli = Cli::parse_from(["sensei", "scaffold", "feature", "auth"]);
        match cli.command {
            Some(Commands::Scaffold { what: Some(ScaffoldTarget::Feature { name }), .. }) => {
                assert_eq!(name, "auth")
            }
            _ => panic!("expected Scaffold feature command"),
        }
    }

    #[test]
    fn scaffold_baseline_subcommand_parses_kind() {
        let cli = Cli::parse_from(["sensei", "scaffold", "baseline", "--kind", "content"]);
        match cli.command {
            Some(Commands::Scaffold { what: Some(ScaffoldTarget::Baseline { kind }), .. }) => {
                assert_eq!(kind, scaffold::BaselineKind::Content)
            }
            _ => panic!("expected Scaffold baseline command"),
        }
        // default kind = code
        let d = Cli::parse_from(["sensei", "scaffold", "baseline"]);
        match d.command {
            Some(Commands::Scaffold { what: Some(ScaffoldTarget::Baseline { kind }), .. }) => {
                assert_eq!(kind, scaffold::BaselineKind::Code)
            }
            _ => panic!("expected Scaffold baseline command"),
        }
    }

    // ── #70 tarball sibling: senseid beside the sensei executable ──────────

    #[test]
    fn daemon_bin_prefers_path_over_sibling() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("senseid"), "").unwrap();
        assert_eq!(
            super::resolve_daemon_bin(
                Some("/brew/bin/senseid".to_string()),
                Some(dir.path()),
                "senseid"
            ),
            std::path::PathBuf::from("/brew/bin/senseid")
        );
    }

    #[test]
    fn daemon_bin_falls_back_to_sibling_when_path_misses() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("senseid"), "").unwrap();
        assert_eq!(
            super::resolve_daemon_bin(None, Some(dir.path()), "senseid"),
            dir.path().join("senseid")
        );
    }

    #[test]
    fn daemon_bin_is_bare_name_when_no_sibling_exists() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            super::resolve_daemon_bin(None, Some(dir.path()), "senseid"),
            std::path::PathBuf::from("senseid")
        );
        assert_eq!(
            super::resolve_daemon_bin(None, None, "senseid"),
            std::path::PathBuf::from("senseid")
        );
    }
}
