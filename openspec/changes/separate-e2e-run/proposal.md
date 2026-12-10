# Proposal: separate-e2e-run

## Why

The e2e harness (#14) stops the user's brew-managed prod daemon and steals its port: `globalSetup` runs `brew services stop sensei` + `pkill -x senseid`, and the e2e daemon binds prod's 7744 (the single-port rule in `SenseiConfig` — the companion core change `instance-daemon-port` lifts it). `make app-e2e-build` also runs `install-debug`, which stops the service, kills the daemon, and overwrites `/opt/homebrew/bin/{senseid,sensei,sensei-mcp}` — the user's prod binaries are replaced with debug ones. A test run thus disrupts the live install end to end (it broke a live lease; "daemon unreachable" console noise on a user's app is the visible symptom). CI never feels it (no brew there), so local and CI have never shared the same harness contract.

## What Changes

- The e2e daemon runs on the instance-derived scratch port (7746 for `e2e`, via the core change) and the harness talks to it there (`SENSEI_PORT` already parametrizes `DAEMON_URL`); the prod daemon keeps running on 7744, untouched.
- `globalSetup` stops stopping the brew service and the global `pkill -x senseid` — both are deleted; the e2e daemon is now the only thing on its port, so there is nothing to race.
- The scratch senseid is resolved from PATH with the workspace debug dir first (no brew-prefix overlay): `make app-e2e-build` drops its `install-debug` dependency, so e2e never touches `/opt/homebrew/bin/senseid`.
- A harness guard fails the run unless the daemon on the scratch port is the e2e instance (dbName check already exists; extended with: the resolved senseid under the harness PATH is not the brew-prefix copy).
- The frontend port follows the instance: `appState.port` is read from the Tauri `get_daemon_port()` invoke at boot (which returns the instance-derived port from Rust) instead of the hardcoded 7744 — otherwise the e2e UI would keep talking to the prod daemon on 7744 while the harness guards only its own fetch.
- No CI claim: no workflow runs e2e today, so there is no CI parity to preserve. (Running e2e in CI is a separate follow-up, noted for Batch 5.)

## Capabilities

### New Capabilities

- `e2e-isolation`: what the e2e harness guarantees about the user's live install (untouched binary, untouched daemon, untouched port) on every run.

### Modified Capabilities

- None (fresh OpenSpec root inventory for this concern).

## Impact

- Affected code: `app/e2e/globalSetup.ts`, `globalTeardown.ts`, `helpers.ts` (port), `app/e2e/playwright.config.ts` if env is plumbed there, `Makefile` (`app-e2e-build` drops `install-debug`), plus the core bump to `core-v0.29.5`.
- The inspect harness (globalSetup-inspect, no instance, real prod DB by design) is explicitly out of scope and unchanged.
- `install-debug` itself stays for manual dev use; only the e2e chain stops depending on it.
