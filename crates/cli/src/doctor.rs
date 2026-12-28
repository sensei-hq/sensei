//! `sensei doctor` — bootstrap diagnostic with a clean, coloured trail.
//!
//! Two information streams collapse into one readable timeline:
//!
//!   * Typed `HealthEvent`s from the bootstrap pipeline → printed as
//!     coloured one-liners (green when something works, red when it
//!     doesn't, yellow when the orchestrator wants the human to do
//!     something).
//!
//!   * `tracing::info!`/`debug!` events from the library — off by default
//!     to keep the timeline scannable. Set `RUST_LOG=sensei_bootstrap=info,sensei_foundation=info`
//!     (or `=debug`/`=trace`) to surface the underlying probes, brew
//!     shell-outs, and per-stage cascade decisions.
//!
//! Exit code: 0 if the terminal payload is Ok, every assistant's capture is
//! healthy and every indexing engine is ready; 1 otherwise.

use owo_colors::{OwoColorize, Stream};
use sensei_bootstrap::{
    self as bootstrap, Component, ComponentStatus, HealthEvent, HealthPayload, HealthStatus,
};
use sensei_foundation::{
    SenseiConfig,
    engines::{self, EngineStatus},
};

const CARGO_PKG_VERSION: &str = env!("CARGO_PKG_VERSION");

// ── Colour helpers ──────────────────────────────────────────────────────────
// Use owo-colors with `if_supports_color(Stream::Stdout, ...)` so the
// palette auto-disables on no-TTY (pipes, CI logs) and respects NO_COLOR.
// Each helper returns a fully-rendered String so callers can compose them
// without fighting the opaque colour wrappers in match arms.

fn green(s: &str) -> String {
    format!("{}", s.if_supports_color(Stream::Stdout, |t| t.green()))
}
fn red(s: &str) -> String {
    format!("{}", s.if_supports_color(Stream::Stdout, |t| t.red()))
}
fn yellow(s: &str) -> String {
    format!("{}", s.if_supports_color(Stream::Stdout, |t| t.yellow()))
}
fn blue(s: &str) -> String {
    format!("{}", s.if_supports_color(Stream::Stdout, |t| t.blue()))
}
fn cyan(s: &str) -> String {
    format!("{}", s.if_supports_color(Stream::Stdout, |t| t.cyan()))
}
fn dim(s: &str) -> String {
    format!("{}", s.if_supports_color(Stream::Stdout, |t| t.dimmed()))
}
fn bold(s: &str) -> String {
    format!("{}", s.if_supports_color(Stream::Stdout, |t| t.bold()))
}

fn verb_for_component(c: &Component) -> &str {
    &c.installing_verb
}

// ── Entry point ─────────────────────────────────────────────────────────────

pub fn run(fix: bool) -> i32 {
    bootstrap::tracing_init::install_console("sensei_bootstrap=warn,sensei_foundation=warn");

    println!("{}", bold(&format!("sensei doctor  {}", dim(&format!("v{CARGO_PKG_VERSION}")))));
    println!(
        "{}",
        dim(
            "Diagnoses your bootstrap dependencies. Set RUST_LOG=sensei_bootstrap=info,sensei_foundation=info"
        )
    );
    println!("{}", dim("for verbose library tracing under each line."));
    println!();

    let terminal: HealthPayload =
        bootstrap::health::check_and_resolve(CARGO_PKG_VERSION, &print_event);

    println!();
    print_terminal(&terminal);

    let capture_pressure = print_capture_section(fix);
    let engines_pressure = print_engines_section(fix);
    let watchdog_pressure = print_watchdog_section();
    let builds_pressure = print_builds_section(fix);
    let auth_pressure = print_auth_section();
    if terminal.status == HealthStatus::Ok
        && capture_pressure == 0
        && engines_pressure == 0
        && watchdog_pressure == 0
        && builds_pressure == 0
        && auth_pressure == 0
    {
        0
    } else {
        1
    }
}

// ── Event printer ───────────────────────────────────────────────────────────

