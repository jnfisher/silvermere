//! Mod packs: a Nightmare Redux export of a few records (a new spell, a weapon trader and
//! its shop), applied to the world a server already runs.
//!
//! Modders share their changes as NMR exports, and NMR's own way to install one is its
//! importer with "Existing Records: Update": each row is written over the record with its
//! key (the members NMR has a column for take the row's values, the others stay as they
//! were) or inserted as a new record. This module does the same over the world in the
//! database rather than over a set of data files:
//!
//! 1. [`plan`] reads the world's content ([`WorldContent::read`]), rebuilds each record a
//!    row names in NMR's record layout from the schema's record ([`super::back`]), writes
//!    the row's columns over it ([`super::put`]) and decodes it again, as the realm import
//!    does over the stock world. The result is a list of changes, field by field, the
//!    records to write and an [`Undo`] holding what they replace.
//! 2. [`write`] writes the records in one transaction: a failure leaves the database as it
//!    was. The undo is written the same way.
//!
//! What lives in play is kept: an existing record's live parts (a room's floor, a shop's
//! stock, an item's copies in play, a monster's alive count and last kill) are the live
//! world's, not the pack's, and the writers keep the state rows of records that have them.
//! A new record starts as NMR would insert it, with nothing alive.
//!
//! "Skip" (NMR's other option) leaves every record the world already has alone and adds
//! only the new ones. A text block in the pack replaces every part of that block, as NMR
//! deletes the parts after the last one it imports.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::hash::Hash;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use silvermere_db::repo::StateWrite;
use silvermere_db::{ContentKey, Db, DbError};
use silvermere_types::flags::RoomFlags;
use silvermere_types::ids::TextBlockNo;
use silvermere_types::records::{
    Action, Class, Item, KnownMonster, LayoutSet, Message, Race, Room, Shop, Spell, TextBlock,
};

use super::{Col, Database, NmrError, Row, back, columns, put};
use crate::decode::{self, DecodeError, LegacyClock, Record};

/// The tables of a mod pack, in the order they are applied and reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModTable {
    Items,
    Rooms,
    Spells,
    Actions,
    Classes,
    Races,
    Shops,
    Monsters,
    Messages,
    TextBlocks,
}

impl ModTable {
    /// Every table, in order.
    pub const ALL: [Self; 10] = [
        Self::Items,
        Self::Rooms,
        Self::Spells,
        Self::Actions,
        Self::Classes,
        Self::Races,
        Self::Shops,
        Self::Monsters,
        Self::Messages,
        Self::TextBlocks,
    ];

    /// NMR's name for the table.
    pub fn nmr(self) -> &'static str {
        match self {
            Self::Items => "Items",
            Self::Rooms => "Rooms",
            Self::Spells => "Spells",
            Self::Actions => "Actions",
            Self::Classes => "Classes",
            Self::Races => "Races",
            Self::Shops => "Shops",
            Self::Monsters => "Monsters",
            Self::Messages => "Messages",
            Self::TextBlocks => "Textblocks",
        }
    }

    /// The schema's name for the table (`text_blocks`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Items => "items",
            Self::Rooms => "rooms",
            Self::Spells => "spells",
            Self::Actions => "actions",
            Self::Classes => "classes",
            Self::Races => "races",
            Self::Shops => "shops",
            Self::Monsters => "monsters",
            Self::Messages => "messages",
            Self::TextBlocks => "text_blocks",
        }
    }

    /// A table by either name, any case, singular or plural (`spell`, `Textblocks`).
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_ascii_lowercase().replace(['_', '-', ' '], "");
        Self::ALL.into_iter().find(|t| {
            let n = t.name().replace('_', "");
            let singular = n
                .strip_suffix("es")
                .filter(|p| p.ends_with('s'))
                .or_else(|| n.strip_suffix('s'));
            s == n || singular == Some(s.as_str())
        })
    }
}

impl fmt::Display for ModTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The world's content tables, as the schema's records: what a pack is applied over, and
/// the records a plan writes or its undo puts back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldContent {
    pub items: Vec<Item>,
    pub rooms: Vec<Room>,
    pub spells: Vec<Spell>,
    pub actions: Vec<Action>,
    pub classes: Vec<Class>,
    pub races: Vec<Race>,
    pub shops: Vec<Shop>,
    pub monsters: Vec<KnownMonster>,
    pub messages: Vec<Message>,
    pub text_blocks: Vec<TextBlock>,
}

