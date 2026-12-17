//! Moved from `db/pg_store/tests/dojo_tests.rs`: these drive the daemon above the store.

use super::*;

#[tokio::test]
async fn suggest_binding_infers_from_git_owner_then_stops_once_bound() {
    let s = PgStore::test_store().await;
    let suffix = format!("suggestbind_{}", uuid::Uuid::new_v4());
    let (pid, fid) = create_test_workspace_and_folder(&s, &suffix).await;
    // An owner no other test uses: the database is shared, and a test that
    // connects an "acme" membership concurrently made "no membership yet" false.
    let owner = format!("acme{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
    // The workspace's repo is owned by it, in mixed case in the remote.
    sqlx_core::query::query("UPDATE sensei.folders SET remote_urls = $2 WHERE id = $1")
        .bind(fid)
        .bind(serde_json::json!([{
            "name": "origin",
            "url": format!("git@github.com:{}/widget.git", owner.to_uppercase()),
        }]))
        .execute(s.pool())
        .await
        .unwrap();
    assert_eq!(
        s.workspace_org_owners(&pid).await.unwrap(),
        vec![owner.clone()],
        "owner parsed + lowercased"
    );

    // No membership connected yet → no suggestion.
    assert!(sensei_engine::dojo::memberships::suggest_binding(&s, &pid).await.unwrap().is_none());

    // Connect a client membership covering "acme".
    let mid = uuid::Uuid::new_v4();
    s.create_dojo_membership(&NewDojoMembership {
        id: mid,
        registry_url: "http://localhost:7755".into(),
        tenant_key: format!("github/{owner}"),
        dojo_url: format!("http://localhost:7755/github/{owner}"),
        kind: "client".into(),
        org_slugs: vec![owner.clone()],
        role: "contributor".into(),
        authenticated_via: "device_code".into(),
        attribution_default: "anonymous".into(),
        sync_status: "healthy".into(),
    })
    .await
    .unwrap();

    // Now it suggests that membership, explaining which owner matched.
    let sug = sensei_engine::dojo::memberships::suggest_binding(&s, &pid)
        .await
        .unwrap()
        .expect("a suggestion");
    assert_eq!(sug.membership_id, mid);
    assert_eq!(sug.kind, "client");
    assert_eq!(sug.matched_slug, owner);
    assert_eq!(sug.tenant_key, format!("github/{owner}"));

    // Once the workspace is bound, the chip no longer applies.
    assert!(s.bind_workspace_to_dojo(&pid, Some(&mid)).await.unwrap());
    assert!(sensei_engine::dojo::memberships::suggest_binding(&s, &pid).await.unwrap().is_none());

    s.bind_workspace_to_dojo(&pid, None).await.unwrap();
    s.delete_dojo_membership(&mid).await.unwrap();
}

#[tokio::test]
async fn collective_preferences_defaults_and_upsert_roundtrip() {
    let pg = PgStore::test_store().await;
    use sensei_engine::collective::preferences::{self, CollectivePreferences};

    // Clean slate — the singleton row may linger from a prior run.
    sqlx_core::query::query("DELETE FROM sensei.collective_preferences")
        .execute(pg.pool())
        .await
        .unwrap();

    // Defaults-when-empty: no row → conservative defaults, updated_at None.
    assert!(pg.get_collective_preferences().await.unwrap().is_none());
    let defaults = preferences::get(&pg).await.unwrap();
    assert_eq!(defaults.destination, "none");
    assert_eq!(defaults.cadence, "manual");
    assert_eq!(defaults.attribution_default, "anonymous");
    assert_eq!(defaults.updated_at, None);

    // Upsert a validated body, then read it back.
    let body = serde_json::json!({
        "destination": "both", "cadence": "daily", "attribution_default": "named",
        "categories": { "memory": false, "guard": false }
    });
    let saved =
        preferences::set(&pg, CollectivePreferences::from_request(&body).unwrap()).await.unwrap();
    assert!(saved.updated_at.is_some(), "upsert assigns updated_at");

    let got = preferences::get(&pg).await.unwrap();
    assert_eq!(got.destination, "both");
    assert_eq!(got.cadence, "daily");
    assert_eq!(got.attribution_default, "named");
    assert_eq!(got.categories.get("memory"), Some(&false));
    assert_eq!(got.categories.get("guard"), Some(&false));
    assert_eq!(got.categories.get("pattern"), Some(&true));
    assert!(got.updated_at.is_some());

    // Re-upsert → still exactly one row (singleton), values fully replaced.
    let body2 = serde_json::json!({ "destination": "global", "cadence": "weekly" });
    preferences::set(&pg, CollectivePreferences::from_request(&body2).unwrap()).await.unwrap();
    let (n,): (i64,) =
        sqlx_core::query_as::query_as("SELECT count(*) FROM sensei.collective_preferences")
            .fetch_one(pg.pool())
            .await
            .unwrap();
    assert_eq!(n, 1, "singleton table holds exactly one row after re-upsert");
    let got2 = preferences::get(&pg).await.unwrap();
    assert_eq!(got2.destination, "global");
    assert_eq!(
        got2.categories.get("memory"),
        Some(&true),
        "full replace resets toggles to default"
    );

    // Cleanup.
    sqlx_core::query::query("DELETE FROM sensei.collective_preferences")
        .execute(pg.pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn tag_orgs_for_persona_tags_only_that_personas_memberships() {
    let s = PgStore::test_store().await;
    let suffix = format!("tagorgs_{}", uuid::Uuid::new_v4());
    let salt = &uuid::Uuid::new_v4().simple().to_string()[..8];
    let slot = format!("tagorgs{salt}");
    let other_slot = format!("tagorgx{salt}");
    let owner = format!("tagorg{salt}");
    let (pid, fid) = create_test_workspace_and_folder(&s, &suffix).await;

    // The workspace's repo is owned by `owner` (mixed case on the remote).
    sqlx_core::query::query("UPDATE sensei.folders SET remote_urls = $2 WHERE id = $1")
        .bind(fid)
        .bind(serde_json::json!([{
            "name": "origin",
            "url": format!("git@github.com:{}/widget.git", owner.to_uppercase()),
        }]))
        .execute(s.pool())
        .await
        .unwrap();

    let persona_id = uuid::Uuid::new_v4();
    let other_persona_id = uuid::Uuid::new_v4();
    for (id, one_slot) in [(&persona_id, &slot), (&other_persona_id, &other_slot)] {
        sqlx_core::query::query(
            "INSERT INTO sensei.personas (id, label, session_slot, verified_at) \
             VALUES ($1, $2, $2, now())",
        )
        .bind(id)
        .bind(one_slot)
        .execute(s.pool())
        .await
        .unwrap();
    }

    let mine = uuid::Uuid::new_v4();
    let theirs = uuid::Uuid::new_v4();
    for (mid, tenant) in [(&mine, owner.as_str()), (&theirs, "someone-else")] {
        s.create_dojo_membership(&NewDojoMembership {
            id: *mid,
            registry_url: "http://localhost:7755".into(),
            tenant_key: format!("github/{tenant}"),
            dojo_url: format!("http://localhost:7755/github/{tenant}"),
            kind: "personal".into(),
            org_slugs: vec![],
            role: "contributor".into(),
            authenticated_via: "github_oauth".into(),
            attribution_default: "anonymous".into(),
            sync_status: "healthy".into(),
        })
        .await
        .unwrap();
    }
    s.set_membership_persona(&mine, &persona_id).await.unwrap();
    s.set_membership_persona(&theirs, &other_persona_id).await.unwrap();

    // Untagged memberships never produce a suggestion (the live bug).
    assert!(
        sensei_engine::dojo::memberships::suggest_binding(&s, &pid).await.unwrap().is_none(),
        "no suggestion before org tagging"
    );

    // Tagging from the token's org list touches only this persona's row.
    let tagged = sensei_engine::dojo::memberships::tag_orgs_for_persona(
        &s,
        &slot,
        &[owner.to_uppercase(), "Unrelated-Org".into()],
    )
    .await
    .unwrap();
    assert_eq!(tagged, 1, "exactly this persona's membership is tagged");
    assert_eq!(
        s.get_dojo_membership(&mine).await.unwrap().unwrap().org_slugs,
        vec![owner.clone(), "unrelated-org".to_string()],
        "slugs stored normalised"
    );
    assert!(
        s.get_dojo_membership(&theirs).await.unwrap().unwrap().org_slugs.is_empty(),
        "the other persona's membership stays untagged"
    );

    // And now binding inference fires for the matching workspace.
    let sug = sensei_engine::dojo::memberships::suggest_binding(&s, &pid)
        .await
        .unwrap()
        .expect("a suggestion after tagging");
    assert_eq!(sug.membership_id, mine);
    assert_eq!(sug.matched_slug, owner);

    s.delete_dojo_membership(&mine).await.unwrap();
    s.delete_dojo_membership(&theirs).await.unwrap();
    for one_slot in [&slot, &other_slot] {
        sqlx_core::query::query("DELETE FROM sensei.personas WHERE session_slot = $1")
            .bind(one_slot)
            .execute(s.pool())
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn connect_team_links_matched_repos_and_reports_missing() {
    let s = PgStore::test_store().await;
    let salt = &uuid::Uuid::new_v4().simple().to_string()[..8];
    let owner = format!("acme{salt}");
    let key = format!("github.com/{owner}/widget");
    let (rid,): (uuid::Uuid,) = sqlx_core::query_as::query_as(
        "INSERT INTO sensei.repositories (repo_key, name) VALUES ($1, 'widget') RETURNING id",
    )
    .bind(&key)
    .fetch_one(s.pool())
    .await
    .unwrap();
    let repo = |name: &str| sensei_engine::dojo::team_connect::TeamRepo {
        name: name.to_string(),
        full_name: format!("{owner}/{name}"),
        clone_url: format!("https://github.com/{owner}/{name}.git"),
        default_branch: Some("main".to_string()),
    };
    let repos = vec![repo("widget"), repo("gadget")];
    let ws_name = format!("teamws{salt}");

    let report = sensei_engine::dojo::team_connect::connect_team(&s, &ws_name, &repos)
        .await
        .unwrap();
    assert!(report.workspace_created);
    assert_eq!(report.matched, vec![key.clone()]);
    assert_eq!(report.missing.len(), 1);
    assert_eq!(report.missing[0].name, "gadget");
    let (n,): (i64,) = sqlx_core::query_as::query_as(
        "SELECT count(*) FROM sensei.repositories_in_workspaces WHERE workspace_id = $1",
    )
    .bind(report.workspace_id)
    .fetch_one(s.pool())
    .await
    .unwrap();
    assert_eq!(n, 1, "the matched repo is linked exactly once");

    // Re-connect is idempotent: same workspace, no duplicate junction rows.
    let again = sensei_engine::dojo::team_connect::connect_team(&s, &ws_name, &repos)
        .await
        .unwrap();
    assert!(!again.workspace_created);
    assert_eq!(again.workspace_id, report.workspace_id);
    let (n,): (i64,) = sqlx_core::query_as::query_as(
        "SELECT count(*) FROM sensei.repositories_in_workspaces WHERE workspace_id = $1",
    )
    .bind(report.workspace_id)
    .fetch_one(s.pool())
    .await
    .unwrap();
    assert_eq!(n, 1);

    sqlx_core::query::query("DELETE FROM sensei.workspaces WHERE id = $1")
        .bind(report.workspace_id)
        .execute(s.pool())
        .await
        .unwrap();
    sqlx_core::query::query("DELETE FROM sensei.repositories WHERE id = $1")
        .bind(rid)
        .execute(s.pool())
        .await
        .unwrap();
}
