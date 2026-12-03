//! Moved from `db/pg_store/tests/tasks_tests.rs`: these drive the daemon above the store.

use super::*;
use sensei_store::pg_store::test_support::LINEAGE_TEST_ID;

/// The restart list must carry what is STILL broken, not what has ever broken.
///
/// A job that failed and later succeeded is fixed; listing it would put finished
/// work back on the queue. So the view keeps a job only when its most recent
/// execution is the failure — and it reports `attempts` (failures accumulated)
/// beside `max_retry` (the runner's counter), because the gap between them is
/// the poison-pill signal: a job re-discovered and re-failed each pass climbs
/// `attempts` while `max_retry` stays flat. That shape produced 17,577,049 rows
/// over 43,312 paths before the stage-3 barrier reached production.
#[tokio::test]
async fn task_failures_lists_only_jobs_whose_latest_run_failed_and_counts_their_attempts() {
    let s = PgStore::test_store().await;
    let fp = format!("/_test/failures/{}", uuid::Uuid::new_v4());
    let kind = sensei_engine::tasks::TaskKind::ProcessFile.to_string();

    // "stuck" — failed twice and never recovered. Belongs on the restart list,
    // with both failures counted.
    for attempt in 0..2 {
        let id = s
            .start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
                task_id: 1,
                parent_task_id: None,
                task_kind: &kind,
                folder_path: &fp,
                path: "src/stuck.rs",
                retry_number: attempt,
                retried_from: None,
            })
            .await
            .unwrap();
        s.fail_task_execution(&id, 5, "boom: no files row for src/stuck.rs, metric churn")
            .await
            .unwrap();
    }

    // "recovered" — failed once, then succeeded. Must NOT appear.
    let failed = s
        .start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
            task_id: 2,
            parent_task_id: None,
            task_kind: &kind,
            folder_path: &fp,
            path: "recovered.rs",
            retry_number: 0,
            retried_from: None,
        })
        .await
        .unwrap();
    s.fail_task_execution(&failed, 5, "boom: transient").await.unwrap();
    let ok = s
        .start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
            task_id: 2,
            parent_task_id: None,
            task_kind: &kind,
            folder_path: &fp,
            path: "recovered.rs",
            retry_number: 1,
            retried_from: None,
        })
        .await
        .unwrap();
    s.complete_task_execution(&ok, 1, 5, None).await.unwrap();

    let rows: Vec<(String, i64, i32)> = sqlx_core::query_as::query_as(
        "SELECT path, attempts, max_retry FROM activity.task_failures \
          WHERE folder_path = $1 ORDER BY path",
    )
    .bind(&fp)
    .fetch_all(s.pool())
    .await
    .unwrap();

    assert_eq!(
        rows.iter().map(|(p, _, _)| p.as_str()).collect::<Vec<_>>(),
        vec!["src/stuck.rs"],
        "only the job whose latest run failed — a recovered job is finished work, not a restart"
    );
    assert_eq!(rows[0].1, 2, "both failures counted, so a poison pill is visible as one number");
    assert_eq!(rows[0].2, 1, "beside the runner's own retry counter");

    // The signature collapses the path out, so many files failing one way group
    // as one cause rather than one cause per file.
    let (sig,): (String,) = sqlx_core::query_as::query_as(
        "SELECT error_signature FROM activity.task_failures WHERE folder_path = $1 LIMIT 1",
    )
    .bind(&fp)
    .fetch_one(s.pool())
    .await
    .unwrap();
    assert!(!sig.contains("src/stuck.rs"), "path collapsed out of the signature, got {sig:?}");
    // And the NON-path subject survives, deliberately. `path` is overloaded the
    // way `folder_path` is — 32 of the live failing jobs carry a metric name
    // (`churn`, `duplication`, `quality`) rather than a file. Those are the
    // subject, like an fqn or a language, and collapsing them would merge
    // genuinely different failures into one unreadable group.
    assert!(sig.contains("metric churn"), "a non-path subject is kept, got {sig:?}");

    sqlx_core::query::query("DELETE FROM activity.task_executions WHERE folder_path = $1")
        .bind(&fp)
        .execute(s.pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn reconcile_orphaned_task_executions_terminates_only_prior_session_running() {
    // D6b: on boot, a `running` task_execution row left over from a dead
    // daemon session (started before this session's start time) can never
    // complete — its in-memory task is gone. Reconcile flips it to a
    // terminal `failed`; a row from THIS session (started at/after the
    // cutoff) and an already-terminal row are both left untouched.
    let s = PgStore::test_store().await;
    let fp = format!("/_test/reconcile/{}", uuid::Uuid::new_v4());

    // A — orphaned: running, started well before the cutoff (prior session).
    let a = s
        .start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
            task_id: 1,
            parent_task_id: None,
            task_kind: &sensei_engine::tasks::TaskKind::ProcessFile.to_string(),
            folder_path: &fp,
            path: "a",
            retry_number: 0,
            retried_from: None,
        })
        .await
        .unwrap();
    sqlx_core::query::query(
        "UPDATE activity.task_executions SET started_at = now() - interval '2 hours' WHERE id = $1",
    )
    .bind(a)
    .execute(s.pool())
    .await
    .unwrap();
    // B — this session: running, started at now() (after the cutoff).
    let b = s
        .start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
            task_id: 2,
            parent_task_id: None,
            task_kind: &sensei_engine::tasks::TaskKind::ProcessFile.to_string(),
            folder_path: &fp,
            path: "b",
            retry_number: 0,
            retried_from: None,
        })
        .await
        .unwrap();
    // C — already terminal from a prior session: must not be re-touched.
    let c = s
        .start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
            task_id: 3,
            parent_task_id: None,
            task_kind: &sensei_engine::tasks::TaskKind::ProcessFile.to_string(),
            folder_path: &fp,
            path: "c",
            retry_number: 0,
            retried_from: None,
        })
        .await
        .unwrap();
    sqlx_core::query::query(
            "UPDATE activity.task_executions SET status = 'completed', started_at = now() - interval '2 hours' WHERE id = $1")
            .bind(c).execute(s.pool()).await.unwrap();

    // Cutoff sits between the prior-session rows (−2h) and this session (now).
    let cutoff = chrono::Utc::now() - chrono::Duration::hours(1);
    // D — boundary: running, started EXACTLY at the cutoff. The sweep is
    // exclusive (`started_at < cutoff`), so a row at session_start belongs
    // to this session and must be left running — locks the `<` vs `<=` line.
    let d = s
        .start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
            task_id: 4,
            parent_task_id: None,
            task_kind: &sensei_engine::tasks::TaskKind::ProcessFile.to_string(),
            folder_path: &fp,
            path: "d",
            retry_number: 0,
            retried_from: None,
        })
        .await
        .unwrap();
    sqlx_core::query::query("UPDATE activity.task_executions SET started_at = $2 WHERE id = $1")
        .bind(d)
        .bind(cutoff)
        .execute(s.pool())
        .await
        .unwrap();

    let n = s.reconcile_orphaned_task_executions(cutoff).await.unwrap();
    assert!(n >= 1, "at least the one orphaned running row is reconciled, got {n}");

    let (a_status, a_completed, a_err): (
        String,
        Option<chrono::DateTime<chrono::Utc>>,
        Option<String>,
    ) = query_as(
        "SELECT status, completed_at, error_message FROM activity.task_executions WHERE id = $1",
    )
    .bind(a)
    .fetch_one(s.pool())
    .await
    .unwrap();
    assert_eq!(a_status, "failed", "orphaned running row is marked failed");
    assert!(a_completed.is_some(), "reconciled row gets a completed_at");
    assert!(a_err.is_some(), "reconciled row records why it was terminated");

    let (b_status, b_completed): (String, Option<chrono::DateTime<chrono::Utc>>) =
        query_as("SELECT status, completed_at FROM activity.task_executions WHERE id = $1")
            .bind(b)
            .fetch_one(s.pool())
            .await
            .unwrap();
    assert_eq!(b_status, "running", "this session's in-flight row is left running");
    assert!(b_completed.is_none(), "this session's row keeps a null completed_at");

    let (c_status,): (String,) =
        query_as("SELECT status FROM activity.task_executions WHERE id = $1")
            .bind(c)
            .fetch_one(s.pool())
            .await
            .unwrap();
    assert_eq!(c_status, "completed", "an already-terminal row is not re-touched");

    let (d_status,): (String,) =
        query_as("SELECT status FROM activity.task_executions WHERE id = $1")
            .bind(d)
            .fetch_one(s.pool())
            .await
            .unwrap();
    assert_eq!(d_status, "running", "a row exactly at the cutoff is this session's — left running");

    // Cleanup.
    sqlx_core::query::query("DELETE FROM activity.task_executions WHERE folder_path = $1")
        .bind(&fp)
        .execute(s.pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn rollup_keeps_failures_raw_and_is_idempotent() {
    // The execution log grew to 4.8M rows / 1.5 GB in 69 days with nothing
    // pruning it. Retention rolls old rows into a daily bucket and deletes
    // them — except failures, whose error_message is the reason to keep a
    // log at all.
    let s = PgStore::test_store().await;
    let fp = format!("/_test/rollup/{}", uuid::Uuid::new_v4());
    let kind = sensei_engine::tasks::TaskKind::ProcessFile.to_string();

    // Three old rows: two completed, one failed. All past the 14d window.
    for (tid, status) in [(901i64, "completed"), (902, "completed"), (903, "failed")] {
        let id = s
            .start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
                task_id: tid,
                parent_task_id: None,
                task_kind: &kind,
                folder_path: &fp,
                path: "x",
                retry_number: 0,
                retried_from: None,
            })
            .await
            .unwrap();
        sqlx_core::query::query(
            "UPDATE activity.task_executions \
                    SET started_at = now() - interval '30 days', status = $2, duration_ms = 10 \
                  WHERE id = $1",
        )
        .bind(id)
        .bind(status)
        .execute(s.pool())
        .await
        .unwrap();
    }

    let (rolled, pruned) = s.rollup_and_prune_task_executions(14, 90).await.unwrap();
    assert!(rolled >= 1 && pruned >= 2, "rolled={rolled} pruned={pruned}");

    let remaining: (i64,) =
        query_as("SELECT count(*) FROM activity.task_executions WHERE folder_path = $1")
            .bind(&fp)
            .fetch_one(s.pool())
            .await
            .unwrap();
    assert_eq!(remaining.0, 1, "the FAILED row survives; the completed ones are rolled up");

    let (status,): (String,) =
        query_as("SELECT status FROM activity.task_executions WHERE folder_path = $1")
            .bind(&fp)
            .fetch_one(s.pool())
            .await
            .unwrap();
    assert_eq!(status, "failed", "and it is the failure that was kept");

    // Idempotency is the load-bearing property: the raw rows are GONE after
    // the first pass, so an additive upsert would double-count on every
    // re-run with no source left to correct it from.
    let day_runs = |s: PgStore, fp: String| async move {
        let r: (i64,) = query_as(
            "SELECT coalesce(sum(runs),0)::int8 FROM activity.task_execution_daily d \
                  WHERE d.day = (now() - interval '30 days')::date \
                    AND d.task_kind::text = 'process_file'",
        )
        .fetch_one(s.pool())
        .await
        .unwrap();
        let _ = fp;
        r.0
    };
    let first = day_runs(s.clone(), fp.clone()).await;
    s.rollup_and_prune_task_executions(14, 90).await.unwrap();
    let second = day_runs(s.clone(), fp.clone()).await;
    assert_eq!(first, second, "re-running the rollup must not double-count");

    sqlx_core::query::query("DELETE FROM activity.task_executions WHERE folder_path = $1")
        .bind(&fp)
        .execute(s.pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn start_task_execution_records_retry_number() {
    // D6c: a re-driven task carries its attempt count, and the execution
    // record must persist it (`task_executions.retry_number`, currently
    // always 0) so retries are observable on the logs/health screen.
    let s = PgStore::test_store().await;
    let fp = format!("/_test/retrynum/{}", uuid::Uuid::new_v4());
    let id = s
        .start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
            task_id: 77,
            parent_task_id: None,
            task_kind: &sensei_engine::tasks::TaskKind::ProcessFile.to_string(),
            folder_path: &fp,
            path: "a.rs",
            retry_number: 2,
            retried_from: None,
        })
        .await
        .unwrap();

    let (rn,): (i32,) = query_as("SELECT retry_number FROM activity.task_executions WHERE id = $1")
        .bind(id)
        .fetch_one(s.pool())
        .await
        .unwrap();
    assert_eq!(rn, 2, "the recorded retry_number matches the attempt");

    sqlx_core::query::query("DELETE FROM activity.task_executions WHERE folder_path = $1")
        .bind(&fp)
        .execute(s.pool())
        .await
        .unwrap();
}

