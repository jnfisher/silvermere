//! Nightmare Redux mod packs on a server's world: preview, apply, undo, history.
//!
//! An apply (from `silvermere mod apply` or the console, through `/v1/mods/apply`) reserves
//! the world on a running server before it starts, excluding editor world holds, and goes:
//!
//! 1. **read**: the pack (an `.mdb`, a `.zip` as posted, a folder) and its files;
//! 2. **plan**: the world's content is read and the pack worked out over it
//!    ([`silvermere_import::nmr::modpack`]): what it adds and changes, field by field;
//! 3. **backup**: a backup as `silvermere backup` takes one, into the backups folder;
//! 4. **hold**: on a running server, the game's own writes are held (`/v1/world-hold`);
//! 5. **write**: every record in one transaction, so a failure writes nothing;
//! 6. **reload**: the running game takes the new world (`/v1/reload-world`); a stopped one
//!    reads it at its next start.
//!
//! A reload the game refuses is rolled back: the records the pack replaced are written back
//! and the world reloaded again. Each mod is kept in `<data_dir>/mods/<id>/`: `record.json`
//! (the report: every step, every change), `undo.json` (the records it replaced and the
//! keys of those it added), `apply.json` (what it wrote) and the file as given, so `undo`
//! can put the world back later and the history survives restarts.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use silvermere_api::{Game, ModFailure, ModRequest};
use silvermere_db::{ContentKey, Db, Dialect};
use silvermere_import::nmr::modpack::{
    self, Change, ChangeKind, Existing, ModOptions, ModTable, PackSummary, TableCounts, Undo,
    WorldContent,
};
use silvermere_import::nmr::source::ModSource;

use crate::config::Config;

/// What became of a mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Worked out only (a preview, a dry run).
    Preview,
    /// Nothing in it differs from the world: nothing was written.
    Unchanged,
    /// Written and taken by the game.
    Applied,
    /// Not written: it could not be read, planned, backed up or written.
    Failed,
    /// Written, refused by the game, and put back.
    RolledBack,
    /// Written, refused by the game, and putting the old records back failed too.
    RollbackFailed,
    /// Applied, then put back by `undo`.
    Undone,
}

impl Status {
    /// The name the record JSON and the API use.
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Preview => "preview",
            Status::Unchanged => "unchanged",
            Status::Applied => "applied",
            Status::Failed => "failed",
            Status::RolledBack => "rolled_back",
            Status::RollbackFailed => "rollback_failed",
            Status::Undone => "undone",
        }
    }
}

/// One step of an apply or an undo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub step: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// Who undid a mod, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Undone {
    pub at: String,
    pub by: String,
}

/// A mod's record: `record.json`, and the answer of every `/v1/mods` route.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    /// `20261204-031500-spellmod-v2-1`; empty for a preview.
    pub id: String,
    /// The file or folder given.
    pub source: String,
    pub status: Status,
    /// When it was applied (or previewed), RFC 3339 UTC.
    pub at: String,
    /// Who applied it: a token's name, `web:<sysop>`, or `cli` for a stopped server.
    pub by: String,
    pub existing: Existing,
    /// The tables applied, empty for all.
    #[serde(default)]
    pub only: Vec<ModTable>,
    /// The packs applied, in order.
    pub packs: Vec<PackSummary>,
    /// Packs in the source that were not applied (undo files, or not named).
    #[serde(default)]
    pub left_out: Vec<String>,
    /// The readmes beside the packs: name and text.
    #[serde(default)]
    pub readmes: Vec<(String, String)>,
    pub counts: BTreeMap<ModTable, TableCounts>,
    /// Every record the packs name. `GET /v1/mods` leaves them out.
    #[serde(default)]
    pub changes: Vec<Change>,
    #[serde(default)]
    pub warnings: Vec<String>,
    /// What happened, in order.
    #[serde(default)]
    pub steps: Vec<Step>,
    /// The backup taken before it was written.
    #[serde(default)]
    pub backup: Option<String>,
    /// Why it failed.
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub undone: Option<Undone>,
}

