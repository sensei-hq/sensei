//! Moved from `db/pg_store/tests/delivery_tests.rs`: these drive the daemon above the store.

use sensei_store::pg_store::PgStore;
use sensei_store::pg_store::test_support::board;

#[tokio::test]
async fn board_figures_answer_every_sprint_and_predictability_from_one_replay() {
    let s = PgStore::test_store().await;
    let t = board(&s).await;
    let now = chrono::Utc::now();
    let figures = sensei_engine::sdlc::sprint_replay::board_figures(&s, t, now).await.unwrap();
    let sprints = sensei_engine::sdlc::sprint_replay::sprint_sdlc(&s, t, now).await.unwrap();
    assert_eq!(figures.by_sprint.len(), sprints.len());
    for (id, f) in &sprints {
        assert_eq!(
            serde_json::to_value(figures.by_sprint.get(id).unwrap()).unwrap(),
            serde_json::to_value(f).unwrap()
        );
    }
    let project = sensei_engine::sdlc::sprint_replay::project_sdlc(&s, t, now).await.unwrap();
    assert_eq!(figures.predictability.ok(), project.predictability);
    assert_eq!(figures.predictability.err(), project.reasons.get("predictability").copied());
}
