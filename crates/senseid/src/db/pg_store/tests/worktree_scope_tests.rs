//! Phase 2 of `add-worktree-overlay-index`: one checkout per repository store
//! in a workspace scope, and a worktree read when it is the one asked for.
//!
//! Live before this: the function `is_checkout` came back 9 times from one
//! workspace search — once from the main checkout and once from each linked
//! worktree, because every checkout shares the repository and so the workspace.
use super::*;

struct Fixture {
    workspace: String,
    main: uuid::Uuid,
    main_child: uuid::Uuid,
    lane: uuid::Uuid,
    lane_child: uuid::Uuid,
    lane_abs: String,
    lane_name: String,
    watch: uuid::Uuid,
    workspace_id: uuid::Uuid,
}

/// A workspace whose repository has a main checkout and one linked worktree,
/// each with a subfolder. `main_indexed = false` leaves the main checkout out,
/// as when it sits outside every watch root.
async fn fixture(s: &PgStore, main_indexed: bool) -> Fixture {
    let uid = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
    let workspace = format!("_test:wtscope:{uid}");
    let workspace_id = s.create_workspace(&workspace, None, None).await.unwrap();
    let base = format!("/_test/wtscope_{uid}");
    let watch =
        s.add_watch_root(&base, &format!("wtscope_{uid}"), &serde_json::json!([])).await.unwrap();
    let store = format!("{base}/main/.git");

    let main_abs = format!("{base}/main");
    let main_name = format!("wtmain_{uid}");
    let main = crate::tasks::test_support::seed_repo_folder(s, &watch, &main_name, &main_abs)
        .await
        .unwrap();
    let repository = s.repository_id_for_folder(&main).await.unwrap().unwrap();
    s.set_folder_workspace(&main, &workspace_id, "main", None).await.unwrap();
    if main_indexed {
        s.set_folder_git_common_dir(&main, &store).await.unwrap();
    }
    let main_child = sub(s, &watch, &main, &format!("{main_abs}/src")).await;

    let lane_abs = format!("{base}/lanes/lane");
    let lane_name = format!("wtlane_{uid}");
    let lane = s.upsert_repo(&watch, &lane_name, &lane_abs).await.unwrap();
    s.link_folder_to_repository(&lane, &repository).await.unwrap();
    s.set_folder_git_common_dir(&lane, &store).await.unwrap();
    let lane_child = sub(s, &watch, &lane, &format!("{lane_abs}/src")).await;

    if !main_indexed {
        sqlx_core::query::query("DELETE FROM sensei.folders WHERE id = ANY($1::uuid[])")
            .bind(vec![main_child, main])
            .execute(s.pool())
            .await
            .unwrap();
    }
    Fixture {
        workspace,
        main,
        main_child,
        lane,
        lane_child,
        lane_abs,
        lane_name,
        watch,
        workspace_id,
    }
}

async fn sub(s: &PgStore, watch: &uuid::Uuid, parent: &uuid::Uuid, abs: &str) -> uuid::Uuid {
    let name = abs.rsplit('/').next().unwrap().to_string();
    let id = s
        .upsert_subfolder(&crate::db::pg_store::SubfolderRow {
            root_id: watch,
            kind: "folder",
            name: &name,
            path: &name,
            abs_path: abs,
            parent_id: Some(parent),
        })
        .await
        .unwrap();
    let repository = s.repository_id_for_folder(parent).await.unwrap();
    if let Some(r) = repository {
        s.link_folder_to_repository(&id, &r).await.unwrap();
    }
    id
}

async fn cleanup(s: &PgStore, f: &Fixture) {
    sqlx_core::query::query("DELETE FROM sensei.folders WHERE root_id = $1")
        .bind(f.watch)
        .execute(s.pool())
        .await
        .ok();
    s.delete_workspace(&f.workspace_id).await.ok();
}

/// Mutation that must break this test: drop the linked-worktree exclusion — the
/// workspace scope reads both checkouts and every symbol comes back twice.
#[tokio::test]
async fn a_workspace_scope_reads_the_main_checkout_not_its_worktrees() {
    let s = pg_store().await;
    let f = fixture(&s, true).await;
    let ids = s.scope_folder_ids(&f.workspace).await.unwrap();
    assert!(
        ids.contains(&f.main) && ids.contains(&f.main_child),
        "main checkout in scope: {ids:?}"
    );
    assert!(
        !ids.contains(&f.lane) && !ids.contains(&f.lane_child),
        "a linked worktree and its subfolders are out of the workspace scope: {ids:?}"
    );
    cleanup(&s, &f).await;
}

/// A worktree whose main checkout is not indexed is the only copy there is —
/// excluding it would lose the repository from the scope.
#[tokio::test]
async fn a_worktree_without_an_indexed_main_checkout_stays_in_scope() {
    let s = pg_store().await;
    let f = fixture(&s, false).await;
    let ids = s.scope_folder_ids(&f.workspace).await.unwrap();
    assert!(ids.contains(&f.lane) && ids.contains(&f.lane_child), "{ids:?}");
    cleanup(&s, &f).await;
}

/// Naming a worktree — by its path or its folder name — reads that worktree.
#[tokio::test]
async fn naming_a_worktree_reads_that_worktree() {
    let s = pg_store().await;
    let f = fixture(&s, true).await;
    for ident in [f.lane_abs.as_str(), f.lane_name.as_str()] {
        let mut ids = s.scope_folder_ids(ident).await.unwrap();
        ids.sort_unstable();
        let mut want = vec![f.lane, f.lane_child];
        want.sort_unstable();
        assert_eq!(ids, want, "scope for {ident}");
    }
    cleanup(&s, &f).await;
}

/// The MCP server sends the repo root its cwd sits in. A linked worktree root
/// becomes the scope; anything else keeps the workspace.
#[tokio::test]
async fn a_checkout_in_a_worktree_scopes_code_reads_to_it() {
    let s = pg_store().await;
    let f = fixture(&s, true).await;
    let main_abs = f.lane_abs.replace("/lanes/lane", "/main");
    assert_eq!(s.code_scope_for_checkout(&f.workspace, &f.lane_abs).await.unwrap(), f.lane_abs);
    assert_eq!(s.code_scope_for_checkout(&f.workspace, &main_abs).await.unwrap(), f.workspace);
    assert_eq!(s.code_scope_for_checkout(&f.workspace, "").await.unwrap(), f.workspace);
    cleanup(&s, &f).await;
}
