//! `silvermere mod`: Nightmare Redux mod packs ([`crate::mods`]).
//!
//! `show` reads a pack alone; `apply --dry-run` works it out against the world and writes
//! nothing. `apply` and `undo` go through a running server's admin API, which holds the
//! game's writes and has it take the new world with nobody disconnected; with no server
//! running they write the database themselves (under the single-writer guard) and the
//! next start reads the new world. `list` and `report` read the history in
//! `<data_dir>/mods/`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use serde_json::Value;
use silvermere_db::{Db, TryAcquire, WriterGuard};
use silvermere_import::nmr::source::ModSource;

use super::api_client::{call_bytes, reach, token_for};
use crate::config::{Config, TokenScope};
use crate::mods::{Installer, Record, Status, options};

/// How long a running server may take over an apply (a backup, a large pack).
const TIMEOUT: Duration = Duration::from_secs(600);

/// `mod` subcommands.
#[derive(Debug, clap::Subcommand)]
pub enum ModCmd {
    /// What a pack holds: its files, tables, row counts, readme. Reads nothing else.
    Show {
        /// An .mdb, a .zip as the mod was posted, or a folder of .mdb files.
        pack: PathBuf,
        /// Print the readmes too.
        #[arg(long)]
        readme: bool,
    },
    /// Apply a pack: back up, write it in one transaction, and have the running game take
    /// it. A failure changes nothing, and a reload the game refuses is rolled back.
    Apply(ApplyArgs),
    /// The mods applied, newest first.
    List {
        /// Print the records as JSON.
        #[arg(long)]
        json: bool,
    },
    /// One mod's report: every step, every record it changed.
    Report {
        /// The mod's id, as `silvermere mod list` shows it.
        id: String,
        /// List the fields each record changed.
        #[arg(long)]
        fields: bool,
        /// Print the record as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Put back what a mod changed (records it added are removed, the ones it changed get
    /// their earlier values back).
    Undo {
        /// The mod's id, as `silvermere mod list` shows it.
        id: String,
        /// Even where a later mod changed the same records.
        #[arg(long)]
        force: bool,
        /// Do not back up first.
        #[arg(long)]
        no_backup: bool,
        /// Print the record as JSON.
        #[arg(long)]
        json: bool,
    },
}

/// `mod apply` flags.
#[derive(Debug, clap::Args)]
pub struct ApplyArgs {
    /// An .mdb, a .zip as the mod was posted, or a folder of .mdb files.
    pub pack: PathBuf,
    /// Work it out against the world and print what would change; write nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Leave the records the world has alone; add only new ones (NMR's "Existing Records:
    /// Skip").
    #[arg(long)]
    pub skip_existing: bool,
    /// Only these tables (comma separated): rooms, items, monsters, spells, classes,
    /// races, shops, messages, text_blocks, actions.
    #[arg(long, value_delimiter = ',')]
    pub only: Vec<String>,
    /// Only this file of a zip or folder of several (repeat for more). By default every
    /// .mdb but those with "undo" in the name, in name order.
    #[arg(long = "file", value_name = "NAME")]
    pub files: Vec<String>,
    /// Do not back up first.
    #[arg(long)]
    pub no_backup: bool,
    /// List the fields each record changes.
    #[arg(long)]
    pub fields: bool,
    /// Print the record as JSON.
    #[arg(long)]
    pub json: bool,
}

pub fn run(cfg: &Config, cmd: &ModCmd) -> anyhow::Result<ExitCode> {
    match cmd {
        ModCmd::Show { pack, readme } => show(cfg, pack, *readme),
        ModCmd::Apply(a) => apply(cfg, a),
        ModCmd::List { json } => {
            list(&crate::mods::dir(cfg), *json);
            Ok(ExitCode::SUCCESS)
        }
        ModCmd::Report { id, fields, json } => {
            let dir = crate::mods::dir(cfg);
            match crate::mods::record_in(&dir, id) {
                Some(r) => {
                    print_record(&r, *fields, *json);
                    Ok(ExitCode::SUCCESS)
                }
                None => {
                    eprintln!("no mod {id} in {}", dir.display());
                    Ok(ExitCode::from(1))
                }
            }
        }
        ModCmd::Undo {
            id,
            force,
            no_backup,
            json,
        } => undo(cfg, id, *force, *no_backup, *json),
    }
}

fn show(cfg: &Config, pack: &Path, readme: bool) -> anyhow::Result<ExitCode> {
    let src = match ModSource::open(pack, &cfg.data_dir, &[]) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return Ok(ExitCode::from(1));
        }
    };
    // the files left out (undo files), opened on their own to show them too
    let others = if src.left_out.is_empty() {
        None
    } else {
        ModSource::open(pack, &cfg.data_dir, &src.left_out).ok()
    };
    let extra = others.as_ref().map_or(&[][..], |s| s.files.as_slice());
    println!("{}", src.name);
    for f in src.files.iter().chain(extra.iter()) {
        let left = src.left_out.contains(&f.name);
        match silvermere_import::nmr::modpack::ModPack::open_named(&f.path, &f.name) {
            Ok(p) => {
                let i = &p.info;
                println!(
                    "  {}{} (Nightmare Redux {}, data files {}, {})",
                    f.name,
                    if left {
                        " [left out: name it with --file]"
                    } else {
                        ""
                    },
                    i.nmr_version.as_deref().unwrap_or("?"),
                    i.dat_version.as_deref().unwrap_or("?"),
                    i.date.as_deref().unwrap_or("undated"),
                );
                for (t, n) in p.tables() {
                    println!("    {t}: {n} row(s)");
                }
            }
            Err(e) => println!("  {}: {e}", f.name),
        }
    }
    for (name, text) in &src.readmes {
        println!("  readme {name}");
        if readme {
            for line in text.lines() {
                println!("    | {line}");
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn print_record(r: &Record, fields: bool, json: bool) {
    if json {
        println!("{}", serde_json::to_string_pretty(r).unwrap_or_default());
    } else {
        print!("{}", r.render(fields));
    }
}

fn list(dir: &Path, json: bool) {
    let recs = crate::mods::records_in(dir);
    if json {
        let v: Vec<Value> = recs.iter().map(Record::summary).collect();
        println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        return;
    }
    if recs.is_empty() {
        println!("no mods applied ({})", dir.display());
        return;
    }
    for r in recs {
        let (a, u) = r
            .counts
            .values()
            .fold((0, 0), |(a, u), n| (a + n.added, u + n.updated));
        println!(
            "{}  {:<11} {}  {a} added, {u} changed  by {}{}",
            r.id,
            r.status.as_str(),
            r.source,
            r.by,
            r.error
                .as_ref()
                .map(|e| format!("  ({e})"))
                .unwrap_or_default()
        );
    }
}

/// Whether a server holds the store now.
fn server_running(cfg: &Config) -> anyhow::Result<bool> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    match rt
        .block_on(WriterGuard::try_acquire(&cfg.database.url))
        .with_context(|| format!("taking the writer guard of {}", cfg.database_shown()))?
    {
        TryAcquire::Taken(g) => {
            // given back at once: the offline path takes it again for as long as it writes
            rt.block_on(g.release());
            Ok(false)
        }
        TryAcquire::Held(_) => Ok(true),
    }
}

fn apply(cfg: &Config, a: &ApplyArgs) -> anyhow::Result<ExitCode> {
    let opts = match options(a.skip_existing, &a.only) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return Ok(ExitCode::from(1));
        }
    };
    if a.dry_run {
        return offline(cfg, false, |inst| async move {
            let src = inst.source_at(&a.pack, &a.files).map_err(|e| (e, None))?;
            inst.preview(&src, &opts).await.map_err(|f| {
                Box::new((f.record.error.clone().unwrap_or_default(), Some(*f.record)))
            })
        })
        .map(|code| finish(code, a.fields, a.json, true));
    }
    if server_running(cfg)? {
        return online_apply(cfg, a);
    }
    offline(cfg, true, |inst| async move {
        let mut inst = inst;
        inst.backup = !a.no_backup;
        let inst = inst;
        let src = inst.source_at(&a.pack, &a.files).map_err(|e| (e, None))?;
        let original = if a.pack.is_file() {
            std::fs::read(&a.pack).ok()
        } else {
            None
        };
        inst.apply(&src, original.as_deref(), &opts, "cli", None)
            .await
            .map_err(|f| Box::new((f.record.error.clone().unwrap_or_default(), Some(*f.record))))
    })
    .map(|code| finish(code, a.fields, a.json, false))
}

