# Proposal: workspace-repo-unlink

## Why

Sensei #36: `DELETE /api/workspaces/{id}/repos/{repo_id}`
(`observatory::remove_solution_repo`) writes `{"workspace_id": null}` into
`sensei.folders.props` and returns `{"ok": true}` — but
`folders.workspace_id` no longer exists (#211 moved membership to
`sensei.repositories_in_workspaces`), so the repository silently stays in
the workspace. The handler also ignores the `{id}` path segment (`_id`), so
it could not target one workspace even if it wrote the right table. Any
caller of this endpoint (today only the unused TS wrapper
`tryRemoveWorkspaceRepo`, which has no production caller — only
`api-trywrite.spec.ts` exercises its shape) is told a removal succeeded
when nothing happened. The false 200 is the defect; there is no live UI
surface to fix because nothing calls it yet.

## What Changes

- `remove_solution_repo` resolves the workspace from `{id}` via the existing
  `resolve_workspace_uuid` (the same resolver the sibling add handler
  uses), looks the folder up by name as today, then removes the junction
  row through the core store primitive
  `unlink_workspace_repository_for_folder(folder_id, workspace_id)`
  (companion core change `scan-derived-membership`, released as the next
  core patch tag — 0.29.7 today; this change bumps ALL NINE `sensei-core`
  git pins in `Cargo.toml` to that tag, never a subset).
- Response contract:
  - membership removed → `200 {"ok": true}`;
  - unknown workspace, unknown repo name, folder carrying no repository,
    or no such `(workspace, repo)` membership → `404` (today's 404s for
    unknown repo are preserved; unknown-workspace and absent-membership
    are new — and no live caller exists to break);
  - store/DB errors → `500` (existing handler posture via
    `map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)`).
- The dead `folders.props` write is deleted — nothing writes
  `workspace_id` into props anymore. Role/label props written by
  `set_folder_workspace` are untouched (different keys, different handler).
- No frontend change: the TS wrapper exists but is uncalled; wiring a UI
  remove action is a follow-up that this contract enables.

## Capabilities

### New Capabilities

- `workspace-repo-removal`: removing one repository from one workspace via
  the daemon API, including its 404 matrix.

### Modified Capabilities

- None.

## Impact

- Affected code: `crates/senseid/src/api/handlers/observatory.rs`
  (`remove_solution_repo` + new `#[cfg(test)]` handler tests mirroring the
  `sessions.rs` `make_state()` pattern), `Cargo.toml` (all nine core pins)
  + regenerated `Cargo.lock`.
- Precondition (task 0.1): the core tag carrying
  `unlink_workspace_repository_for_folder` exists before the pin bump;
  locally the test template is rebuilt from the new `.core` schema before
  the handler tests run (CI provisions from the pinned `.core`
  automatically).
- Closes sensei #36 on release verification.
