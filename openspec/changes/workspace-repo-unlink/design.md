# Design: workspace-repo-unlink

## Handler shape

Mirror the sibling `add_solution_repo` above it in the same file, which
already resolves the workspace and the folder correctly:

```rust
pub(crate) async fn remove_solution_repo(
    State(state): State<AppState>,
    Path((id, repo_id)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let workspace_id = resolve_workspace_uuid(&state, &id).await?
        .ok_or(StatusCode::NOT_FOUND)?;
    let folder = state.pg.get_repo_by_name(&repo_id).await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let folder_id = sensei_model::util::json_uuid(&folder["id"])
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;

    let removed = state.pg
        .unlink_workspace_repository_for_folder(&folder_id, &workspace_id)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !removed {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(Json(serde_json::json!({"ok": true})))
}
```

`resolve_workspace_uuid` returns `Err(500)` on DB error; for name-form ids
`Ok(None)` on a genuine miss (its doc comment in `api/util.rs`). For
UUID-form ids it returns `Ok(Some(uuid))` for any parseable UUID with NO
existence check — so an unknown UUID workspace 404s one step later, via
`unlink → false`, not via the resolver. Either way the response is 404;
the `?` still propagates the outage-vs-miss distinction for name form.

## Why the folder form, not the id-pair form

The route's `{repo_id}` is a folder NAME (the add handler treats it the
same way), and the store's folder-form unlink resolves
`folders.repository_id` internally — the exact mirror of
`link_workspace_repository_for_folder`, which the add handler's
`set_folder_workspace` already uses. The handler never needs the raw
repository id.

Name-addressing limits (inherited from the add handler, documented in the
spec): `{repo_id}` as a folder UUID is NOT accepted (404 — the UI does not
send it today; `get_workspace_repos` returns folder UUIDs as `id`, so a
future UI caller must pass the root folder's name). Same-named roots
resolve via `get_repo_by_name`'s `LIMIT 1` with no ORDER BY — one
arbitrary row; root names must be unique (pre-existing constraint of the
add path, not introduced here).

## 404 matrix

| Case | Result | Why |
|---|---|---|
| Unknown `{id}` (name form) | 404 | `resolve_workspace_uuid` → `None` |
| Unknown `{id}` (UUID form) | 404 | parses, no membership → unlink `false` |
| Unknown repo name | 404 | `get_repo_by_name` → `None` (unchanged behavior) |
| Folder carries no repository | 404 | unlink returns `false` |
| Membership absent in that workspace | 404 | unlink returns `false` |
| Membership removed | 200 `{"ok":true}` | unlink returns `true` |

Idempotency note: a second DELETE of the same pair is a 404, not a 200 —
the resource (membership) is gone, and the issue's expected contract says
"return 404 when there is no such membership". This is a deliberate
contract change from today's always-200 (no live caller depends on it).

## Tests (`#[cfg(test)]` in observatory.rs, sessions.rs pattern)

Copy `make_state()` from `sessions.rs` (the `PgStore::connect_test()`
construction at sessions.rs:608-629, Option + early return on missing DB)
verbatim — the remove path touches only `state.pg`. Task 1.1 requires the
test DB reachable locally (after task 0.1's template rebuild); a skip is
visible in output as a pass with no assertions run, so the red run must
list the tests FAILED by name (below), not merely exit non-zero.

Test fn names all contain `remove_solution_repo` so the filter
`cargo test -p senseid remove_solution_repo` matches them (a zero-match
filter exits 0 — the red proof must show the named failures).

Seeding recipe (all helpers reachable from senseid; `test-support` is
already a dev-dependency):
- W and its folder F: `create_test_workspace_and_folder(&pg, unique_name)`
  (core test_support.rs:626) — folder F is repository-bearing.
- W2: `create_workspace(name)` (workspaces.rs:5).
- R := the folder's `repository_id` (read via
  `repository_id_for_folder` or raw SELECT).
- Memberships: `link_workspace_repository(W, R)` AND
  `link_workspace_repository(W2, R)` (W2 membership must survive a W
  removal — test 1 asserts it).
- Test 5 seeds via `set_folder_workspace(F, W, "root", Some("lbl"))` so
  role/label props exist to snapshot.
- Test 6 folder: `create_test_folder_unattributed` (test_support.rs:574).
- Unique suffix via `format!("…_{}", Uuid::new_v4())` on every name.
- Cleanup: DELETE junction cascades with workspace delete; explicitly
  DELETE the workspace rows (W, W2), folder F, and repository R by id —
  folder/repository rows do NOT cascade from workspace deletion and must
  not be left on the shared test root.

Tests:
1. `remove_solution_repo_removes_membership` — DELETE (W, F.name) → Ok
   `{"ok":true}`; (W,R) row absent; (W2,R) row still present.
2. `remove_solution_repo_second_delete_404s` — DELETE twice; second → 404.
3. `remove_solution_repo_wrong_workspace_404s_and_preserves` — DELETE
   via W3 (a third workspace with no link to R) → 404; (W,R) intact.
4. `remove_solution_repo_unknowns_404` — random UUID workspace with the
   REAL seeded folder name → 404; random name workspace with the real
   folder name → 404; real workspace W with an unknown repo name → 404.
   (The unknown-workspace halves must use the real folder name or they
   pass pre-fix via the repo lookup instead of failing on the workspace
   half.)
5. `remove_solution_repo_writes_no_props` — snapshot `folders.props`
   after `set_folder_workspace` seed; DELETE → props unchanged, no
   `workspace_id` key.
6. `remove_solution_repo_unattributed_folder_404s` — unattributed folder
   → 404.

Red expectation (pre-fix handler): tests 1, 2, 3, 5, 6 and the
unknown-workspace halves of 4 fail (current handler ignores `{id}` and
returns 200; test 5's props snapshot gains `workspace_id:null`; test 6's
unattributed folder is found by name and the props write succeeds → 200).
Only the unknown-repo half of 4 already passes (404) today. Record the
actual red list in the PR.

## Pin

Task 0.1 gates the branch. All NINE `tag = "core-v0.29.6"` lines in
`sensei/Cargo.toml` (dojo-protocol, engine, foundation, indexer, logger,
model, store, transcript, transcript-formats) move together to the new
tag — a subset bump would mix two core revisions in one build.
`cargo check -p senseid` regenerates the lockfile entries. The tag to
bump to is (latest core tag + 1 patch) per `make release-core v=…` — no
auto-increment exists; 0.29.7 is correct today (core-v0.29.6 latest,
verified). `git ls-remote` is the existence gate; `cargo check` resolving
`unlink_workspace_repository_for_folder` is the symbol proof.

Locally, before task 1.1: `make fetch-core && make test-template`
(sensei Makefile builds the lane template from `.core` schema — "Rebuild
after the core tag moves") so seeding runs against the schema carrying
the `source` column. CI provisions from the pinned `.core` automatically
(rust.yml) and needs no step.