/// A task the watchdog abandons stops existing: nothing reports it as a class.
/// The count is per day and kind, and the worst offenders are named by kind
/// AND path, because "process_file timed out" says nothing about which file.
///
/// The failures are written with the executor's own message, so a change to
/// what the watchdog writes cannot leave this query matching nothing.
#[tokio::test]
async fn watchdog_abandonments_count_per_day_and_name_the_worst_offenders() {
    let s = PgStore::test_store().await;
    let fp = format!("/_test/watchdog/{}", uuid::Uuid::new_v4());
    let file = sensei_engine::tasks::TaskKind::ProcessFile;
    let group = sensei_engine::tasks::TaskKind::ComputeGroupMetrics;
    let abandon = |kind: &sensei_engine::tasks::TaskKind| {
        sensei_engine::tasks::executor::watchdog_message(kind, 7, kind.watchdog_timeout())
    };

    let fail = async |kind: &sensei_engine::tasks::TaskKind, path: &str, message: String| {
        let id = s
            .start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
                task_id: 7,
                parent_task_id: None,
                task_kind: &kind.to_string(),
                folder_path: &fp,
                path,
                retry_number: 0,
                retried_from: None,
            })
            .await
            .unwrap();
        s.fail_task_execution(&id, 180_000, &message).await.unwrap();
        id
    };
    for _ in 0..3 {
        fail(&file, "src/huge.rs", abandon(&file)).await;
    }
    fail(&file, "src/other.rs", abandon(&file)).await;
    fail(&group, "", abandon(&group)).await;
    // A failure that is not the watchdog's is not an abandonment.
    fail(&file, "src/broken.rs", "parse error: unexpected token".to_string()).await;
    // One outside the window is not counted.
    let old = fail(&file, "src/huge.rs", abandon(&file)).await;
    sqlx_core::query::query(
        "UPDATE activity.task_executions SET started_at = now() - interval '30 days' WHERE id = $1",
    )
    .bind(old)
    .execute(s.pool())
    .await
    .unwrap();

    let a = s.watchdog_abandonments(7, 10).await.unwrap();

    let today = chrono::Utc::now().date_naive();
    let on = |kind: &str| {
        a.by_day.iter().find(|d| d.day == today && d.task_kind == kind).map(|d| d.count)
    };
    assert_eq!(on("process_file"), Some(4), "{:?}", a.by_day);
    assert_eq!(on("compute_group_metrics"), Some(1), "{:?}", a.by_day);
    assert_eq!(a.by_day.iter().map(|d| d.count).sum::<i64>(), 5, "only this window's abandonments");

    let worst = &a.worst[0];
    assert_eq!(
        (worst.task_kind.as_str(), worst.path.as_str(), worst.count),
        ("process_file", "src/huge.rs", 3)
    );
    assert!(a.worst.iter().all(|w| w.path != "src/broken.rs"), "{:?}", a.worst);
    assert_eq!(s.watchdog_abandonments(7, 1).await.unwrap().worst.len(), 1, "the limit holds");
}

