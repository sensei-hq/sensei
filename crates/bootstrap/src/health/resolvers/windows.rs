//! The Windows prerequisites' resolvers (#505): the `sensei-pg` container,
//! winget installs (Ollama, Git for Windows), and the database setup behind a
//! credentials check. Compiled everywhere so every host runs their tests.

use crate::health::checkers::windows::{
    PortSource, Probe, describe, published, unreachable_detail,
};
use crate::health::resolver::{ResolveOutcome, Resolver};
use crate::health::resolvers::db_setup::DatabaseResolver;
use crate::health::types::{ComponentId, Remedy};
use sensei_foundation::config::SenseiConfig;
use sensei_foundation::host_login::HostLoginError;
use sensei_foundation::pg_container::{
    CONTAINER, Runner, State, bind_conflict, engine_cli, restart_args, rm_args, run_args,
    start_args, state,
};
use sensei_foundation::process_util::{TimedOutcome, output_with_timeout};
use std::time::Duration;

/// How long a started container may take to accept connections (`initdb` on
/// first run included).
const READY_WAIT: Duration = Duration::from_secs(60);

/// How long the engine's start command may run: a Podman machine boots a VM.
const ENGINE_START_WAIT: Duration = Duration::from_secs(180);

/// How long a started engine may take to answer `info` after its start
/// command returns.
const ENGINE_WAIT: Duration = Duration::from_secs(30);

/// Creates `sensei-pg` when it is missing, starts it when it is stopped,
/// recreates it (its volume kept) when it is published anywhere but
/// `127.0.0.1:<sensei's port>` (sensei-hq/sensei#2), and restarts it when it
/// runs but Postgres does not answer from the host (its port forward lost).
/// It starts a stopped engine first (#95); installing one is a remedy.
pub struct DockerPostgresResolver {
    pub run: Runner,
    pub probe: Probe,
    pub port: PortSource,
    /// Why the credentials cannot be used, if they cannot ([`credentials_problem`]).
    pub credentials: fn() -> Option<String>,
    /// Creates the container on a host port ([`create_container`]).
    pub create: fn(u16) -> Result<(), String>,
    /// Starts the container engine when it does not answer ([`start_engine`]).
    pub start_engine: fn() -> Result<(), String>,
}

impl Resolver for DockerPostgresResolver {
    fn id(&self) -> &'static str {
        "docker_postgres"
    }
    fn resolves(&self) -> &'static [ComponentId] {
        &[ComponentId::Postgres]
    }

    fn resolve(&self, _targets: &[ComponentId]) -> ResolveOutcome {
        let port = match (self.port)() {
            Ok(port) => port,
            Err(e) => return ResolveOutcome::NeedsHumanAction(port_setting_remedy(&e)),
        };
        let mut current = state(self.run);
        // The engine first (#95): the Podman machine does not start with the
        // OS and stops when the host sleeps, which left Postgres "needing a
        // hand" until the user started Podman themselves.
        if let State::EngineDown(_) = current {
            if let Err(e) = (self.start_engine)() {
                return ResolveOutcome::NeedsHumanAction(start_engine_remedy(&e));
            }
            current = wait_for_engine(self.run, ENGINE_WAIT);
        }
        match current {
            State::Running if published(self.run, port).is_err() => {
                // An engine cannot change a container's ports: remove it and
                // create it again. The volume keeps the data and the password.
                // Not without the credentials to create it again with.
                if let Some(problem) = (self.credentials)() {
                    return ResolveOutcome::NeedsHumanAction(credentials_remedy(&problem));
                }
                if let Err(e) = self.engine(&rm_args()) {
                    return ResolveOutcome::NeedsHumanAction(container_remedy(&e));
                }
                if let Err(e) = (self.create)(port) {
                    return ResolveOutcome::NeedsHumanAction(engine_failed_remedy(port, &e));
                }
            }
            State::Running => {
                if (self.probe)().is_ok() {
                    return ResolveOutcome::Resolved;
                }
                if let Err(e) = self.engine(&restart_args()) {
                    return ResolveOutcome::NeedsHumanAction(container_remedy(&e));
                }
            }
            State::NoDocker(_) => return ResolveOutcome::NeedsHumanAction(install_docker_remedy()),
            State::EngineDown(e) => {
                return ResolveOutcome::NeedsHumanAction(start_engine_remedy(&format!(
                    "it was started but still does not answer: {e}"
                )));
            }
            State::Unknown(_) => {
                return ResolveOutcome::NeedsHumanAction(container_remedy(&describe(&current)));
            }
            State::Stopped => {
                if let Err(e) = self.engine(&start_args()) {
                    return ResolveOutcome::NeedsHumanAction(engine_failed_remedy(port, &e));
                }
            }
            State::Missing => {
                if let Some(problem) = (self.credentials)() {
                    return ResolveOutcome::NeedsHumanAction(credentials_remedy(&problem));
                }
                if let Err(e) = (self.create)(port) {
                    return ResolveOutcome::NeedsHumanAction(engine_failed_remedy(port, &e));
                }
            }
        }
        wait_until_ready(self.run, self.probe, port, READY_WAIT)
    }

    fn fallback_remedy(&self) -> Remedy {
        match (self.port)() {
            Ok(port) => {
                container_remedy(&format!("Postgres is still not answering on port {port}"))
            }
            Err(e) => port_setting_remedy(&e),
        }
    }
}