fn print_event(ev: HealthEvent) {
    match ev {
        HealthEvent::Phase { phase } => {
            let label = match phase {
                HealthStatus::Checking => cyan("● checking"),
                HealthStatus::Resolving => yellow("● resolving"),
                HealthStatus::Ok => green("● ok"),
                HealthStatus::NeedsAction => red("● needs action"),
            };
            println!("\n{label}");
        }
        HealthEvent::Component { id, patch } => {
            let status = patch.status;
            let detail = patch.detail.flatten();
            let version = patch.version.flatten();
            let icon_status = match status {
                Some(ComponentStatus::Ready) => green("✓"),
                Some(ComponentStatus::Installing) => yellow("…"),
                Some(ComponentStatus::Failed) => red("✗"),
                Some(ComponentStatus::Pending) | Some(ComponentStatus::Checking) | None => dim("·"),
            };
            let id_col = format!("{:<10}", id);
            let status_word = match status {
                Some(ComponentStatus::Ready) => green("ready"),
                Some(ComponentStatus::Installing) => yellow(bootstrap::installing_verb_for(&id)),
                Some(ComponentStatus::Failed) => red("failed"),
                Some(ComponentStatus::Pending) => dim("pending"),
                Some(ComponentStatus::Checking) => cyan("checking"),
                None => dim("—"),
            };
            let mut tail = String::new();
            if let Some(v) = version.filter(|v| !v.is_empty()) {
                tail.push_str(&dim(&format!(" {v}")));
            }
            if let Some(d) = detail.filter(|d| !d.is_empty()) {
                tail.push_str(&format!(" {}", dim(&d)));
            }
            println!("  {icon_status} {id_col} {status_word}{tail}");
        }
        HealthEvent::Remedy { remedy } => {
            // Per-component remedy emitted during resolve. The final
            // consolidated one is printed by print_terminal at the bottom,
            // so here we just hint that one was proposed.
            println!("  {} {}", yellow("⚠"), dim("remedy proposed — see summary below"));
            let _ = remedy; // we don't print the script per-component
        }
        HealthEvent::Report { payload } => {
            // The first Report is the initial check's verdict — render
            // every component so the user sees green/red per-row right
            // away (the library's check() doesn't emit per-component
            // events; only resolve does).
            for c in &payload.components {
                let (icon, status_word) = match c.status {
                    ComponentStatus::Ready => (green("✓"), green("ready")),
                    ComponentStatus::Installing => (yellow("…"), yellow(verb_for_component(c))),
                    ComponentStatus::Failed => (red("✗"), red("failed")),
                    ComponentStatus::Pending => (dim("·"), dim("pending")),
                    ComponentStatus::Checking => (cyan("·"), cyan("checking")),
                };
                let mut tail = String::new();
                if let Some(v) = c.version.as_deref().filter(|v| !v.is_empty()) {
                    tail.push_str(&dim(&format!("  {v}")));
                }
                if let Some(d) = c.detail.as_deref().filter(|d| !d.is_empty()) {
                    tail.push_str(&format!("  {}", dim(d)));
                }
                println!("  {icon} {:<10} {status_word}{tail}", c.id);
            }
            let label = match payload.status {
                HealthStatus::Ok => green("ok"),
                HealthStatus::NeedsAction => red("needs action"),
                HealthStatus::Checking => cyan("checking"),
                HealthStatus::Resolving => yellow("resolving"),
            };
            println!("  {} {}", blue("⤳"), bold(&label));
        }
    }
}

// ── Capture / Assistants section ────────────────────────────────────────────

/// Render the Capture / Assistants section by querying the daemon. Returns
/// extra exit-code pressure: 1 if any adapter is failing, else 0.
fn print_capture_section(fix: bool) -> i32 {
    let cfg = SenseiConfig::from_env();
    let base = format!("http://127.0.0.1:{}", cfg.daemon_port);
    println!();
    println!("{}", bold("Capture / Assistants"));

    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .expect("build http client");

    let health: serde_json::Value = match client.get(format!("{base}/api/assistants/health")).send()
    {
        Ok(r) => match r.json() {
            Ok(j) => j,
            Err(e) => {
                println!("  {} {}", red("✗"), dim(&format!("bad response: {e}")));
                return 1;
            }
        },
        Err(_) => {
            println!(
                "  {} {}",
                red("✗"),
                dim(
                    "daemon unreachable — cannot verify capture. Is senseid running? `sensei start`"
                )
            );
            return 1;
        }
    };

    let adapters = health["adapters"].as_array().cloned().unwrap_or_default();
    if adapters.is_empty() {
        println!("  {} {}", dim("·"), dim("no configured assistants detected"));
        return 0;
    }

    let mut worst_fail = 0;
    let mut failing_ids: Vec<String> = vec![];
    for a in &adapters {
        let id = a["adapter_id"].as_str().unwrap_or("?");
        let astatus = a["status"].as_str().unwrap_or("unknown");
        let (icon, _) = status_glyph(astatus);
        println!("  {} {}", icon, bold(id));
        for c in a["checks"].as_array().cloned().unwrap_or_default() {
            let cid = c["id"].as_str().unwrap_or("?");
            let cstatus = c["status"].as_str().unwrap_or("unknown");
            let detail = c["detail"].as_str().unwrap_or("");
            let (gi, _) = status_glyph(cstatus);
            println!("    {} {:<12} {}", gi, cid, dim(detail));
        }
        if astatus == "fail" {
            worst_fail = 1;
            failing_ids.push(id.to_string());
        }
    }

    if fix && !failing_ids.is_empty() {
        println!();
        for id in &failing_ids {
            println!("  {} resolving {}…", yellow("…"), id);
            let body = serde_json::json!({ "adapter_id": id });
            match client
                .post(format!("{base}/api/assistants/resolve"))
                .json(&body)
                .send()
                .and_then(|r| r.json::<serde_json::Value>())
            {
                Ok(rep) => {
                    for line in resolve_report_lines(&rep) {
                        println!("{line}");
                    }
                }
                Err(e) => println!("    {} request failed: {}", red("✗"), dim(&e.to_string())),
            }
        }
        println!("{}", dim("Re-run `sensei doctor` to confirm."));
    } else if worst_fail == 1 {
        println!();
        println!(
            "{}",
            dim(
                "Run `sensei doctor --fix` to auto-resolve, or restart your Claude session if only `events` is stale."
            )
        );
    }

    worst_fail
}