/// The failures feed: terminal failures newest-first with kind, path, and
/// reason. Completed and still-running rows are not failures.
#[tokio::test]
async fn failed_tasks_lists_terminal_failures_with_reasons() {
    let s = PgStore::test_store().await;
    let fp = format!("/_test/failed/{}/repo", uuid::Uuid::new_v4());
    let start = async |kind: &str, path: &str| {
        s.start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
            task_id: 11,
            parent_task_id: None,
            task_kind: kind,
            folder_path: &fp,
            path,
            retry_number: 0,
            retried_from: None,
        })
        .await
        .unwrap()
    };
    let bad = start("process_file", "src/broken.rs").await;
    s.fail_task_execution(&bad, 120, "parse error: unexpected token").await.unwrap();
    let gone = start("process_file", "src/gone.rs").await;
    s.fail_task_execution(
        &gone,
        200_000,
        &sensei_engine::tasks::executor::watchdog_message(
            &sensei_engine::tasks::TaskKind::ProcessFile,
            11,
            sensei_engine::tasks::TaskKind::ProcessFile.watchdog_timeout(),
        ),
    )
    .await
    .unwrap();
    let ok = start("process_file", "src/fine.rs").await;
    s.complete_task_execution(&ok, 10, 50, None).await.unwrap();
    let _running = start("process_file", "src/slow.rs").await;

    let rows = s.failed_tasks(7, 100).await.unwrap();
    let paths: Vec<&str> = rows.iter().map(|r| r["path"].as_str().unwrap()).collect();
    assert!(paths.contains(&"src/broken.rs") && paths.contains(&"src/gone.rs"), "{paths:?}");
    assert!(!paths.contains(&"src/fine.rs") && !paths.contains(&"src/slow.rs"), "{paths:?}");
    let broken = rows.iter().find(|r| r["path"] == "src/broken.rs").unwrap();
    assert_eq!(broken["kind"], "process_file");
    assert_eq!(broken["error"], "parse error: unexpected token");
    assert_eq!(s.failed_tasks(7, 1).await.unwrap().len(), 1, "the limit holds");
}

