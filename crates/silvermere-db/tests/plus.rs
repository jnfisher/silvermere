//! MajorMUD Plus's description table: round trip, the unapproved listing, and the cascade
//! when its account is deleted.

use crate::common;
use common::*;
use silvermere_types::records::Description;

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

    // the account's description goes with it
    db.accounts().delete(lars).await.unwrap();
    assert!(d.get(lars).await.unwrap().is_none());
    db.close().await;
}
