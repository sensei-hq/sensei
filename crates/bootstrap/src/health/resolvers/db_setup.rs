//! DatabaseResolver — create the sensei database, install pgvector, deploy
//! the schema via dbd-core. Restored to call into the `database` module after
//! the previous version shipped a phantom `sensei db:create` CLI subcommand
//! that doesn't exist (lost when `_legacy/database.rs` was deleted).

use crate::health::resolver::{ResolveOutcome, Resolver};
use crate::health::resolvers::postgres_install::{
    MIN_MAJOR, PREFERRED_MAJOR, PgCandidate, preferred_formula, started_pg_candidate,
};
use crate::health::types::{ComponentId, Remedy};
use sensei_foundation::database;

/// Bootstrap crate's Cargo.toml version. The `make bump` flow keeps this in
/// sync with the workspace `VERSION` file, so it matches the running app.
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct DatabaseResolver {
    pub db_name: String,
}

impl Resolver for DatabaseResolver {
    fn id(&self) -> &'static str {
        "db_setup"
    }
    fn resolves(&self) -> &'static [ComponentId] {
        &[ComponentId::Database]
    }

    fn resolve(&self, _targets: &[ComponentId]) -> ResolveOutcome {
        match database::setup(&self.db_name, APP_VERSION) {
            Ok(()) => ResolveOutcome::Resolved,
            Err(e) => ResolveOutcome::NeedsHumanAction(db_failed_remedy(
                &self.db_name,
                e,
                db_platform(),
                started_pg_candidate().as_ref(),
            )),
        }
    }

    fn fallback_remedy(&self) -> Remedy {
        db_failed_remedy(
            &self.db_name,
            "post-resolve check still failing".to_string(),
            db_platform(),
            started_pg_candidate().as_ref(),
        )
    }
}

/// Which OS's remedy dialect applies (#71). A parameter (not cfg! inline)
/// so every branch is testable on every platform: Linux installs have no
/// Homebrew to point at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DbPlatform {
    Windows,
    Linux,
    Macos,
}

fn db_platform() -> DbPlatform {
    if cfg!(windows) {
        DbPlatform::Windows
    } else if cfg!(target_os = "linux") {
        DbPlatform::Linux
    } else {
        DbPlatform::Macos
    }
}