impl Record {
    fn new(source: &str, by: &str, opts: &ModOptions) -> Self {
        let mut only: Vec<ModTable> = opts.only.iter().flatten().copied().collect();
        only.sort();
        Self {
            id: String::new(),
            source: source.to_string(),
            status: Status::Preview,
            at: jiff::Timestamp::now().to_string(),
            by: by.to_string(),
            existing: opts.existing,
            only,
            packs: Vec::new(),
            left_out: Vec::new(),
            readmes: Vec::new(),
            counts: BTreeMap::new(),
            changes: Vec::new(),
            warnings: Vec::new(),
            steps: Vec::new(),
            backup: None,
            error: None,
            undone: None,
        }
    }

    fn step(&mut self, step: &str, ok: bool, detail: impl Into<String>) {
        self.steps.push(Step {
            step: step.to_string(),
            ok,
            detail: detail.into(),
        });
    }

    /// The records it added or changed, as `table:key`. Action names are case-insensitive
    /// in the schema, so their key is folded here.
    pub fn touched(&self) -> BTreeSet<String> {
        self.changes
            .iter()
            .filter(|c| matches!(c.kind, ChangeKind::Added | ChangeKind::Updated))
            .map(|c| {
                let key = match c.table {
                    ModTable::Actions => c.key.trim().to_ascii_lowercase(),
                    _ => c.key.clone(),
                };
                format!("{}:{key}", c.table)
            })
            .collect()
    }

    /// The record without its change list, for the history.
    pub fn summary(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Some(o) = v.as_object_mut() {
            o.remove("changes");
            o.remove("readmes");
            o.insert("change_count".into(), json!(self.changes.len()));
        }
        v
    }

    /// The report as the CLI prints it: the outcome, the steps, the counts and every
    /// change (fields too with `fields`).
    pub fn render(&self, fields: bool) -> String {
        let mut s = String::new();
        let what = match self.status {
            Status::Preview => "would change",
            Status::Unchanged => "changes nothing: the world has it already",
            Status::Applied => "applied",
            Status::Failed => "FAILED: nothing was changed",
            Status::RolledBack => "FAILED and rolled back: the world is as it was",
            Status::RollbackFailed => {
                "FAILED: the rollback failed too, the world may have changed; restore the backup"
            }
            Status::Undone => "undone",
        };
        let _ = writeln!(s, "{}: {what}", self.source);
        if !self.id.is_empty() {
            let _ = writeln!(s, "id {}", self.id);
        }
        if let Some(e) = &self.error {
            let _ = writeln!(s, "error: {e}");
        }
        for p in &self.packs {
            let info = &p.info;
            let _ = writeln!(
                s,
                "pack {} (Nightmare Redux {}, data files {}, {})",
                p.file,
                info.nmr_version.as_deref().unwrap_or("?"),
                info.dat_version.as_deref().unwrap_or("?"),
                info.date.as_deref().unwrap_or("undated"),
            );
        }
        for f in &self.left_out {
            let _ = writeln!(s, "left out {f} (name it with --file to apply it)");
        }
        for st in &self.steps {
            let mark = if st.ok { "ok  " } else { "FAIL" };
            let _ = write!(s, "  {mark} {}", st.step);
            if !st.detail.is_empty() {
                let _ = write!(s, ": {}", st.detail);
            }
            s.push('\n');
        }
        for (t, n) in &self.counts {
            let _ = writeln!(
                s,
                "{t}: {} added, {} updated, {} unchanged, {} skipped",
                n.added, n.updated, n.unchanged, n.skipped
            );
        }
        for c in self
            .changes
            .iter()
            .filter(|c| c.kind != ChangeKind::Unchanged)
        {
            if fields {
                let _ = writeln!(s, "  {c}");
            } else {
                let _ = write!(s, "  {} {} {}", verb(c.kind), c.table, c.key);
                if !c.name.is_empty() {
                    let _ = write!(s, " ({})", c.name);
                }
                if !c.fields.is_empty() {
                    let _ = write!(s, ": {} field(s)", c.fields.len());
                }
                s.push('\n');
            }
        }
        for w in &self.warnings {
            let _ = writeln!(s, "warning: {w}");
        }
        if let Some(b) = &self.backup {
            let _ = writeln!(s, "backup: {b}");
        }
        if let Some(u) = &self.undone {
            let _ = writeln!(s, "undone {} by {}", u.at, u.by);
        }
        s
    }
}

