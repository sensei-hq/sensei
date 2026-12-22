# Design: sync-workspace-identity

## Current state (grounded 2026-12-17, live daemon)

- **Watch roots**: `~/Developer` (92 repos) and `~/Work` (39) only.
  Removed today: paused sub-roots `dbd`, `gateway`, `sensei`,
  `torii` (674 folder rows reassigned to `~/Developer`, rows
  deleted — direct DB transaction, because
  `DELETE /api/scan/roots/{id}?repositories=remove` prunes folder
  graph data and `?repositories=keep` only pauses; the API has no
  row-only removal, see open question 3) and tmp roots
  `/tmp/sensei-e2e-corpus`, `/tmp/sensei-e2e-empty` (API remove;
  pruned 1 folder / 1 repo / 1 workspace).
- **Local identity**: `scan_folder`
  (`crates/senseid/src/api/handlers/workspace.rs`) discovers repos;
  `resolve_workspace` (sensei-core
  `tasks/code_index/workspace.rs`) gives each repo its own
  workspace unless frontmatter `workspace:` or `parent:child`
  naming groups it. Story-smith's 12 repos: 12 workspaces by
  default; only `smith-story` + `storysmith-site` appear as named
  workspaces in the registry.
- **GitHub auth**: device/OAuth sign-in (`handlers/auth.rs`)
  provisions memberships (`jerry`/device_code,
  `jerrythomas`/github_oauth, both pointing at the local dev dojo
  `localhost:5173`). `GET /api/auth/orgs` lists token orgs. No
  teams endpoint is called anywhere. Live `org_slugs: []` on both
  memberships, `bound_workspaces: []` — `infer_binding`
  (sensei-core `dojo/routing.rs`) matches remote owners against
  `org_slugs`, so it can never suggest; `suggest_binding`/
  `bind_workspace` (sensei `handlers/dojo.rs`) sit idle.
- **Sync**: `repository_graph` push per (repo, branch) gated
  solely by the dojo `SyncPlan.graph_branches`
  (`tasks/dojo_sync.rs`) — the daemon keeps NO local tracked-branch
  set (`repositories` has no branch column; the indexer records
  only each folder's current checkout branch in `folders.branch`;
  nothing reads remote heads). Branches outside the plan are
  marked `not_a_tracked_branch`, which today skips every
  `develop` checkout; `forge_mirror` pull (2 live rows
  in error: dojo Cloudflare subrequest limit, unreachable
  localhost dojo); metrics per repo. 317 sync-state rows: 122
  synced, 192 skipped, 2 error, 1 partial (3MB cap).
- **Clone**: none. The engine shells out to `git` CLI everywhere
  (`Command::new("git")`); no clone/fetch-repo path exists.
- **Issues**: tracker pull stores the full GitHub body as
  `description` (`tracker/github.rs`). Kept by decision.

## Phase 1 — team-first identity

### Discovery

- New auth-context read: `GET /user/orgs` (already used by
  `/api/auth/orgs`) plus `GET /orgs/{org}/teams` and
  `GET /orgs/{org}/teams/{slug}/repos`, using the stored provider
  token. Requires `read:org`; the implementation batch must verify
  the current OAuth/device scopes grant it and extend them if not
  (open question 1).
- Paginated, cached per membership (teams change rarely); failures
  degrade to org-level listing, never block sign-in.
- A team (org + slug + repo list with clone URLs) is the identity
  proposal unit. Personal repos with no team default to an
  org-scoped or per-repo workspace proposal, user-confirmed.

### Connect

- User connects a team → workspace created (or matched to an
  existing local workspace by repo-remote overlap) with the team's
  repos recorded as members. Matching key: normalized remote URL
  (reuse the normalization `infer_binding` already compares
  against). Local repos whose remotes match become folder members
  in place; no moves in phase 1.
- **Clone-on-sync**: missing repos clone via `git clone` (engine,
  same CLI pattern as existing git calls) into
  `<root>/<workspace-slug>/<repo>` where `<root>` is the
  user-selected watch root; a single-repo workspace clones to
  `<root>/<repo>`. Clone registers through the existing
  folder/register path so watcher + indexer pick it up; no new
  registration code.
- After clone/match, the workspace binds to the membership
  (`bind_workspace`) and normal sync takes over: graph push for
  plan-tracked branches, forge mirror pull, metrics activation.

### Local-only → dojo connect

- Sign-in completion (and orgs refresh) writes the token's org
  slugs into `org_slugs` via `set_orgs` (normalization exists;
  manual connections-pane edit remains the override).
