//! Moved from `db/pg_store/tests/activity_tests.rs`: these drive the daemon above the store.

use super::*;

#[tokio::test]
async fn unclassified_verdict_sessions_returns_only_in_window_unclassified() {
    use sensei_engine::tasks::handlers::tool_insights::HEALTH_VERDICT_WINDOW_DAYS;
    let s = PgStore::test_store().await;
    let now = chrono::Utc::now().timestamp_millis();
    let day_ms = 86_400_000i64;

    // (a) in-window PostToolUse, never classified → should appear.
    let pending_sid = format!("_test-unclassified-pending-{}", uuid::Uuid::new_v4());
    s.insert_hook_event(&HookEventRow {
        session_id: &pending_sid,
        assistant_family: "claude",
        event_type: "PostToolUse",
        tool_name: Some("Read"),
        cwd: None,
        ts: now,
        success: Some(true),
        payload: &serde_json::json!({"tool_response": "x"}),
    })
    .await
    .unwrap();

    // (b) in-window PostToolUse that already carries a verdict row → excluded.
    let classified_sid = format!("_test-unclassified-classified-{}", uuid::Uuid::new_v4());
    let ev_id = s
        .insert_hook_event(&HookEventRow {
            session_id: &classified_sid,
            assistant_family: "claude",
            event_type: "PostToolUse",
            tool_name: Some("Read"),
            cwd: None,
            ts: now,
            success: Some(true),
            payload: &serde_json::json!({"tool_response": "y"}),
        })
        .await
        .unwrap();
    s.upsert_verdicts_batch(&[(
        classified_sid.clone(),
        ev_id,
        Some("Read".to_string()),
        "used",
        0.9f32,
        "seed".to_string(),
    )])
    .await
    .unwrap();

    // (c) out-of-window PostToolUse (30 days old), unclassified → excluded.
    let old_sid = format!("_test-unclassified-old-{}", uuid::Uuid::new_v4());
    s.insert_hook_event(&HookEventRow {
        session_id: &old_sid,
        assistant_family: "claude",
        event_type: "PostToolUse",
        tool_name: Some("Read"),
        cwd: None,
        ts: now - 30 * day_ms,
        success: Some(true),
        payload: &serde_json::json!({"tool_response": "z"}),
    })
    .await
    .unwrap();

    let pending = s.unclassified_verdict_sessions(HEALTH_VERDICT_WINDOW_DAYS).await.unwrap();
    assert!(pending.contains(&pending_sid), "in-window unclassified session is pending");
    assert!(!pending.contains(&classified_sid), "already-classified session excluded");
    assert!(!pending.contains(&old_sid), "out-of-window session excluded");
}