fn verb(k: ChangeKind) -> &'static str {
    match k {
        ChangeKind::Added => "added",
        ChangeKind::Updated => "updated",
        ChangeKind::Unchanged => "unchanged",
        ChangeKind::Skipped => "skipped",
    }
}

/// What a refused reload must put back: the current rows of every record the write will
/// touch, and the keys the write will create (removed to roll back).
fn current_undo(world: &WorldContent, put: &WorldContent, remove: &[ContentKey]) -> Undo {
    fn canonical(key: &ContentKey) -> ContentKey {
        match key {
            ContentKey::Action(name) => ContentKey::Action(name.trim().to_ascii_lowercase()),
            other => other.clone(),
        }
    }

    fn table<T: Clone>(
        world: &[T],
        put: &[T],
        remove: &[ContentKey],
        key: impl Fn(&T) -> ContentKey,
    ) -> (Vec<T>, Vec<ContentKey>) {
        let mut touched: HashSet<ContentKey> = put.iter().map(|r| canonical(&key(r))).collect();
        touched.extend(remove.iter().map(canonical));
        let mut present = HashSet::new();
        let mut restore = Vec::new();
        for row in world {
            let k = canonical(&key(row));
            if touched.contains(&k) {
                restore.push(row.clone());
                present.insert(k);
            }
        }
        let mut removing = HashSet::new();
        let mut delete = Vec::new();
        for row in put {
            let k = canonical(&key(row));
            if !present.contains(&k) && removing.insert(k) {
                delete.push(key(row));
            }
        }
        (restore, delete)
    }

    let mut back = Undo::default();
    let (restore, delete) = table(&world.items, &put.items, remove, |d| {
        ContentKey::Item(d.number)
    });
    back.restore.items = restore;
    back.remove.extend(delete);
    let (restore, delete) = table(&world.rooms, &put.rooms, remove, |d| {
        ContentKey::Room(d.key)
    });
    back.restore.rooms = restore;
    back.remove.extend(delete);
    let (restore, delete) = table(&world.spells, &put.spells, remove, |d| {
        ContentKey::Spell(d.number)
    });
    back.restore.spells = restore;
    back.remove.extend(delete);
    let (restore, delete) = table(&world.actions, &put.actions, remove, |d| {
        ContentKey::Action(d.name.clone())
    });
    back.restore.actions = restore;
    back.remove.extend(delete);
    let (restore, delete) = table(&world.classes, &put.classes, remove, |d| {
        ContentKey::Class(d.number)
    });
    back.restore.classes = restore;
    back.remove.extend(delete);
    let (restore, delete) = table(&world.races, &put.races, remove, |d| {
        ContentKey::Race(d.number)
    });
    back.restore.races = restore;
    back.remove.extend(delete);
    let (restore, delete) = table(&world.shops, &put.shops, remove, |d| {
        ContentKey::Shop(d.number)
    });
    back.restore.shops = restore;
    back.remove.extend(delete);
    let (restore, delete) = table(&world.monsters, &put.monsters, remove, |d| {
        ContentKey::Monster(d.number)
    });
    back.restore.monsters = restore;
    back.remove.extend(delete);
    let (restore, delete) = table(&world.messages, &put.messages, remove, |d| {
        ContentKey::Message(d.number)
    });
    back.restore.messages = restore;
    back.remove.extend(delete);
    let (restore, delete) = table(&world.text_blocks, &put.text_blocks, remove, |d| {
        ContentKey::TextBlock(d.number)
    });
    back.restore.text_blocks = restore;
    back.remove.extend(delete);
    back
}

/// A refusal or failure: its status, code and record.
#[derive(Debug, Clone)]
pub struct Failure {
    pub status: StatusCode,
    pub code: &'static str,
    pub record: Box<Record>,
}