impl DockerPostgresResolver {
    /// One engine call that must succeed; its error output when it does not.
    fn engine(&self, args: &[String]) -> Result<(), String> {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        match (self.run)(&args) {
            Ok(r) if r.ok => Ok(()),
            Ok(r) => Err(r.stderr),
            Err(e) => Err(e),
        }
    }
}

/// `docker run` with the credentials handed over through the environment
/// (`POSTGRES_USER`/`POSTGRES_PASSWORD` from `PGUSER`/`PGPASSWORD`), so the
/// password is never on a command line. Bounded generously: the first run
/// pulls the image.
pub fn create_container(port: u16) -> Result<(), String> {
    let mut cmd = engine_cli()?;
    cmd.args(run_args(port));
    for (from, to) in [("PGUSER", "POSTGRES_USER"), ("PGPASSWORD", "POSTGRES_PASSWORD")] {
        let value = sensei_foundation::credentials::current(from)?
            .ok_or_else(|| format!("{from} is not set"))?;
        cmd.env(to, value);
    }
    match output_with_timeout(cmd, Duration::from_secs(15 * 60)) {
        TimedOutcome::Done(o) if o.status.success() => Ok(()),
        TimedOutcome::Done(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
        TimedOutcome::TimedOut => Err("docker run timed out after 15 minutes".into()),
        TimedOutcome::Failed(e) => Err(format!("docker: {e}")),
    }
}

/// Poll until Postgres is ready inside the container AND answers from the
/// host, or `limit` passes. Which of the two failed decides the remedy.
fn wait_until_ready(run: Runner, probe: Probe, port: u16, limit: Duration) -> ResolveOutcome {
    let deadline = std::time::Instant::now() + limit;
    loop {
        let inside = (run)(&["exec", CONTAINER, "pg_isready", "--quiet"]).is_ok_and(|r| r.ok);
        let from_host = if inside { probe() } else { Ok(()) };
        match (inside, from_host) {
            (true, Ok(())) => return ResolveOutcome::Resolved,
            (true, Err(e)) if std::time::Instant::now() >= deadline => {
                return ResolveOutcome::NeedsHumanAction(port_forward_remedy(port, &e));
            }
            (false, _) if std::time::Instant::now() >= deadline => {
                return ResolveOutcome::NeedsHumanAction(container_remedy(&format!(
                    "{CONTAINER} did not accept connections within {}s",
                    limit.as_secs()
                )));
            }
            _ => std::thread::sleep(Duration::from_secs(1)),
        }
    }
}

/// The command that starts the container engine installed here: the Podman
/// machine when Podman is installed (its CLI may also answer as `docker`),
/// else Docker Desktop.
fn engine_start_command() -> [&'static str; 3] {
    if sensei_foundation::util::which_binary("podman").is_some() {
        ["podman", "machine", "start"]
    } else {
        ["docker", "desktop", "start"]
    }
}

/// Starts the container engine: the Podman machine when Podman is installed,
/// else Docker Desktop.
pub fn start_engine() -> Result<(), String> {
    let [cli, args @ ..] = engine_start_command();
    let mut cmd = std::process::Command::new(cli);
    cmd.args(args);
    match output_with_timeout(cmd, ENGINE_START_WAIT) {
        TimedOutcome::Done(o) if o.status.success() => Ok(()),
        TimedOutcome::Done(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            Err(if err.is_empty() {
                format!("`{}` failed ({})", args_line(), o.status)
            } else {
                err
            })
        }
        TimedOutcome::TimedOut => {
            Err(format!("`{}` did not finish within {}s", args_line(), ENGINE_START_WAIT.as_secs()))
        }
        TimedOutcome::Failed(e) => Err(format!("{cli}: {e}")),
    }
}

/// The engine start command as one line, for messages and remedies.
fn args_line() -> String {
    engine_start_command().join(" ")
}

/// Poll until the engine answers (anything but [`State::EngineDown`]) or
/// `limit` passes; the last state read either way.
fn wait_for_engine(run: Runner, limit: Duration) -> State {
    let deadline = std::time::Instant::now() + limit;
    loop {
        let current = state(run);
        if !matches!(current, State::EngineDown(_)) || std::time::Instant::now() >= deadline {
            return current;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

pub fn credentials_problem() -> Option<String> {
    match sensei_foundation::credentials::env_file() {
        Some(path) => sensei_foundation::credentials::missing(&path),
        None => Some("no home directory, so ~/.sensei/.env cannot be found".into()),
    }
}

/// Postgres's `DatabaseResolver`, once the credentials it connects with
/// exist. After them it verifies the daemon's host login (#7): `probe`
/// is `fn(&str) -> Result<(), HostLoginError>`-shaped (`host_login_probe`);
/// tests stub it.
pub struct CredentialedDatabaseResolver {
    pub inner: DatabaseResolver,
    pub probe: fn(&str) -> Result<(), HostLoginError>,
}

impl CredentialedDatabaseResolver {
    fn probe_login(&self) -> Result<(), HostLoginError> {
        (self.probe)(&self.inner.db_name)
    }
}

impl Resolver for CredentialedDatabaseResolver {
    fn id(&self) -> &'static str {
        self.inner.id()
    }
    fn resolves(&self) -> &'static [ComponentId] {
        self.inner.resolves()
    }
    fn resolve(&self, targets: &[ComponentId]) -> ResolveOutcome {
        match credentials_problem() {
            Some(problem) => ResolveOutcome::NeedsHumanAction(credentials_remedy(&problem)),
            None => match self.probe_login() {
                Ok(()) => self.inner.resolve(targets),
                Err(HostLoginError::PasswordAuth(msg)) => {
                    ResolveOutcome::NeedsHumanAction(host_login_remedy(msg))
                }
                Err(HostLoginError::Other(msg)) => ResolveOutcome::NeedsHumanAction(Remedy {
                    message: format!("The database host login failed ({msg})."),
                    script: "sensei doctor --fix".to_string(),
                    url: None,
                }),
            },
        }
    }
    fn fallback_remedy(&self) -> Remedy {
        match self.probe_login() {
            Err(HostLoginError::PasswordAuth(msg)) => host_login_remedy(msg),
            _ => self.inner.fallback_remedy(),
        }
    }
}

/// The password-reset remedy for a host-login auth failure: the password is
/// fixed at volume creation, so the role is reset through the trusted
/// in-container path (#7).
fn host_login_remedy(msg: String) -> Remedy {
    Remedy {
        message: format!(
            "The database host login failed ({msg}). The password is fixed when the data volume is first created; reset the role to the PGUSER/PGPASSWORD in ~/.sensei/.env, then run `sensei doctor --fix` again."
        ),
        script: "docker exec -e PGPASSWORD=$env:PGPASSWORD sensei-pg psql -U $env:PGUSER -c \"ALTER ROLE $env:PGUSER WITH PASSWORD '$env:PGPASSWORD'\"".to_string(),
        url: None,
    }
}

/// Installs one winget package, for one component.
pub struct WingetInstallResolver {
    pub id: &'static str,
    pub component: &'static [ComponentId],
    pub package: &'static str,
    pub name: &'static str,
}

impl Resolver for WingetInstallResolver {
    fn id(&self) -> &'static str {
        self.id
    }
    fn resolves(&self) -> &'static [ComponentId] {
        self.component
    }
    fn resolve(&self, _targets: &[ComponentId]) -> ResolveOutcome {
        winget_install(self.package, self.name)
    }
    fn fallback_remedy(&self) -> Remedy {
        winget_remedy(self.package, self.name, "it is installed but not yet answering")
    }
}