impl WorldContent {
    /// The content tables of `db`.
    pub async fn read(db: &Db) -> Result<Self, DbError> {
        Ok(Self {
            items: db.items().all().await?,
            rooms: db.rooms().all().await?,
            spells: db.spells().all().await?,
            actions: db.actions().all().await?,
            classes: db.classes().all().await?,
            races: db.races().all().await?,
            shops: db.shops().all().await?,
            monsters: db.monsters().all().await?,
            messages: db.messages().all().await?,
            text_blocks: db.text_blocks().all().await?,
        })
    }

    /// Whether it holds no record.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
            && self.rooms.is_empty()
            && self.spells.is_empty()
            && self.actions.is_empty()
            && self.classes.is_empty()
            && self.races.is_empty()
            && self.shops.is_empty()
            && self.monsters.is_empty()
            && self.messages.is_empty()
            && self.text_blocks.is_empty()
    }
}

/// What to do with a row whose record the world already has (NMR's "Existing Records").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Existing {
    /// Write the row over it.
    #[default]
    Update,
    /// Leave it as it is; only new records are added.
    Skip,
}

/// How to apply a pack.
#[derive(Debug, Clone, Default)]
pub struct ModOptions {
    /// Rows for records the world has.
    pub existing: Existing,
    /// Only these tables (`None`: every table the pack has).
    pub only: Option<HashSet<ModTable>>,
}

/// The pack's `Info` table: which NMR wrote it, for which data files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackInfo {
    /// `NMR Version`.
    pub nmr_version: Option<String>,
    /// `Dat File Version` (`1.11p`, `1.11o WG3`...).
    pub dat_version: Option<String>,
    /// `Date`, as stored.
    pub date: Option<String>,
}

/// A mod pack, read whole.
#[derive(Debug)]
pub struct ModPack {
    /// The file name.
    pub name: String,
    /// The `Info` table's last row.
    pub info: PackInfo,
    db: Database,
}

impl ModPack {
    /// Reads `path`: an NMR export with at least one of its tables.
    pub fn open(path: &Path) -> Result<Self, NmrError> {
        Self::from_db(Database::open(path)?)
    }

    /// [`ModPack::open`], named `name` (its name in a zip or folder).
    pub fn open_named(path: &Path, name: &str) -> Result<Self, NmrError> {
        Self::from_db(Database::open_as(path, name.to_string())?)
    }

    fn from_db(db: Database) -> Result<Self, NmrError> {
        let info = db
            .rows("Info")
            .last()
            .map(|row| PackInfo {
                nmr_version: cell_text(&row, "NMR Version"),
                dat_version: cell_text(&row, "Dat File Version"),
                date: cell_text(&row, "Date"),
            })
            .unwrap_or_default();
        Ok(Self {
            name: db.name.clone(),
            info,
            db,
        })
    }

    /// Rows per table, for the tables the pack has rows in.
    pub fn tables(&self) -> Vec<(ModTable, usize)> {
        ModTable::ALL
            .into_iter()
            .map(|t| (t, self.db.row_count(t.nmr())))
            .filter(|(_, n)| *n > 0)
            .collect()
    }
}

/// A cell as text, whatever its type (`Date` is a date, the versions text).
fn cell_text(row: &Row<'_>, column: &str) -> Option<String> {
    use jetdb::Value;
    let s = match row.get(column)? {
        Value::Text(s) => s.split('\0').next().unwrap_or("").trim().to_string(),
        Value::Null => return None,
        other => format!("{other:?}"),
    };
    (!s.is_empty()).then_some(s)
}

/// What a row did to its record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// A record the world did not have.
    Added,
    /// A record the world had, changed.
    Updated,
    /// A record the world had, already as the pack has it.
    Unchanged,
    /// A record the world had, left alone ([`Existing::Skip`]).
    Skipped,
}

impl ChangeKind {
    fn verb(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Updated => "updated",
            Self::Unchanged => "unchanged",
            Self::Skipped => "skipped",
        }
    }
}

/// One field a row changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldChange {
    /// The field, as the schema's record names it (`abilities[2]`, `stock[4].item`).
    pub field: String,
    pub before: Json,
    pub after: Json,
}

