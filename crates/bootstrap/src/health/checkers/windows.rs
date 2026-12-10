//! The Windows prerequisites' checkers (#505): the `sensei-pg` container, the
//! database credentials in `~/.sensei/.env`, and Git for Windows' `sh`.
//! Compiled everywhere so every host runs their tests.

use crate::health::checker::{CheckOutcome, Checker};
use sensei_foundation::host_login::{HostLoginError, host_login_probe};
use sensei_foundation::pg_container::{CONTAINER, Runner, State, state};
use std::path::PathBuf;

/// Whether Postgres answers where the daemon connects
/// ([`sensei_foundation::pg_container::reachable_from_host`] in production).
pub type Probe = fn() -> Result<(), String>;

/// sensei's Postgres port ([`sensei_foundation::config::postgres_port`] in
/// production): `PGPORT`, else 55432 on Windows (sensei-hq/sensei#2).
pub type PortSource = fn() -> Result<u16, String>;

/// The container engine, the `sensei-pg` container running, and Postgres
/// answering from the host — a running container whose published port is not
/// forwarded leaves the daemon waiting on a connection that never answers.
pub struct DockerPostgresChecker {
    pub run: Runner,
    pub probe: Probe,
    pub port: PortSource,
}

impl Checker for DockerPostgresChecker {
    fn check(&self) -> CheckOutcome {
        match state(self.run) {
            State::Running => {
                let port = match (self.port)() {
                    Ok(port) => port,
                    Err(e) => return CheckOutcome::failed(e),
                };
                if let Err(e) = published(self.run, port) {
                    return CheckOutcome::failed(e);
                }
                match (self.probe)() {
                    Ok(()) => CheckOutcome::ready_no_version(),
                    Err(e) => CheckOutcome::failed(unreachable_detail(port, &e)),
                }
            }
            other => CheckOutcome::failed(describe(&other)),
        }
    }
}

pub(crate) fn unreachable_detail(port: u16, why: &str) -> String {
    use sensei_foundation::config::POSTGRES_HOST;
    format!(
        "container {CONTAINER} is running, but Postgres does not answer on {POSTGRES_HOST}:{port} ({why})"
    )
}

/// Whether the container is published on `127.0.0.1:<port>` and nowhere else;
/// the error says where it is published instead.
pub(crate) fn published(run: Runner, port: u16) -> Result<(), String> {
    use sensei_foundation::pg_container::{port_args, published_as};
    let args = port_args();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let at = match run(&args) {
        Ok(r) if r.ok && published_as(&r.stdout, port) => return Ok(()),
        Ok(r) if r.ok && !r.stdout.trim().is_empty() => {
            r.stdout.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(", ")
        }
        // `port` exits non-zero when nothing is published.
        Ok(_) => "no host port".to_string(),
        Err(e) => return Err(e),
    };
    Err(format!("container {CONTAINER} is published on {at}, not 127.0.0.1:{port}"))
}

/// What a state that is not `Running` means to a person.
pub(crate) fn describe(state: &State) -> String {
    match state {
        State::Running => format!("container {CONTAINER} is running"),
        State::NoDocker(e) => format!("no container engine is installed ({e})"),
        State::EngineDown(e) => format!("the container engine is not running ({e})"),
        State::Missing => format!("container {CONTAINER} does not exist"),
        State::Stopped => format!("container {CONTAINER} is stopped"),
        State::Unknown(e) => format!("the container engine could not report on {CONTAINER}: {e}"),
    }
}

/// The daemon's host login: TCP to the published port with the environment
/// credentials (`select 1`). Fails where the container's trusted checks pass
/// but the password no longer matches `~/.sensei/.env` (#7).
pub struct HostLoginChecker {
    pub db_name: String,
    pub probe: fn(&str) -> Result<(), HostLoginError>,
}

impl HostLoginChecker {
    pub fn new(db_name: String) -> Self {
        Self { db_name, probe: host_login_probe }
    }
}

