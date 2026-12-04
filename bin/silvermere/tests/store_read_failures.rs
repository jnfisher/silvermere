//! #46: a store read a waiting state needs is answered when it fails, not dropped.
//!
//! The pool is closed under a running store, so every character read below fails. Each
//! job must produce exactly one `EngineInput::Custom` for its session: one answer per
//! job, or a second answer goes unnoticed. The session ids are distinct, so a second
//! answer would repeat an id and leave another job unanswered.
//!
//! The pool is reconnected before the job queue closes. The persistence worker retries
//! a closed pool forever, so the final flush would otherwise hang the test on the wrong
//! failure.

use crate::common;

use std::time::Duration;

use silvermere::store::{self, Job};
use silvermere_engine::gangs::{GangQuery, OfflineOp};
use silvermere_engine::{EngineInput, SessionId};

const WAIT: Duration = Duration::from_secs(5);

#[tokio::test]
async fn a_closed_pool_gets_an_answer_for_every_read() {
    let (t, _url) = common::seeded(&[]).await;
    let db = t.db().clone();
    let (persist, worker) =
        silvermere_db::Persist::spawn(db.clone(), silvermere_db::PersistConfig::default());
    let (jobs, jobs_rx) = tokio::sync::mpsc::unbounded_channel();
    let (to_engine, from_store) = std::sync::mpsc::channel();
    let (flushed, _barrier) = tokio::sync::watch::channel(0u64);
    let store = tokio::spawn(store::run(
        db.clone(),
        persist,
        worker,
        jobs_rx,
        to_engine,
        flushed,
    ));

    // every read from here on fails
    db.close().await;

    for job in [
        Job::NameCheck {
            id: SessionId(1),
            name: "Kasimir".into(),
        },
        Job::Roster { id: SessionId(2) },
        Job::GangQuery {
            id: SessionId(3),
            query: GangQuery::Members {
                gang: "Wolves".into(),
            },
        },
        Job::GangQuery {
            id: SessionId(4),
            query: GangQuery::Offline {
                name: "Dan".into(),
                gang: "Wolves".into(),
                op: OfflineOp::Promote,
            },
        },
    ] {
        jobs.send(job).unwrap();
    }

    // the answers come on the store's std channel: receive them off the runtime
    let (answers, from_store) = tokio::task::spawn_blocking(move || {
        let mut got = Vec::new();
        for id in 1..=4 {
            let answer = from_store
                .recv_timeout(WAIT)
                .unwrap_or_else(|_| panic!("no answer for session {id} within {WAIT:?}"));
            got.push(answer);
        }
        (got, from_store)
    })
    .await
    .unwrap();

    let mut answered: Vec<SessionId> = answers
        .iter()
        .map(|a| match a {
            EngineInput::Custom {
                session: Some(id), ..
            } => *id,
            _ => panic!("not a Custom answer for a session: {a:?}"),
        })
        .collect();
    answered.sort_by_key(|id| id.0);
    assert_eq!(
        answered,
        [SessionId(1), SessionId(2), SessionId(3), SessionId(4)],
        "one answer per job"
    );

    // before the queue closes: the worker retries a closed pool forever
    db.reconnect().await.unwrap();
    drop(jobs);
    drop(from_store);
    store.await.unwrap();
    t.close().await;
}
