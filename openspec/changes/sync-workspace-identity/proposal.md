# Proposal: sync-workspace-identity — team-first workspaces, clone-on-sync

Status: **design for review** (2026-12-17 decisions). Parent: sensei
#19 (P0: sync unverified). Implementation starts after this spec is
approved, phase by phase.

## Why

A workspace is sensei's unit of sync, metrics and team attribution,
but today nothing decides what a workspace *is* except a local scan
accident: each discovered repo becomes its own workspace unless a
human hand-groups it (frontmatter `workspace:` key, `parent:child`
folder names, manual links). The motivating case: `~/Developer/
story-smith/` holds 12 repos that belong together because the
GitHub `StorySmith` team (org `sensei-hq`) lists exactly those 12 —
the folder and the team agree, and neither is wired to the other.
Meanwhile the sync machinery that should bind workspaces to a dojo
is dead in practice: both live memberships carry `org_slugs: []`, so
binding inference can never fire, nothing is bound, there is no way
to clone a dojo/GitHub workspace to disk, and `develop` graph pushes
are skipped as untracked.

## What

Phase 1 — **forge-first identity (model A)**:

1. **Teams discovery**: on GitHub auth, list orgs → teams → team
   repos from the stored provider token. A team proposes a
   workspace with that repo list.
2. **Connect + clone-on-sync**: user picks a team (or confirms a
   proposed workspace); existing locals match by normalized remote
   URL; missing repos clone into
   `<chosen watch root>/<workspace>/<repo>` (single-repo workspace:
   `<chosen watch root>/<repo>`). After clone/bind, existing sync
   runs: graph push, forge mirror pull, metrics.
3. **Membership org tagging**: sign-in populates `org_slugs` from
   the token's orgs (manual edit stays), so
   `infer_binding` suggests bindings for local workspaces whose
   remote owners match — the local-only → dojo connect path.
4. **Tracked branches, one local source**: the daemon owns a
   per-repository tracked-branch set beside the indexer (seeded
   default branch + `develop`, user-extensible); the dojo plan
   only echoes acceptance, never originates the set. The daemon
   pushes each locally tracked branch it has a checkout for.
   Local indexing stays branch-agnostic (current branch or
   worktree, whatever is checked out).

Phase 2 — **proposals + UI overrides (model B shape)**:

5. **App UI**: remove a repo from a workspace, add one, merge two
   workspaces. UI membership overrides folder-derived grouping;
   the folder scan proposes, the user disposes.
6. **Group-together action**: optionally reorganize disk so a
   workspace's repos sit under `<root>/<workspace>/` (move +
   folder-row update), offered never forced.
7. **Dojo-side suggestions**: detect repo groups on the dojo and
   suggest creating a workspace — and suggest creating the matching
   GitHub team — so local, dojo and forge converge on one grouping.

Issues keep today's full-body pull (body stored as description);
no stub redesign in this change.

## Non-goals

- Folder-name heuristics as identity (folder is a proposal hint
  only, never the authority A provides).
- Non-GitHub forges for team discovery in phase 1 (GitLab/Jira
  trackers keep working as today).
- Changing issue storage (#50/#51 own the puller dedupe).
- Replacing the local dev dojo: local Supabase dojo stays the
  test/verification instance; the remote deployed dojo is
  production. Memberships point at whichever the user signed into.

## Decisions recorded 2026-12-17

- Watch roots: exactly the user's primaries (`~/Developer`,
  `~/Work` here). The 4 paused sub-roots and 2 tmp e2e roots were
  removed from the live daemon the same day (folders reassigned to
  `~/Developer`, nothing pruned).
- Identity order: A (team) first, then B-style proposals/UI.
- Clone root is user-selectable among watch roots.
- Tracked branches: `main` and `develop`.
- Issue bodies: keep full-body pull as-is.
