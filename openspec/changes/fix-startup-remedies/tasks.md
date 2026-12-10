# Tasks: fix-startup-remedies

## 1. Red: remedies, watchdog, guard

- [x] 1.1 Add a `HostLoginChecker` and wire it into the Windows `Database` `AndChecker` chain after `PostgresDatabaseChecker`; add unit tests (auth → reset remedy asserted, other → raw) that build the wired three-checker chain and fail on the old two-checker shape.
- [x] 1.2 Extend `db_failed_remedy` tests: a deploy-shaped (`"dbd database connection failed: …"`) error and a Windows flag assert no `createdb` script and a host-login pointer; run `cargo test -p sensei-bootstrap` and confirm the new cases fail.
- [x] 1.3 Add a pure `watchdog_error_message(status: reqwest::StatusCode, body: &str) -> String` in `crates/cli/src/doctor.rs` (degraded `message` vs status+body) with one test per case; run `cargo test -p sensei-cli` and confirm both fail before the helper exists.
- [x] 1.4 Add `.githooks/check-cargo-locks.sh` (fail on a staged `Cargo.lock` — read via `git show :<path>` — with a core crate entry lacking `source =` or `[[patch.unused]]`) wired into `pre-commit`, with a self-test in the style of `check-no-leaks.sh --test`; run the self-test and confirm it fails before the check exists.

## 2. Green: wire the remedies

- [x] 2.0 Pre-check (halt for a human on failure): confirm the core git tag carrying the probe exists (`git ls-remote --tags origin "core-v0.29.2*"`, name it here: `core-v0.29.2`; `make release-core` pushes a git tag, not a GitHub Release); only then bump the pin in `Cargo.toml`/`app/src-tauri/Cargo.lock` to that tag, and prove `HostLoginError` resolves with `cargo check -p sensei-bootstrap` (halt if the symbol is missing).
- [x] 2.1 Wire `HostLoginChecker` to the foundation probe (via `fn() -> Result<(), HostLoginError>`), returning the ALTER ROLE remedy on `PasswordAuth` and the raw error otherwise; run the 1.1 tests green.
- [x] 2.2 Make `db_failed_remedy` step-aware and OS-aware: signature gains `windows: bool` (callers pass `cfg!(windows)`, tests pass true/false), exact-prefix branches per design, Windows never `createdb`, deploy → host-login pointer; run the 1.2 tests green.
- [x] 2.3 Call `watchdog_error_message` from `print_watchdog_section` on the non-success path (body read before `error_for_status()`); run the 1.3 tests green.
- [x] 2.4 Run all gates (`cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `make test-fast`) and confirm zero failures.

## 3. Close

- [x] 3.1 After merge and CI green on `develop`, close #7 #8 #9 #6 on `sensei-hq/sensei` with references to the new tests and CI.
