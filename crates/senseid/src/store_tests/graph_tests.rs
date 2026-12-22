//! Moved from `db/pg_store/tests/graph_tests.rs`: these drive the daemon above the store.

use super::*;

#[tokio::test]
async fn detect_communities_assigns_deterministic_ids_by_natural_key() {
    // D4 invariant 2: community_id is DETERMINISTIC — communities are ranked
    // 1..k by the natural key (file_path, line_start, …) of their smallest
    // member, so an identical graph always yields identical ids. Two disjoint
    // triangles ⇒ two communities; the one holding the earliest node is #1.
    let s = PgStore::test_store().await;
    let fid = create_test_folder(&s, &format!("commdet_{}", uuid::Uuid::new_v4())).await;
    let mut n = std::collections::HashMap::new();
    for (name, line) in [("a", 10), ("b", 20), ("c", 30), ("d", 40), ("e", 50), ("f", 60)] {
        let id = s
            .seed_node(&fid, "function", name, "a.rs", None, Some("()"), Some(line), Some(line + 1))
            .await
            .unwrap();
        n.insert(name, id);
    }
    // Two disjoint triangles: {a,b,c} and {d,e,f} (resolved calls).
    for (x, y) in [("a", "b"), ("b", "c"), ("c", "a"), ("d", "e"), ("e", "f"), ("f", "d")] {
        s.insert_edge(&fid, &n[x], sensei_store::pg_store::EdgeTarget::Node(&n[y]), "calls")
            .await
            .unwrap();
    }

    let read_ids = |s: &PgStore, n: &std::collections::HashMap<&str, uuid::Uuid>| {
        let ids: Vec<uuid::Uuid> = ["a", "b", "c", "d", "e", "f"].iter().map(|k| n[*k]).collect();
        let pool = s.pool().clone();
        async move {
            let mut out = Vec::new();
            for id in ids {
                let (v,): (Option<i32>,) =
                    query_as("SELECT community_id FROM sensei.nodes WHERE id=$1")
                        .bind(id)
                        .fetch_one(&pool)
                        .await
                        .unwrap();
                out.push(v);
            }
            out
        }
    };

    sensei_engine::tasks::code_index::community::detect_communities_for_folder(&s, &fid)
        .await
        .unwrap();
    let first: Vec<Option<i32>> = read_ids(&s, &n).await;
    // {a,b,c} share a community; {d,e,f} share another; triangle-a (earliest
    // natural key) is community 1, triangle-d is 2.
    assert_eq!(&first[0..3], &[Some(1), Some(1), Some(1)], "earliest triangle is community 1");
    assert_eq!(&first[3..6], &[Some(2), Some(2), Some(2)], "later triangle is community 2");

    // Invariant 5 after a REAL detect run (not just the hand-built replace):
    // claimed sum(node_count) == real nodes carrying a community_id.
    let (claimed,): (i64,) = query_as(
        "SELECT COALESCE(sum(node_count),0) FROM inference.communities WHERE folder_id=$1",
    )
    .bind(fid)
    .fetch_one(s.pool())
    .await
    .unwrap();
    let (real,): (i64,) = query_as(
        "SELECT count(*) FROM sensei.nodes WHERE folder_id=$1 AND community_id IS NOT NULL",
    )
    .bind(fid)
    .fetch_one(s.pool())
    .await
    .unwrap();
    assert_eq!(claimed, real, "per-folder claimed == real after detect_communities (invariant 5)");

    // Re-running over the identical graph yields the identical assignment.
    sensei_engine::tasks::code_index::community::detect_communities_for_folder(&s, &fid)
        .await
        .unwrap();
    let second: Vec<Option<i32>> = read_ids(&s, &n).await;
    assert_eq!(first, second, "identical graph ⇒ identical community ids (deterministic)");

    s.delete_nodes_by_folder(&fid).await.unwrap();
}

