//! Moved from `db/pg_store/relay/gate.rs`: these run the worker's lease sweep.

use super::*;
use sensei_relay::gate::GateOutcome;
use sensei_store::pg_store::relay::test_support::fx_gate;
use sensei_store::pg_store::relay::test_support::{fx_two_crews, t0, task_state, v7};
use sensei_store::pg_store::relay::*;
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn pass_runs_the_handed_over_gate_and_announces_it() {
    // The ticker's pass: sweep, then the gate for what the sweep handed
    // over, the outcome written and the agent task announced.
    use sensei_relay::gate::FakeGateRunner;
    let pg = PgStore::test_store().await;
    let (c1, _, _, a2, _, _) = fx_two_crews(&pg).await;
    let (t, g) = (v7(0xef), v7(0xf0));
    fx_gate(&pg, c1, a2, t, g).await;
    let (tx, mut rx) = tokio::sync::broadcast::channel(32);
    let fake = FakeGateRunner::new(GateOutcome::Merged { sha: "abc".into() });
    let rep = sensei_engine::tasks::relay_lease_sweep::pass(&pg, &tx, &fake, t0()).await.unwrap();
    assert_eq!(rep.gate_tasks, vec![g]);
    let seen = fake.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert_eq!((seen[0].branch.as_str(), seen[0].base_branch.as_str()), ("lane/x", "develop"));
    assert_eq!(task_state(&pg, t).await, "done");
    assert_eq!(task_state(&pg, g).await, "done");
    let mut ops = Vec::new();
    while let Ok(event) = rx.try_recv() {
        let v = serde_json::to_value(&event).unwrap();
        if v["entity"] == "task" {
            ops.push((v["data"]["op"].to_string(), v["data"]["task_id"].to_string()));
        }
    }
    assert!(
        ops.contains(&(json!("gate").to_string(), json!(t.to_string()).to_string())),
        "{ops:?}"
    );
    // Nothing left to gate: the runner is not asked.
    let rep = sensei_engine::tasks::relay_lease_sweep::pass(&pg, &tx, &fake, t0()).await.unwrap();
    assert!(rep.gate_tasks.is_empty());
    assert_eq!(fake.seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_gate_that_cannot_run_puts_its_ask_on_the_stream() {
    // #418: the gate's ask to the person is a decision like any other:
    // Needs you gains its row from the stream.
    use sensei_relay::gate::FakeGateRunner;
    let pg = PgStore::test_store().await;
    let (c1, _, _, a2, _, _) = fx_two_crews(&pg).await;
    let (t, g) = (v7(0xf1), v7(0xf2));
    fx_gate(&pg, c1, a2, t, g).await;
    let (tx, mut rx) = tokio::sync::broadcast::channel(32);
    let fake = FakeGateRunner::new(GateOutcome::Error("git not installed".into()));
    sensei_engine::tasks::relay_lease_sweep::pass(&pg, &tx, &fake, t0()).await.unwrap();
    let asked: Uuid = sqlx_core::query_scalar::query_scalar(
        "select id from relay.actions where kind = 'asked' and task_id = $1",
    )
    .bind(g)
    .fetch_one(pg.pool())
    .await
    .unwrap();
    let mut decisions = Vec::new();
    while let Ok(event) = rx.try_recv() {
        let v = serde_json::to_value(&event).unwrap();
        if v["entity"] == "decision" {
            decisions.push(v);
        }
    }
    assert_eq!(decisions.len(), 1, "{decisions:?}");
    assert_eq!(decisions[0]["action"], "add");
    assert_eq!(decisions[0]["data"]["id"], asked.to_string());
    assert_eq!(decisions[0]["data"]["crew_id"], c1.to_string());
    assert_eq!(decisions[0]["data"]["options"][0]["id"], GATE_RETRY_OPTION);
}