/// The sensei component on Windows: installs Git for Windows when its `sh` is
/// what is missing; the sensei binaries themselves come from the release.
pub struct SenseiWindowsResolver;

impl Resolver for SenseiWindowsResolver {
    fn id(&self) -> &'static str {
        "sensei_windows"
    }
    fn resolves(&self) -> &'static [ComponentId] {
        &[ComponentId::Sensei]
    }
    fn resolve(&self, _targets: &[ComponentId]) -> ResolveOutcome {
        if sensei_foundation::util::posix_shell().is_err() {
            return winget_install(GIT_PACKAGE, "Git for Windows");
        }
        ResolveOutcome::NeedsHumanAction(self.fallback_remedy())
    }
    fn fallback_remedy(&self) -> Remedy {
        let cfg = SenseiConfig::from_env();
        Remedy {
            message: format!(
                "The sensei binaries ({}, {}, {}) are not on PATH. Install them from the Windows release and add its folder to PATH.",
                cfg.sensei_binary(),
                cfg.senseid_binary(),
                cfg.sensei_mcp_binary()
            ),
            script: format!("start {}", sensei_foundation::config::RELEASES_LATEST_URL),
            url: Some(sensei_foundation::config::RELEASES_LATEST_URL.into()),
        }
    }
}

pub const GIT_PACKAGE: &str = "Git.Git";
pub const OLLAMA_PACKAGE: &str = "Ollama.Ollama";