impl Failure {
    fn new(status: StatusCode, code: &'static str, mut record: Record, error: String) -> Self {
        if record.status == Status::Preview {
            record.status = Status::Failed;
        }
        record.error = Some(error);
        Self {
            status,
            code,
            record: Box::new(record),
        }
    }

    /// For the API.
    pub fn into_api(self) -> ModFailure {
        ModFailure {
            status: self.status,
            code: self.code,
            record: serde_json::to_value(&self.record).unwrap_or(Value::Null),
        }
    }
}

/// The options a request names: `only` table names (any case, singular or plural).
pub fn options(skip_existing: bool, only: &[String]) -> Result<ModOptions, String> {
    let mut tables = std::collections::HashSet::new();
    for name in only {
        match ModTable::parse(name) {
            Some(t) => {
                tables.insert(t);
            }
            None => {
                let all: Vec<&str> = ModTable::ALL.iter().map(|t| t.name()).collect();
                return Err(format!(
                    "no table {name:?}: the tables are {}",
                    all.join(", ")
                ));
            }
        }
    }
    Ok(ModOptions {
        existing: if skip_existing {
            Existing::Skip
        } else {
            Existing::Update
        },
        only: (!tables.is_empty()).then_some(tables),
    })
}

/// Applies, undoes and lists the mods of one server.
pub struct Installer {
    cfg: Config,
    db: Arc<Db>,
    /// One apply or undo at a time.
    lock: tokio::sync::Mutex<()>,
    /// Take a backup before writing (`--no-backup` turns it off).
    pub backup: bool,
}

impl Installer {
    pub fn new(cfg: Config, db: Arc<Db>) -> Self {
        Self {
            cfg,
            db,
            lock: tokio::sync::Mutex::new(()),
            backup: true,
        }
    }

    /// `<data_dir>/mods`.
    pub fn dir(&self) -> PathBuf {
        dir(&self.cfg)
    }

    fn scratch(&self) -> PathBuf {
        self.cfg.data_dir.clone()
    }

    /// The source in an upload.
    pub fn source_of(&self, req: &ModRequest) -> Result<ModSource, String> {
        ModSource::from_bytes(&req.name, &req.bytes, &self.scratch(), &req.files)
            .map_err(|e| e.to_string())
    }

    /// A file or folder on disk.
    pub fn source_at(&self, path: &Path, files: &[String]) -> Result<ModSource, String> {
        ModSource::open(path, &self.scratch(), files).map_err(|e| e.to_string())
    }

