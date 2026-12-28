//! A request waiting on the database gives up when the database restarts
//! (sensei-core #35).
//!
//! After a host sleep the Postgres VM is gone but its port forward keeps the
//! daemon's sockets open, so a statement in flight waits for an answer that
//! never comes — and its request with it, holding a pool slot. When the server
//! comes back (a new start time, watched daemon-wide by the core), every
//! request still waiting answers 503 instead, which hands its connection back.
//!
//! The 503 says the outcome is UNKNOWN, not "retry": the restart is noticed up
//! to a minute late, so a request may already have committed on the new server.
//!
//! No time limit: gateway calls and model provisioning legitimately run for
//! minutes, and a restart is the one moment a waiting statement is known dead.

use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Json, Response};
use tokio::sync::watch;

/// Answer `req` through `next`, or 503 if the database restarts first.
pub async fn abandon_on_db_restart(
    mut restarts: watch::Receiver<u64>,
    req: Request,
    next: Next,
) -> Response {
    // Restarts before this request are not its own: it talks to the new server.
    restarts.borrow_and_update();
    let restarted = async move {
        match restarts.changed().await {
            Ok(()) => {}
            // No watcher left to say: a gone watch is not a restart.
            Err(_) => std::future::pending().await,
        }
    };
    tokio::select! {
        res = next.run(req) => res,
        () = restarted => restarted_response(),
    }
}

fn restarted_response() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(serde_json::json!({
            "ok": false,
            "reason": "db_restarted",
            "message": "The database restarted while this request was in progress, so its outcome is unknown. Check the current state before repeating it.",
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use std::time::Duration;
    use tower::ServiceExt;

    fn app(restarts: watch::Receiver<u64>) -> axum::Router {
        axum::Router::new()
            .route("/quick", axum::routing::get(|| async { "ok" }))
            .route("/stuck", axum::routing::get(std::future::pending::<&'static str>))
            .layer(axum::middleware::from_fn(move |req, next| {
                abandon_on_db_restart(restarts.clone(), req, next)
            }))
    }

    fn get(path: &str) -> axum::http::Request<axum::body::Body> {
        axum::http::Request::builder().uri(path).body(axum::body::Body::empty()).unwrap()
    }

    /// The stranded request: waiting on a statement the old server took with
    /// it. A restart answers it 503, saying why, so its slot is handed back.
    #[tokio::test]
    async fn a_request_waiting_through_a_restart_answers_503() {
        let (tx, rx) = watch::channel(0u64);
        let pending = tokio::spawn(app(rx).oneshot(get("/stuck")));
        tokio::time::sleep(Duration::from_millis(50)).await;
        tx.send_modify(|n| *n += 1);
        let res = tokio::time::timeout(Duration::from_secs(2), pending)
            .await
            .expect("the restart ends the wait")
            .unwrap()
            .unwrap();
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = axum::body::to_bytes(res.into_body(), 4096).await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["reason"], "db_restarted", "{body}");
        // The request may already have committed on the new server before the
        // restart was noticed: its outcome is unknown, so it must not be
        // presented as safe to repeat.
        let message = body["message"].as_str().unwrap_or_default();
        assert!(message.contains("unknown"), "{message}");
        assert!(!message.to_lowercase().contains("retry"), "{message}");
    }

    /// A restart BEFORE the request arrived is not this request's: it talks to
    /// the new server and must not be cut.
    #[tokio::test]
    async fn a_restart_before_the_request_does_not_cut_it() {
        let (tx, rx) = watch::channel(0u64);
        tx.send_modify(|n| *n += 1);
        let res = app(rx).oneshot(get("/quick")).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }

    /// With no watcher left (the daemon never started one, or it ended) the
    /// request simply runs — a gone watch is not a restart.
    #[tokio::test]
    async fn a_gone_watch_is_not_a_restart() {
        let (tx, rx) = watch::channel(0u64);
        drop(tx);
        let res = tokio::time::timeout(Duration::from_secs(2), app(rx).oneshot(get("/quick")))
            .await
            .expect("answers")
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
}