fn winget_args(package: &str) -> Vec<String> {
    ["install", "--id", package, "-e", "--accept-source-agreements", "--accept-package-agreements"]
        .map(String::from)
        .into()
}

fn winget_install(package: &str, name: &str) -> ResolveOutcome {
    let mut cmd = match sensei_foundation::util::command_for("winget") {
        Ok(c) => c,
        Err(e) => return ResolveOutcome::NeedsHumanAction(winget_remedy(package, name, &e)),
    };
    cmd.args(winget_args(package));
    match output_with_timeout(cmd, Duration::from_secs(15 * 60)) {
        TimedOutcome::Done(o) if o.status.success() => ResolveOutcome::Resolved,
        TimedOutcome::Done(o) => ResolveOutcome::NeedsHumanAction(winget_remedy(
            package,
            name,
            &format!("winget exited {}: {}", o.status, String::from_utf8_lossy(&o.stdout).trim()),
        )),
        TimedOutcome::TimedOut => ResolveOutcome::NeedsHumanAction(winget_remedy(
            package,
            name,
            "winget did not finish within 15 minutes",
        )),
        TimedOutcome::Failed(e) => {
            ResolveOutcome::NeedsHumanAction(winget_remedy(package, name, &e.to_string()))
        }
    }
}

fn winget_remedy(package: &str, name: &str, detail: &str) -> Remedy {
    Remedy {
        message: format!(
            "Couldn't install {name} automatically ({detail}). Run the script below, then `sensei doctor` again."
        ),
        script: format!("winget {}", winget_args(package).join(" ")),
        url: None,
    }
}

