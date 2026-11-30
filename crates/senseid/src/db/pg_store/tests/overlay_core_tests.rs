//! Phase 3 of `add-worktree-overlay-index`: the cores. A store keeps a core per
//! active branch (`main` complete, `develop` a layer on it), and every checkout
//! is a layer on its base core (design D2, D3).
use super::*;

/// 3.2: a `core` folder can be recorded and a checkout layered on it through
/// `folders.core_folder_id`; deleting the core sets that key NULL on every
/// layer (D3: a deleted core is rebuilt, its layers are not lost with it).
///
/// Breaking mutations: drop the `core` kind; make the key cascade (deleting a
/// core would delete every checkout layered on it).
#[tokio::test]
async fn a_checkout_layers_on_a_core_and_outlives_it() {
    let s = pg_store().await;
    let uid = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
    let checkout = create_test_folder(&s, &format!("ovl_co_{uid}")).await;
    let (core,): (uuid::Uuid,) = sqlx_core::query_as::query_as(
        "INSERT INTO sensei.folders(root_id, kind, name, path, abs_path, branch)
         SELECT root_id, 'core'::sensei.folder_kind, 'main', 'main', $2, 'main'
           FROM sensei.folders WHERE id = $1
         RETURNING id",
    )
    .bind(checkout)
    .bind(format!("/_test/cores/ovl_{uid}/main"))
    .fetch_one(s.pool())
    .await
    .unwrap();
    sqlx_core::query::query("UPDATE sensei.folders SET core_folder_id = $2 WHERE id = $1")
        .bind(checkout)
        .bind(core)
        .execute(s.pool())
        .await
        .unwrap();

    sqlx_core::query::query("DELETE FROM sensei.folders WHERE id = $1")
        .bind(core)
        .execute(s.pool())
        .await
        .unwrap();
    let (layer,): (Option<uuid::Uuid>,) =
        sqlx_core::query_as::query_as("SELECT core_folder_id FROM sensei.folders WHERE id = $1")
            .bind(checkout)
            .fetch_one(s.pool())
            .await
            .expect("the checkout survives its core");
    assert_eq!(layer, None, "the layer's link is cleared, the layer kept");

    sqlx_core::query::query("DELETE FROM sensei.folders WHERE id = $1")
        .bind(checkout)
        .execute(s.pool())
        .await
        .unwrap();
}