/// Abandonments as per-task rows, not just aggregates: which task, where,
// when, and the watchdog reason.
#[tokio::test]
async fn abandoned_task_list_names_per_task_rows() {
    let s = PgStore::test_store().await;
    let fp = format!("/_test/abandoned-list/{}/repo", uuid::Uuid::new_v4());
    let fail = async |path: &str, message: String| {
        let id = s
            .start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
                task_id: 13,
                parent_task_id: None,
                task_kind: "process_file",
                folder_path: &fp,
                path,
                retry_number: 0,
                retried_from: None,
            })
            .await
            .unwrap();
        s.fail_task_execution(&id, 180_000, &message).await.unwrap();
    };
    fail(
        "src/huge.rs",
        sensei_engine::tasks::executor::watchdog_message(
            &sensei_engine::tasks::TaskKind::ProcessFile,
            13,
            sensei_engine::tasks::TaskKind::ProcessFile.watchdog_timeout(),
        ),
    )
    .await;
    fail("src/broken.rs", "parse error: unexpected token".to_string()).await;

    let rows = s.abandoned_task_list(7, 10).await.unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["path"], "src/huge.rs");
    assert_eq!(rows[0]["kind"], "process_file");
    assert!(rows[0]["error"].as_str().unwrap().starts_with("watchdog:"));
}