type Outcome = Result<Record, Box<(String, Option<Record>)>>;

/// Runs `f` on an installer over the store: under the writer guard when `write`.
fn offline<F, Fut>(cfg: &Config, write: bool, f: F) -> anyhow::Result<Outcome>
where
    F: FnOnce(Installer) -> Fut,
    Fut: std::future::Future<Output = Outcome>,
{
    let body = || -> anyhow::Result<Outcome> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        rt.block_on(async {
            let db = Db::connect_and_migrate(&cfg.database.url)
                .await
                .with_context(|| format!("opening {}", cfg.database_shown()))?;
            let db = Arc::new(db);
            let out = f(Installer::new(cfg.clone(), db.clone())).await;
            db.close().await;
            Ok(out)
        })
    };
    if write {
        super::with_guard(cfg, "mod apply", body)
    } else {
        body()
    }
}

/// Prints the outcome; exit 0 when it went through (or would).
fn finish(out: Outcome, fields: bool, json: bool, dry: bool) -> ExitCode {
    match out {
        Ok(r) => {
            print_record(&r, fields || (dry && !json && r.changes.len() <= 200), json);
            ExitCode::SUCCESS
        }
        Err(b) => match *b {
            (e, Some(r)) => {
                print_record(&r, fields, json);
                if !json {
                    let what = match r.status {
                        Status::Applied | Status::Undone | Status::RollbackFailed => "mod failed",
                        _ => "mod not applied",
                    };
                    eprintln!("{what}: {e}");
                }
                ExitCode::from(1)
            }
            (e, None) => {
                eprintln!("{e}");
                ExitCode::from(1)
            }
        },
    }
}