/// What `sensei doctor --fix` prints for one `/api/assistants/resolve` report.
fn resolve_report_lines(rep: &serde_json::Value) -> Vec<String> {
    let mut lines = if rep["ok"].as_bool().unwrap_or(false) {
        vec![format!("    {} resolved", green("✓"))]
    } else {
        vec![format!("    {} failed: {}", red("✗"), dim(&rep["errors"].to_string()))]
    };
    for w in rep["warnings"].as_array().into_iter().flatten().filter_map(|w| w.as_str()) {
        lines.push(format!("    ! {w}"));
    }
    lines
}

// ── Watchdog section ────────────────────────────────────────────────────────

/// The window the doctor reads abandonments over.
const WATCHDOG_DAYS: i32 = 7;

/// `/api/tasks/abandoned` as the doctor reads it.
#[derive(serde::Deserialize)]
struct Abandonments {
    days: i32,
    by_day: Vec<AbandonedDay>,
    worst: Vec<AbandonedTask>,
}

#[derive(serde::Deserialize)]
struct AbandonedDay {
    day: String,
    task_kind: String,
    count: i64,
}

#[derive(serde::Deserialize)]
struct AbandonedTask {
    task_kind: String,
    path: String,
    count: i64,
    last_at: String,
}

/// What to show when the watchdog request fails: the daemon's degraded-mode
/// explanation when the body carries it (`reason: "db_unavailable"`), else
/// the status and the body. A bare `503` would read as a connection problem
/// when the database is the cause the daemon already named (#9).
fn watchdog_error_message(status: reqwest::StatusCode, body: &str) -> String {
    #[derive(serde::Deserialize)]
    struct Degraded {
        reason: String,
        message: String,
    }
    if let Ok(d) = serde_json::from_str::<Degraded>(body)
        && d.reason == "db_unavailable"
    {
        return d.message;
    }
    format!("{status}: {body}")
}

/// Render the tasks the watchdog abandoned (#188). An abandonment is a warning,
/// not a failure: it makes "slow" visible before it is "missing". Returns exit
/// pressure 1 only when the daemon could not answer — an unread count is not a
/// clean one.
fn print_watchdog_section() -> i32 {
    let cfg = SenseiConfig::from_env();
    let url =
        format!("http://127.0.0.1:{}/api/tasks/abandoned?days={WATCHDOG_DAYS}", cfg.daemon_port);
    println!();
    println!("{}", bold("Watchdog"));
    let read = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .and_then(|c| c.get(&url).send());
    match read {
        Ok(r) if r.status().is_success() => match r.json::<Abandonments>() {
            Ok(a) => {
                let lines = abandonment_lines(&a);
                let glyph = if a.by_day.is_empty() { green("✓") } else { yellow("⚠") };
                println!("  {} {}", glyph, lines[0]);
                for line in &lines[1..] {
                    println!("    {}", dim(line));
                }
                0
            }
            Err(e) => {
                println!("  {} {}", red("✗"), dim(&format!("cannot read abandonments: {e}")));
                1
            }
        },
        Ok(r) => {
            let status = r.status();
            let body = match r.text() {
                Ok(body) => body,
                Err(e) => {
                    println!("  {} {}", red("✗"), dim(&format!("cannot read abandonments: {e}")));
                    return 1;
                }
            };
            println!(
                "  {} {}",
                red("✗"),
                dim(&format!(
                    "cannot read abandonments: {}",
                    watchdog_error_message(status, &body)
                ))
            );
            1
        }
        Err(e) => {
            println!("  {} {}", red("✗"), dim(&format!("cannot read abandonments: {e}")));
            1
        }
    }
}