/// `running` is the PostgreSQL actually serving (started candidate),
/// when detection found one — the pgvector remedy is state-aware on it.
fn db_failed_remedy(
    db_name: &str,
    detail: String,
    platform: DbPlatform,
    running: Option<&PgCandidate>,
) -> Remedy {
    // Password-auth failure (checked first: a deploy-wrapped auth error still
    // lands here) points at the host login (#7), never at database creation.
    if detail.contains("password authentication failed") {
        return Remedy {
            message: format!(
                "The database setup could not log in from the host ({detail}). The password is fixed when the data volume is first created; reset the role to the PGUSER/PGPASSWORD in ~/.sensei/.env, then run `sensei doctor --fix` again."
            ),
            script: host_login_reset_script(),
            url: None,
        };
    }
    // The "X not installed" message comes from `sensei_foundation::util::command_for`
    // and means the resolver couldn't find one of psql / createdb /
    // pg_isready in PATH or the EXTRA_BIN_DIRS fallback (Homebrew
    // prefixes + keg-only postgres subdirs). In that case the existing
    // `createdb` remedy is actively misleading — the daemon's environment can't
    // see postgres binaries, but the user's shell almost certainly
    // can, so they run `createdb`, it succeeds, and the resolver still
    // fails on the next pass. Surface the actual root cause and a
    // remedy that fixes it (link the keg-only formula, or install
    // postgres if it's genuinely missing).
    if detail.contains(" not installed") {
        // Linux tarball installs have no Homebrew (#71): point at the
        // distro's packages and a doctor re-run, never at brew.
        if platform == DbPlatform::Linux {
            return Remedy {
                message: format!(
                    "Postgres CLI tools are not visible to the daemon ({detail}). Install PostgreSQL {PREFERRED_MAJOR}+ (17 is the minimum) and pgvector with your distro's package manager (e.g. Debian/Ubuntu: postgresql-17 + postgresql-17-pgvector, or your release's postgresql + postgresql-vector packages; Fedora/RHEL: postgresql-server + pgvector; Arch: postgresql + pgvector), start the PostgreSQL service, and make sure psql/createdb are on PATH. Then run `sensei doctor --fix` again."
                ),
                script: "sensei doctor --fix".to_string(),
                url: None,
            };
        }
        let preferred = preferred_formula();
        return Remedy {
            message: format!(
                "Postgres CLI tools are not visible to the daemon ({detail}). Install PostgreSQL {PREFERRED_MAJOR}+ (17 is the minimum) or, if you already have a keg-only version, link it (e.g. `brew link --force {preferred}`) so psql/createdb land in /opt/homebrew/bin."
            ),
            script: format!("brew install {preferred} && brew link --force {preferred}"),
            url: None,
        };
    }
    // Postgres is up but the server cannot load `vector`. Two shapes: the
    // pgvector formula was never installed, or it was installed but its
    // bottle has no build for the running server's major (current
    // pgvector bottles cover 18/19 only, so a PG17 server stays broken
    // through any number of `brew install pgvector` retries — it exits 0
    // "already installed" and changes nothing). The remedy is state-aware
    // on the detected running major: switch only when it is behind the
    // preferred latest, and stop only that detected service.
    if detail.contains("vector.control") || detail.contains("extension \"vector\" is not available")
    {
        // Linux: distro pgvector package matching the server major, then
        // a doctor re-run — no Homebrew to drive the switch with (#71).
        if platform == DbPlatform::Linux {
            return Remedy {
                message: format!(
                    "PostgreSQL is running but the pgvector extension is not available to it ({detail}). Install your distro's pgvector package built for the running PostgreSQL major (17 is the minimum supported — align the server first if yours is older), restart PostgreSQL, then run `sensei doctor --fix` again. If the old data directory holds data you need, migrate it first (pg_upgrade or dump/restore) — nothing here touches it."
                ),
                script: "sensei doctor --fix".to_string(),
                url: None,
            };
        }
        return Remedy {
            message: format!(
                "PostgreSQL is running but the pgvector extension is not available to it ({detail}). The installed pgvector build may have no library for the running server's major. Align PostgreSQL and pgvector on the latest supported major ({MIN_MAJOR} is the minimum supported) with the script below — it installs pgvector, stops only the detected older service if one is running, and starts the aligned one. If the old data directory holds data you need, migrate it first (pg_upgrade or dump/restore) — the script leaves it untouched. Then re-run the health check."
            ),
            script: pgvector_switch_script(running),
            url: None,
        };
    }
    // Deploy step (every `dbd …` error): the only step that connects from
    // the host. It is a host-login problem until proven otherwise (#8).
    if detail.contains("dbd ") {
        return Remedy {
            message: format!(
                "The schema deploy failed ({detail}). The deploy connects from the host — check the host login (PGPORT + PGUSER/PGPASSWORD from ~/.sensei/.env) first, then run `sensei doctor --fix` again."
            ),
            script: "sensei doctor --fix".to_string(),
            url: None,
        };
    }
    // Create step on Windows: the tools live in the container, so a host
    // `createdb` cannot run there. Re-run the resolver instead (#8).
    if platform == DbPlatform::Windows && detail.contains("createdb ") {
        return Remedy {
            message: format!(
                "Creating the database failed in the container ({detail}). The volume data is untouched; run `sensei doctor --fix` again to retry."
            ),
            script: "sensei doctor --fix".to_string(),
            url: None,
        };
    }
    // Check step (or anything else unclassified): keep the manual create on
    // every OS but Windows, where no host `createdb` exists (#8).
    if platform == DbPlatform::Windows {
        return Remedy {
            message: format!(
                "Couldn't set up the database automatically ({detail}). Make sure the sensei-pg container is running, then run `sensei doctor --fix` again."
            ),
            script: "sensei doctor --fix".to_string(),
            url: None,
        };
    }
    Remedy {
        message: format!(
            "Couldn't set up the database automatically ({detail}). Make sure PostgreSQL is running, then create the database manually. The pgvector extension and schema are deployed by `dbd` on the next run."
        ),
        script: format!("createdb {db_name}"),
        url: None,
    }
}