impl Checker for HostLoginChecker {
    fn check(&self) -> CheckOutcome {
        match (self.probe)(&self.db_name) {
            Ok(()) => CheckOutcome::ready_no_version(),
            Err(HostLoginError::PasswordAuth(msg)) => CheckOutcome::failed(format!(
                "the database host login was rejected ({msg}); the password is fixed when the data volume is first created — sensei doctor --fix shows the reset."
            )),
            Err(HostLoginError::Other(msg)) => {
                CheckOutcome::failed(format!("the database host login failed ({msg})"))
            }
        }
    }
}

/// `PGUSER` and `PGPASSWORD`, from the environment or `~/.sensei/.env`.
pub struct CredentialsChecker {
    pub env_file: Option<PathBuf>,
}

impl Checker for CredentialsChecker {
    fn check(&self) -> CheckOutcome {
        let Some(path) = &self.env_file else {
            return CheckOutcome::failed("no home directory, so ~/.sensei/.env cannot be found");
        };
        match sensei_foundation::credentials::missing(path) {
            None => CheckOutcome::ready_no_version(),
            Some(problem) => CheckOutcome::failed(problem),
        }
    }
}

/// The POSIX `sh` sensei's hooks run under: Git for Windows' on Windows.
pub struct PosixShellChecker;

