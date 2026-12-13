//! Kai classes and scripts: the `learns_power` hook, asked as TRAIN gives a Kai class the
//! powers of its level (`update_kai_powers`), and `p:book()`, the book as SPELLS and POWERS
//! list it, for a pack's own list (the commons pack's `commons.powers`).

use crate::casting::{DRUID, druid, lines, plr, run, spell, world};

use std::sync::Arc;

use silvermere_engine::World;
use silvermere_engine::lua::{self, ScriptSetup};
use silvermere_engine::spells::spellbook::update_kai_powers;
use silvermere_script::IdLock;
use silvermere_types::enums::{Magery, SpellTarget, SpellType};
use silvermere_types::ids::SpellNo;

const TIGER: SpellNo = SpellNo(301);
const BULL: SpellNo = SpellNo(302);
const HIGH: SpellNo = SpellNo(303);

fn scripted(w: &mut World, source: &str) {
    w.script_setup = Some(Arc::new(ScriptSetup {
        sources: vec![("kai.lua".into(), source.into())],
        memory: 16 * 1024 * 1024,
        budgets: Default::default(),
        lock: IdLock::default(),
    }));
    lua::start(w).expect("scripts start");
}

/// The casting world with three Kai powers: two of level 2, one of level 20.
fn kai_world() -> World {
    let mut w = world();
    for (n, name, short, level) in [
        (TIGER, "way of the tiger", "tige", 2),
        (BULL, "way of the bull", "bull", 2),
        (HIGH, "way of the dragon", "drag", 20),
    ] {
        let s = spell(
            n.0,
            name,
            short,
            SpellType::from_code(3),
            SpellTarget::from_code(1),
            Magery::Kai,
            level,
            0,
            1,
            (0, 0),
            (0, 0, 0, 0),
            0,
            0,
            0,
            &[],
        );
        w.spells.insert(n, s);
    }
    w
}

fn knows(w: &mut World, id: silvermere_engine::SessionId, n: SpellNo) -> bool {
    plr(w, id).spellbook.contains(&n)
}

// the stock rule: every Kai power of the level or below goes in, under one heading
#[test]
fn with_no_hook_every_power_of_the_level_is_learned() {
    let mut w = kai_world();
    let id = druid(&mut w, "Kenji", 5);
    lines(&mut w, id);
    update_kai_powers(&mut w, id);
    assert!(knows(&mut w, id, TIGER));
    assert!(knows(&mut w, id, BULL));
    assert!(!knows(&mut w, id, HIGH));
    let out = lines(&mut w, id);
    assert!(
        out.iter().any(|l| l.contains("way of the tiger")),
        "{out:?}"
    );
    assert!(out.iter().any(|l| l.contains("way of the bull")), "{out:?}");
}