/// State-aware script aligning server + pgvector:
/// - running major behind the preferred latest: install latest +
///   pgvector, stop only the detected running service (`;` so a
///   stop failure cannot abort the start), start latest;
/// - running major already current: pgvector install only, start
///   the running service — no switch, no stop;
/// - nothing detected (clean box): install latest + pgvector, start
///   latest — no stop line for a service that does not exist.
///
/// The old data directory is never touched — migrating it stays the
/// user's explicit step, named in the remedy message.
fn pgvector_switch_script(running: Option<&PgCandidate>) -> String {
    let preferred = preferred_formula();
    match running {
        Some(candidate) if candidate.major < PREFERRED_MAJOR => format!(
            "brew install {preferred} pgvector && brew services stop {}; brew services start {preferred}",
            candidate.formula
        ),
        Some(candidate) => {
            format!("brew install pgvector && brew services start {}", candidate.formula)
        }
        None => format!("brew install {preferred} pgvector && brew services start {preferred}"),
    }
}

/// Reset the database role's password to the `.env` value, through the
/// trusted in-container path (the container's own socket, not the port).
fn host_login_reset_script() -> String {
    "docker exec -e PGPASSWORD=$env:PGPASSWORD sensei-pg psql -U $env:PGUSER -c \"ALTER ROLE $env:PGUSER WITH PASSWORD '$env:PGPASSWORD'\"".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_is_db_setup() {
        let r = DatabaseResolver { db_name: "test".to_string() };
        assert_eq!(r.id(), "db_setup");
    }

    #[test]
    fn covers_database_only() {
        let r = DatabaseResolver { db_name: "test".to_string() };
        assert_eq!(r.resolves(), &[ComponentId::Database]);
    }

    fn running(formula: &str, major: u32) -> PgCandidate {
        PgCandidate { formula: formula.to_string(), major }
    }

    #[test]
    fn failed_remedy_uses_db_name_in_script() {
        let r = db_failed_remedy("sensei_test", "bang".to_string(), DbPlatform::Macos, None);
        assert_eq!(r.script, "createdb sensei_test");
        assert!(r.message.contains("bang"));
        assert!(
            r.message.contains("dbd"),
            "remedy message should explain that dbd handles the extension + schema"
        );
    }

    #[test]
    fn failed_remedy_for_missing_vector_extension_aligns_server_and_pgvector() {
        // psql's message when the server has no pgvector files (PG 17).
        // `brew install pgvector` alone is a no-op here when the bottle
        // has no build for the running major (it exits 0 "already
        // installed"), so the remedy must switch to a supported major,
        // not repeat that install.
        let detail = "failed to enable pgvector: ERROR:  extension \"vector\" is not available\n\
            DETAIL:  Could not open extension control file \
            \"/home/linuxbrew/.linuxbrew/opt/postgresql@17/share/postgresql@17/extension/vector.control\": \
            No such file or directory.";
        let r = db_failed_remedy(
            "sensei",
            detail.to_string(),
            DbPlatform::Macos,
            Some(&running("postgresql@17", 17)),
        );
        assert_eq!(
            r.script,
            "brew install postgresql pgvector && brew services stop postgresql@17; \
             brew services start postgresql"
        );
        assert!(r.message.contains("pgvector"));
        assert!(r.message.contains("17 is the minimum"));
        assert!(!r.script.contains("createdb"));
    }

    #[test]
    fn failed_remedy_for_missing_vector_on_a_clean_box_never_stops_anything() {
        // Nothing detected running: the script installs latest + pgvector
        // and starts it — no stop line for a service that does not exist.
        let detail = "failed to enable pgvector: ERROR:  extension \"vector\" is not available";
        let r = db_failed_remedy("sensei", detail.to_string(), DbPlatform::Macos, None);
        assert_eq!(r.script, "brew install postgresql pgvector && brew services start postgresql");
        assert!(!r.script.contains("stop"), "{}", r.script);
    }

    #[test]
    fn failed_remedy_for_missing_vector_on_a_current_major_only_installs_pgvector() {
        // Running major already current: no switch, no stop — pgvector
        // install plus starting the detected service.
        let detail = "failed to enable pgvector: ERROR:  extension \"vector\" is not available";
        let r = db_failed_remedy(
            "sensei",
            detail.to_string(),
            DbPlatform::Macos,
            Some(&running("postgresql@19", 19)),
        );
        assert_eq!(r.script, "brew install pgvector && brew services start postgresql@19");
    }

    #[test]
    fn app_version_matches_cargo_pkg_version() {
        assert_eq!(APP_VERSION, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn fallback_remedy_carries_db_name_and_manual_script() {
        let r = DatabaseResolver { db_name: "sensei_test".to_string() }.fallback_remedy();
        if cfg!(windows) {
            // No host `createdb` exists on Windows (#8): every remedy retries.
            assert_eq!(r.script, "sensei doctor --fix");
        } else {
            assert_eq!(r.script, "createdb sensei_test");
        }
    }

    // #8: password-auth failures (even wrapped in a deploy error) point at
    // the host login with the reset path, never at database creation.
    #[test]
    fn failed_remedy_for_password_auth_points_at_host_login() {
        let r = db_failed_remedy(
            "sensei_test",
            "dbd database connection failed: password authentication failed for user \"sensei\""
                .to_string(),
            DbPlatform::Windows,
            None,
        );
        assert!(!r.script.contains("createdb"), "{}", r.script);
        assert!(r.script.contains("ALTER ROLE"), "{}", r.script);
        assert!(r.message.contains("host"), "{}", r.message);
    }

    // #8: deploy-step failures on Windows point at the host login.
    #[test]
    fn failed_remedy_for_deploy_points_at_host_login_on_windows() {
        let r = db_failed_remedy(
            "sensei_test",
            "dbd reconcile failed: connection reset".to_string(),
            DbPlatform::Windows,
            None,
        );
        assert!(!r.script.contains("createdb"), "{}", r.script);
        assert!(r.message.contains("host login"), "{}", r.message);
    }

    // #8: create-step failures on Windows never suggest a host createdb.
    #[test]
    fn failed_remedy_for_create_on_windows_never_suggests_host_createdb() {
        let r = db_failed_remedy(
            "sensei_test",
            "createdb sensei_test failed: boom".to_string(),
            DbPlatform::Windows,
            None,
        );
        assert!(!r.script.contains("createdb"), "{}", r.script);
        assert_eq!(r.script, "sensei doctor --fix");
    }

    // #8: off Windows the manual create remains for the check step.
    #[test]
    fn failed_remedy_off_windows_keeps_manual_create() {
        let r = db_failed_remedy("sensei_test", "bang".to_string(), DbPlatform::Macos, None);
        assert_eq!(r.script, "createdb sensei_test");
    }

    #[test]
    fn failed_remedy_for_missing_pg_binary_points_at_install_link_rather_than_createdb() {
        // When `database::setup` errors out because psql/createdb
        // aren't on PATH (the daemon-environment-PATH-too-narrow case),
        // the "createdb sensei" remedy is actively misleading: the
        // user's shell can usually find psql, so they run the script,
        // it succeeds, and the resolver still fails next pass. The
        // remedy should instead point at the actual cause — link or
        // install postgresql so the daemon can see it.
        let r = db_failed_remedy(
            "sensei_test",
            "psql not installed".to_string(),
            DbPlatform::Macos,
            None,
        );
        assert!(r.script.contains("brew install postgresql &&"));
        assert!(r.script.contains("brew link --force postgresql"));
        assert!(r.message.contains("not visible to the daemon"));
        // The DB-name-specific `createdb` script should NOT appear here.
        assert!(
            !r.script.contains("createdb"),
            "missing-binary remedy should not suggest createdb (which would run from the user's shell and confuse the loop): {}",
            r.script,
        );
    }

    // #71: on Linux the missing-binary remedy must not assume Homebrew —
    // the tarball install has no brew at all. Distro/manual install steps
    // plus a doctor re-run are the platform-appropriate guidance.
    #[test]
    fn failed_remedy_for_missing_pg_binary_on_linux_points_at_distro_install() {
        let r = db_failed_remedy(
            "sensei_test",
            "psql not installed".to_string(),
            DbPlatform::Linux,
            None,
        );
        assert!(!r.script.contains("brew"), "{}", r.script);
        assert!(!r.message.contains("brew"), "{}", r.message);
        assert_eq!(r.script, "sensei doctor --fix");
        assert!(r.message.contains("not visible to the daemon"), "{}", r.message);
        assert!(r.message.contains("distro"), "{}", r.message);
    }

    #[test]
    fn failed_remedy_for_missing_vector_on_linux_points_at_distro_pgvector() {
        let detail = "failed to enable pgvector: ERROR:  extension \"vector\" is not available";
        let r = db_failed_remedy(
            "sensei",
            detail.to_string(),
            DbPlatform::Linux,
            Some(&running("postgresql@17", 17)),
        );
        assert!(!r.script.contains("brew"), "{}", r.script);
        assert!(!r.message.contains("brew"), "{}", r.message);
        assert_eq!(r.script, "sensei doctor --fix");
        assert!(r.message.contains("pgvector"), "{}", r.message);
        assert!(r.message.contains("distro"), "{}", r.message);
    }
}