impl Checker for PosixShellChecker {
    fn check(&self) -> CheckOutcome {
        match sensei_foundation::util::posix_shell() {
            Ok(_) => CheckOutcome::ready_no_version(),
            Err(e) => CheckOutcome::failed(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::types::ComponentStatus;
    use sensei_foundation::pg_container::Run;

    fn ok(stdout: &str) -> Result<Run, String> {
        Ok(Run { ok: true, stdout: stdout.into(), stderr: String::new() })
    }

    #[test]
    fn a_running_container_is_ready() {
        let c = DockerPostgresChecker {
            port: || Ok(55432),
            probe: || Ok(()),
            run: |a| match a[0] {
                "ps" => ok("sensei-pg\trunning"),
                "port" => ok("127.0.0.1:55432"),
                _ => ok("27"),
            },
        };
        assert!(matches!(c.check().status, ComponentStatus::Ready));
    }

    #[test]
    fn a_running_container_postgres_does_not_answer_from_fails_naming_the_address() {
        let c = DockerPostgresChecker {
            port: || Ok(55432),
            probe: || Err("127.0.0.1:55432 took the connection but did not answer".into()),
            run: |a| match a[0] {
                "ps" => ok("sensei-pg\trunning"),
                "port" => ok("127.0.0.1:55432"),
                _ => ok("27"),
            },
        };
        let o = c.check();
        assert!(matches!(o.status, ComponentStatus::Failed));
        // The address is the platform's POSTGRES_HOST: 127.0.0.1 on Windows, localhost elsewhere.
        let host = sensei_foundation::config::POSTGRES_HOST;
        assert_eq!(
            o.detail.as_deref(),
            Some(
                format!(
                    "container sensei-pg is running, but Postgres does not answer on {host}:55432 \
                     (127.0.0.1:55432 took the connection but did not answer)"
                )
                .as_str()
            )
        );
    }

    #[test]
    fn a_running_container_on_another_port_fails_naming_where_it_is() {
        let c = DockerPostgresChecker {
            port: || Ok(55432),
            probe: || Ok(()),
            run: |a| match a[0] {
                "ps" => ok("sensei-pg\trunning"),
                "port" => ok("0.0.0.0:5432\n[::]:5432"),
                _ => ok("27"),
            },
        };
        let o = c.check();
        assert!(matches!(o.status, ComponentStatus::Failed));
        assert_eq!(
            o.detail.as_deref(),
            Some(
                "container sensei-pg is published on 0.0.0.0:5432, [::]:5432, not 127.0.0.1:55432"
            )
        );
    }

    #[test]
    fn a_running_container_published_on_no_port_fails() {
        let c = DockerPostgresChecker {
            port: || Ok(55432),
            probe: || Ok(()),
            run: |a| match a[0] {
                "ps" => ok("sensei-pg\trunning"),
                "port" => Ok(Run {
                    ok: false,
                    stdout: String::new(),
                    stderr: "no public port '5432/tcp' published for sensei-pg".into(),
                }),
                _ => ok("27"),
            },
        };
        assert_eq!(
            c.check().detail.as_deref(),
            Some("container sensei-pg is published on no host port, not 127.0.0.1:55432")
        );
    }

    #[test]
    fn a_bad_pgport_fails_naming_it() {
        let c = DockerPostgresChecker {
            port: || Err("PGPORT=abc is not a port number (1-65535)".into()),
            probe: || Ok(()),
            run: |a| if a[0] == "ps" { ok("sensei-pg\trunning") } else { ok("27") },
        };
        assert_eq!(c.check().detail.as_deref(), Some("PGPORT=abc is not a port number (1-65535)"));
    }

    #[test]
    fn a_stopped_container_fails_naming_it() {
        let c = DockerPostgresChecker {
            port: || Ok(55432),
            probe: || Ok(()),
            run: |a| if a[0] == "ps" { ok("sensei-pg\texited") } else { ok("27") },
        };
        let o = c.check();
        assert!(matches!(o.status, ComponentStatus::Failed));
        assert_eq!(o.detail.as_deref(), Some("container sensei-pg is stopped"));
    }

    #[test]
    fn docker_down_fails_on_docker_not_the_container() {
        let c = DockerPostgresChecker {
            port: || Ok(55432),
            probe: || Ok(()),
            run: |a| match a[0] {
                "info" => {
                    Ok(Run { ok: false, stdout: String::new(), stderr: "pipe not found".into() })
                }
                "ps" => ok("sensei-pg\trunning"),
                _ => ok("27"),
            },
        };
        let o = c.check();
        assert!(matches!(o.status, ComponentStatus::Failed));
        assert!(o.detail.unwrap().starts_with("the container engine is not running"));
    }

    #[test]
    fn no_docker_fails_naming_docker() {
        let c = DockerPostgresChecker {
            port: || Ok(55432),
            probe: || Ok(()),
            run: |_| Err("neither docker nor podman is installed".into()),
        };
        assert_eq!(
            c.check().detail.as_deref(),
            Some("no container engine is installed (neither docker nor podman is installed)")
        );
    }

    // #7: a wrong-password host login fails naming Postgres's error.
    #[test]
    fn host_login_password_auth_fails_naming_pg() {
        let c = HostLoginChecker {
            db_name: "sensei_test".into(),
            probe: |_| {
                Err(HostLoginError::PasswordAuth(
                    "password authentication failed for user \"sensei\"".into(),
                ))
            },
        };
        let o = c.check();
        assert!(matches!(o.status, ComponentStatus::Failed));
        assert!(o.detail.unwrap().contains("password authentication failed"));
    }

    #[test]
    fn host_login_other_fails_raw() {
        let c = HostLoginChecker {
            db_name: "sensei_test".into(),
            probe: |_| Err(HostLoginError::Other("connection refused".into())),
        };
        let o = c.check();
        assert!(matches!(o.status, ComponentStatus::Failed));
        assert!(o.detail.unwrap().contains("connection refused"));
    }

    #[test]
    fn host_login_ready() {
        let c = HostLoginChecker { db_name: "sensei_test".into(), probe: |_| Ok(()) };
        assert!(matches!(c.check().status, ComponentStatus::Ready));
    }

    #[test]
    fn credentials_in_the_file_are_ready() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".env");
        std::fs::write(&path, "PGUSER=sensei\nPGPASSWORD=s3cret\n").unwrap();
        let o = CredentialsChecker { env_file: Some(path) }.check();
        assert!(matches!(o.status, ComponentStatus::Ready), "{:?}", o.detail);
    }

    #[test]
    fn a_malformed_file_fails_without_showing_its_contents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(".env");
        std::fs::write(&path, "PGUSER=sensei\ns3cret\n").unwrap();
        let o = CredentialsChecker { env_file: Some(path) }.check();
        assert!(matches!(o.status, ComponentStatus::Failed));
        let detail = o.detail.unwrap();
        assert!(detail.contains("line 2"), "{detail}");
        assert!(!detail.contains("s3cret"), "{detail}");
    }

    #[test]
    fn no_home_directory_fails() {
        let o = CredentialsChecker { env_file: None }.check();
        assert!(matches!(o.status, ComponentStatus::Failed));
    }

    #[cfg(unix)]
    #[test]
    fn sh_is_found_on_unix() {
        assert!(matches!(PosixShellChecker.check().status, ComponentStatus::Ready));
    }
}