/// One record of the pack and what it does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub table: ModTable,
    /// The record's key as the report shows it (`112`, `1/2970`, `bow`).
    pub key: String,
    /// The record's name after the change.
    pub name: String,
    pub kind: ChangeKind,
    /// The fields an update changes (none for the other kinds).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldChange>,
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} {}", self.kind.verb(), self.table, self.key)?;
        if !self.name.is_empty() {
            write!(f, " ({})", self.name)?;
        }
        for c in &self.fields {
            write!(
                f,
                "\n    {}: {} -> {}",
                c.field,
                short(&c.before),
                short(&c.after)
            )?;
        }
        Ok(())
    }
}

fn short(v: &Json) -> String {
    let s = match v {
        Json::String(s) => format!("{s:?}"),
        other => other.to_string(),
    };
    if s.chars().count() > 70 {
        let mut t: String = s.chars().take(67).collect();
        t.push_str("...");
        t
    } else {
        s
    }
}

/// What puts the world back as it was before a pack: the records it replaced, and the
/// keys of those it added.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Undo {
    pub restore: WorldContent,
    pub remove: Vec<ContentKey>,
}

impl Undo {
    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        self.restore.is_empty() && self.remove.is_empty()
    }
}

/// Counts per table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableCounts {
    pub added: u32,
    pub updated: u32,
    pub unchanged: u32,
    pub skipped: u32,
}

/// One file of a mod, as a plan reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackSummary {
    /// The file's name in what was given (`SpellMod_v2.1.mdb`, `Mod/part1.mdb`).
    pub file: String,
    pub info: PackInfo,
    /// Rows per table.
    pub tables: Vec<(ModTable, usize)>,
}

/// A mod (one or more packs) worked out against a world: nothing written yet.
#[derive(Debug, Clone)]
pub struct ModPlan {
    /// The packs, in the order they were applied.
    pub packs: Vec<PackSummary>,
    /// One per record the pack names, table by table, in the pack's order.
    pub changes: Vec<Change>,
    /// The records to write.
    pub write: WorldContent,
    /// What puts the world back.
    pub undo: Undo,
    /// Rows that were not applied, and why; one line each.
    pub warnings: Vec<String>,
}

impl ModPlan {
    /// Counts per table, for the tables the pack touched.
    pub fn counts(&self) -> BTreeMap<ModTable, TableCounts> {
        let mut out: BTreeMap<ModTable, TableCounts> = BTreeMap::new();
        for c in &self.changes {
            let n = out.entry(c.table).or_default();
            match c.kind {
                ChangeKind::Added => n.added += 1,
                ChangeKind::Updated => n.updated += 1,
                ChangeKind::Unchanged => n.unchanged += 1,
                ChangeKind::Skipped => n.skipped += 1,
            }
        }
        out
    }

    /// Whether writing it would change nothing.
    pub fn is_noop(&self) -> bool {
        self.write.is_empty()
    }

    /// The count lines: `spells: 1 added, 2 updated, 0 unchanged, 0 skipped`.
    pub fn summary(&self) -> String {
        let mut s = String::new();
        for (t, n) in self.counts() {
            s.push_str(&format!(
                "{t}: {} added, {} updated, {} unchanged, {} skipped\n",
                n.added, n.updated, n.unchanged, n.skipped
            ));
        }
        s
    }
}

impl fmt::Display for ModPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.summary())?;
        for c in self
            .changes
            .iter()
            .filter(|c| c.kind != ChangeKind::Unchanged)
        {
            writeln!(f, "{c}")?;
        }
        for w in &self.warnings {
            writeln!(f, "warning: {w}")?;
        }
        Ok(())
    }
}

/// The records of one table being planned.
struct Table<'a, D> {
    table: ModTable,
    nmr: &'a str,
    cols: &'a [Col],
    live: &'a [D],
}

/// What one table's plan gives.
struct Planned<D> {
    changes: Vec<Change>,
    write: Vec<D>,
    restore: Vec<D>,
    remove: Vec<ContentKey>,
}

