//! PostgresInstallResolver — resolves ComponentId::Postgres via
//! `brew services start` / `brew install` of ONE PostgreSQL major, then
//! `brew install pgvector` (the schema's `vector` extension).
//!
//! Version policy: PostgreSQL 17 is the minimum supported major — not a
//! pin. The resolver prefers, in order:
//!   1. a `postgresql@<N>` (N >= 17) whose brew service is already started
//!      (the server actually serving sensei's port, whatever its major);
//!   2. the newest installed `postgresql@<N>` with N >= 17;
//!   3. a fresh install of the unversioned `postgresql` formula
//!      (Homebrew's latest major — currently 19; there is no
//!      `postgresql@latest`).
//!
//! Install alone leaves the server stopped — every downstream checker
//! (PortChecker, database setup) would then fail — so a start always
//! follows. Both steps are idempotent: brew skips installed formulas
//! (exit 0, "already installed and up-to-date") and treats "already
//! started" as success. Note formula-installed-outcome no longer implies
//! the *running* server can load `vector`: a pgvector bottle built only
//! for newer majors leaves a PG17 server without the extension, which
//! the database step's remedy now names explicitly.

use crate::health::resolver::{ResolveOutcome, Resolver};
use crate::health::resolvers::brew_helpers::{
    BrewError, brew_install_and_start_to_outcome, brew_install_to_outcome, brew_services_start,
    homebrew_install_remedy,
};
use crate::health::types::{ComponentId, Remedy};
use sensei_foundation::util::which_binary;
use std::path::PathBuf;
use std::process::Command;

/// Minimum supported PostgreSQL major. Older majors are never selected.
pub(crate) const MIN_MAJOR: u32 = 17;
/// Rank of the unversioned `postgresql` formula (Homebrew's latest
/// major, currently 19) for candidate ordering, and the major fresh
/// installs track. Bump when Homebrew's latest major moves; explicit
/// installed majors >= [`MIN_MAJOR`] are accepted regardless of rank.
pub(crate) const PREFERRED_MAJOR: u32 = 19;

/// Test-only helper (fresh installs track the unversioned formula);
/// kept for candidate construction in tests.
#[cfg(test)]
pub(crate) fn formula_for_major(major: u32) -> String {
    format!("postgresql@{major}")
}

/// Fresh-install target: the unversioned formula tracks Homebrew's
/// latest major on a box with nothing installed yet.
pub(crate) fn preferred_formula() -> String {
    "postgresql".to_string()
}

const TARGETS: &[ComponentId] = &[ComponentId::Postgres];

/// One selectable PostgreSQL: its brew formula/service name and major.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PgCandidate {
    pub formula: String,
    pub major: u32,
}

impl PgCandidate {
    fn new(formula: String, major: u32) -> Self {
        Self { formula, major }
    }
    fn preferred() -> Self {
        Self::new(preferred_formula(), PREFERRED_MAJOR)
    }
}

/// The major a brew formula name denotes: `postgresql@18` → 18. The
/// unversioned `postgresql` tracks Homebrew's newest major, so it ranks
/// as [`PREFERRED_MAJOR`] (ordering only — its formula name is preserved
/// for service calls). Anything else is not a PostgreSQL formula.
fn major_of_formula(name: &str) -> Option<u32> {
    if name == "postgresql" {
        return Some(PREFERRED_MAJOR);
    }
    let rest = name.strip_prefix("postgresql@")?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    rest.parse().ok()
}

/// Pick the PostgreSQL to bring up: a started major at/above the minimum
/// wins (it is the server holding the port and the data), else the newest
/// installed major at/above the minimum, else the preferred fresh install.
fn choose_candidate(started: Option<PgCandidate>, installed: &[PgCandidate]) -> PgCandidate {
    if let Some(candidate) = started.filter(|c| c.major >= MIN_MAJOR) {
        return candidate;
    }
    installed
        .iter()
        .filter(|c| c.major >= MIN_MAJOR)
        .max_by_key(|c| c.major)
        .cloned()
        .unwrap_or_else(PgCandidate::preferred)
}

