# Tasks: separate-e2e-run

## 0. Pre-check (halt for a human on failure): the core port lands first

- [ ] 0.1 Confirm the core tag carrying the instance port exists (`git ls-remote --tags origin "core-v0.29.6*"` in sensei-core; expected tag `core-v0.29.6` — `make release-core` pushes a git tag, not a GitHub Release); only then bump the pin in `Cargo.toml`/`Cargo.lock` to that tag, and prove the new port resolves (`cargo check -p sensei-bootstrap`, and grep `.core` for `daemon_port_for_instance`). Halt if the symbol is missing.

## 1. Red: the frontend port and the harness guard

- [ ] 1.1 (frontend port) Add a unit test: with a stubbed Tauri invoke returning 7746 for `get_daemon_port`, `appState.port` is 7746 after the boot read (and `DEFAULT_PORT` before it / in browser mode). Run `bun run test:unit` and confirm it fails (`port` is `readonly` and the invoke is never called).
- [ ] 1.2 (harness guard) Add `app/e2e/tests/e2e-isolation.spec.ts` asserting the guard's two halves as the harness defines them: (a) the daemon answering on 7746 reports `dbName` `sensei_e2e`; (b) PATH-resolved senseid (`execFileSync('which', ['senseid'])` + trim, same resolution the app performs) is not `/opt/homebrew/bin/senseid`. Run under the CURRENT harness env (no PATH prepend, port hardcoded 7744 and ignoring `SENSEI_PORT`) and confirm it fails (nothing serves 7746; the PATH check resolves the brew-prefix copy once `install-debug` has overlaid it — record which half fails).

## 2. Green: run e2e alongside prod, never against it

- [ ] 2.1 (frontend) Make `appState.port` `$state` (default `DEFAULT_PORT`), read it from the Tauri `get_daemon_port` invoke at app load (Tauri only; browser/dev keeps the default), and drop the "build-time constant" comment. Run 1.1 green.
- [ ] 2.2 (harness) `app/e2e/globalSetup.ts` + `globalSetup-cold.ts`: delete `stopBrewSensei()` + the `pkill -x senseid` steps; `const DAEMON_PORT = parseInt(process.env.SENSEI_PORT ?? '7746', 10)`; prepend `join(APP_REPO, '..', 'target', 'debug')` to the spawn env PATH. `app/e2e/helpers.ts`: `PORT` default `'7744'` → `'7746'`. `app/e2e/globalTeardown.ts`: delete the `pkill -x senseid` AND the `brew services start sensei` restore; stop only the e2e daemon via POST `http://127.0.0.1:7746/stop` before killing the app PID. `Makefile`: `app-e2e-build` = `crates-debug` + `app-e2e-bundle` (drop `install-debug`); `test-app-e2e` trap drops its `brew services start sensei`. `app/e2e/isolated-home.ts`: `SENSEI_MCP_BIN` → the debug-dir `sensei-mcp`. Out of scope (named): `crash-recovery.spec.ts`'s own `which senseid` spawn. Run 1.2 green.

## 3. Verify and release

- [ ] 3.1 Run the gates: `bun run check`, `bun run test:unit`, full e2e suite (`make test-app-e2e` — the full suite, not just the two probes above: the port move touches every spec), `cargo test --workspace`, `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `make test-fast`. Confirm zero failures. With prod running before and after the e2e run, `brew services list` shows sensei `started` and `lsof -i :7744` answers throughout (record both outputs in the PR).
- [ ] 3.2 Merge to `develop` (human approval before the merge; note `make bump` auto-pushes develop), then PR to `main` and release a patch (`make bump v=patch`, changelog entry, tag + Release workflow, install to `/Applications`, verify `sensei --version` + `sensei doctor`). Human approval required before the tag push. The core pin bump to `core-v0.29.6` rides in this branch (task 0.1).
- [ ] 3.3 After the release is verified on the shipped artifact, close #14 on `sensei-hq/sensei`. Human approval required before closing.