/// The pack's bytes and name as the API takes them: the file, or a zip of a folder.
fn upload(pack: &Path) -> anyhow::Result<(String, Vec<u8>)> {
    let name = pack
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "pack".into());
    if pack.is_dir() {
        let mut files = Vec::new();
        collect(pack, pack, &mut files)?;
        return Ok((format!("{name}.zip"), silvermere_import::zip::write(&files)));
    }
    let bytes = std::fs::read(pack).with_context(|| format!("reading {}", pack.display()))?;
    Ok((name, bytes))
}

fn collect(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) -> anyhow::Result<()> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect(root, &p, out)?;
        } else {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            let lower = rel.to_ascii_lowercase();
            if lower.ends_with(".mdb") || lower.ends_with(".txt") || lower.ends_with(".htm") {
                out.push((rel, std::fs::read(&p)?));
            }
        }
    }
    Ok(())
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// Sends a call to the running server; its record, or why not.
fn send(cfg: &Config, path: &str, body: &[u8]) -> Outcome {
    let bind = &cfg.server.admin_bind;
    let addr = reach(bind)
        .ok_or_else(|| Box::new((format!("server.admin_bind `{bind}` is not host:port"), None)))?;
    let token = token_for(cfg, TokenScope::Admin).ok_or_else(|| {
        Box::new((
            "a server is running, and the config has no admin API token with its secret to \
             ask it: set SILVERMERE_ADMIN_TOKEN to the server's token, or stop the server"
                .to_string(),
            None,
        ))
    })?;
    let (status, text) = call_bytes(addr, "POST", path, Some(&token), body, TIMEOUT)
        .map_err(|e| Box::new((format!("calling POST {path} on {addr}: {e}"), None)))?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let rec: Option<Record> = serde_json::from_value(v.clone()).ok();
    if status == 200 {
        return rec.ok_or_else(|| Box::new((format!("the server answered: {text}"), None)));
    }
    let msg = v
        .get("error")
        .and_then(Value::as_str)
        .filter(|_| rec.is_some())
        .map(str::to_owned)
        .unwrap_or_else(|| super::sysop::error_message(&text));
    Err(Box::new((
        format!("the server on {addr} answered {status}: {msg}"),
        rec,
    )))
}