#[tokio::test]
async fn detect_communities_clears_stale_on_empty_folder() {
    // D4 invariant 5: running detection on a folder that has become empty
    // clears its stale community rows (the nodes.is_empty() → replace([]) path).
    let s = PgStore::test_store().await;
    let fid = create_test_folder(&s, &format!("commempty_{}", uuid::Uuid::new_v4())).await;
    s.upsert_community(&fid, 1, "stale", 3).await.unwrap();
    assert_eq!(s.list_communities(&fid).await.unwrap().len(), 1, "seeded a stale community");

    // No nodes exist for this folder → detection must clear the stale rows.
    sensei_engine::tasks::code_index::community::detect_communities_for_folder(&s, &fid)
        .await
        .unwrap();
    assert!(
        s.list_communities(&fid).await.unwrap().is_empty(),
        "an empty folder's stale communities are cleared"
    );

    s.delete_nodes_by_folder(&fid).await.unwrap();
}

#[tokio::test]
async fn community_coverage_full_singletons_inherit_file_community() {
    // D4.4: every node gets a community_id. A file's symbols with NO call/
    // import edge still land in a community via `parent_id` containment
    // (they cluster under the file), and any residual singleton inherits its
    // enclosing file community — so coverage is ~100% (invariant 5), not just
    // the nodes that happen to carry a resolved semantic edge.
    let s = PgStore::test_store().await;
    let fid = create_test_folder(&s, &format!("commcov_{}", uuid::Uuid::new_v4())).await;
    // A file with a struct + two methods, and NO edges between any of them.
    let file = s
        .seed_node(&fid, "file", "widget.rs", "src/widget.rs", None, None, Some(1), Some(99))
        .await
        .unwrap();
    sensei_store::pg_store::test_support::seed_node(
        &s,
        &fid,
        "struct",
        "Widget",
        "src/widget.rs",
        Some(&file),
        None,
        Some(2),
        Some(2),
    )
    .await
    .unwrap();
    sensei_store::pg_store::test_support::seed_node(
        &s,
        &fid,
        "method",
        "new",
        "src/widget.rs",
        Some(&file),
        Some("() -> Self"),
        Some(3),
        Some(5),
    )
    .await
    .unwrap();
    sensei_store::pg_store::test_support::seed_node(
        &s,
        &fid,
        "method",
        "render",
        "src/widget.rs",
        Some(&file),
        Some("(&self)"),
        Some(7),
        Some(20),
    )
    .await
    .unwrap();

    sensei_engine::tasks::code_index::community::detect_communities_for_folder(&s, &fid)
        .await
        .unwrap();

    let (total,): (i64,) = query_as("SELECT count(*) FROM sensei.nodes WHERE folder_id=$1")
        .bind(fid)
        .fetch_one(s.pool())
        .await
        .unwrap();
    let (covered,): (i64,) = query_as(
        "SELECT count(*) FROM sensei.nodes WHERE folder_id=$1 AND community_id IS NOT NULL",
    )
    .bind(fid)
    .fetch_one(s.pool())
    .await
    .unwrap();
    assert_eq!(total, 4, "seeded 4 nodes");
    assert_eq!(
        covered, total,
        "every node carries a community_id (singletons inherit the file community)"
    );

    // per-folder integrity still holds with the broadened coverage.
    let (claimed,): (i64,) = query_as(
        "SELECT COALESCE(sum(node_count),0) FROM inference.communities WHERE folder_id=$1",
    )
    .bind(fid)
    .fetch_one(s.pool())
    .await
    .unwrap();
    assert_eq!(claimed, covered, "claimed == real (invariant 5)");

    s.delete_nodes_by_folder(&fid).await.unwrap();
}

#[tokio::test]
async fn community_adjacency_includes_extends() {
    // D4.4: the adjacency set is broadened to calls,imports,extends,references
    // (the dead `implements` is dropped). Two classes in DIFFERENT files
    // (so `parent_id` containment does NOT group them) linked only by an
    // `extends` edge land in the SAME community — before D4b, `extends` was
    // ignored and they would be separate singletons.
    let s = PgStore::test_store().await;
    let fid = create_test_folder(&s, &format!("commext_{}", uuid::Uuid::new_v4())).await;
    let base = s
        .seed_node(&fid, "class", "Base", "src/base.rs", None, Some("class Base"), Some(1), Some(5))
        .await
        .unwrap();
    let derived = s
        .seed_node(
            &fid,
            "class",
            "Derived",
            "src/derived.rs",
            None,
            Some("class Derived"),
            Some(1),
            Some(5),
        )
        .await
        .unwrap();
    s.insert_edge(&fid, &derived, sensei_store::pg_store::EdgeTarget::Node(&base), "extends")
        .await
        .unwrap();

    sensei_engine::tasks::code_index::community::detect_communities_for_folder(&s, &fid)
        .await
        .unwrap();

    let cid = |id: uuid::Uuid| {
        let pool = s.pool().clone();
        async move {
            let (v,): (Option<i32>,) =
                query_as("SELECT community_id FROM sensei.nodes WHERE id=$1")
                    .bind(id)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            v
        }
    };
    let cb = cid(base).await;
    let cd = cid(derived).await;
    assert!(cb.is_some(), "extends-linked class carries a community");
    assert_eq!(cb, cd, "extends-linked classes share a community (broadened adjacency)");

    s.delete_nodes_by_folder(&fid).await.unwrap();
}