fn install_docker_remedy() -> Remedy {
    Remedy {
        message: "Postgres runs in a container on Windows. Install Docker Desktop, Rancher Desktop or Podman, start it, then run `sensei doctor --fix` again.".into(),
        script: "winget install --id Docker.DockerDesktop -e".into(),
        url: Some("https://docs.docker.com/desktop/setup/install/windows-install/".into()),
    }
}

fn start_engine_remedy(detail: &str) -> Remedy {
    let start = args_line();
    Remedy {
        message: format!(
            "The container engine is not running and sensei could not start it: {detail}. Start it (`{start}`), wait until it reports running, then run `sensei doctor --fix` again."
        ),
        script: start,
        url: None,
    }
}

fn credentials_remedy(problem: &str) -> Remedy {
    Remedy {
        message: format!(
            "{problem}. Put two lines in the file — PGUSER=<a user name> and PGPASSWORD=<a password you choose> — then run `sensei doctor --fix` again. The container is created with these, and sensei connects with them."
        ),
        script: EDIT_ENV_FILE.into(),
        url: None,
    }
}

/// Opens `~/.sensei/.env` for editing, creating its folder first.
const EDIT_ENV_FILE: &str = r#"New-Item -ItemType Directory -Force "$HOME\.sensei" | Out-Null; notepad "$HOME\.sensei\.env""#;

/// Lists what listens on `port`, and which process it is.
fn listener_script(port: u16) -> String {
    format!(
        "Get-NetTCPConnection -LocalPort {port} -State Listen | Select-Object LocalAddress, OwningProcess"
    )
}

fn port_setting_remedy(problem: &str) -> Remedy {
    Remedy {
        message: format!(
            "{problem}. Correct PGPORT in ~/.sensei/.env (or remove it to use sensei's default port), then run `sensei doctor --fix` again."
        ),
        script: EDIT_ENV_FILE.into(),
        url: None,
    }
}

/// An engine call that creates or starts the container failed: a host port
/// another program holds is named, with how to choose another; anything else
/// is the container's own remedy.
fn engine_failed_remedy(port: u16, error: &str) -> Remedy {
    if !bind_conflict(error) {
        return container_remedy(error);
    }
    Remedy {
        message: format!(
            "Port {port} on 127.0.0.1 is taken by another program, so the {CONTAINER} container cannot use it ({error}). Stop that program, or choose a free port for sensei: add PGPORT=<port> to ~/.sensei/.env, then run `sensei doctor --fix` again."
        ),
        script: listener_script(port),
        url: None,
    }
}

fn port_forward_remedy(port: u16, why: &str) -> Remedy {
    Remedy {
        message: format!(
            "{}. Restarting the container did not help. Check that no other program holds port {port} (or choose another for sensei with PGPORT=<port> in ~/.sensei/.env), then restart the container engine (Podman: `podman machine stop`, `podman machine start`, `podman restart {CONTAINER}`; Docker Desktop: restart it) and run `sensei doctor --fix` again.",
            unreachable_detail(port, why)
        ),
        script: listener_script(port),
        url: None,
    }
}