    /// Reads and plans `src` over the world: a record with status [`Status::Preview`]
    /// (or [`Status::Unchanged`]) and the plan.
    async fn plan(
        &self,
        src: &ModSource,
        opts: &ModOptions,
        by: &str,
    ) -> Result<(Record, modpack::ModPlan), Failure> {
        let mut rec = Record::new(&src.name, by, opts);
        rec.left_out = src.left_out.clone();
        rec.readmes = src.readmes.clone();
        let packs = match src.packs() {
            Ok(p) => p,
            Err(e) => {
                rec.step("read", false, e.to_string());
                return Err(Failure::new(
                    StatusCode::BAD_REQUEST,
                    "bad_pack",
                    rec,
                    e.to_string(),
                ));
            }
        };
        rec.step(
            "read",
            true,
            format!("{} pack(s): {}", packs.len(), names(src)),
        );
        let world = match WorldContent::read(&self.db).await {
            Ok(w) => w,
            Err(e) => {
                rec.step("plan", false, format!("reading the world: {e}"));
                return Err(Failure::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "store_failed",
                    rec,
                    format!("reading the world: {e}"),
                ));
            }
        };
        let plan = match modpack::plan(&packs, &world, opts) {
            Ok(p) => p,
            Err(e) => {
                rec.step("plan", false, e.to_string());
                return Err(Failure::new(
                    StatusCode::BAD_REQUEST,
                    "bad_pack",
                    rec,
                    e.to_string(),
                ));
            }
        };
        rec.packs = plan.packs.clone();
        rec.counts = plan.counts();
        rec.changes = plan.changes.clone();
        rec.warnings = plan.warnings.clone();
        let (added, updated) = rec
            .counts
            .values()
            .fold((0, 0), |(a, u), n| (a + n.added, u + n.updated));
        rec.step("plan", true, format!("{added} to add, {updated} to change"));
        if plan.is_noop() {
            rec.status = Status::Unchanged;
        }
        Ok((rec, plan))
    }

    /// What `src` would change; nothing is written.
    pub async fn preview(&self, src: &ModSource, opts: &ModOptions) -> Result<Record, Failure> {
        self.plan(src, opts, "").await.map(|(r, _)| r)
    }

    /// Applies `src`: backup, hold, write, reload (`game`: a running server; `None` for a
    /// stopped one, which reads the world at its next start). `original` is the file as
    /// given, kept with the record.
    pub async fn apply(
        &self,
        src: &ModSource,
        original: Option<&[u8]>,
        opts: &ModOptions,
        by: &str,
        game: Option<&Game>,
    ) -> Result<Record, Failure> {
        let _one = self.lock.lock().await;
        let (mut rec, plan) = self.plan(src, opts, by).await?;
        if rec.status == Status::Unchanged {
            return Ok(rec);
        }
        rec.id = self.new_id(&src.name);
        let dir = self.dir().join(&rec.id);
        let keep = |rec: &Record| {
            if let Err(e) = save(&dir.join("record.json"), rec) {
                tracing::error!(%e, id = %rec.id, "the mod's record was not saved");
            }
        };
        // the undo before anything is written: a write that commits leaves it on disk
        if let Err(e) = std::fs::create_dir_all(&dir)
            .map_err(anyhow::Error::from)
            .and_then(|()| save(&dir.join("undo.json"), &plan.undo))
            .and_then(|()| {
                save(
                    &dir.join("apply.json"),
                    &Undo {
                        restore: plan.write.clone(),
                        remove: Vec::new(),
                    },
                )
            })
        {
            rec.step("save", false, e.to_string());
            let f = Failure::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "save_failed",
                rec,
                format!("{}: {e}", dir.display()),
            );
            let _ = std::fs::remove_dir_all(&dir);
            return Err(f);
        }
        if let Some(bytes) = original {
            let name = safe_name(&src.name);
            let _ = std::fs::write(dir.join(name), bytes);
        }
        if let Err(f) = self.take_backup(&mut rec).await {
            keep(&f.record);
            return Err(f);
        }
        let outcome = self
            .write_and_reload(&mut rec, game, &plan.write, &[], "write")
            .await;
        match outcome {
            Ok(()) => {
                rec.status = Status::Applied;
                if let Err(e) = save(&dir.join("record.json"), &rec) {
                    return Err(Failure::new(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "record_save_failed",
                        rec,
                        format!(
                            "the world was changed, but {} was not saved: {e}",
                            dir.join("record.json").display()
                        ),
                    ));
                }
                tracing::info!(id = %rec.id, source = %rec.source, by, "mod applied");
                Ok(rec)
            }
            Err(mut f) => {
                if let Err(e) = save(&dir.join("record.json"), &f.record) {
                    tracing::error!(%e, id = %f.record.id, "the mod's record was not saved");
                    if let Some(error) = &mut f.record.error {
                        write!(error, "; its record was not saved: {e}").ok();
                    }
                }
                if f.record.status == Status::RollbackFailed {
                    tracing::error!(id = %f.record.id, error = ?f.record.error, "mod rollback failed");
                } else {
                    tracing::error!(id = %f.record.id, error = ?f.record.error, "mod not applied");
                }
                Err(f)
            }
        }
    }

    /// Takes the backup, unless turned off.
    async fn take_backup(&self, rec: &mut Record) -> Result<(), Failure> {
        if !self.backup {
            rec.step("backup", true, "skipped (--no-backup)");
            return Ok(());
        }
        let cfg = self.cfg.clone();
        let taken = tokio::task::spawn_blocking(move || {
            let dialect = Dialect::from_url(&cfg.database.url).map_err(|e| e.to_string())?;
            let folder = crate::backups::folder(&cfg);
            let mut at = jiff::Timestamp::now();
            loop {
                let dest = folder.join(silvermere_db::backup::backup_name(at, dialect));
                if !dest.exists() {
                    return crate::backups::take(&cfg, &dest).map_err(|e| e.to_string());
                }
                at += jiff::SignedDuration::from_secs(1);
            }
        })
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
        match taken {
            Ok(t) => {
                let file = t.file.display().to_string();
                rec.step("backup", true, file.clone());
                rec.backup = Some(file);
                Ok(())
            }
            Err(e) => {
                rec.step("backup", false, e.clone());
                Err(Failure::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "backup_failed",
                    rec.clone(),
                    format!("no backup could be taken, so nothing was changed: {e}"),
                ))
            }
        }
    }

    /// Holds, snapshots the world, writes `put`/`remove`, reloads; a refused reload writes
    /// the snapshot back and reloads again. `what` names the write step.
    async fn write_and_reload(
        &self,
        rec: &mut Record,
        game: Option<&Game>,
        put: &WorldContent,
        remove: &[ContentKey],
        what: &str,
    ) -> Result<(), Failure> {
        let hold = match game {
            Some(g) => match (g.hold)().await {
                Ok(h) => {
                    rec.step("hold", true, "the game's writes are held");
                    Some(h)
                }
                Err(e) => {
                    rec.step("hold", false, e.clone());
                    return Err(Failure::new(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "hold_unavailable",
                        rec.clone(),
                        format!("the game's writes could not be held, so nothing was changed: {e}"),
                    ));
                }
            },
            None => None,
        };
        let rollback = if game.is_some() {
            match WorldContent::read(&self.db).await {
                Ok(world) => Some(current_undo(&world, put, remove)),
                Err(e) => {
                    rec.step("snapshot", false, e.to_string());
                    return Err(Failure::new(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "store_failed",
                        rec.clone(),
                        format!(
                            "reading the records to restore failed, so nothing was changed: {e}"
                        ),
                    ));
                }
            }
        } else {
            None
        };
        if let Err(e) = modpack::write(&self.db, put, remove).await {
            rec.step(what, false, e.to_string());
            return Err(Failure::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "store_failed",
                rec.clone(),
                format!("the database refused the change, so nothing was changed: {e}"),
            ));
        }
        rec.step(what, true, "one transaction");
        let Some(g) = game else {
            rec.step(
                "reload",
                true,
                "the server is not running: its next start reads the new world",
            );
            return Ok(());
        };
        match (g.reload)().await {
            Ok(v) => {
                rec.step(
                    "reload",
                    true,
                    format!("the game took the new world ({} ms)", v["ms"]),
                );
                drop(hold);
                Ok(())
            }
            Err(e) => {
                rec.step("reload", false, e.clone());
                let back = rollback.expect("snapshot taken for a running server");
                let back_ok = modpack::write(&self.db, &back.restore, &back.remove).await;
                let error = match back_ok {
                    Ok(()) => {
                        rec.step("rollback", true, "the records it replaced are written back");
                        match (g.reload)().await {
                            Ok(_) => rec.step("reload", true, "the game has the world as it was"),
                            Err(e2) => rec.step("reload", false, e2),
                        }
                        rec.status = Status::RolledBack;
                        format!("{e}; the change was rolled back")
                    }
                    Err(e2) => {
                        rec.step("rollback", false, e2.to_string());
                        rec.status = Status::RollbackFailed;
                        format!(
                            "{e}; rolling it back failed too ({e2}): restore the backup {}",
                            rec.backup.as_deref().unwrap_or("(none was taken)")
                        )
                    }
                };
                drop(hold);
                Err(Failure::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "reload_failed",
                    rec.clone(),
                    error,
                ))
            }
        }
    }

    /// Puts back what mod `id` changed. A later applied mod that changed the same records
    /// refuses it unless `force`.
    pub async fn undo(
        &self,
        id: &str,
        by: &str,
        force: bool,
        game: Option<&Game>,
    ) -> Result<Record, Failure> {
        let _one = self.lock.lock().await;
        let blank = || Record::new(id, by, &ModOptions::default());
        let Some(mut rec) = self.get(id) else {
            return Err(Failure::new(
                StatusCode::NOT_FOUND,
                "no_such_mod",
                blank(),
                format!("no mod {id}"),
            ));
        };
        if rec.status != Status::Applied {
            let why = format!(
                "mod {id} is {:?}, not applied: there is nothing to undo",
                rec.status
            );
            return Err(Failure::new(StatusCode::CONFLICT, "not_applied", rec, why));
        }
        if !force {
            let mine = rec.touched();
            let mut later = Vec::new();
            let mut records = BTreeSet::new();
            for r in self.records() {
                if r.status != Status::Applied || r.at <= rec.at {
                    continue;
                }
                let common: BTreeSet<String> = mine.intersection(&r.touched()).cloned().collect();
                if !common.is_empty() {
                    later.push(r.id);
                    records.extend(common);
                }
            }
            if !later.is_empty() {
                let why = format!(
                    "a later mod changed some of the same records ({}; overlapping: {}); undo it first, or force",
                    later.join(", "),
                    records.into_iter().collect::<Vec<_>>().join(", ")
                );
                return Err(Failure::new(StatusCode::CONFLICT, "later_mods", rec, why));
            }
        }
        let dir = self.dir().join(id);
        let undo: Undo = match load(&dir.join("undo.json")) {
            Ok(u) => u,
            Err(e) => {
                let why = format!("{}: {e}", dir.join("undo.json").display());
                return Err(Failure::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "no_undo",
                    rec,
                    why,
                ));
            }
        };
        let mut work = rec.clone();
        work.steps = vec![Step {
            step: "undo".into(),
            ok: true,
            detail: format!("by {by}"),
        }];
        self.take_backup(&mut work).await?;
        match self
            .write_and_reload(&mut work, game, &undo.restore, &undo.remove, "write")
            .await
        {
            Ok(()) => {
                rec.status = Status::Undone;
                rec.error = None;
                rec.undone = Some(Undone {
                    at: jiff::Timestamp::now().to_string(),
                    by: by.to_string(),
                });
                rec.steps.extend(work.steps);
                save(&dir.join("record.json"), &rec).map_err(|e| {
                    Failure::new(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "record_save_failed",
                        rec.clone(),
                        format!(
                            "the world was undone, but {} was not saved: {e}",
                            dir.join("record.json").display()
                        ),
                    )
                })?;
                tracing::info!(id, by, "mod undone");
                Ok(rec)
            }
            Err(mut f) => {
                // the mod stays applied unless putting the undone world back failed
                if f.record.status != Status::RollbackFailed {
                    f.record.status = Status::Applied;
                }
                rec.status = f.record.status;
                rec.error = f.record.error.clone();
                if rec.status == Status::RollbackFailed {
                    rec.backup = f.record.backup.clone();
                }
                rec.steps.extend(f.record.steps.clone());
                if let Err(e) = save(&dir.join("record.json"), &rec) {
                    tracing::error!(%e, id, "the mod's record was not saved");
                    if let Some(error) = &mut f.record.error {
                        write!(error, "; its record was not saved: {e}").ok();
                    }
                }
                Err(f)
            }
        }
    }

    /// Every record, newest first.
    pub fn records(&self) -> Vec<Record> {
        records_in(&self.dir())
    }

    /// Mod `id`'s record.
    pub fn get(&self, id: &str) -> Option<Record> {
        record_in(&self.dir(), id)
    }

    fn new_id(&self, source: &str) -> String {
        let stamp = jiff::Timestamp::now().strftime("%Y%m%d-%H%M%S").to_string();
        let stem = Path::new(source)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut slug: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        while slug.contains("--") {
            slug = slug.replace("--", "-");
        }
        let slug: String = slug.trim_matches('-').chars().take(40).collect();
        let base = if slug.is_empty() {
            stamp
        } else {
            format!("{stamp}-{slug}")
        };
        let mut id = base.clone();
        let mut n = 2;
        while self.dir().join(&id).exists() {
            id = format!("{base}-{n}");
            n += 1;
        }
        id
    }
}