/// The watchdog section's lines: a total, one line per day (its kinds in the
/// daemon's order, most first), then the worst offenders by kind and path.
fn abandonment_lines(a: &Abandonments) -> Vec<String> {
    let total: i64 = a.by_day.iter().map(|d| d.count).sum();
    if total == 0 {
        return vec![format!("no task abandoned in the last {} days", a.days)];
    }
    let mut lines = vec![format!("{total} tasks abandoned in the last {} days", a.days)];
    for day in a.by_day.chunk_by(|x, y| x.day == y.day) {
        let count: i64 = day.iter().map(|d| d.count).sum();
        let kinds: Vec<String> =
            day.iter().map(|d| format!("{} {}", d.task_kind, d.count)).collect();
        lines.push(format!("{}  {count}  {}", day[0].day, kinds.join(" · ")));
    }
    lines.push("worst:".to_string());
    for w in &a.worst {
        let path = if w.path.is_empty() { "—" } else { &w.path };
        let day = w.last_at.get(..10).unwrap_or(&w.last_at);
        lines.push(format!("{}× {}  {path}  (last {day})", w.count, w.task_kind));
    }
    lines
}

// ── Indexing engines section ────────────────────────────────────────────────

/// Render the Indexing engines section — the compilers the indexer places call
/// edges with. With `fix`, the engines that are not ready are installed first.
/// The auth section's lines and exit pressure from the daemon's two
/// auth payloads: one line per assistant (mode, drift, each failing
/// check with its detail) and one per router (its configured kind).
/// Pressure 1 when any check fails — a shadowed subscription login —
/// or any assistant's config has drifted from its latest transition.
fn render_auth_lines(
    assistants: &serde_json::Value,
    routers: &serde_json::Value,
) -> (Vec<String>, i32) {
    let mut lines = Vec::new();
    let mut pressure = 0;
    if let Some(list) = assistants["assistants"].as_array() {
        for a in list {
            let id = a["id"].as_str().unwrap_or("?");
            let mode = a["mode"].as_str().unwrap_or("?");
            lines.push(format!("{id}  {mode}"));
            if a["drift"].as_bool() == Some(true) {
                pressure = 1;
                let to = a["last_transition"]["to_mode"].as_str().unwrap_or("?");
                lines.push(format!(
                    "{id}  drift: configured {mode} but the last committed transition went to {to}"
                ));
            }
            if let Some(checks) = a["checks"].as_array() {
                for c in checks {
                    if c["status"].as_str() == Some("fail") {
                        pressure = 1;
                        lines.push(format!(
                            "{id}  ✗ {}: {}",
                            c["label"].as_str().unwrap_or("?"),
                            c["detail"].as_str().unwrap_or("(no detail)")
                        ));
                    }
                }
            }
        }
    }
    if let Some(list) = routers["routers"].as_array() {
        for r in list {
            lines.push(format!(
                "{}  {}",
                r["id"].as_str().unwrap_or("?"),
                r["auth_mode"].as_str().unwrap_or("?")
            ));
        }
    }
    (lines, pressure)
}

