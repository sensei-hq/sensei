# e2e-isolation

What the e2e harness guarantees about the user's live install on every run.

## Prod is untouched

**WHEN** the e2e suite runs locally (both the `e2e` and `cold` setups), **THEN** the user's brew-managed prod daemon keeps running (never stopped, never killed), the prod port 7744 is never bound by the e2e daemon, and the user's `/opt/homebrew/bin/senseid` is never executed by e2e (the run resolves senseid from the workspace debug dir instead).

## Guard

**WHEN** the daemon answering on the scratch port is not the e2e instance (wrong `dbName`) or the resolved senseid is the brew-prefix copy, **THEN** the harness fails fast with a named error before any test runs.

## Frontend follows the instance

**WHEN** the app boots with `SENSEI_INSTANCE=e2e`, **THEN** the frontend's daemon URL uses the instance-derived port (7746, from the Tauri `get_daemon_port` invoke), not the hardcoded 7744 — the e2e UI never reads or writes the prod database.
