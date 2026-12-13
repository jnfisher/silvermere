//! Roll hooks (design/script-library.md): `hit_roll`, `crit_roll`, `damage_roll` and
//! `dodge_roll` see a blow's rolls as they're made and may change each. A hook that changes
//! nothing leaves the fight roll for roll as the game's.

use std::sync::Arc;

use crate::combat_flow::{ARENA, RAT, kang, lines, monster_round, round, spawn, world};

use silvermere_engine::lua::{self, ScriptSetup};
use silvermere_engine::{SeededRng, SessionId, World};
use silvermere_script::mlua::{IntoLuaMulti, Value};
use silvermere_script::{IdLock, Tier};
use silvermere_types::enums::MessageLevel;
use silvermere_types::ids::ActiveMonsterId;

/// The arena with a seeded stream, `source` running, Kasimir and a sturdy rat.
fn arena(source: &str) -> (World, SessionId, ActiveMonsterId) {
    let mut w = world();
    w.rng = SeededRng::new(17);
    if !source.is_empty() {
        w.script_setup = Some(Arc::new(ScriptSetup {
            sources: vec![("rolls.lua".into(), source.into())],
            memory: 16 * 1024 * 1024,
            budgets: Default::default(),
            lock: IdLock::default(),
        }));
        lua::start(&mut w).expect("scripts start");
    }
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    if let Some(m) = w.active_monsters.peek_mut(rat) {
        (m.hp, m.maxhp, m.dr) = (30_000, 30_000, 0);
    }
    (w, k, rat)
}

fn rat_hp(w: &World, rat: ActiveMonsterId) -> i16 {
    w.active_monsters.peek(rat).map_or(0, |m| m.hp)
}

/// A script global the hooks counted into.
fn count(name: &str) -> i64 {
    lua::host().unwrap().global::<i64>(name).unwrap()
}

/// Kasimir's rounds and the rat's, then what the fight came to.
fn fight(w: &mut World, k: SessionId, rat: ActiveMonsterId) -> (u64, i16, i16, Vec<String>) {
    for _ in 0..4 {
        round(w, k, rat);
        monster_round(w, rat, k);
    }
    let hp = w.session(k).unwrap().player().unwrap().hp;
    (w.rng.draws(), rat_hp(w, rat), hp, lines(w, k))
}

#[test]
fn roll_hooks_that_change_nothing_leave_the_fight_roll_for_roll() {
    let (mut w, k, rat) = arena("");
    let stock = fight(&mut w, k, rat);
    let (mut w, k, rat) = arena(
        "SEEN = 0
         for _, e in ipairs({ 'hit_roll', 'crit_roll', 'damage_roll', 'dodge_roll' }) do
           sm.on(e, function(a, d, r) SEEN = SEEN + 1; local _ = r.chance end)
         end",
    );
    assert_eq!(fight(&mut w, k, rat), stock);
    assert!(count("SEEN") > 8, "the hooks saw the blows");
    lua::stop();
}

#[test]
fn a_hit_roll_hook_sees_the_roll_and_decides_the_hit() {
    let (mut w, k, rat) = arena(
        "SEEN = 0
         sm.on('hit_roll', function(a, d, r)
           assert(r.roll >= 1 and r.roll < 100 and r.chance >= 0 and r.move == 'attack')
           assert(r.extra == false)
           if a.name == 'Kasimir' then SEEN = SEEN + 1 end
           r.hit = false
         end)",
    );
    round(&mut w, k, rat);
    assert_eq!(rat_hp(&w, rat), 30_000, "every blow missed");
    assert!(count("SEEN") > 0);
    lua::stop();
    // a chance of 100 lands every blow
    let (mut w, k, rat) = arena("sm.on('hit_roll', function(a, d, r) r.chance = 100 end)");
    round(&mut w, k, rat);
    let ls = lines(&mut w, k);
    assert!(
        !ls.is_empty() && ls.iter().all(|l| !l.contains("miss")),
        "{ls:?}"
    );
    lua::stop();
}

#[test]
fn crit_and_damage_hooks_set_a_hits_result() {
    let (mut w, k, rat) = arena(
        "sm.on('hit_roll', function(a, d, r) r.hit = true end)
         sm.on('crit_roll', function(a, d, r) r.critical = false end)
         sm.on('damage_roll', function(a, d, r)
           assert(r.damage >= r.min and r.damage <= r.max)
           r.damage = 7
         end)
         sm.on('dodge_roll', function(a, d, r) r.dodged = false end)",
    );
    round(&mut w, k, rat);
    let lost = 30_000 - i32::from(rat_hp(&w, rat));
    assert!(lost > 0 && lost % 7 == 0, "lost {lost}");
    lua::stop();
}

#[test]
fn a_dodge_roll_hook_can_make_anything_dodge() {
    let (mut w, k, rat) = arena(
        "sm.on('hit_roll', function(a, d, r) r.hit = true end)
         sm.on('dodge_roll', function(a, d, r) r.dodged = true end)",
    );
    round(&mut w, k, rat);
    assert_eq!(rat_hp(&w, rat), 30_000);
    lua::stop();
}

#[test]
fn a_monsters_blows_and_a_scripts_extra_blows_are_offered_too() {
    let (mut w, k, rat) = arena(
        "MONSTER, EXTRA = 0, 0
         sm.on('crit_roll', function(a, d, r)
           if d.name == 'Kasimir' then MONSTER = MONSTER + 1 end
           if r.extra then EXTRA = EXTRA + 1; r.critical = true end
         end)
         sm.on('hit_roll', function(a, d, r) r.hit = true end)
         sm.on('strike', function(p, m)
           local b = p:extra_blow{ target = m }
           return { b.critical }
         end)",
    );
    monster_round(&mut w, rat, k);
    assert!(count("MONSTER") > 0, "the rat's blows");
    let r = lua::fire(&mut w, "strike", Tier::Action, |h, lua| {
        (h.player(k)?, h.monster(rat)?).into_lua_multi(lua)
    });
    let Value::Table(t) = &r[0] else {
        panic!("{r:?}")
    };
    assert!(
        t.get::<bool>(1).unwrap(),
        "the extra blow was made a critical"
    );
    assert_eq!(count("EXTRA"), 1);
    lua::stop();
}

// A round ends on a blow the energy left can't pay for: rolled, as the game rolls it, but
// not made, so no hook hears of it.
#[test]
fn a_blow_the_energy_cant_pay_for_is_offered_to_nobody() {
    let (mut w, k, rat) = arena(
        "SEEN = 0
         sm.on('hit_roll', function(a, d, r) SEEN = SEEN + 1; r.hit = false end)",
    );
    round(&mut w, k, rat);
    let ls = lines(&mut w, k);
    // every blow made missed, a line each; the roll the energy refused has none
    assert!(!ls.is_empty());
    assert_eq!(count("SEEN"), ls.len() as i64, "{ls:?}");
    lua::stop();
}