/// The started PostgreSQL in `brew services list` output, if any. Lines
/// look like `postgresql@17 started <user> <plist>`; the second token is
/// the status.
fn parse_started_pg(services_list: &str) -> Option<PgCandidate> {
    for line in services_list.lines() {
        let mut tokens = line.split_whitespace();
        let (Some(name), Some(status)) = (tokens.next(), tokens.next()) else {
            continue;
        };
        if status != "started" {
            continue;
        }
        if let Some(major) = major_of_formula(name) {
            return Some(PgCandidate::new(name.to_string(), major));
        }
    }
    None
}

fn brew_prefix() -> Option<PathBuf> {
    let brew = which_binary("brew")?;
    let output = Command::new(brew).arg("--prefix").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let prefix = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!prefix.is_empty()).then(|| PathBuf::from(prefix))
}

/// Installed `postgresql@<N>`/`postgresql` kegs under the brew prefix's
/// `opt/` (an opt symlink exists only for the linked installed version).
/// A keg counts only when its `postgres` server binary is really there.
fn installed_candidates() -> Vec<PgCandidate> {
    let Some(opt_dir) = brew_prefix().map(|p| p.join("opt")) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&opt_dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let major = major_of_formula(&name)?;
            entry
                .path()
                .join("bin")
                .join("postgres")
                .exists()
                .then(|| PgCandidate::new(name, major))
        })
        .collect()
}

/// The started PostgreSQL candidate, if any — exported for the
/// database resolver's state-aware remedy (it needs the major actually
/// serving, not the selection the install resolver would make).
pub(crate) fn started_pg_candidate() -> Option<PgCandidate> {
    let brew = which_binary("brew")?;
    let output = Command::new(brew).args(["services", "list"]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_started_pg(&String::from_utf8_lossy(&output.stdout))
}

fn choose_live_candidate() -> PgCandidate {
    choose_candidate(started_pg_candidate(), &installed_candidates())
}

pub struct PostgresInstallResolver;

impl Resolver for PostgresInstallResolver {
    fn id(&self) -> &'static str {
        "postgres_install"
    }
    fn resolves(&self) -> &'static [ComponentId] {
        TARGETS
    }

    fn resolve(&self, _targets: &[ComponentId]) -> ResolveOutcome {
        let candidate = choose_live_candidate();
        tracing::info!(
            formula = %candidate.formula,
            major = candidate.major,
            "postgres version selection (>=17: started, else newest installed, else fresh preferred)"
        );
        then_install_extensions(resolve_candidate(&candidate), |f| brew_install_to_outcome(f, &[]))
    }

    fn fallback_remedy(&self) -> Remedy {
        postgres_fallback_remedy(&choose_live_candidate(), cfg!(target_os = "linux"))
    }
}

/// The remedy when no Homebrew is available to drive the install. On
/// Linux that is the normal tarball case, and "install Homebrew" is the
/// wrong answer there (#71): point at the distro's PostgreSQL packages.
/// Elsewhere the Homebrew install script remains the path.
fn postgres_no_brew_remedy(linux: bool) -> Remedy {
    if linux {
        Remedy {
            message: format!(
                "PostgreSQL isn't installed yet. Install PostgreSQL {PREFERRED_MAJOR}+ (17 is the minimum) and pgvector with your distro's package manager (e.g. Debian/Ubuntu: postgresql-17 + postgresql-17-pgvector; Fedora/RHEL: postgresql-server + pgvector; Arch: postgresql + pgvector), start the service, and make sure psql/pg_isready are on PATH, then run `sensei doctor --fix` again."
            ),
            script: "sensei doctor --fix".to_string(),
            url: None,
        }
    } else {
        homebrew_install_remedy()
    }
}

/// Bring up the chosen PostgreSQL: start its service when installed, else
/// install it and start the service. A missing brew surfaces the
/// Homebrew-install remedy through the install path.
fn resolve_candidate(candidate: &PgCandidate) -> ResolveOutcome {
    match brew_services_start(&candidate.formula) {
        Ok(()) => ResolveOutcome::Resolved,
        // No Homebrew on Linux: the brew install path below can only
        // answer "install Homebrew" — wrong for a tarball install (#71).
        Err(BrewError::BrewNotFound) if cfg!(target_os = "linux") => {
            ResolveOutcome::NeedsHumanAction(postgres_no_brew_remedy(true))
        }
        Err(_) => brew_install_and_start_to_outcome(&candidate.formula, &[], &candidate.formula),
    }
}