fn container_remedy(detail: &str) -> Remedy {
    Remedy {
        message: format!(
            "The {CONTAINER} Postgres container needs attention: {detail}. Its log usually says why."
        ),
        script: format!("docker logs --tail 50 {CONTAINER}"),
        url: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sensei_foundation::pg_container::Run;

    fn ok(stdout: &str) -> Result<Run, String> {
        Ok(Run { ok: true, stdout: stdout.into(), stderr: String::new() })
    }
    fn fail(stderr: &str) -> Result<Run, String> {
        Ok(Run { ok: false, stdout: String::new(), stderr: stderr.into() })
    }
    /// A resolver on port 55432 with credentials in place, whose creates are
    /// unexpected unless a test says otherwise.
    fn resolver(run: Runner, probe: Probe) -> DockerPostgresResolver {
        DockerPostgresResolver {
            run,
            probe,
            port: || Ok(55432),
            credentials: || None,
            create: |p| panic!("unexpected create on {p}"),
            start_engine: || panic!("unexpected engine start"),
        }
    }
    fn human(o: ResolveOutcome) -> Remedy {
        match o {
            ResolveOutcome::NeedsHumanAction(r) => r,
            ResolveOutcome::Resolved => panic!("expected a remedy"),
        }
    }

    #[test]
    fn the_missing_binaries_remedy_sends_users_to_the_public_releases_page() {
        // The source repo is private; its releases page 404s for users (#538).
        let r = SenseiWindowsResolver.fallback_remedy();
        let expected = "https://github.com/sensei-hq/sensei-releases/releases/latest";
        assert_eq!(r.url.as_deref(), Some(expected));
        assert_eq!(r.script, format!("start {expected}"));
    }

    #[test]
    fn a_running_container_needs_nothing() {
        let r = resolver(
            |a| match a[0] {
                "ps" => ok("sensei-pg\trunning"),
                "port" => ok("127.0.0.1:55432"),
                _ => ok("27"),
            },
            || Ok(()),
        );
        assert!(matches!(r.resolve(&[]), ResolveOutcome::Resolved));
    }

    #[test]
    fn a_stopped_container_is_started_and_waited_for() {
        let r = resolver(
            |a| match a {
                ["ps", ..] => ok("sensei-pg\texited"),
                ["start", "sensei-pg"] => ok("sensei-pg"),
                ["exec", "sensei-pg", "pg_isready", ..] => ok(""),
                ["--version"] | ["info", ..] => ok("27"),
                other => panic!("unexpected docker {other:?}"),
            },
            || Ok(()),
        );
        assert!(matches!(r.resolve(&[]), ResolveOutcome::Resolved));
    }

    #[test]
    fn a_failed_start_is_a_remedy_carrying_dockers_reason() {
        let r = resolver(
            |a| match a[0] {
                "ps" => ok("sensei-pg\texited"),
                "start" => fail("port is already allocated"),
                _ => ok("27"),
            },
            || Ok(()),
        );
        let remedy = human(r.resolve(&[]));
        assert!(remedy.message.contains("port is already allocated"), "{}", remedy.message);
    }

    #[test]
    fn no_docker_asks_for_docker_desktop() {
        let r = resolver(|_| Err("docker not installed".into()), || Ok(()));
        assert!(human(r.resolve(&[])).script.contains("Docker.DockerDesktop"));
    }

    /// #95: a stopped engine (the Podman machine after a reboot or a sleep) is
    /// started, then the container, then Postgres is waited for — no hand.
    #[test]
    fn a_stopped_engine_is_started_then_the_container() {
        static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let r = DockerPostgresResolver {
            start_engine: || {
                STARTED.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            },
            ..resolver(
                |a| match a {
                    ["info"] if !STARTED.load(std::sync::atomic::Ordering::SeqCst) => {
                        fail("Cannot connect to Podman")
                    }
                    ["ps", ..] => ok("sensei-pg\texited"),
                    ["start", "sensei-pg"] => ok("sensei-pg"),
                    ["exec", "sensei-pg", "pg_isready", ..] => ok(""),
                    ["--version"] | ["info"] => ok("5"),
                    other => panic!("unexpected engine call {other:?}"),
                },
                || Ok(()),
            )
        };
        assert!(matches!(r.resolve(&[]), ResolveOutcome::Resolved));
        assert!(STARTED.load(std::sync::atomic::Ordering::SeqCst), "the engine was started");
    }

    /// An engine that cannot be started is a remedy carrying the engine's own
    /// reason, naming the command that starts the engine installed here.
    #[test]
    fn a_failed_engine_start_is_a_remedy_carrying_its_reason() {
        let r = DockerPostgresResolver {
            start_engine: || Err("VM failed to boot".into()),
            ..resolver(|a| if a[0] == "info" { fail("no engine") } else { ok("5") }, || Ok(()))
        };
        let remedy = human(r.resolve(&[]));
        assert!(remedy.message.contains("VM failed to boot"), "{}", remedy.message);
        assert_eq!(remedy.script, engine_start_command().join(" "));
    }

    #[test]
    fn a_container_that_never_answers_is_a_remedy() {
        let o = wait_until_ready(|_| fail("no response"), || Ok(()), 55432, Duration::ZERO);
        assert!(human(o).message.contains("did not accept connections"));
    }

    #[test]
    fn a_running_container_postgres_does_not_answer_from_is_restarted() {
        static PROBES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        static RESTARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let r = DockerPostgresResolver {
            // Silent until the container is restarted, then answering.
            probe: || {
                PROBES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if RESTARTED.load(std::sync::atomic::Ordering::SeqCst) {
                    Ok(())
                } else {
                    Err("127.0.0.1:55432 took the connection but did not answer".into())
                }
            },
            run: |a| match a {
                ["ps", ..] => ok("sensei-pg\trunning"),
                ["port", ..] => ok("127.0.0.1:55432"),
                ["restart", "sensei-pg"] => {
                    RESTARTED.store(true, std::sync::atomic::Ordering::SeqCst);
                    ok("sensei-pg")
                }
                ["exec", "sensei-pg", "pg_isready", ..] => ok(""),
                ["--version"] | ["info"] => ok("27"),
                other => panic!("unexpected engine call {other:?}"),
            },
            ..resolver(|_| unreachable!(), || unreachable!())
        };
        assert!(matches!(r.resolve(&[]), ResolveOutcome::Resolved));
        assert!(RESTARTED.load(std::sync::atomic::Ordering::SeqCst));
        assert!(PROBES.load(std::sync::atomic::Ordering::SeqCst) >= 2);
    }

    #[test]
    fn ready_inside_but_silent_from_the_host_is_a_port_forward_remedy() {
        let o = wait_until_ready(
            |_| ok(""),
            || Err("127.0.0.1:55432 took the connection but did not answer".into()),
            55432,
            Duration::ZERO,
        );
        let remedy = human(o);
        let host = sensei_foundation::config::POSTGRES_HOST;
        assert!(
            remedy.message.contains(&format!("does not answer on {host}:55432")),
            "{}",
            remedy.message
        );
        assert!(remedy.message.contains("PGPORT="), "{}", remedy.message);
        assert!(remedy.message.contains("podman machine stop"), "{}", remedy.message);
        assert!(remedy.script.starts_with("Get-NetTCPConnection -LocalPort 55432"));
    }

    static CREATED_ON: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    static REMOVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    #[test]
    fn a_container_on_another_port_is_recreated_on_sensei_s_keeping_its_volume() {
        let r = DockerPostgresResolver {
            create: |p| {
                assert!(REMOVED.load(std::sync::atomic::Ordering::SeqCst), "removed first");
                CREATED_ON.store(p.into(), std::sync::atomic::Ordering::SeqCst);
                Ok(())
            },
            ..resolver(
                |a| match a {
                    ["ps", ..] => ok("sensei-pg\trunning"),
                    ["port", ..] => ok("0.0.0.0:5432\n[::]:5432"),
                    ["rm", "-f", "sensei-pg"] => {
                        REMOVED.store(true, std::sync::atomic::Ordering::SeqCst);
                        ok("sensei-pg")
                    }
                    ["exec", "sensei-pg", "pg_isready", ..] => ok(""),
                    ["--version"] | ["info"] => ok("27"),
                    other => panic!("unexpected engine call {other:?}"),
                },
                || Ok(()),
            )
        };
        assert!(matches!(r.resolve(&[]), ResolveOutcome::Resolved));
        assert_eq!(CREATED_ON.load(std::sync::atomic::Ordering::SeqCst), 55432);
    }

    #[test]
    fn without_credentials_a_container_on_another_port_is_left_in_place() {
        let r = DockerPostgresResolver {
            credentials: || Some("database credentials missing: set PGPASSWORD".into()),
            ..resolver(
                |a| match a {
                    ["ps", ..] => ok("sensei-pg\trunning"),
                    ["port", ..] => ok("0.0.0.0:5432"),
                    ["--version"] | ["info"] => ok("27"),
                    other => panic!("unexpected engine call {other:?}"),
                },
                || Ok(()),
            )
        };
        let remedy = human(r.resolve(&[]));
        assert!(remedy.message.contains("set PGPASSWORD"), "{}", remedy.message);
    }

    #[test]
    fn a_missing_container_is_created_on_sensei_s_port() {
        static ON: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let r = DockerPostgresResolver {
            create: |p| {
                ON.store(p.into(), std::sync::atomic::Ordering::SeqCst);
                Ok(())
            },
            ..resolver(
                |a| match a {
                    ["ps", ..] => ok(""),
                    ["exec", "sensei-pg", "pg_isready", ..] => ok(""),
                    ["--version"] | ["info"] => ok("27"),
                    other => panic!("unexpected engine call {other:?}"),
                },
                || Ok(()),
            )
        };
        assert!(matches!(r.resolve(&[]), ResolveOutcome::Resolved));
        assert_eq!(ON.load(std::sync::atomic::Ordering::SeqCst), 55432);
    }

    #[test]
    fn a_taken_port_names_it_and_how_to_choose_another() {
        let r = DockerPostgresResolver {
            create: |_| Err("Bind for 127.0.0.1:55432 failed: port is already allocated".into()),
            ..resolver(
                |a| match a {
                    ["ps", ..] => ok(""),
                    ["--version"] | ["info"] => ok("27"),
                    other => panic!("unexpected engine call {other:?}"),
                },
                || Ok(()),
            )
        };
        let remedy = human(r.resolve(&[]));
        assert!(remedy.message.contains("Port 55432"), "{}", remedy.message);
        assert!(remedy.message.contains("PGPORT="), "{}", remedy.message);
        assert!(remedy.message.contains("port is already allocated"), "{}", remedy.message);
        assert!(
            remedy.script.starts_with("Get-NetTCPConnection -LocalPort 55432"),
            "{}",
            remedy.script
        );
    }

    #[test]
    fn a_bad_pgport_is_a_remedy_naming_it_and_the_file() {
        let r = DockerPostgresResolver {
            port: || Err("PGPORT=abc is not a port number (1-65535)".into()),
            ..resolver(|_| panic!("no engine call with no port"), || Ok(()))
        };
        let remedy = human(r.resolve(&[]));
        assert!(remedy.message.contains("PGPORT=abc is not a port number"), "{}", remedy.message);
        assert!(remedy.message.contains(".sensei"), "{}", remedy.message);
    }

    #[test]
    fn winget_installs_by_exact_id_without_prompts() {
        assert_eq!(
            winget_args("Ollama.Ollama"),
            [
                "install",
                "--id",
                "Ollama.Ollama",
                "-e",
                "--accept-source-agreements",
                "--accept-package-agreements"
            ]
        );
        assert!(
            winget_remedy(GIT_PACKAGE, "Git for Windows", "x")
                .script
                .starts_with("winget install --id Git.Git -e")
        );
    }

    #[test]
    fn the_credentials_remedy_names_both_keys_and_holds_no_password() {
        let r = credentials_remedy(
            "database credentials missing: set PGPASSWORD in C:\\Users\\a\\.sensei\\.env",
        );
        assert!(r.message.contains("PGUSER=") && r.message.contains("PGPASSWORD="));
        assert!(r.script.contains(r"\.sensei\.env"));
        assert!(!r.script.contains("PGPASSWORD"), "the script opens the file; it sets no value");
    }
}