#[test]
fn a_hook_that_returns_false_keeps_the_power_out_and_unannounced() {
    let mut w = kai_world();
    scripted(
        &mut w,
        &format!(
            "asked = {{}}
             sm.on('learns_power', function(p, spell)
               asked[#asked + 1] = p.name .. ' ' .. spell
               if spell == {} then return false end
             end)",
            BULL.0
        ),
    );
    let id = druid(&mut w, "Kenji", 5);
    lines(&mut w, id);
    update_kai_powers(&mut w, id);
    assert!(knows(&mut w, id, TIGER));
    assert!(!knows(&mut w, id, BULL));
    let out = lines(&mut w, id);
    assert!(
        out.iter().any(|l| l.contains("way of the tiger")),
        "{out:?}"
    );
    assert!(
        !out.iter().any(|l| l.contains("way of the bull")),
        "{out:?}"
    );
    // asked only about the powers of the level that aren't in the book
    let asked: Vec<String> = lua::host().unwrap().global("asked").unwrap();
    assert_eq!(
        asked,
        vec![format!("Kenji {}", TIGER.0), format!("Kenji {}", BULL.0)]
    );
    // a second TRAIN asks again about the one kept out, not the one learned
    update_kai_powers(&mut w, id);
    let asked: Vec<String> = lua::host().unwrap().global("asked").unwrap();
    assert_eq!(asked.len(), 3);
    assert_eq!(asked[2], format!("Kenji {}", BULL.0));
    lua::stop();
}

#[test]
fn a_hook_that_returns_anything_else_leaves_the_stock_rule() {
    let mut w = kai_world();
    scripted(
        &mut w,
        "sm.on('learns_power', function(p, spell) return nil end)
         sm.on('learns_power', function(p, spell) return true end)",
    );
    let id = druid(&mut w, "Kenji", 5);
    update_kai_powers(&mut w, id);
    assert!(knows(&mut w, id, TIGER));
    assert!(knows(&mut w, id, BULL));
    lua::stop();
}

#[test]
fn every_power_kept_out_prints_no_heading() {
    let mut w = kai_world();
    scripted(&mut w, "sm.on('learns_power', function() return false end)");
    let id = druid(&mut w, "Kenji", 5);
    lines(&mut w, id);
    update_kai_powers(&mut w, id);
    assert!(!knows(&mut w, id, TIGER));
    assert_eq!(lines(&mut w, id), Vec::<String>::new());
    lua::stop();
}

/// A Kai druid (the class's magery made Kai) of level 5 who knows the two level-2 powers.
fn kai_druid(w: &mut World) -> silvermere_engine::SessionId {
    w.classes.get_mut(&DRUID).unwrap().magery = Magery::Kai;
    let id = druid(w, "Kenji", 5);
    plr(w, id).spellbook = vec![SpellNo(0); 100];
    update_kai_powers(w, id);
    lines(w, id);
    id
}

const BOOK: &str = "
    sm.command{ word = 'book', min = 3, run = function(p)
      local rows, kai = p:book()
      READ = { tostring(kai) }
      for _, r in ipairs(rows) do
        READ[#READ + 1] = table.concat({ r.spell, r.level, r.cost, r.short, r.name }, ' ')
      end
    end }
";

fn read_book(w: &mut World, id: silvermere_engine::SessionId) -> Vec<String> {
    run(w, id, "book");
    let t: silvermere_script::mlua::Table = lua::host().unwrap().global("READ").unwrap();
    t.sequence_values::<String>().map(|v| v.unwrap()).collect()
}

#[test]
fn book_reads_the_slots_in_the_lists_order() {
    let mut w = kai_world();
    scripted(&mut w, BOOK);
    let id = kai_druid(&mut w);
    // level, then name: the bull before the tiger
    assert_eq!(
        read_book(&mut w, id),
        [
            "true",
            "302 2 1 bull way of the bull",
            "301 2 1 tige way of the tiger"
        ]
    );
    lua::stop();
}

#[test]
fn book_only_reads() {
    let mut w = kai_world();
    scripted(&mut w, BOOK);
    let id = kai_druid(&mut w);
    // a power gone from the spells: left out, but still in the slot until a list forgets it
    w.spells.remove(&TIGER);
    let before = plr(&mut w, id).spellbook.clone();
    assert_eq!(
        read_book(&mut w, id),
        ["true", "302 2 1 bull way of the bull"]
    );
    assert_eq!(plr(&mut w, id).spellbook, before);
    run(&mut w, id, "powers");
    assert_ne!(
        plr(&mut w, id).spellbook,
        before,
        "POWERS forgets it, as ever"
    );
    lua::stop();
}

#[test]
fn book_of_a_spellcaster_is_not_kai() {
    let mut w = kai_world();
    scripted(&mut w, BOOK);
    let id = druid(&mut w, "Thornwyn", 5);
    let out = read_book(&mut w, id);
    assert_eq!(out[0], "false");
    assert!(out.len() > 1, "the druid's spells: {out:?}");
    lua::stop();
}
