# Proposal: fix-startup-remedies

## Why

Five startup paths mislead users when install checks fail: (1) the Windows database check never tests the daemon's host login, so health says ready while the daemon runs degraded with `password authentication failed` (#7); (2) the database-setup remedy suggests a host `createdb` on Windows where no host tool exists, despite the failing step usually being the schema deploy (#8); (3) `sensei doctor` prints a bare `503` instead of the daemon's degraded-mode message (#9); (4) the local core `[patch]` workflow strips the core's git sources from `Cargo.lock`, with no guard against committing it (#6). The companion foundation probe (`sensei-core/openspec/changes/verify-host-login`) classifies the login; this change wires it and fixes the remedies.

## What Changes

- The Windows `Database` checker gains a host-login step after the credentials + existence checks: probe the daemon's login via the foundation helper and, on password-auth failure, return the password-reset remedy (`ALTER ROLE` through the trusted in-container path).
- `db_failed_remedy` becomes step-aware: it shows the failing step's error first, never suggests a host `createdb` on Windows, and points deploy-step failures at the host login (#7).
- `sensei doctor`'s watchdog section reads a non-success response body; when it carries the degraded payload (`reason: "db_unavailable"`), it prints the daemon `message`, otherwise status + body.
- A pre-commit guard fails when a staged `Cargo.lock` carries a `sensei-*` package without a `source =` line or a `[[patch.unused]]` entry.

## Capabilities

### New Capabilities

- `startup-remedies`: how database, doctor, and commit failures name their cause and remedy during install and local development.

### Modified Capabilities

- None (fresh OpenSpec root inventory for this concern; `fix-core-dir-detection` covers test tooling).

## Impact

- Affected code: `crates/bootstrap/src/health/{checkers,platforms}/*` (chain + remedy), `crates/bootstrap/src/health/resolvers/db_setup.rs`, `crates/cli/src/doctor.rs`, `.githooks/` + `scripts/` (lockfile guard), plus the core tag bump once the foundation probe lands.
- `app/` wizard (#4) and Linux window (#11) are explicitly deferred to the next batch (app surfaces); this change does not alter layout or navigation.
