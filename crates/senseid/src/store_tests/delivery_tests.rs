//! Moved from `db/pg_store/tests/delivery_tests.rs`: these drive the daemon above the store.

use crate::db::pg_store::tests::delivery_tests::board;
use crate::db::pg_store::tests::pg_store;

#[tokio::test]
async fn board_figures_answer_every_sprint_and_predictability_from_one_replay() {
    let s = pg_store().await;
    let t = board(&s).await;
    let now = chrono::Utc::now();
    let figures = crate::sdlc::sprint_replay::board_figures(&s, t, now).await.unwrap();
    let sprints = crate::sdlc::sprint_replay::sprint_sdlc(&s, t, now).await.unwrap();
    assert_eq!(figures.by_sprint.len(), sprints.len());
    for (id, f) in &sprints {
        assert_eq!(
            serde_json::to_value(figures.by_sprint.get(id).unwrap()).unwrap(),
            serde_json::to_value(f).unwrap()
        );
    }
    let project = crate::sdlc::sprint_replay::project_sdlc(&s, t, now).await.unwrap();
    assert_eq!(figures.predictability.ok(), project.predictability);
    assert_eq!(figures.predictability.err(), project.reasons.get("predictability").copied());
}
