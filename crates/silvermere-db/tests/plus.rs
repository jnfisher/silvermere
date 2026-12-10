//! MajorMUD Plus's tables: descriptions, their unapproved listing and account cascade, and
//! registries keyed by the character's first name.

use crate::common;
use common::*;
use silvermere_types::records::{Description, Registry};

#[tokio::test]
async fn descriptions_round_trip_and_follow_their_account() {
    let db = db().await;
    let mut seq = Seq::new(1);
    let lars = new_account(&db, &mut seq, "Lars").await;
    let mia = new_account(&db, &mut seq, "Mia").await;
    let d = db.descriptions();

    let text = Description {
        text: "A tall traveller.\nHe carries a staff.".into(),
        approved: false,
        updated: 1_760_400_000,
    };
    d.put(lars, &text).await.unwrap();
    assert_eq!(d.get(lars).await.unwrap(), Some(text.clone()));

    let approved = Description {
        approved: true,
        updated: 1_760_400_100,
        ..text.clone()
    };
    d.put(lars, &approved).await.unwrap();
    assert_eq!(d.get(lars).await.unwrap(), Some(approved));
    d.put(mia, &text).await.unwrap();
    assert_eq!(
        d.unapproved_usernames().await.unwrap(),
        vec!["Mia".to_string()]
    );

    assert!(d.delete(mia).await.unwrap());
    assert!(!d.delete(mia).await.unwrap());
    assert!(d.get(mia).await.unwrap().is_none());
    assert!(d.unapproved_usernames().await.unwrap().is_empty());

    // the account's description goes with it
    db.accounts().delete(lars).await.unwrap();
    assert!(d.get(lars).await.unwrap().is_none());
    db.close().await;
}

#[tokio::test]
async fn registries_round_trip_case_insensitively_and_outlive_accounts() {
    let db = db().await;
    let mut seq = Seq::new(2);
    let lars = new_account(&db, &mut seq, "Lars").await;
    let r = db.registries();

    let mut registry = Registry {
        age: 0,
        updated: 1_760_400_000,
        ..Registry::default()
    };
    registry.lines[0] = "The Hollow".into();
    r.put("Lars", &registry).await.unwrap();
    assert_eq!(r.get("lars").await.unwrap(), Some(registry.clone()));

    // the same first name in another case is the same row
    let changed = Registry {
        age: 42,
        updated: 1_760_400_100,
        ..registry
    };
    r.put("LARS", &changed).await.unwrap();
    assert_eq!(r.get("Lars").await.unwrap(), Some(changed.clone()));

    let mut mia = Registry {
        updated: 1_760_400_200,
        ..Registry::default()
    };
    mia.lines[9] = "Remember me".into();
    r.put("Mia", &mia).await.unwrap();
    assert_eq!(
        r.names_from("l").await.unwrap(),
        vec!["Lars".to_string(), "Mia".to_string()]
    );
    assert!(r.get("Other").await.unwrap().is_none());

    // a registry has no account key: deleting the account leaves it for a sysop to remove
    db.accounts().delete(lars).await.unwrap();
    assert_eq!(r.get("Lars").await.unwrap(), Some(changed));

    assert!(r.delete("lars").await.unwrap());
    assert!(!r.delete("lars").await.unwrap());
    assert!(r.get("Lars").await.unwrap().is_none());
    assert_eq!(r.names_from("a").await.unwrap(), vec!["Mia".to_string()]);
    db.close().await;
}