/// Extensions the sensei schema needs that Homebrew ships as their own
/// formulas. No supported PostgreSQL major ships `vector` by itself.
const EXTENSION_FORMULAS: &[&str] = &["pgvector"];

/// Once postgres is up, install each extension formula (idempotent: brew
/// skips an installed one). A cascade that did not bring postgres up keeps
/// its own remedy; the first extension that fails to install returns its.
fn then_install_extensions(
    cascade: ResolveOutcome,
    install: impl Fn(&str) -> ResolveOutcome,
) -> ResolveOutcome {
    if !matches!(cascade, ResolveOutcome::Resolved) {
        return cascade;
    }
    for formula in EXTENSION_FORMULAS {
        if let failed @ ResolveOutcome::NeedsHumanAction(_) = install(formula) {
            return failed;
        }
    }
    ResolveOutcome::Resolved
}

/// Most likely cause of a post-resolve check still failing: a versioned
/// PostgreSQL formula is keg-only, so `pg_isready`/`psql` aren't symlinked
/// onto PATH even after a successful install. Force-link, then restart.
fn postgres_fallback_remedy(candidate: &PgCandidate, linux: bool) -> Remedy {
    if linux {
        // No keg-only formulae on a distro install (#71): the equivalent
        // check is service running + tools on PATH, then re-run doctor.
        return Remedy {
            message: format!(
                "PostgreSQL didn't come up after install. Make sure your distro's PostgreSQL {}+ service is running and psql/pg_isready are on PATH, then run `sensei doctor --fix` again.",
                candidate.major
            ),
            script: "sensei doctor --fix".to_string(),
            url: None,
        };
    }
    Remedy {
        message: format!(
            "PostgreSQL didn't come up after install. The `{}` formula is keg-only, so its CLI tools (psql, pg_isready) need to be force-linked. Run the script below.",
            candidate.formula
        ),
        script: format!(
            "brew link --force --overwrite {} && brew services restart {}",
            candidate.formula, candidate.formula
        ),
        url: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(major: u32) -> PgCandidate {
        PgCandidate::new(formula_for_major(major), major)
    }

    #[test]
    fn id_is_postgres_install() {
        assert_eq!(PostgresInstallResolver.id(), "postgres_install");
    }

    #[test]
    fn resolves_only_postgres() {
        assert_eq!(PostgresInstallResolver.resolves(), &[ComponentId::Postgres]);
    }

    #[test]
    fn does_not_cover_others() {
        let t = PostgresInstallResolver.resolves();
        assert!(!t.contains(&ComponentId::Ollama));
        assert!(!t.contains(&ComponentId::Sensei));
        assert!(!t.contains(&ComponentId::Database));
        assert!(!t.contains(&ComponentId::Daemon));
    }

    #[test]
    fn major_of_formula_parses_versioned_and_rejects_the_rest() {
        assert_eq!(major_of_formula("postgresql@17"), Some(17));
        assert_eq!(major_of_formula("postgresql@18"), Some(18));
        assert_eq!(major_of_formula("postgresql@19"), Some(19));
        // Unversioned tracks the newest major: ranks as the preferred one
        // but keeps its own formula name for service calls.
        assert_eq!(major_of_formula("postgresql"), Some(PREFERRED_MAJOR));
        assert_eq!(major_of_formula("postgresql@x"), None);
        assert_eq!(major_of_formula("postgresql@17beta"), None);
        assert_eq!(major_of_formula("postgresql@"), None);
        assert_eq!(major_of_formula("postgres"), None);
        assert_eq!(major_of_formula("pgvector"), None);
    }

    #[test]
    fn a_started_18_wins_over_an_installed_17() {
        let chosen = choose_candidate(Some(cand(18)), &[cand(17), cand(18)]);
        assert_eq!(chosen, cand(18));
    }

    #[test]
    fn a_started_minimum_17_is_kept_not_upgraded_underneath_its_data() {
        // 17 meets the minimum: the running server (and its datadir) is
        // used as-is; switching majors is the manual remedy's call.
        let chosen = choose_candidate(Some(cand(17)), &[cand(17), cand(18)]);
        assert_eq!(chosen, cand(17));
    }

    #[test]
    fn newest_installed_wins_when_nothing_is_started() {
        assert_eq!(choose_candidate(None, &[cand(17), cand(18)]), cand(18));
        assert_eq!(choose_candidate(None, &[cand(19), cand(17)]), cand(19));
        assert_eq!(choose_candidate(None, &[cand(17)]), cand(17));
    }

    #[test]
    fn below_minimum_is_never_chosen() {
        // A started 16 does not satisfy the minimum; an installed 17 does.
        assert_eq!(choose_candidate(Some(cand(16)), &[cand(17)]), cand(17));
        // Nothing acceptable installed: fresh-install the preferred major.
        assert_eq!(choose_candidate(Some(cand(16)), &[cand(16)]), PgCandidate::preferred());
        assert_eq!(choose_candidate(None, &[]), PgCandidate::preferred());
    }

    #[test]
    fn parse_started_pg_reads_brew_services_list() {
        let list = "Name                 Status     User\n\
                    ollama               started    apex ~/Library/LaunchAgents/sh.brew.ollama.plist\n\
                    postgresql@18        started    apex ~/Library/LaunchAgents/sh.brew.postgresql@18.plist\n\
                    postgresql@17        none       apex\n";
        assert_eq!(parse_started_pg(list), Some(cand(18)));
        assert_eq!(parse_started_pg("postgresql@17 none apex\n"), None);
        assert_eq!(parse_started_pg(""), None);
        let unversioned = parse_started_pg("postgresql started apex ~/x.plist\n");
        assert_eq!(unversioned, Some(PgCandidate::new("postgresql".to_string(), PREFERRED_MAJOR)));
    }

    #[test]
    fn a_running_postgres_then_gets_pgvector_installed() {
        let installed = std::cell::RefCell::new(Vec::new());
        let out = then_install_extensions(ResolveOutcome::Resolved, |f| {
            installed.borrow_mut().push(f.to_string());
            ResolveOutcome::Resolved
        });
        assert!(matches!(out, ResolveOutcome::Resolved));
        assert_eq!(installed.into_inner(), ["pgvector"]);
    }

    #[test]
    fn a_failed_cascade_installs_no_extension_and_keeps_its_remedy() {
        let remedy = Remedy { message: "m".into(), script: "cascade".into(), url: None };
        let out = then_install_extensions(ResolveOutcome::NeedsHumanAction(remedy), |_| {
            panic!("no extension install when postgres did not come up")
        });
        let ResolveOutcome::NeedsHumanAction(r) = out else { panic!("expected a remedy") };
        assert_eq!(r.script, "cascade");
    }

    #[test]
    fn a_failed_pgvector_install_surfaces_its_remedy() {
        let out = then_install_extensions(ResolveOutcome::Resolved, |f| {
            ResolveOutcome::NeedsHumanAction(Remedy {
                message: "m".into(),
                script: format!("brew install {f}"),
                url: None,
            })
        });
        let ResolveOutcome::NeedsHumanAction(r) = out else { panic!("expected a remedy") };
        assert_eq!(r.script, "brew install pgvector");
    }

    #[test]
    fn fallback_remedy_addresses_keg_only_link_for_the_chosen_major() {
        let r = postgres_fallback_remedy(&cand(18), false);
        assert!(r.script.contains("brew link --force"));
        assert!(r.script.contains("postgresql@18"));
        assert!(r.script.contains("brew services restart"));
        assert!(r.message.contains("keg-only"));
    }

    // #71: on Linux without Homebrew, the missing-brew remedy for the
    // Postgres component must point at the distro install, not brew.
    #[test]
    fn no_brew_remedy_on_linux_points_at_distro_postgres() {
        let r = postgres_no_brew_remedy(true);
        assert!(!r.script.contains("brew"), "{}", r.script);
        assert!(!r.message.contains("brew"), "{}", r.message);
        assert_eq!(r.script, "sensei doctor --fix");
        assert!(r.message.contains("distro"), "{}", r.message);
        let mac = postgres_no_brew_remedy(false);
        assert!(mac.script.contains("Homebrew/install"), "{}", mac.script);
    }

    #[test]
    fn fallback_remedy_on_linux_never_suggests_brew_link() {
        let r = postgres_fallback_remedy(&cand(18), true);
        assert_eq!(r.script, "sensei doctor --fix");
        assert!(!r.script.contains("brew"), "{}", r.script);
        assert!(!r.message.contains("brew"), "{}", r.message);
    }
}