fn online_apply(cfg: &Config, a: &ApplyArgs) -> anyhow::Result<ExitCode> {
    if a.no_backup {
        eprintln!("--no-backup is for a stopped server: a running one always backs up first");
        return Ok(ExitCode::from(1));
    }
    let (name, bytes) = upload(&a.pack)?;
    let mut q = format!("name={}", encode(&name));
    if a.skip_existing {
        q.push_str("&existing=skip");
    }
    if !a.only.is_empty() {
        q.push_str(&format!("&only={}", encode(&a.only.join(","))));
    }
    for f in &a.files {
        q.push_str(&format!("&file={}", encode(f)));
    }
    eprintln!("a server is running: applying through its admin API");
    let out = send(cfg, &format!("/v1/mods/apply?{q}"), &bytes);
    Ok(finish(out, a.fields, a.json, false))
}

fn undo(
    cfg: &Config,
    id: &str,
    force: bool,
    no_backup: bool,
    json: bool,
) -> anyhow::Result<ExitCode> {
    if server_running(cfg)? {
        if no_backup {
            eprintln!("--no-backup is for a stopped server: a running one always backs up first");
            return Ok(ExitCode::from(1));
        }
        eprintln!("a server is running: undoing through its admin API");
        let path = format!(
            "/v1/mods/{}/undo{}",
            encode(id),
            if force { "?force=true" } else { "" }
        );
        return Ok(finish(send(cfg, &path, &[]), false, json, false));
    }
    let out = offline(cfg, true, |mut inst| async move {
        inst.backup = !no_backup;
        inst.undo(id, "cli", force, None)
            .await
            .map_err(|f| Box::new((f.record.error.clone().unwrap_or_default(), Some(*f.record))))
    })?;
    Ok(finish(out, false, json, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mods::Status;

    #[test]
    fn query_values_are_encoded() {
        assert_eq!(encode("Spell Mod v2.1.zip"), "Spell%20Mod%20v2.1.zip");
        assert_eq!(encode("a&b=c"), "a%26b%3Dc");
    }

    #[test]
    fn records_say_what_happened() {
        let mut r = Record {
            id: "20261204-031500-x".into(),
            source: "x.zip".into(),
            status: Status::RolledBack,
            at: String::new(),
            by: "cli".into(),
            existing: Default::default(),
            only: Vec::new(),
            packs: Vec::new(),
            left_out: vec!["x_Undo.mdb".into()],
            readmes: Vec::new(),
            counts: Default::default(),
            changes: Vec::new(),
            warnings: Vec::new(),
            steps: Vec::new(),
            backup: Some("/data/backups/silvermere-1.db".into()),
            error: Some("the game refused the new world".into()),
            undone: None,
        };
        let s = r.render(false);
        assert!(s.contains("rolled back"), "{s}");
        assert!(s.contains("left out x_Undo.mdb"), "{s}");
        assert!(s.contains("backup: /data/backups/silvermere-1.db"), "{s}");
        r.status = Status::Applied;
        assert!(r.render(false).starts_with("x.zip: applied"));
        r.status = Status::RollbackFailed;
        let s = r.render(false);
        assert!(s.starts_with("x.zip: FAILED: the rollback failed"), "{s}");
        assert!(!s.contains("nothing was changed"), "{s}");
        assert_eq!(Status::RollbackFailed.as_str(), "rollback_failed");
    }
}
