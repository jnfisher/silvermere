//! SYSOP RELOAD through the store: the live game options are read again, but the
//! startup-only keys (the add-on's `[game.plus]` and `game.addons` among them) keep the
//! values the running game loaded at startup, as the web's Apply now does.

use crate::common;

use std::time::Duration;

use silvermere::bridge::load_snapshot;
use silvermere::store::{self, Job};
use silvermere_engine::{Engine, SeededRng, SystemClock, World};
use silvermere_types::config::{GameConfig, PlusConfig};

#[tokio::test]
async fn reload_keeps_the_startup_only_game_options() {
    let (t, _url) = common::seeded(&[]).await;
    let db = t.db().clone();

    let running = GameConfig {
        addons: vec!["plus".into()],
        plus: PlusConfig {
            desc_copper: 100,
            ..Default::default()
        },
        max_top: 10,
        ..Default::default()
    };
    let world = World::load(running, 8, load_snapshot(&db).await.unwrap(), 0).unwrap();
    let (tx, _rx) = std::sync::mpsc::channel();
    let mut engine = Engine::new(world, SystemClock, SeededRng::new(1), tx);

    let (persist, worker) =
        silvermere_db::Persist::spawn(db.clone(), silvermere_db::PersistConfig::default());
    let (jobs_tx, jobs_rx) = tokio::sync::mpsc::unbounded_channel();
    let (to_engine, from_store) = std::sync::mpsc::channel();
    let (flushed, _barriers) = tokio::sync::watch::channel(0u64);
    let store = tokio::spawn(store::run(
        db.clone(),
        persist,
        worker,
        jobs_rx,
        to_engine,
        flushed,
    ));

    // a settings file that changes a startup key, the add-on's options and one live key
    let loaded = GameConfig {
        addons: vec!["none".into()],
        plus: PlusConfig {
            desc_copper: 999,
            ..Default::default()
        },
        max_top: 20,
        ..Default::default()
    };
    jobs_tx
        .send(Job::Reload {
            id: silvermere_engine::SessionId(0),
            game: Some(Box::new(loaded)),
        })
        .unwrap();

    let answer = tokio::task::spawn_blocking(move || {
        from_store
            .recv_timeout(Duration::from_secs(20))
            .expect("the store answers the reload")
    })
    .await
    .unwrap();
    engine.handle(answer);

    assert_eq!(engine.world.config.addons, vec!["plus".to_string()]);
    assert_eq!(engine.world.config.plus.desc_copper, 100);
    assert_eq!(engine.world.config.max_top, 20);

    drop(jobs_tx);
    store.await.unwrap();
}