/// Plans one table: each row, pack after pack, over the record with its key (the live one,
/// or one an earlier row made), or over zeros for a new one.
#[allow(clippy::too_many_arguments)]
fn plan_table<D, R, K>(
    packs: &[ModPack],
    t: Table<'_, D>,
    opts: &ModOptions,
    warnings: &mut Vec<String>,
    key_of: impl Fn(&D) -> K,
    row_key: impl Fn(&Row<'_>) -> Option<K>,
    to_record: impl Fn(&D) -> R,
    from_record: impl Fn(&R) -> Result<D, DecodeError>,
    fix: impl Fn(Option<&D>, &mut D),
    label: impl Fn(&D) -> (String, String),
    content_key: impl Fn(&D) -> ContentKey,
) -> Result<Planned<D>, NmrError>
where
    D: Clone + PartialEq + Serialize,
    R: Record,
    K: Hash + Eq + Clone,
{
    let set = LayoutSet::Worldgroup;
    let live: HashMap<K, &D> = t.live.iter().map(|d| (key_of(d), d)).collect();
    let mut order: Vec<K> = Vec::new();
    let mut made: HashMap<K, D> = HashMap::new();
    let mut skipped: HashSet<K> = HashSet::new();
    let rows = packs
        .iter()
        .flat_map(|p| p.db.rows(t.nmr).enumerate().map(move |(n, r)| (p, n, r)));
    for (pack, n, row) in rows {
        let decode_err = |source| NmrError::Decode {
            file: pack.name.clone(),
            table: t.nmr.to_string(),
            source,
        };
        let Some(key) = row_key(&row) else {
            warnings.push(format!(
                "{} [{}] row {}: no key, not applied",
                pack.name,
                t.nmr,
                n + 1
            ));
            continue;
        };
        let old = live.get(&key).copied();
        if old.is_some() && opts.existing == Existing::Skip {
            if skipped.insert(key.clone()) {
                order.push(key);
            }
            continue;
        }
        let mut buf = match made.get(&key).or(old) {
            Some(d) => to_record(d).encode_as(set),
            None => vec![0; R::layout(set).len],
        };
        for col in t.cols {
            put(&mut buf, col, &row);
        }
        let record = R::decode_as(&buf, set).map_err(decode_err)?;
        let mut d = from_record(&record).map_err(decode_err)?;
        fix(old, &mut d);
        if !made.contains_key(&key) {
            order.push(key.clone());
        }
        made.insert(key, d);
    }
    let mut out = Planned {
        changes: Vec::new(),
        write: Vec::new(),
        restore: Vec::new(),
        remove: Vec::new(),
    };
    for key in order {
        let old = live.get(&key).copied();
        let Some(new) = made.remove(&key) else {
            // skipped: the world's record stays
            let d = old.expect("only existing records are skipped");
            let (k, name) = label(d);
            out.changes.push(Change {
                table: t.table,
                key: k,
                name,
                kind: ChangeKind::Skipped,
                fields: Vec::new(),
            });
            continue;
        };
        let (k, name) = label(&new);
        let (kind, fields) = match old {
            None => {
                out.remove.push(content_key(&new));
                out.write.push(new);
                (ChangeKind::Added, Vec::new())
            }
            Some(old) if *old == new => (ChangeKind::Unchanged, Vec::new()),
            Some(old) => {
                let fields = diff(old, &new);
                out.restore.push(old.clone());
                out.write.push(new);
                (ChangeKind::Updated, fields)
            }
        };
        out.changes.push(Change {
            table: t.table,
            key: k,
            name,
            kind,
            fields,
        });
    }
    Ok(out)
}

/// The leaf fields that differ between two records, by path.
pub fn diff<T: Serialize>(before: &T, after: &T) -> Vec<FieldChange> {
    fn flatten(prefix: &str, v: Json, out: &mut BTreeMap<String, Json>) {
        match v {
            Json::Object(m) => {
                for (k, v) in m {
                    let p = if prefix.is_empty() {
                        k
                    } else {
                        format!("{prefix}.{k}")
                    };
                    flatten(&p, v, out);
                }
            }
            Json::Array(a) => {
                for (i, v) in a.into_iter().enumerate() {
                    flatten(&format!("{prefix}[{i}]"), v, out);
                }
            }
            leaf => {
                out.insert(prefix.to_string(), leaf);
            }
        }
    }
    let (mut a, mut b) = (BTreeMap::new(), BTreeMap::new());
    flatten(
        "",
        serde_json::to_value(before).unwrap_or(Json::Null),
        &mut a,
    );
    flatten(
        "",
        serde_json::to_value(after).unwrap_or(Json::Null),
        &mut b,
    );
    let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter_map(|k| {
            let (x, y) = (
                a.get(k).cloned().unwrap_or(Json::Null),
                b.get(k).cloned().unwrap_or(Json::Null),
            );
            (x != y).then(|| FieldChange {
                field: k.clone(),
                before: x,
                after: y,
            })
        })
        .collect()
}

fn num_key(row: &Row<'_>) -> Option<i64> {
    row.int("Number")
}

fn wants(opts: &ModOptions, t: ModTable) -> bool {
    opts.only.as_ref().is_none_or(|o| o.contains(&t))
}

/// NMR's experience rule: an award over 2147483646 becomes 65538 x 32767.
fn exp_rule(m: &mut KnownMonster) {
    let award = f64::from(m.exp as u32) * f64::from(m.level);
    if award > 2_147_483_646.0 {
        m.exp = 65_538;
        m.level = 32_767;
    }
}

/// Works out what `packs`, applied in order, do to `world`; writes nothing.
pub fn plan(
    packs: &[ModPack],
    world: &WorldContent,
    opts: &ModOptions,
) -> Result<ModPlan, NmrError> {
    let rows = |t: ModTable| packs.iter().map(|p| p.db.row_count(t.nmr())).sum::<usize>();
    let mut warnings = Vec::new();
    let mut changes = Vec::new();
    let mut write = WorldContent::default();
    let mut undo = Undo::default();
    let clock = LegacyClock::utc_now();
    macro_rules! take {
        ($p:expr, $field:ident) => {{
            let p = $p;
            changes.extend(p.changes);
            write.$field = p.write;
            undo.restore.$field = p.restore;
            undo.remove.extend(p.remove);
        }};
    }
    if let Some(only) = &opts.only {
        for t in only {
            if rows(*t) == 0 {
                warnings.push(format!("the pack has no {t}"));
            }
        }
    }
    for t in ModTable::ALL {
        if !wants(opts, t) || rows(t) == 0 {
            continue;
        }
        macro_rules! table {
            ($live:expr) => {
                Table {
                    table: t,
                    nmr: t.nmr(),
                    cols: cols(t),
                    live: $live,
                }
            };
        }
        match t {
            ModTable::Items => take!(
                plan_table(
                    packs,
                    table!(&world.items),
                    opts,
                    &mut warnings,
                    |d: &Item| i64::from(d.number.0),
                    num_key,
                    back::from_item,
                    |r| Ok(decode::to_item(r)),
                    |old, d| d.active = old.map_or(0, |o| o.active),
                    |d| (d.number.0.to_string(), d.name.clone()),
                    |d| ContentKey::Item(d.number),
                )?,
                items
            ),
            ModTable::Rooms => take!(
                plan_table(
                    packs,
                    table!(&world.rooms),
                    opts,
                    &mut warnings,
                    |d: &Room| (i64::from(d.key.map.0), i64::from(d.key.room.0)),
                    |row| Some((row.int("Map Number")?, row.int("Room Number")?)),
                    back::from_room,
                    |r| Ok(decode::split_room(r).0),
                    keep_room_state,
                    |d| (format!("{}/{}", d.key.map.0, d.key.room.0), d.name.clone()),
                    |d| ContentKey::Room(d.key),
                )?,
                rooms
            ),
            ModTable::Spells => take!(
                plan_table(
                    packs,
                    table!(&world.spells),
                    opts,
                    &mut warnings,
                    |d: &Spell| i64::from(d.number.0),
                    num_key,
                    back::from_spell,
                    |r| Ok(decode::to_spell(r)),
                    |_, _| {},
                    |d| (d.number.0.to_string(), d.name.clone()),
                    |d| ContentKey::Spell(d.number),
                )?,
                spells
            ),
            ModTable::Actions => take!(
                plan_table(
                    packs,
                    table!(&world.actions),
                    opts,
                    &mut warnings,
                    |d: &Action| d.name.trim().to_ascii_lowercase(),
                    |row| {
                        row.text("Action")
                            .map(|s| s.trim().to_ascii_lowercase())
                            .filter(|s| !s.is_empty())
                    },
                    back::from_action,
                    |r| Ok(decode::to_action(r)),
                    |_, _| {},
                    |d| (d.name.clone(), String::new()),
                    |d| ContentKey::Action(d.name.clone()),
                )?,
                actions
            ),
            ModTable::Classes => take!(
                plan_table(
                    packs,
                    table!(&world.classes),
                    opts,
                    &mut warnings,
                    |d: &Class| i64::from(d.number.0),
                    num_key,
                    back::from_class,
                    |r| Ok(decode::to_class(r)),
                    |_, _| {},
                    |d| (d.number.0.to_string(), d.name.clone()),
                    |d| ContentKey::Class(d.number),
                )?,
                classes
            ),
            ModTable::Races => take!(
                plan_table(
                    packs,
                    table!(&world.races),
                    opts,
                    &mut warnings,
                    |d: &Race| i64::from(d.number.0),
                    num_key,
                    back::from_race,
                    |r| Ok(decode::to_race(r)),
                    |_, _| {},
                    |d| (d.number.0.to_string(), d.name.clone()),
                    |d| ContentKey::Race(d.number),
                )?,
                races
            ),
            ModTable::Shops => take!(
                plan_table(
                    packs,
                    table!(&world.shops),
                    opts,
                    &mut warnings,
                    |d: &Shop| i64::from(d.number.0),
                    num_key,
                    back::from_shop,
                    |r| Ok(decode::split_shop(r).0),
                    keep_shop_stock,
                    |d| (d.number.0.to_string(), d.name.clone()),
                    |d| ContentKey::Shop(d.number),
                )?,
                shops
            ),
            ModTable::Monsters => take!(
                plan_table(
                    packs,
                    table!(&world.monsters),
                    opts,
                    &mut warnings,
                    |d: &KnownMonster| i64::from(d.number.0),
                    num_key,
                    back::from_monster,
                    |r| decode::split_monster(r, &clock).map(|(m, _)| m),
                    |old, d| {
                        exp_rule(d);
                        d.curalive = old.map_or(0, |o| o.curalive);
                        d.killed_at = old.map_or(0, |o| o.killed_at);
                    },
                    |d| (d.number.0.to_string(), d.name.clone()),
                    |d| ContentKey::Monster(d.number),
                )?,
                monsters
            ),
            ModTable::Messages => take!(
                plan_table(
                    packs,
                    table!(&world.messages),
                    opts,
                    &mut warnings,
                    |d: &Message| i64::from(d.number.0),
                    num_key,
                    back::from_message,
                    |r| Ok(decode::to_message(r)),
                    |_, _| {},
                    |d| (d.number.0.to_string(), d.msgs[0].clone()),
                    |d| ContentKey::Message(d.number),
                )?,
                messages
            ),
            ModTable::TextBlocks => {
                let p = plan_text_blocks(packs, &world.text_blocks, opts);
                changes.extend(p.changes);
                write.text_blocks = p.write;
                undo.restore.text_blocks = p.restore;
                undo.remove.extend(p.remove);
            }
        }
    }
    Ok(ModPlan {
        packs: packs
            .iter()
            .map(|p| PackSummary {
                file: p.name.clone(),
                info: p.info.clone(),
                tables: p.tables(),
            })
            .collect(),
        changes,
        write,
        undo,
        warnings,
    })
}

fn cols(t: ModTable) -> &'static [Col] {
    match t {
        ModTable::Items => columns::ITEMS,
        ModTable::Rooms => columns::ROOMS,
        ModTable::Spells => columns::SPELLS,
        ModTable::Actions => columns::ACTIONS,
        ModTable::Classes => columns::CLASSES,
        ModTable::Races => columns::RACES,
        ModTable::Shops => columns::SHOPS,
        ModTable::Monsters => columns::MONSTERS,
        ModTable::Messages => columns::MESSAGES,
        ModTable::TextBlocks => &[],
    }
}

