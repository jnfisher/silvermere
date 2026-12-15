//! The scripts' definitions over the world read from the database.
//!
//! At start, after the world is read and before it loads, [`prepare`] runs every script with
//! `sm.define`, `sm.id` and `sm.stock` over that world's stock names and `ids.lock`, and
//! [`apply`] puts the defined records into the snapshot. The definitions are kept
//! ([`set_active`]) so the admin API's world reload applies them again to the world it reads.
//! [`setup`] gives the engine the sources to run again on its own thread, where the hooks
//! live.

use std::path::Path;
use std::sync::{Arc, RwLock};

use anyhow::Context as _;
use silvermere_engine::WorldSnapshot;
use silvermere_rules::rng::SeededRng;
use silvermere_script::define::install;
use silvermere_script::{
    Definitions, IdLock, Kind, Limits, StockNames, Vm, WorldRecords, load_sources, script_files,
};

use crate::config::ScriptsCfg;

/// The definitions scripts made, ready to apply to a snapshot.
#[derive(Debug, Clone)]
pub struct ScriptWorld {
    pub defs: Definitions,
    /// Each script's path and text, for the engine to run them again on its thread.
    pub sources: Vec<(String, String)>,
    /// `ids.lock` after the definitions.
    pub lock: IdLock,
    /// The memory cap and the tier budgets (`[scripts]`).
    pub limits: Limits,
}

static ACTIVE: RwLock<Option<Arc<ScriptWorld>>> = RwLock::new(None);

/// Keeps `sw` for later world reloads (`None` when scripts are off).
pub fn set_active(sw: Option<Arc<ScriptWorld>>) {
    if let Ok(mut a) = ACTIVE.write() {
        *a = sw;
    }
}

/// The definitions kept by [`set_active`].
pub fn active() -> Option<Arc<ScriptWorld>> {
    ACTIVE.read().ok().and_then(|a| a.clone())
}

/// Every stock record's number and name, for `sm.stock` and for keeping new numbers clear.
pub fn stock_names(s: &WorldSnapshot) -> StockNames {
    let mut names = StockNames::default();
    for c in &s.classes {
        names.add(Kind::Class, i64::from(c.number.0), &c.name);
    }
    for i in &s.items {
        names.add(Kind::Item, i64::from(i.number.0), &i.name);
    }
    for sh in &s.shops {
        names.add(Kind::Shop, i64::from(sh.number.0), &sh.name);
    }
    for sp in &s.spells {
        names.add(Kind::Spell, i64::from(sp.number.0), &sp.name);
    }
    for t in &s.text_blocks {
        names.add(Kind::Text, i64::from(t.number.0), "");
    }
    for m in &s.messages {
        names.add(Kind::Message, i64::from(m.number.0), "");
    }
    for r in &s.rooms {
        names.add_room(r.key.map.0, r.key.room.0);
    }
    for m in &s.monsters {
        names.add(Kind::Monster, i64::from(m.number.0), &m.name);
    }
    names
}

/// The lock file in the scripts folder.
pub fn lock_path(dir: &Path) -> std::path::PathBuf {
    dir.join("ids.lock")
}