/// Where a server keeps its mods: `<data_dir>/mods`.
pub fn dir(cfg: &Config) -> PathBuf {
    cfg.data_dir.join("mods")
}

/// Every record in `dir`, newest first.
pub fn records_in(dir: &Path) -> Vec<Record> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<Record> = rd
        .flatten()
        .filter_map(|e| load(&e.path().join("record.json")).ok())
        .collect();
    out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.id.cmp(&a.id)));
    out
}

/// Mod `id`'s record in `dir`.
pub fn record_in(dir: &Path, id: &str) -> Option<Record> {
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
        return None;
    }
    load(&dir.join(id).join("record.json")).ok()
}

fn names(src: &ModSource) -> String {
    src.files
        .iter()
        .map(|f| f.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// A file name with no folder part (the upload's own name).
fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let base = base.trim_start_matches('.');
    if base.is_empty() || base == "record.json" || base == "undo.json" || base == "apply.json" {
        "upload".into()
    } else {
        base.to_string()
    }
}

fn save<T: Serialize>(path: &Path, v: &T) -> anyhow::Result<()> {
    let tmp = path.with_extension("json.partial");
    std::fs::write(&tmp, serde_json::to_vec(v)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn load<T: for<'de> Deserialize<'de>>(path: &Path) -> anyhow::Result<T> {
    Ok(serde_json::from_slice(&std::fs::read(path)?)?)
}

/// [`silvermere_api::ModInstaller`] for a running server.
pub struct ApiInstaller(pub Arc<Installer>);

impl silvermere_api::ModInstaller for ApiInstaller {
    fn list(&self) -> silvermere_api::events::BoxFuture<'_, Result<Value, String>> {
        Box::pin(async move {
            let mods: Vec<Value> = self.0.records().iter().map(Record::summary).collect();
            Ok(json!({ "mods": mods }))
        })
    }

    fn get(
        &self,
        id: String,
    ) -> silvermere_api::events::BoxFuture<'_, Result<Option<Value>, String>> {
        Box::pin(async move {
            Ok(self
                .0
                .get(&id)
                .map(|r| serde_json::to_value(r).unwrap_or(Value::Null)))
        })
    }

    fn preview(
        &self,
        req: ModRequest,
    ) -> silvermere_api::events::BoxFuture<'_, Result<Value, ModFailure>> {
        Box::pin(async move {
            let (src, opts) = self.request(&req).map_err(Failure::into_api)?;
            let rec = self
                .0
                .preview(&src, &opts)
                .await
                .map_err(Failure::into_api)?;
            Ok(serde_json::to_value(rec).unwrap_or(Value::Null))
        })
    }

    fn apply(
        &self,
        req: ModRequest,
        by: String,
        game: Game,
    ) -> silvermere_api::events::BoxFuture<'_, Result<Value, ModFailure>> {
        Box::pin(async move {
            let (src, opts) = self.request(&req).map_err(Failure::into_api)?;
            let rec = self
                .0
                .apply(&src, Some(&req.bytes), &opts, &by, Some(&game))
                .await
                .map_err(Failure::into_api)?;
            Ok(serde_json::to_value(rec).unwrap_or(Value::Null))
        })
    }

    fn undo(
        &self,
        id: String,
        by: String,
        force: bool,
        game: Game,
    ) -> silvermere_api::events::BoxFuture<'_, Result<Value, ModFailure>> {
        Box::pin(async move {
            let rec = self
                .0
                .undo(&id, &by, force, Some(&game))
                .await
                .map_err(Failure::into_api)?;
            Ok(serde_json::to_value(rec).unwrap_or(Value::Null))
        })
    }
}

impl ApiInstaller {
    fn request(&self, req: &ModRequest) -> Result<(ModSource, ModOptions), Failure> {
        let blank = || Record::new(&req.name, "", &ModOptions::default());
        let opts = options(req.skip_existing, &req.only)
            .map_err(|e| Failure::new(StatusCode::BAD_REQUEST, "bad_table", blank(), e))?;
        let src = self
            .0
            .source_of(req)
            .map_err(|e| Failure::new(StatusCode::BAD_REQUEST, "bad_pack", blank(), e))?;
        Ok((src, opts))
    }
}