/// An existing room keeps its live parts: the floor, coins, owner, monsters and counts
/// (`room_state`); a new one starts with what the row gives it.
fn keep_room_state(old: Option<&Room>, d: &mut Room) {
    let Some(o) = old else { return };
    d.coins = o.coins;
    d.hidcoins = o.hidcoins;
    d.owner = o.owner.clone();
    d.flags
        .set(RoomFlags::SPECALIVE, o.flags.contains(RoomFlags::SPECALIVE));
    d.foundmask = o.foundmask;
    d.lastkill = o.lastkill;
    d.areacount = o.areacount;
    d.searchers = o.searchers;
    d.nummonsters = o.nummonsters;
    d.items = o.items;
    d.hiditems = o.hiditems;
    d.monsters = o.monsters;
}

/// An existing shop keeps its live stock (`shop_stock`; the game holds it too and keeps it
/// over a reload): a slot whose item the pack changes fills as it regenerates.
fn keep_shop_stock(old: Option<&Shop>, d: &mut Shop) {
    let Some(o) = old else { return };
    for (slot, live) in d.stock.iter_mut().zip(o.stock.iter()) {
        slot.qty = live.qty;
    }
}

/// The text blocks: a block number in a pack replaces every part the world (or an earlier
/// pack) has of it.
fn plan_text_blocks(
    packs: &[ModPack],
    live: &[TextBlock],
    opts: &ModOptions,
) -> Planned<TextBlock> {
    let mut by_number: BTreeMap<i32, Vec<TextBlock>> = BTreeMap::new();
    let mut order: Vec<i32> = Vec::new();
    for pack in packs {
        let mut this: BTreeMap<i32, Vec<TextBlock>> = BTreeMap::new();
        for d in &super::text_blocks(&pack.db, &[]) {
            let b = decode::to_text_block(&d.record);
            if !by_number.contains_key(&b.number.0) && !this.contains_key(&b.number.0) {
                order.push(b.number.0);
            }
            this.entry(b.number.0).or_default().push(b);
        }
        by_number.extend(this);
    }
    let mut old_by_number: HashMap<i32, Vec<TextBlock>> = HashMap::new();
    for b in live {
        old_by_number.entry(b.number.0).or_default().push(b.clone());
    }
    let mut out = Planned {
        changes: Vec::new(),
        write: Vec::new(),
        restore: Vec::new(),
        remove: Vec::new(),
    };
    for n in order {
        let mut new = by_number.remove(&n).unwrap_or_default();
        new.sort_by_key(|b| b.part);
        let old = old_by_number.get_mut(&n).map(|v| {
            v.sort_by_key(|b| b.part);
            v.clone()
        });
        let name = new
            .first()
            .map(|b| b.text.chars().take(40).collect::<String>())
            .unwrap_or_default();
        let (kind, fields) = match &old {
            Some(_) if opts.existing == Existing::Skip => (ChangeKind::Skipped, Vec::new()),
            None => {
                out.remove.push(ContentKey::TextBlock(TextBlockNo(n)));
                out.write.extend(new);
                (ChangeKind::Added, Vec::new())
            }
            Some(o) if *o == new => (ChangeKind::Unchanged, Vec::new()),
            Some(o) => {
                let fields = diff(o, &new);
                out.restore.extend(o.iter().cloned());
                out.write.extend(new);
                (ChangeKind::Updated, fields)
            }
        };
        out.changes.push(Change {
            table: ModTable::TextBlocks,
            key: n.to_string(),
            name,
            kind,
            fields,
        });
    }
    out
}

