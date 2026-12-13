# Proposal: builds-volume — a senseid feature (DEFERRED)

Status: **deferred until the open-issues backlog clears**
(2026-12-13 decision). This spec is the plan; implementation is a
later batch. Filed as sensei issue (see backlog row).

## Why

Rust build churn on the main volume floods filesystem-event watchers
(`~/Developer` changes reaching fseventsd clients, Spotlight, editors
and senseid's own watcher) with events no indexer should act on, and
build caches from many workspaces pile onto one volume with no
owner. Locally this is already solved by hand: an isolated APFS
volume (`/Volumes/Builds`, same container `disk3`) holds every
workspace's `target/` behind a symlink (`link-build-dir`), and
`reclaim-space` reclaims stale caches. The scripts work; they are
not a feature — senseid neither knows about the volume nor helps
maintain it, and the arrangement is invisible to anyone who did not
write the scripts.

## What (when taken up)

1. **Discovery + status**: senseid knows the Builds volume and each
   workspace's linked state (linked / unlinked-with-size / tracked-
   target-left-alone), surfaced where workspace health already
   surface (`senseid doctor`, daemon health).
2. **Link on register**: a newly registered workspace gets its build
   dir linked automatically (move + symlink, the script's semantics),
   with the same git-exclude and Time Machine exclusion.
3. **Reclaim as a verb**: the daemon runs reclaim policy (keep-days,
   per-section) on a cadence instead of a human remembering a shell
   script; stale `.stale-*` copies and idle caches are its input.
4. **Beyond Rust**: opt-in linking for other ecosystems' heavy,
   regenerable dirs (`node_modules`, `.NET bin/obj`, JVM `target`,
   Python `.venv`) — each only where the toolchain tolerates a
   symlinked dir, proven per ecosystem before it is offered.
5. **Parallel work**: per-worktree build folders (the naming scheme
   already keys on full path, so worktrees never collide) and
   transient build dirs for agent runs, cleaned up by reclaim —
   parallel builds without watcher storms or shared-target locks.

## Non-goals

- Moving the volume itself or cross-platform parity in the same
  batch (Linux/Windows equivalents ride the sensei #15 bootstrap).
- Touching any dir a tool requires to be a real directory.
