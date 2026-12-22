//! Platform implementations of PlatformProvider, and the probes they share.

pub mod macos;
pub mod windows;

use crate::health::checker::Checker;
use crate::health::checkers::port::PortChecker;
use std::time::Duration;

// Port-checker timeouts are sized for the resolve-phase re-check.
// `brew services start postgresql@<major>` takes 1-5s before the port
// is bound; `senseid start` daemonizes and binds within 1-2s.
// The initial check (retry=false) uses a 400ms single-attempt probe
// so closed ports report failed in ~ms instead of paying the full
// patient deadline (which used to add 13s of wasted wall time).
pub(crate) const POSTGRES_PORT_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const OLLAMA_PORT_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const DAEMON_PORT_TIMEOUT: Duration = Duration::from_secs(3);

/// The probe of sensei's Postgres port ([`sensei_foundation::config::postgres_port`]).
pub(crate) fn postgres_port_checker(retry: bool) -> Box<dyn Checker> {
    postgres_checker_for(sensei_foundation::config::postgres_port(), retry)
}

/// [`port`] on `port`, or a check that fails with why there is no port.
fn postgres_checker_for(postgres: Result<u16, String>, retry: bool) -> Box<dyn Checker> {
    match postgres {
        Ok(p) => port("postgres", p, retry, POSTGRES_PORT_TIMEOUT),
        Err(e) => Box::new(NoPort(e)),
    }
}

/// A port check that cannot run: why there is no port is its failure.
struct NoPort(String);

impl Checker for NoPort {
    fn check(&self) -> crate::health::checker::CheckOutcome {
        crate::health::checker::CheckOutcome::failed(self.0.clone())
    }
}

/// A port probe: a quick single attempt on the initial check, a patient one
/// on the post-resolver re-check (`retry`).
pub(crate) fn port(
    label: &'static str,
    port: u16,
    retry: bool,
    recheck_timeout: Duration,
) -> Box<dyn Checker> {
    if retry {
        Box::new(PortChecker::with_timeout(label, port, recheck_timeout))
    } else {
        Box::new(PortChecker::new(label, port))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::types::ComponentStatus;

    #[test]
    fn a_bad_pgport_fails_the_postgres_port_check_naming_it() {
        let o =
            postgres_checker_for(Err("PGPORT=abc is not a port number (1-65535)".into()), false)
                .check();
        assert!(matches!(o.status, ComponentStatus::Failed));
        assert_eq!(o.detail.as_deref(), Some("PGPORT=abc is not a port number (1-65535)"));
    }
}