pub fn read_lock(dir: &Path) -> anyhow::Result<IdLock> {
    let path = lock_path(dir);
    match std::fs::read_to_string(&path) {
        Ok(text) => IdLock::parse(&text).with_context(|| path.display().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(IdLock::default()),
        Err(e) => Err(e).with_context(|| path.display().to_string()),
    }
}

/// Every script under `dir`: its path and text, in load order.
pub fn read_sources(dir: &Path) -> anyhow::Result<Vec<(String, String)>> {
    // packs first: one that needs a newer script API or a pack that isn't there stops
    // here, before any of its scripts runs
    if let Err(problems) = silvermere_script::read_packs(dir) {
        anyhow::bail!(
            "script packs can't run:
{}",
            problems.join(
                "
"
            )
        );
    }
    // the packs' manifests ride along, for their settings (`sm.settings`)
    let mut out = silvermere_script::pack::manifest_sources(dir);
    for f in script_files(dir)? {
        let text = std::fs::read_to_string(dir.join(&f)).with_context(|| f.clone())?;
        out.push((f, text));
    }
    Ok(out)
}

/// Runs the scripts in `dir` over `stock`: the definitions and the lock after them.
pub fn define(
    scripts: &ScriptsCfg,
    dir: &Path,
    stock: StockNames,
) -> anyhow::Result<(Definitions, IdLock)> {
    define_sources(scripts, dir, &read_sources(dir)?, stock)
}

/// [`define`] over sources already read.
pub fn define_sources(
    scripts: &ScriptsCfg,
    dir: &Path,
    sources: &[(String, String)],
    stock: StockNames,
) -> anyhow::Result<(Definitions, IdLock)> {
    let lock = read_lock(dir)?;
    let vm = Vm::new(scripts.limits())?;
    let collector = install(vm.lua(), lock, stock).map_err(|e| anyhow::anyhow!("{e}"))?;
    // loading draws from a fixed seed so a script's top level runs the same every start
    let mut rng = SeededRng::new(0);
    if let Err(errors) = load_sources(&vm, sources, &mut rng) {
        anyhow::bail!("scripts failed to load:\n{errors}");
    }
    collector
        .finish()
        .map_err(|e| anyhow::anyhow!("scripts failed to load:\n{}", e.join("\n")))
}

/// Writes the lock when it gained names; a folder that can't be written is only warned
/// about, since the numbers stay right for this run.
pub fn save_lock(dir: &Path, lock: &IdLock) {
    if !lock.changed() {
        return;
    }
    let path = lock_path(dir);
    match std::fs::write(&path, lock.to_text()) {
        Ok(()) => tracing::info!(file = %path.display(), "new script record names written"),
        Err(e) => tracing::warn!(
            file = %path.display(),
            "new script record names could not be written ({e}); copy them in by hand or they may change"
        ),
    }
}

/// The start's definitions: nothing when scripts are off.
pub fn prepare(
    scripts: &ScriptsCfg,
    snapshot: &WorldSnapshot,
) -> anyhow::Result<Option<Arc<ScriptWorld>>> {
    if !scripts.enabled {
        return Ok(None);
    }
    for note in crate::packs::drift(&scripts.dir) {
        tracing::warn!("{note}");
    }
    let sources = read_sources(&scripts.dir)?;
    let (defs, lock) = define_sources(scripts, &scripts.dir, &sources, stock_names(snapshot))?;
    save_lock(&scripts.dir, &lock);
    tracing::info!(
        scripts = sources.len(),
        classes = defs.classes.len(),
        items = defs.items.len(),
        shops = defs.shops.len(),
        spells = defs.spells.len(),
        monsters = defs.monsters.len(),
        texts = defs.texts.len(),
        rooms = defs.rooms.len(),
        help = defs.help.len(),
        "script definitions ready"
    );
    Ok(Some(Arc::new(ScriptWorld {
        defs,
        sources,
        lock,
        limits: scripts.limits(),
    })))
}

/// Puts the defined records into `snapshot`.
pub fn apply(sw: &ScriptWorld, snapshot: &mut WorldSnapshot) -> anyhow::Result<()> {
    sw.defs
        .apply(WorldRecords {
            classes: &mut snapshot.classes,
            items: &mut snapshot.items,
            shops: &mut snapshot.shops,
            spells: &mut snapshot.spells,
            text_blocks: &mut snapshot.text_blocks,
            messages: &mut snapshot.messages,
            rooms: &mut snapshot.rooms,
            monsters: &mut snapshot.monsters,
        })
        .map_err(|e| anyhow::anyhow!("script definitions don't fit the world:\n{}", e.join("\n")))
}

/// What the engine needs to run the scripts on its thread.
pub fn setup(sw: &ScriptWorld) -> silvermere_engine::lua::ScriptSetup {
    silvermere_engine::lua::ScriptSetup {
        sources: sw.sources.clone(),
        memory: sw.limits.memory,
        budgets: sw.limits.budgets,
        lock: sw.lock.clone(),
    }
}

/// The monster kinds the scripts defined, for `World::script_monsters`.
pub fn monsters(sw: &ScriptWorld) -> std::collections::BTreeSet<silvermere_types::ids::MonsterNo> {
    sw.defs
        .monsters
        .iter()
        .map(|m| silvermere_types::ids::MonsterNo(m.number as i32))
        .collect()
}

/// The HELP topics the scripts defined, for `World::script_help`.
pub fn help(sw: &ScriptWorld) -> Vec<(String, String)> {
    sw.defs
        .help
        .iter()
        .map(|h| (h.words.clone(), h.text.clone()))
        .collect()
}