/// Writes `content` and removes `remove`, in one transaction: on any error nothing is
/// written. Every text block number written loses the parts it had first. The live state
/// of records that have it is kept (a new record's is made from it).
pub async fn write(db: &Db, content: &WorldContent, remove: &[ContentKey]) -> Result<(), DbError> {
    let state = StateWrite::CreateMissing;
    let mut tx = db.begin_import().await?;
    for key in remove {
        tx.delete(key).await?;
    }
    let numbers: std::collections::BTreeSet<i32> =
        content.text_blocks.iter().map(|b| b.number.0).collect();
    for n in numbers {
        tx.delete(&ContentKey::TextBlock(TextBlockNo(n))).await?;
    }
    tx.items(&content.items, state).await?;
    tx.rooms(&content.rooms, state).await?;
    tx.spells(&content.spells).await?;
    tx.actions(&content.actions).await?;
    tx.classes(&content.classes).await?;
    tx.races(&content.races).await?;
    tx.shops(&content.shops, state).await?;
    tx.monsters(&content.monsters, state).await?;
    tx.messages(&content.messages).await?;
    tx.text_blocks(&content.text_blocks).await?;
    tx.commit_edit().await
}

#[cfg(test)]
mod tests {
    use super::ModTable;

    #[test]
    fn table_names_parse_singular_and_plural() {
        for (singular, plural, table) in [
            ("item", "items", ModTable::Items),
            ("room", "rooms", ModTable::Rooms),
            ("spell", "spells", ModTable::Spells),
            ("action", "actions", ModTable::Actions),
            ("class", "classes", ModTable::Classes),
            ("race", "races", ModTable::Races),
            ("shop", "shops", ModTable::Shops),
            ("monster", "monsters", ModTable::Monsters),
            ("message", "messages", ModTable::Messages),
            ("textblock", "text_blocks", ModTable::TextBlocks),
        ] {
            assert_eq!(ModTable::parse(singular), Some(table), "{singular}");
            assert_eq!(ModTable::parse(plural), Some(table), "{plural}");
        }
    }
}
