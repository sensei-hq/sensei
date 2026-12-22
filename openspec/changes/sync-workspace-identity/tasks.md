# Tasks: sync-workspace-identity

Baselines (2026-12-17): watch roots = `~/Developer` + `~/Work`
only (stale roots removed). Live memberships `org_slugs: []`,
`bound_workspaces: []`. Red for phase 1 = no teams read, no clone
path, binding suggestion always `None` on live data.

## 0. Design (this change)

- [x] 0.1 Ground current scan/identity/binding/sync state on the
  live daemon; record decisions (team-first, selectable clone
  root, tracked = default branch + `develop`, full-body issues kept).

## 1. Team-first identity (model A)

- [x] 1.1 Populate `org_slugs` from token orgs at sign-in
  (`set_orgs`); test: live memberships gain slugs, `suggest_binding`
  fires for a matching local workspace.
- [x] 1.2 Teams discovery read (orgs → teams → repos) over the
  stored provider token, paginated + cached; scope check
  (`read:org`) per design question 1.
- [x] 1.3 Team → workspace connect: match locals by normalized
  remote URL, record missing repos as clone candidates.
- [x] 1.4 Clone-on-sync: engine `git clone` into
  `<selected root>/<workspace>/<repo>` (single-repo:
  `<root>/<repo>`), register via existing folder path; spike
  private-repo auth first (design question 5).
- [x] 1.5 Daemon-owned tracked-branch set per repository (seeded
  default branch + `develop` from remote heads; user-extensible);
  registration offers it, dojo plan echoes acceptance only, push
  gate reads the local set. Test: `develop` rows push on a live
  repo; a dojo plan lacking `develop` cannot silently shrink the
  local set (refusal visible in `sync_state`).
- [x] 1.6 Row-only root removal (`?repositories=detach`, design
  question 3) — small, do with 1.1 if cheap.

## 2. Proposals + UI (model B shape)

- [x] 2.1 App workspace UI: remove/add repo, merge workspaces;
  stored membership overrides scan grouping in
  `resolve_workspace` precedence.
- [x] 2.2 Group-together disk reorganization action (opt-in;
  `abs_path` updates, watcher re-register).
- [x] 2.3 Dojo-side group suggestions → workspace proposal →
  GitHub team creation suggestion (surface per design question 2).

## Gates

- [x] Per phase: senseid + engine suites green (zero-errors;
  core hook suites per commit), then shipped-binary verification —
  live StorySmith connect 2026-12-17: workspace created, 12/12
  repos matched, org_slugs tagged. Remaining: tracked-branch
  seeding/bind on first completed dojo pass (memberships were
  `authenticating`); live clone path unit-tested only (all 12
  already local).