/// The Assistant auth section: every surface's credential kind, with
/// shadowed logins and config drift as pressure. Pressure 1 only when
/// the daemon could not answer — an unread state is not a clean one.
fn print_auth_section() -> i32 {
    let cfg = SenseiConfig::from_env();
    let base = format!("http://127.0.0.1:{}", cfg.daemon_port);
    println!();
    println!("{}", bold("Assistant auth"));
    let client =
        reqwest::blocking::Client::builder().timeout(std::time::Duration::from_secs(5)).build();
    let read = |path: &str| -> Result<serde_json::Value, String> {
        let client = client.as_ref().map_err(|e| e.to_string())?;
        let resp = client.get(format!("{base}{path}")).send().map_err(|e| e.to_string())?;
        if resp.status().is_success() {
            resp.json().map_err(|e| e.to_string())
        } else {
            Err(format!("daemon answered {}", resp.status()))
        }
    };
    let pressure = match (read("/api/assistants/auth"), read("/api/gateway/routers")) {
        (Ok(assistants), Ok(routers)) => {
            let (lines, pressure) = render_auth_lines(&assistants, &routers);
            for line in &lines {
                println!("  {line}");
            }
            pressure
        }
        (Err(why), _) | (_, Err(why)) => {
            println!("  {} {}", red("✗"), dim(&format!("cannot read auth state: {why}")));
            1
        }
    };
    // Transcript retention (#54): effective days from the daemon's DB
    // config (or the env mirror the ACP writers read), floored at 45 by
    // the one foundation helper; plus what Claude Code's own settings
    // currently carry, so a provider-side rotation shorter than the
    // analysis horizon is visible instead of silent. Informational.
    let configured = if let Ok(c) = read("/api/config") {
        c["transcripts.retain_days"].as_str().map(str::to_string)
    } else {
        None
    };
    let retain_days = sensei_foundation::config::transcripts_retain_days(
        configured.or_else(|| std::env::var("SENSEI_TRANSCRIPT_RETAIN_DAYS").ok()),
    );
    let claude_note = if let Ok(home) = std::env::var("HOME") {
        let settings = format!("{home}/.claude/settings.json");
        match std::fs::read_to_string(&settings) {
            Ok(text) => match text.find("cleanupPeriodDays") {
                Some(at) => {
                    let digits: String = text[at..]
                        .chars()
                        .skip_while(|c| !c.is_ascii_digit())
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    format!("; claude cleanupPeriodDays: {digits}")
                }
                None => "; claude cleanupPeriodDays: unset".to_string(),
            },
            Err(e) => format!("; claude settings unreadable ({e})"),
        }
    } else {
        "; claude settings unavailable (HOME unset)".to_string()
    };
    println!("  {} transcripts retained ≥{retain_days}d{claude_note}", dim("·"));
    println!("  {} other ACPs: provider-managed rotation; sensei ingests on write", dim("·"));
    pressure
}

/// Returns extra exit-code pressure: 1 if any engine is still not ready.
fn print_engines_section(fix: bool) -> i32 {
    println!();
    println!("{}", bold("Indexing engines"));

    let statuses = if fix {
        let ensured = engines::ensure();
        for engine in &ensured.installed {
            println!("  {} installing {}…", yellow("…"), engine.label());
        }
        for failure in &ensured.failures {
            println!("    {} {}", red("✗"), dim(&failure.to_string()));
        }
        ensured.after
    } else {
        engines::check()
    };

    for status in &statuses {
        if status.is_ready() {
            println!("  {} {:<10} {}", green("✓"), status.engine.label(), green("ready"));
            continue;
        }
        println!("  {} {:<10} {}", red("✗"), status.engine.label(), red("missing"));
        for cause in &status.missing {
            println!("      {}", dim(&cause.to_string()));
        }
    }

    let pressure = engines_pressure(&statuses);
    if pressure != 0 && !fix {
        println!();
        println!("{}", dim("Run `sensei doctor --fix` to install them."));
    }
    pressure
}

// ── Builds volume section ───────────────────────────────────────────────────

/// The builds-volume setup step (#30): report whether the configured
/// volume exists; with `--fix`, offer the one approved creation
/// (explained first, confirmed by the user). Afterwards the daemon
/// links silently and the user opts out per-folder via exclusions —
/// no further prompts.
///
/// A missing volume is a warning, not a failure: declining the
/// volume is a legitimate state (the daemon ticks stay no-ops).
/// Exit pressure 1 only when an approved creation attempt fails.
///
/// Core platform setup landed in sensei-core #51 (v0.29.53): macOS
/// creates a real APFS volume (sudo diskutil, as before); Linux and
/// Windows create a plain directory via foundation `create_root`.
/// Platforms with no setup path keep the warning/skip — never exit
/// pressure — so `doctor --fix` stays healthy everywhere (#88).
pub(crate) fn print_builds_section(fix: bool) -> i32 {
    use sensei_foundation::build_volume;
    print_builds_section_with(
        fix,
        cfg!(any(target_os = "macos", target_os = "linux", target_os = "windows")),
        &build_volume::configured_root(),
    )
}

