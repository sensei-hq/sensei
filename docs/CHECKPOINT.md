# Checkpoint — Batch 4 (e2e isolation, #14)

- Slice: `fix/separate-e2e-run` → PR #35 → `develop` (synced c09f3dc3a).
- Done: frontend port via `get_daemon_port` invoke + D83 `configError`
  surfacing; harness isolation (7746, isolated HOME, PATH guard);
  3551 unit green, fabrication clean, svelte-check 0, PR CI green
  (pre-sync); isolation spec 3/3 green locally.
- Remaining: CI on synced commit → merge #35 → `make bump v=patch`
  → PR to `main` → `make release` → verify shipped artifact → close #14.
- Known: full local e2e suite times out under load 30+ (prod daemon
  ~400% CPU); flake is environmental, not the diff (CI green).
- Next command: `gh pr checks 35` (expect all green), then
  `gh pr merge 35 --merge` (user approved option A).
