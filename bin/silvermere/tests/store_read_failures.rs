//! #46: a store read a waiting state needs is answered when it fails, not dropped.
//!
//! The pool is closed under a running store, so every character read below fails. Each
//! job must produce exactly one `EngineInput::Custom`: one answer per job, so a second
//! send is a duplicate and a missing one leaves a state waiting. The four session jobs
//! have distinct ids, so a duplicate is a repeated id rather than a shifted set; the
//! cleanup and account-delete scans have no session and are counted apart.
//!
//! The pool is reconnected before the job queue closes. The persistence worker retries
//! a closed pool forever, so the final flush would otherwise hang the test on the wrong
//! failure.

use crate::common;

use std::time::Duration;

use silvermere::store::{self, Job};
use silvermere_engine::gangs::{GangQuery, OfflineOp};
use silvermere_engine::{EngineInput, SessionId};
use silvermere_types::ids::AccountId;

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
        Job::CleanupScan,
        Job::AccountDeleteScan {
            account: AccountId(99),
        },
    ] {
        jobs.send(job).unwrap();
    }

    // the answers come on the store's std channel: receive them off the runtime
    let (answers, from_store) = tokio::task::spawn_blocking(move || {
        let mut got = Vec::new();
        for n in 1..=6 {
            let answer = from_store
                .recv_timeout(WAIT)
                .unwrap_or_else(|_| panic!("answer {n} of 6 did not arrive within {WAIT:?}"));
            got.push(answer);
        }
        (got, from_store)
    })
    .await
    .unwrap();

    let mut answered: Vec<SessionId> = Vec::new();
    let mut sessionless = 0usize;
    for answer in &answers {
        match answer {
            EngineInput::Custom {
                session: Some(id), ..
            } => answered.push(*id),
            EngineInput::Custom { session: None, .. } => sessionless += 1,
            other => panic!("not a Custom answer: {other:?}"),
        }
    }
    answered.sort_by_key(|id| id.0);
    assert_eq!(
        answered,
        [SessionId(1), SessionId(2), SessionId(3), SessionId(4)],
        "one answer per session job"
    );
    assert_eq!(
        sessionless, 2,
        "one answer each for the cleanup and account-delete scans"
    );

    // before the queue closes: the worker retries a closed pool forever
    db.reconnect().await.unwrap();
    drop(jobs);
    store.await.unwrap();
    // the store dropped its sender: a seventh answer would still be in the channel
    let extra = from_store.try_recv();
    assert!(
        matches!(extra, Err(std::sync::mpsc::TryRecvError::Disconnected)),
        "a second answer for one job: {extra:?}"
    );
    t.close().await;
}
