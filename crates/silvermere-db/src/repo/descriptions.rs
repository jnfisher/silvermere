//! MajorMUD Plus descriptions: `character_descriptions`, one per account, read on login
//! and written when the player saves one.

use silvermere_types::ids::AccountId;
use silvermere_types::records::Description;

use crate::Result;
use crate::pool::Db;
use crate::repo::{Args, Conn, Get, select_sql, upsert_sql};

const COLS: &[&str] = &["account_id", "text", "approved", "updated"];

fn args(account: AccountId, d: &Description) -> Args {
    let mut a = Args::new();
    a.add(account.0).add(&d.text).add(d.approved).add(d.updated);
    a
}

fn row(account: AccountId, r: &sqlx::any::AnyRow) -> Result<(AccountId, Description)> {
    let g = Get::new(r, "character_descriptions");
    Ok((
        account,
        Description {
            text: g.text("text")?,
            approved: g.boolean("approved")?,
            updated: g.i64("updated")?,
        },
    ))
}

/// Upserts the description of `account`.
pub(crate) async fn put(conn: &mut Conn, account: AccountId, d: &Description) -> Result<()> {
    args(account, d)
        .query(upsert_sql("character_descriptions", COLS, &["account_id"]))
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Deletes the description of `account`.
pub(crate) async fn delete(conn: &mut Conn, account: AccountId) -> Result<bool> {
    let mut a = Args::new();
    a.add(account.0);
    let done = a
        .query("DELETE FROM character_descriptions WHERE account_id = $1".to_string())
        .execute(&mut *conn)
        .await?;
    Ok(done.rows_affected() > 0)
}

/// Character descriptions.
#[derive(Debug, Clone, Copy)]
pub struct Descriptions<'a> {
    db: &'a Db,
}

impl<'a> Descriptions<'a> {
    pub(crate) fn new(db: &'a Db) -> Self {
        Self { db }
    }

    /// The description of `account`.
    pub async fn get(&self, account: AccountId) -> Result<Option<Description>> {
        let mut a = Args::new();
        a.add(account.0);
        let found = a
            .query(select_sql(
                "character_descriptions",
                &["text", "approved", "updated"],
                "WHERE account_id = $1",
            ))
            .fetch_optional(&self.db.pool())
            .await?;
        found.map(|r| row(account, &r).map(|(_, d)| d)).transpose()
    }

    /// Writes the description of `account`.
    pub async fn put(&self, account: AccountId, d: &Description) -> Result<()> {
        let mut conn = self.db.pool().acquire().await?;
        put(&mut conn, account, d).await
    }

    /// Deletes the description of `account`.
    pub async fn delete(&self, account: AccountId) -> Result<bool> {
        let mut conn = self.db.pool().acquire().await?;
        delete(&mut conn, account).await
    }

    /// The usernames of the accounts with an unapproved description, for the sysop's listing.
    /// One join rather than a read of every account.
    pub async fn unapproved_usernames(&self) -> Result<Vec<String>> {
        let mut a = Args::new();
        a.add(false);
        let rows = a
            .query(
                "SELECT accounts.username FROM character_descriptions \
                 JOIN accounts ON accounts.id = character_descriptions.account_id \
                 WHERE character_descriptions.approved = $1 \
                 ORDER BY character_descriptions.account_id"
                    .to_string(),
            )
            .fetch_all(&self.db.pool())
            .await?;
        rows.iter()
            .map(|r| Get::new(r, "accounts").text("username"))
            .collect()
    }
}
