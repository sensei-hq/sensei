//! `add-code-read-provenance`: what the index has not processed in a scope.
use super::*;

async fn folder(s: &PgStore, tag: &str) -> (uuid::Uuid, uuid::Uuid, String) {
    let uid = uuid::Uuid::new_v4().simple().to_string()[..8].to_string();
    let base = format!("/_test/coderead_{tag}_{uid}");
    let watch =
        s.add_watch_root(&base, &format!("cr_{uid}"), &serde_json::json!([])).await.unwrap();
    let abs = format!("{base}/repo");
    let id = crate::tasks::test_support::seed_repo_folder(s, &watch, &format!("cr_{uid}"), &abs)
        .await
        .unwrap();
    (watch, id, abs)
}

/// Discovered and not yet parsed counts; parsed, skipped, and another folder's
/// files do not. Live 2026-11-29: a checkout reading `indexed` with 2,840 such
/// files, and every search in it answering "not found".
///
/// Breaking mutation: drop `skip_reason IS NULL` — a vendored or unsupported
/// file would be reported as waiting for ever.
#[tokio::test]
async fn unparsed_files_in_scope_count_only_what_awaits_a_parse() {
    let s = pg_store().await;
    let (watch, id, abs) = folder(&s, "a").await;
    let (watch_b, other, _) = folder(&s, "b").await;
    for p in ["src/b.rs", "src/a.rs", "src/c.rs"] {
        crate::tasks::test_support::seed_file(&s, &id, p).await.unwrap();
    }
    s.mark_file_parsed(&id, "src/c.rs").await.unwrap();
    s.upsert_file_row(
        &crate::db::pg_store::FileFingerprint {
            folder_id: &id,
            file_path: "vendor/x.rs",
            mtime: 1,
            content_hash: "v",
        },
        Some(crate::classifiers::ScanSkipReason::Vendored),
    )
    .await
    .unwrap();
    crate::tasks::test_support::seed_file(&s, &other, "src/elsewhere.rs").await.unwrap();

    let (count, sample) = s.unparsed_files_in_scope(&[id], 1).await.unwrap();
    assert_eq!(count, 2, "a.rs and b.rs");
    assert_eq!(sample, vec![format!("{abs}/src/a.rs")], "sorted, limited");

    let (none, empty) = s.unparsed_files_in_scope(&[], 20).await.unwrap();
    assert_eq!((none, empty.len()), (0, 0));

    s.remove_watch_root(&watch).await.ok();
    s.remove_watch_root(&watch_b).await.ok();
}
