# Design: fix-startup-remedies

## Context

The bootstrap health layer composes `Checker`/`Resolver` chains per platform (`health/platforms/windows.rs` for Windows: credentials → database existence → schema). The foundation probe (`sensei-core`, `verify-host-login`) classifies the host login. The doctor watchdog reads `error_for_status()` and discards the body. The pre-commit hook runs `check-no-leaks.sh` then `make test-fast`. See `proposal.md` and `specs/startup-remedies/spec.md`.

## Goals / Non-Goals

**Goals:**

- Windows `Database` chain: credentials, existence, then host login (probe), with auth failure → reset remedy.
- `db_failed_remedy`: step-aware classification by known error substrings; OS-aware scripts (no host `createdb` on Windows); deploy → host-login pointer.
- Watchdog: body-aware error rendering via a pure, unit-tested helper.
- Pre-commit already covers stage-scanning; extend it with the lockfile check, following `check-no-leaks.sh`'s staged-only shape (no new infra).

**Non-Goals:**

- `app/` wizard footer (#4) and Linux window (#11) — deferred to the next batch (app surfaces).
- Foundation probe internals (companion change).
- Windows E2E (no Windows runner locally; CI covers via the `windows` job).

## Decisions

- **Insert the probe as a `HostLoginChecker` in the Windows `Database` `AndChecker` chain (fn-pointer-injectable like existing checkers).** The probe fn type is `fn() -> Result<(), HostLoginError>` mirroring `Probe`/`PortSource`, so tests stub success/auth/other without a database.
- **Step classification by existing error substrings, OS injected as a parameter.** `db_failed_remedy` gains `windows: bool` (callers pass `cfg!(windows)`; tests pass true/false directly, so Windows branches are testable on Linux/CI runners). Branches by exact prefixes from `database::setup` errors: `" not installed"` (binary missing), `"vector.control"` / `"extension \"vector\" is not available"` (pgvector), `"password authentication failed"` (host login — checked before the prefix branches so a deploy-wrapped auth error still resolves here), `"createdb {db} failed"` (create), `"dbd "` prefix (deploy; schema source, scope, connection, reconcile, apply, import, reported failures), `"database check failed"` / fallback (check). Zero other API churn; `setup()` keeps `Result<(), String>`. A typed step enum was considered and rejected (would churn every signature for a remedy-only signal).
- **Lockfile guard scans staged blobs whole.** `check-cargo-locks.sh` reads staged content via `git show :Cargo.lock` (and `git show :app/src-tauri/Cargo.lock` when staged), matching the spec wording ("a staged `Cargo.lock`").
- **Lockfile guard as a second `.githooks/` script called from `pre-commit` before `make test-fast`.** Implements issue #6's option A (pre-commit check), scoped to staged `Cargo.lock` files; the workspace `Cargo.lock` and `app/src-tauri/Cargo.lock` both covered. Docs update for "Working on the core" is a one-paragraph follow-up (issue option B) kept out of this change to leave behavior verifiable.

## Risks / Trade-offs

- [Risk] The probe adds connection latency on Windows. → Mitigation: bounded by the checker timeout like other probes; failure mode is a failed check with a named remedy, never a hang.
- [Risk] Substring classification mislabels a deploy error. → Mitigation: auth/deploy detection matches Postgres/verbose error text; both failure branches print the full raw error, only the remedy differs.
- [Trade-off] Shell depends on the core probe landing first (tag bump). → Mitigation: branch order — core `verify-host-login` merges and tags first, then the shell pin moves; the shell change lists the tag as an input.