#[tokio::test]
async fn god_node_ids_rank_by_adjacency_not_by_a_stored_column() {
    // A community's god_node_ids are its top-5 members by degree. Degree is
    // counted from the adjacency `detect_communities_for_folder` has already
    // built from the edges — NOT read back from a `nodes.degree` cache that a
    // separate barrier had to populate first (56 of 430,988 rows were measurably
    // stale, and that drift produced wrong god nodes in 4 live communities).
    //
    // Two things give this test teeth:
    // The hub is LAST in natural-key order, so a ranking that fell back to the
    // tie-break alone — which is what a missing degree signal degrades to — would
    // put it last instead of first.
    let s = PgStore::test_store().await;
    let fid = create_test_folder(&s, &format!("godnode_{}", uuid::Uuid::new_v4())).await;
    let a = s
        .seed_node(&fid, "function", "a", "a.rs", None, Some("()"), Some(1), Some(2))
        .await
        .unwrap();
    let b = s
        .seed_node(&fid, "function", "b", "a.rs", None, Some("()"), Some(3), Some(4))
        .await
        .unwrap();
    let c = s
        .seed_node(&fid, "function", "c", "a.rs", None, Some("()"), Some(5), Some(6))
        .await
        .unwrap();
    let hub = s
        .seed_node(&fid, "function", "hub", "a.rs", None, Some("()"), Some(9), Some(10))
        .await
        .unwrap();
    // a→hub, b→hub, c→hub, a→b. Adjacency degrees: hub=3, a=2, b=2, c=1.
    s.insert_edge(&fid, &a, sensei_store::pg_store::EdgeTarget::Node(&hub), "calls").await.unwrap();
    s.insert_edge(&fid, &b, sensei_store::pg_store::EdgeTarget::Node(&hub), "calls").await.unwrap();
    s.insert_edge(&fid, &c, sensei_store::pg_store::EdgeTarget::Node(&hub), "calls").await.unwrap();
    s.insert_edge(&fid, &a, sensei_store::pg_store::EdgeTarget::Node(&b), "calls").await.unwrap();

    sensei_engine::tasks::code_index::community::detect_communities_for_folder(&s, &fid)
        .await
        .unwrap();

    // The subject is the HUB'S community, wherever the partition put it:
    // this graph's modularity ties between one community and a split, and
    // the deterministic Leiden order takes the split — reading row 1 by
    // community_id tested the partition, not the ranking.
    let rows: Vec<(Vec<uuid::Uuid>,)> =
        query_as("SELECT god_node_ids FROM inference.communities WHERE folder_id=$1")
            .bind(fid)
            .fetch_all(s.pool())
            .await
            .unwrap();
    let god = rows
        .iter()
        .map(|(g,)| g)
        .find(|g| g.contains(&hub))
        .expect("the hub's community lists it among its god nodes");
    assert_eq!(
        god.first(),
        Some(&hub),
        "the hub ranks first within its community from the adjacency, \
         despite being last by natural key"
    );
    assert!(rows.iter().all(|(g,)| g.len() <= 5), "at most 5 god nodes per community");

    s.delete_nodes_by_folder(&fid).await.unwrap();
}