fn print_builds_section_with(fix: bool, supported: bool, root: &std::path::Path) -> i32 {
    use sensei_foundation::build_volume;

    println!();
    println!("{}", bold("Builds volume"));
    if build_volume::exists(root) {
        println!("  {} {}", green("✓"), dim(&format!("{} ready", root.display())));
        return 0;
    }
    println!("  {} {}", yellow("⚠"), dim(&format!("{} missing", root.display())));
    if !fix {
        println!("{}", dim("    Rust build output stays on the main volume until it exists."));
        if supported {
            println!("{}", dim("    Run `sensei doctor --fix` to create it: a one-time approval,"));
            println!(
                "{}",
                dim("    after which linking is silent (opt out any time via folder exclusions).")
            );
        } else {
            println!("{}", dim("    Builds volume setup is not available on this platform yet."));
        }
        return 0;
    }
    if !supported {
        println!(
            "{}",
            dim("    Skipped — builds volume setup is not available on this platform yet;")
        );
        println!("{}", dim("    build output stays on the main volume."));
        return 0;
    }

    #[cfg(target_os = "macos")]
    {
        print_builds_section_apfs(root)
    }
    #[cfg(not(target_os = "macos"))]
    {
        print_builds_section_dir(root)
    }
}

/// The macOS creation flow: propose the APFS volume (container +
/// free space), confirm, then `sudo diskutil`.
#[cfg(target_os = "macos")]
fn print_builds_section_apfs(root: &std::path::Path) -> i32 {
    use sensei_foundation::build_volume;

    let container = match build_volume::boot_container() {
        Ok(c) => c,
        Err(e) => {
            println!("    {} {}", red("✗"), dim(&e));
            return 1;
        }
    };
    let Some(name) = build_volume::volume_name(root) else {
        println!(
            "    {} {}",
            red("✗"),
            dim(&format!("cannot derive a volume name from {}", root.display()))
        );
        return 1;
    };
    let free_note = match container.free_bytes {
        Some(bytes) => format!(" ({:.1} GB free)", bytes as f64 / 1_000_000_000.0),
        None => String::new(),
    };
    println!(
        "{}",
        dim(&format!(
            "    Creates APFS volume {name} on container {}{}: build output moves",
            container.container, free_note
        ))
    );
    println!("{}", dim("    off the main volume. sudo will ask for your password."));
    if !crate::confirm("Create it now?", false) {
        println!("    {}", dim("skipped — nothing created"));
        return 0;
    }
    match build_volume::create_volume(&container.container, &name) {
        Ok(()) if build_volume::exists(root) => {
            println!("  {} {}", green("✓"), dim(&format!("{} created", root.display())));
            0
        }
        Ok(()) => {
            println!(
                "    {} {}",
                red("✗"),
                dim(&format!("volume created but {} is still not a directory", root.display()))
            );
            1
        }
        Err(e) => {
            println!("    {} {}", red("✗"), dim(&e));
            1
        }
    }
}

/// The non-macOS creation flow (#51/#88): propose the plain
/// directory, confirm, then foundation `create_root` — no volume,
/// no sudo. Same pressure contract as the APFS flow: decline is a
/// skip, a failed creation is pressure 1.
#[cfg(not(target_os = "macos"))]
fn print_builds_section_dir(root: &std::path::Path) -> i32 {
    use sensei_foundation::build_volume;

    println!(
        "{}",
        dim(&format!(
            "    Creates the builds directory {}: build output moves off",
            root.display()
        ))
    );
    println!("{}", dim("    the workspace drives. Delete the directory to undo."));
    if !crate::confirm("Create it now?", false) {
        println!("    {}", dim("skipped — nothing created"));
        return 0;
    }
    match build_volume::create_root(root) {
        Ok(()) if build_volume::exists(root) => {
            println!("  {} {}", green("✓"), dim(&format!("{} created", root.display())));
            0
        }
        Ok(()) => {
            println!(
                "    {} {}",
                red("✗"),
                dim(&format!("created but {} is still not a directory", root.display()))
            );
            1
        }
        Err(e) => {
            println!("    {} {}", red("✗"), dim(&e));
            1
        }
    }
}

/// Exit-code pressure from the engines: 1 if any is not ready, else 0.
fn engines_pressure(statuses: &[EngineStatus]) -> i32 {
    i32::from(statuses.iter().any(|s| !s.is_ready()))
}

/// Map a status string to a coloured glyph.
fn status_glyph(s: &str) -> (String, &'static str) {
    match s {
        "ok" => (green("✓"), "ok"),
        "warn" => (yellow("⚠"), "warn"),
        "fail" => (red("✗"), "fail"),
        _ => (dim("·"), "unknown"),
    }
}

// ── Terminal summary ────────────────────────────────────────────────────────