#[tokio::test]
async fn a_retry_names_the_exact_prior_attempt_row_and_its_task() {
    let s = PgStore::test_store().await;
    let old_id = LINEAGE_TEST_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let new_id = LINEAGE_TEST_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let fp = format!("/_test/lineage/{}", uuid::Uuid::new_v4());
    let kind = sensei_engine::tasks::TaskKind::ProcessFile.to_string();
    let first = s
        .start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
            task_id: old_id,
            parent_task_id: None,
            task_kind: &kind,
            folder_path: &fp,
            path: "src/a.rs",
            retry_number: 0,
            retried_from: None,
        })
        .await
        .unwrap();
    s.fail_task_execution(&first, 5, "boom").await.unwrap();
    // A new task retries it (new session ID, carried retry number).
    s.start_task_execution(&sensei_store::pg_store::TaskExecutionStart {
        task_id: new_id,
        parent_task_id: None,
        task_kind: &kind,
        folder_path: &fp,
        path: "src/a.rs",
        retry_number: 1,
        retried_from: Some(first),
    })
    .await
    .unwrap();
    let rows = s
        .task_execution_attempts(new_id, chrono::Utc::now() - chrono::Duration::hours(1))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["retriedFrom"], first.to_string());
    assert_eq!(rows[0]["retriedFromTaskId"].as_i64(), Some(old_id));
    // The first attempt names no lineage.
    let rows = s
        .task_execution_attempts(old_id, chrono::Utc::now() - chrono::Duration::hours(1))
        .await
        .unwrap();
    assert!(rows[0].get("retriedFrom").unwrap().is_null());
}