#[tokio::test]
async fn community_description_authoritative_write_is_honest_null() {
    // D4.5 never-fabricate: the authoritative detection write leaves every
    // community's description NULL with props.source='null' — honest-empty,
    // NEVER a static template. (Model prose is stamped later, off-barrier, by
    // enrich_community_descriptions.) The Done-gate keys on
    // props.source ∈ {'narration-cache','null'}.
    let s = PgStore::test_store().await;
    let fid = create_test_folder(&s, &format!("commdesc_{}", uuid::Uuid::new_v4())).await;
    let a = s
        .seed_node(&fid, "function", "a", "a.rs", None, Some("()"), Some(1), Some(2))
        .await
        .unwrap();
    let b = s
        .seed_node(&fid, "function", "b", "a.rs", None, Some("()"), Some(3), Some(4))
        .await
        .unwrap();
    s.insert_edge(&fid, &a, sensei_store::pg_store::EdgeTarget::Node(&b), "calls").await.unwrap();

    sensei_engine::tasks::code_index::community::detect_communities_for_folder(&s, &fid)
        .await
        .unwrap();

    let rows: Vec<(Option<String>, serde_json::Value)> =
        query_as("SELECT description, props FROM inference.communities WHERE folder_id=$1")
            .bind(fid)
            .fetch_all(s.pool())
            .await
            .unwrap();
    assert!(!rows.is_empty(), "at least one community was written");
    for (desc, props) in &rows {
        assert_eq!(*desc, None, "description is honest-NULL without a gateway");
        let source = props.get("source").and_then(|v| v.as_str());
        assert_eq!(source, Some("null"), "props.source records the honest-empty provenance");
        assert_ne!(source, Some("template"), "never a templated description (never-fabricate)");
    }

    s.delete_nodes_by_folder(&fid).await.unwrap();
}

#[tokio::test]
async fn graph_nodes_and_tree_expose_fqn_and_containers() {
    // Phase 7.2: the graph/nodes projection (get_nodes_scoped) carries `fqn` +
    // `resolved` so the Atlas can key symbols by moniker, and /tree (build_tree)
    // nests the Phase-5 type/module containers (file → type → method) via
    // parent_id. These are the two projections the retrieval endpoints delegate to.
    let s = PgStore::test_store().await;
    let fid = create_test_folder(&s, &format!("retr_{}", uuid::Uuid::new_v4())).await;

    // file → struct container → method(fqn), nested by parent_id (Phase 5 shape).
    let file_id = s
        .seed_node(&fid, "file", "lib.rs", "src/lib.rs", None, None, Some(1), Some(9))
        .await
        .unwrap();
    let type_id = s
        .seed_node(
            &fid,
            "struct",
            "Widget",
            "src/lib.rs",
            Some(&file_id),
            Some("struct Widget"),
            Some(2),
            Some(6),
        )
        .await
        .unwrap();
    let method_fqn = "rust·pkg·lib·Widget·render";
    let method_id = s
        .seed_node_by_fqn(
            &fid,
            method_fqn,
            "method",
            "render",
            Some("rust"),
            Some(sensei_store::pg_store::FqnDef {
                file_path: "src/lib.rs",
                signature: Some("fn render(&self)"),
                line_start: Some(3),
                line_end: Some(5),
                is_exported: true,
                parent_id: Some(&type_id),
            }),
        )
        .await
        .unwrap();

    // ── graph/nodes exposes fqn + resolved ──
    let nodes = s.get_nodes_scoped(&[fid]).await.unwrap();
    let method = nodes.iter().find(|n| n["name"] == "render").expect("method node in projection");
    assert_eq!(sensei_model::util::json_uuid(&method["id"]), Some(method_id), "same method node");
    assert_eq!(
        method["fqn"].as_str(),
        Some(method_fqn),
        "get_nodes_scoped workspaces the node's fqn"
    );
    assert_eq!(method["resolved"].as_bool(), Some(true), "and its resolved flag");
    assert_eq!(
        method["is_test"].as_bool(),
        Some(false),
        "and its is_test flag (default false here)"
    );

    // ── /tree nests the type container → method (Phase 5 parent_id) ──
    let folders = s.get_folders_scoped(&[fid]).await.unwrap();
    let tree = sensei_engine::code_tree::build_tree(&folders, &nodes);
    let files = tree["tree"][0]["nodes"].as_array().expect("folder root nodes");
    let file = files.iter().find(|n| n["name"] == "lib.rs").expect("file node under folder");
    let widget = file["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "Widget")
        .expect("type container nested under file");
    assert_eq!(widget["kind"], "struct", "the type container carries its kind");
    let render = widget["children"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "render")
        .expect("method nested under the type container");
    assert_eq!(render["kind"], "method", "the method nests under the type container (Phase 5)");

    s.delete_nodes_by_folder(&fid).await.unwrap();
}