fn print_terminal(t: &HealthPayload) {
    let bar = "─".repeat(60);
    println!("{}", dim(&bar));
    let header = match t.status {
        HealthStatus::Ok => green("✓ All five components healthy."),
        HealthStatus::NeedsAction => red("✗ One or more components need attention."),
        _ => yellow(&format!("{:?}", t.status)),
    };
    println!("{}", bold(&header));
    println!();

    // Per-component table.
    for c in &t.components {
        let (icon, status_word) = match c.status {
            ComponentStatus::Ready => (green("✓"), green("ready")),
            ComponentStatus::Installing => (yellow("…"), yellow(verb_for_component(c))),
            ComponentStatus::Failed => (red("✗"), red("failed")),
            ComponentStatus::Pending => (dim("·"), dim("pending")),
            ComponentStatus::Checking => (cyan("·"), cyan("checking")),
        };
        let mut tail = String::new();
        if let Some(v) = c.version.as_deref().filter(|v| !v.is_empty()) {
            tail.push_str(&dim(&format!("  {v}")));
        }
        if let Some(d) = c.detail.as_deref().filter(|d| !d.is_empty()) {
            tail.push_str(&format!("  {}", dim(d)));
        }
        println!("  {icon} {:<10} {status_word}{tail}", c.id);
    }

    // Consolidated remedy (if any).
    if let Some(r) = &t.remedy {
        println!();
        println!("{}", bold(&yellow("Remedy")));
        for line in r.message.lines() {
            println!("  {line}");
        }
        println!();
        println!("{}", dim("Run:"));
        for line in r.script.lines() {
            println!("    {}", bold(line));
        }
        println!();
        println!("{}", dim("After running the script above, re-run `sensei doctor` to verify."));
    } else if t.status == HealthStatus::Ok {
        println!();
        println!("{}", dim("Nothing else to do."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The resolve re-detects the installs (#455 review); a failed re-detect
    // rides on the report as a warning and is printed under the verdict.
    #[test]
    fn a_resolve_prints_its_warnings() {
        let lines = resolve_report_lines(&serde_json::json!({
            "adapter_id": "cursor", "ok": true, "actions": [], "errors": [],
            "warnings": ["re-detect installs: boom"],
        }));
        assert_eq!(
            lines,
            vec![
                format!("    {} resolved", green("✓")),
                "    ! re-detect installs: boom".to_string()
            ]
        );
    }
    use sensei_foundation::engines::{Cause, Engine, EngineStatus};

    fn status(engine: Engine, missing: Vec<Cause>) -> EngineStatus {
        EngineStatus { engine, missing }
    }

    /// #9: a degraded 503 body renders as the daemon's message, not the status.
    #[test]
    fn degraded_503_renders_the_daemon_message() {
        let body = r#"{"reason":"db_unavailable","message":"password authentication failed for user \"sensei\""}"#;
        assert_eq!(
            watchdog_error_message(reqwest::StatusCode::SERVICE_UNAVAILABLE, body),
            "password authentication failed for user \"sensei\""
        );
    }

    /// #9: any other body renders as status plus body.
    #[test]
    fn other_bodies_render_as_status_plus_body() {
        let body = r#"{"error":"not found"}"#;
        let msg = watchdog_error_message(reqwest::StatusCode::NOT_FOUND, body);
        assert!(msg.contains("404"), "{msg}");
        assert!(msg.contains(body), "{msg}");
    }

    /// #188: the doctor shows what the watchdog abandoned — a total, the
    /// count per day split by kind, and the worst offenders by kind and path.
    #[test]
    fn abandonments_render_per_day_and_name_the_worst() {
        let body = serde_json::json!({
            "days": 7,
            "by_day": [
                { "day": "2026-10-25", "task_kind": "ingest_capture", "count": 3 },
                { "day": "2026-10-25", "task_kind": "compile_projects", "count": 1 },
                { "day": "2026-10-23", "task_kind": "compute_group_metrics", "count": 2 }
            ],
            "worst": [
                { "task_kind": "ingest_capture", "path": "/t/a.jsonl", "count": 3,
                  "last_at": "2026-10-25T14:02:00Z" },
                { "task_kind": "compute_group_metrics", "path": "", "count": 2,
                  "last_at": "2026-10-23T09:00:00Z" }
            ]
        });
        let lines = abandonment_lines(&serde_json::from_value(body).unwrap());
        assert_eq!(lines[0], "6 tasks abandoned in the last 7 days");
        assert_eq!(lines[1], "2026-10-25  4  ingest_capture 3 · compile_projects 1");
        assert_eq!(lines[2], "2026-10-23  2  compute_group_metrics 2");
        assert_eq!(lines[3], "worst:");
        assert_eq!(lines[4], "3× ingest_capture  /t/a.jsonl  (last 2026-10-25)");
        assert_eq!(lines[5], "2× compute_group_metrics  —  (last 2026-10-23)");
        assert_eq!(lines.len(), 6);
    }

    #[test]
    fn no_abandonment_says_so() {
        let body = serde_json::json!({ "days": 7, "by_day": [], "worst": [] });
        assert_eq!(
            abandonment_lines(&serde_json::from_value(body).unwrap()),
            vec!["no task abandoned in the last 7 days"]
        );
    }

    #[test]
    fn every_engine_ready_adds_no_exit_pressure() {
        let ready = [status(Engine::Rust, vec![]), status(Engine::TypeScript, vec![])];
        assert_eq!(engines_pressure(&ready), 0);
    }

    #[test]
    fn auth_section_renders_shadow_and_drift_as_pressure() {
        let assistants = serde_json::json!({
            "assistants": [
                {
                    "id": "claude-code", "mode": "subscription", "drift": false,
                    "since": "2026-12-15T00:00:00Z", "last_transition": null,
                    "checks": [
                        { "id": "auth.subscription-login", "label": "subscription login detected", "status": "ok", "detail": null },
                        { "id": "auth.shadow", "label": "subscription not shadowed by api key", "status": "fail", "detail": "ANTHROPIC_API_KEY is set in the daemon environment and shadows the subscription login" }
                    ]
                },
                {
                    "id": "muse", "mode": "api_key", "drift": true,
                    "since": "2026-12-10T00:00:00Z",
                    "last_transition": { "from_mode": "api_key", "to_mode": "subscription", "actor": "user" },
                    "checks": []
                }
            ]
        });
        let (lines, pressure) =
            render_auth_lines(&assistants, &serde_json::json!({ "routers": [] }));
        assert_eq!(pressure, 1);
        let joined = lines.join("\n");
        assert!(joined.contains("claude-code"), "{joined}");
        assert!(joined.contains("ANTHROPIC_API_KEY"), "the shadow names its variable: {joined}");
        assert!(joined.contains("drift"), "the drift is named: {joined}");
    }

    #[test]
    fn auth_section_clean_is_no_pressure() {
        let assistants = serde_json::json!({
            "assistants": [
                {
                    "id": "claude-code", "mode": "subscription", "drift": false,
                    "since": null, "last_transition": null,
                    "checks": [
                        { "id": "auth.subscription-login", "label": "subscription login detected", "status": "ok", "detail": null }
                    ]
                }
            ]
        });
        let routers = serde_json::json!({
            "routers": [
                { "id": "anthropic", "auth_mode": "subscription", "configured": true }
            ]
        });
        let (lines, pressure) = render_auth_lines(&assistants, &routers);
        assert_eq!(pressure, 0);
        let joined = lines.join("\n");
        assert!(joined.contains("anthropic"), "{joined}");
        assert!(joined.contains("subscription"), "{joined}");
    }

    // #88: off macOS there is no builds-volume setup to drive (core
    // platform setup is still open there), so a missing root is a
    // warning/skip — like declining the volume — with NO exit pressure,
    // with or without --fix. Before this, the stub error from the core
    // macOS-only functions became pressure 1 and failed the whole
    // doctor run on Windows/Linux.
    #[test]
    fn builds_section_on_unsupported_platform_is_a_warning_not_pressure() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("missing-builds");
        assert_eq!(super::print_builds_section_with(true, false, &root), 0);
        assert_eq!(super::print_builds_section_with(false, false, &root), 0);
    }

    // #51/#88: core platform setup landed, so off macOS --fix drives
    // confirm → create_root (plain directory) instead of skipping.
    // confirm()'s empty-input default is yes, and cargo test stdin
    // is EOF — so this exercises the real creation path on a temp
    // root. (macOS keeps the APFS flow, which needs sudo/diskutil
    // and stays covered by the wrapper gate alone.)
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn builds_section_creates_missing_root_off_macos() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("missing").join("Builds");
        assert_eq!(super::print_builds_section_with(true, true, &root), 0);
        assert!(root.is_dir(), "approved creation made the root");
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn builds_section_failed_creation_is_pressure() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, "x").unwrap();
        let root = blocker.join("Builds");
        assert_eq!(super::print_builds_section_with(true, true, &root), 1);
    }

    #[test]
    fn one_engine_missing_fails_the_doctor() {
        let one_missing =
            [status(Engine::Rust, vec![]), status(Engine::TypeScript, vec![Cause::NodeMissing])];
        assert_eq!(engines_pressure(&one_missing), 1);
        let all_missing = [
            status(Engine::Rust, vec![Cause::RustupMissing]),
            status(Engine::TypeScript, vec![Cause::NodeMissing]),
        ];
        assert_eq!(engines_pressure(&all_missing), 1);
    }
}