- `infer_binding` then suggests bindings for local workspaces;
  user confirms → bind → sync pushes. This is the "local found,
  dojo lacks it → pull from dojo side and connect" flow: the dojo
  gains the workspace/repos from the push, membership syncs state
  back down.

### Tracked branches (single source, daemon-owned)

- The tracked-branch set lives daemon-side per repository, beside
  the indexer — the same store the indexer already writes
  (`folders.branch` per checkout). One read path serves indexer
  reporting and the sync push gate; no second copy on the dojo may
  redefine it.
- Seeding at registration/clone/scan: the remote's default branch
  (today only the dojo plan knows `is_default`; the daemon must
  learn it from the remote HEAD symref — no remote-heads reading
  exists yet) plus `develop` when the remote has it.
  User-extensible per repo afterwards. This covers the live
  `master`-default repo: tracked = {master, develop if present},
  not a hardcoded `main`.
- The registration offer carries the local set; the dojo plan's
  `graph_branches` becomes an acceptance echo (storage/permission
  gate), never an origin. Push proceeds for locally tracked
  branches; a dojo refusal lands in `sync_state` as a visible
  skip/error — silent divergence is the failure this prevents.
  (Today an absent plan field means "graph does not sync"; under
  local ownership the local set governs, and absence only means
  the dojo has not echoed acceptance yet.)
- Storage shape (new column vs join table on `repositories`) is an
  implementation spike; `repositories` has no branch column today.
- Local indexing is untouched: it indexes the current branch /
  worktree as checked out, published or not, tracked or not.

## Phase 2 — proposals + UI

- **App workspace UI** (`sensei/app`): remove repo from workspace,
  add repo, merge workspaces. Persisted membership wins over
  scan-derived grouping: `resolve_workspace` must consult stored
  membership before minting per-repo workspaces (implementation
  batch verifies current precedence and flips it if needed).
- **Group-together**: optional disk reorganization — move each
  member repo dir under `<root>/<workspace>/`, update
  `folders.abs_path` in the same transaction family as the pruner,
  re-register watcher paths. Offered per workspace, never on scan.
- **Dojo suggestions**: group detection over dojo-known repos
  (shared owner, co-activity) → suggest workspace creation →
  suggest creating the GitHub team of the same name. Closes the
  loop A→B: forge confirms what local proposed. (Dojo web surface
  is a separate repo; located at plan time — open question 2.)

## Data touchpoints (blast-radius note)

- `folders_to_watch`: unchanged (roots are user-chosen, clones go
  under an existing root).
- `folders`: clone registers new rows; group-together updates
  `abs_path`/`root_id`. `root_id` FK is `ON DELETE CASCADE` from
  `folders_to_watch` — row-only root removal (done by hand today)
  needs either the reassign dance or an API mode; see question 3.
- `workspaces` / `repositories_in_workspaces`: connect creates or
  reuses; merge/move in phase 2. Whether a team link
  (org + team slug) needs a column is open question 4.
- `dojo memberships.org_slugs`: populated at sign-in (existing
  column + writer).
- `repositories` (new): daemon-owned tracked-branch set per repo —
  the single source above; seeded from remote HEAD + `develop`.
- `sync_state`: unchanged entities; `develop` rows stop being
  `not_a_tracked_branch` skips once the local tracked set includes
  it and the dojo echoes acceptance.

## Open questions for the implementation batch

1. **Scopes**: do current GitHub OAuth/device grants include
   `read:org` (teams list needs org membership visibility)?
   Verify live; extend the requested scope set if not — that is a
   re-auth for existing memberships.
2. **Dojo web repo**: where dojo-side suggestion UI lives (not in
   this workspace root). Locate before phase 2 scheduling.
3. **Row-only root removal API**: add `?repositories=detach`
   (reassign folders to the covering parent root, delete row) so
   the hand-SQL done 2026-12-17 becomes a product path? Small,
   recommended.
4. **Team link storage**: workspace column for (forge, org, team
   slug), or derive from member remotes + org_slugs each time?
   Derive-first; add column only if matching proves ambiguous.
5. **Clone auth**: SSH vs HTTPS+token for private repos — use
   whatever credential the tracker/provider token already resolves
   to; spike with one private StorySmith repo before offering.
6. **forge_mirror errors**: Cloudflare subrequest limit is
   dojo-side batching; localhost-unreachable is the dev dojo being
   down. Neither blocks phase 1; track under #19.
