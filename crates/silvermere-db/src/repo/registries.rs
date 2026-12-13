//! MajorMUD Plus character registries: `character_registries`, keyed by the character's
//! first name. A registry has no account key and outlives its character until a sysop removes
//! it.

use silvermere_types::records::Registry;

use crate::Result;
use crate::dialect::Dialect;
use crate::pool::Db;
use crate::repo::{Args, Conn, Get, insert_sql, select_sql, upsert_sql};

const COLS: &[&str] = &[
    "firstname",
    "age",
    "line0",
    "line1",
    "line2",
    "line3",
    "line4",
    "line5",
    "line6",
    "line7",
    "line8",
    "line9",
    "updated",
];

const LINE_COLS: [&str; 10] = [
    "line0", "line1", "line2", "line3", "line4", "line5", "line6", "line7", "line8", "line9",
];

fn args(firstname: &str, r: &Registry) -> Args {
    let mut a = Args::new();
    a.add(firstname).add(i64::from(r.age));
    for line in &r.lines {
        a.add(line);
    }
    a.add(r.updated);
    a
}

fn read_row(g: &Get<'_>) -> Result<Registry> {
    let mut lines: [String; 10] = Default::default();
    for (line, col) in lines.iter_mut().zip(LINE_COLS) {
        *line = g.text(col)?;
    }
    Ok(Registry {
        age: g.int("age")?,
        lines,
        updated: g.i64("updated")?,
    })
}

/// The upsert. PostgreSQL's key is the `lower(firstname)` index, so its conflict target is
/// that expression; SQLite's key is the column's case-insensitive collation.
fn put_sql(dialect: Dialect) -> String {
    match dialect {
        Dialect::Sqlite => upsert_sql("character_registries", COLS, &["firstname"]),
        Dialect::Postgres => {
            let updates: Vec<String> = COLS
                .iter()
                .filter(|c| **c != "firstname")
                .map(|c| format!("{c} = excluded.{c}"))
                .collect();
            format!(
                "{} ON CONFLICT (lower(firstname)) DO UPDATE SET {}",
                insert_sql("character_registries", COLS),
                updates.join(", ")
            )
        }
    }
}

/// Upserts the registry of `firstname`.
pub(crate) async fn put(
    conn: &mut Conn,
    dialect: Dialect,
    firstname: &str,
    r: &Registry,
) -> Result<()> {
    args(firstname, r)
        .query(put_sql(dialect))
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Character registries.
#[derive(Debug, Clone, Copy)]
pub struct Registries<'a> {
    db: &'a Db,
}

impl<'a> Registries<'a> {
    pub(crate) fn new(db: &'a Db) -> Self {
        Self { db }
    }

    /// The registry of the character whose first name is `firstname`, case-insensitive.
    pub async fn get(&self, firstname: &str) -> Result<Option<Registry>> {
        let d = self.db.dialect();
        let mut cols = vec!["firstname"];
        cols.extend_from_slice(&COLS[1..]);
        let mut a = Args::new();
        a.add(firstname);
        let found = a
            .query(select_sql(
                "character_registries",
                &cols,
                &format!("WHERE {}", d.ci_eq("firstname", "$1")),
            ))
            .fetch_optional(&self.db.pool())
            .await?;
        found
            .map(|row| read_row(&Get::new(&row, "character_registries")))
            .transpose()
    }

    /// Writes the registry of `firstname`.
    pub async fn put(&self, firstname: &str, r: &Registry) -> Result<()> {
        let mut conn = self.db.pool().acquire().await?;
        put(&mut conn, self.db.dialect(), firstname, r).await
    }

    /// Deletes the registry of `firstname`, case-insensitively.
    pub async fn delete(&self, firstname: &str) -> Result<bool> {
        let d = self.db.dialect();
        let mut a = Args::new();
        a.add(firstname);
        let done = a
            .query(format!(
                "DELETE FROM character_registries WHERE {}",
                d.ci_eq("firstname", "$1")
            ))
            .execute(&self.db.pool())
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// The names of registries at or after `from`, case-insensitively, in key order.
    pub async fn names_from(&self, from: &str) -> Result<Vec<String>> {
        let d = self.db.dialect();
        let mut a = Args::new();
        a.add(from);
        let rows = a
            .query(format!(
                "SELECT firstname FROM character_registries WHERE {} ORDER BY {}",
                d.ci_ge("firstname", "$1"),
                d.ci_column("firstname")
            ))
            .fetch_all(&self.db.pool())
            .await?;
        rows.iter()
            .map(|r| Get::new(r, "character_registries").text("firstname"))
            .collect()
    }
}
