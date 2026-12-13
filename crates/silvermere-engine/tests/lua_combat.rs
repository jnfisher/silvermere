//! Scripts in the fight: `fighter` shapes a blow's sides, `blow` changes its result,
//! `monster_choice` weighs who a monster attacks, `p:set_mod` changes standing numbers. With
//! no scripts a fight is the game's, roll for roll.

use crate::combat_flow::{ARENA, RAT, alive, hp, kang, lines, monster_round, round, spawn, world};

use std::sync::Arc;

use silvermere_engine::World;
use silvermere_engine::lua::{self, ScriptSetup};
use silvermere_script::mlua::{IntoLuaMulti, Value};
use silvermere_script::{IdLock, Tier};
use silvermere_types::enums::MessageLevel;
use silvermere_types::ids::ActiveMonsterId;

fn scripted(w: &mut World, source: &str) {
    w.script_setup = Some(Arc::new(ScriptSetup {
        sources: vec![("fight.lua".into(), source.into())],
        memory: 16 * 1024 * 1024,
        budgets: Default::default(),
        lock: IdLock::default(),
    }));
    lua::start(w).expect("scripts start");
}

fn rat_hp(w: &World, rat: ActiveMonsterId) -> i16 {
    w.active_monsters
        .values()
        .find(|m| m.number == rat)
        .map_or(0, |m| m.hp)
}

/// Rounds of player and rat in turn, the player's hp and the rat's after each.
fn fight(w: &mut World, rounds: usize) -> Vec<(i16, i16)> {
    let k = kang(w, "Kasimir", MessageLevel::High);
    let rat = spawn(w, RAT, ARENA, 1);
    let mut out = Vec::new();
    for _ in 0..rounds {
        round(w, k, rat);
        if !alive(w, rat) {
            out.push((hp(w, k), 0));
            break;
        }
        monster_round(w, rat, k);
        out.push((hp(w, k), rat_hp(w, rat)));
        lines(w, k);
    }
    out
}

#[test]
fn hooks_that_change_nothing_leave_the_fight_roll_for_roll() {
    let mut stock = world();
    stock.rng = silvermere_engine::SeededRng::new(42);
    let a = fight(&mut stock, 12);
    let mut w = world();
    w.rng = silvermere_engine::SeededRng::new(42);
    scripted(
        &mut w,
        "seen = 0
         sm.on('fighter', function(att, def, a, d, mv) seen = seen + 1 end)
         sm.on('blow', function(att, def, b, mv) seen = seen + 1 end)",
    );
    let b = fight(&mut w, 12);
    assert_eq!(a, b, "a hook that changes nothing changes no roll");
    let seen: i64 = lua::host().unwrap().global("seen").unwrap();
    assert!(seen > 0);
    lua::stop();
}

#[test]
fn a_blow_hook_sets_the_damage_of_a_players_hits() {
    let mut w = world();
    scripted(
        &mut w,
        "hits = 0
         sm.on('fighter', function(att, def, a, d, mv)
           if att.name == 'Kasimir' then a.hit_pct = 1000 end   -- as sure as a blow gets
         end)
         sm.on('blow', function(att, def, b, mv)
           if att.name == 'Kasimir' and b.outcome == 'hit' then
             b.damage = 1
             hits = hits + 1
           end
         end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    let before = rat_hp(&w, rat);
    round(&mut w, k, rat);
    let hits: i64 = lua::host().unwrap().global("hits").unwrap();
    assert!(hits >= 1);
    assert_eq!(i64::from(before - rat_hp(&w, rat)), hits, "each hit did 1");
    lua::stop();
}

#[test]
fn a_blow_hook_can_stop_a_monsters_damage() {
    let mut w = world();
    scripted(
        &mut w,
        "sm.on('blow', function(att, def, b, mv)
           if def.name == 'Kasimir' and b.outcome == 'hit' then b.damage = 0 end
         end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    let start = hp(&w, k);
    for _ in 0..15 {
        monster_round(&mut w, rat, k);
    }
    assert_eq!(hp(&w, k), start);
    lua::stop();
}

#[test]
fn a_fighter_hook_sees_both_sides_and_the_move() {
    let mut w = world();
    scripted(
        &mut w,
        "log = {}
         sm.on('fighter', function(att, def, a, d, mv)
           log[#log + 1] = tostring(att.name) .. '>' .. tostring(def.name) .. ':' .. mv
             .. ':' .. tostring(a.energy > 0) .. ':' .. tostring(d.dv ~= nil)
         end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    round(&mut w, k, rat);
    monster_round(&mut w, rat, k);
    let log: Vec<String> = lua::host().unwrap().global("log").unwrap();
    assert!(
        log.iter()
            .any(|l| l == "Kasimir>giant rat:attack:true:true"),
        "{log:?}"
    );
    assert!(
        log.iter()
            .any(|l| l == "giant rat>Kasimir:attack:true:true"),
        "{log:?}"
    );
    lua::stop();
}

/// The crits of Kasimir's blows over `rounds` rounds on a rat that can't die, every blow
/// a crit with `rolls` rolls of its damage: their total, and what the hook read first.
fn lucky_crits(rolls: i64, rounds: usize) -> (i64, i64) {
    let mut w = world();
    w.rng = silvermere_engine::SeededRng::new(5);
    scripted(
        &mut w,
        &format!(
            "total, seen = 0, nil
             sm.on('fighter', function(att, def, a, d, mv)
               if att.kind_name then return end
               seen = seen or a.crit_rolls
               a.crit = 400
               a.crit_rolls = {rolls}
             end)
             sm.on('blow', function(att, def, b)
               if not att.kind_name and b.critical then total = total + b.damage end
             end)"
        ),
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    for _ in 0..rounds {
        if let Some(m) = w.active_monsters.peek_mut(rat) {
            (m.hp, m.maxhp) = (30_000, 30_000);
        }
        round(&mut w, k, rat);
        lines(&mut w, k);
    }
    let h = lua::host().unwrap();
    let out = (h.global("total").unwrap(), h.global("seen").unwrap());
    lua::stop();
    out
}

#[test]
fn a_fighter_hook_gives_lucky_crits() {
    let (one, seen) = lucky_crits(1, 40);
    // a blow starts with one roll
    assert_eq!(seen, 1);
    let (three, _) = lucky_crits(3, 40);
    assert!(
        one > 0 && three > one * 11 / 10,
        "one roll {one}, three {three}"
    );
}

#[test]
fn a_taunt_draws_the_monsters_attack() {
    let mut w = world();
    scripted(
        &mut w,
        "sm.on('monster_choice', function(mon, p)
           if p.name == 'Brenna' then return 1000 end
           return -1000
         end)",
    );
    let a = kang(&mut w, "Kasimir", MessageLevel::High);
    let b = kang(&mut w, "Brenna", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    let (ha, hb) = (hp(&w, a), hp(&w, b));
    for _ in 0..10 {
        if let Some(m) = w.active_monsters.values_mut().find(|m| m.number == rat) {
            m.energy = m.maxenergy as u16;
        }
        silvermere_engine::monsters::combat_ai::do_monster_combat(&mut w);
    }
    assert_eq!(hp(&w, a), ha, "the rat never turned on Kasimir");
    assert!(hp(&w, b) < hb, "the rat went for Brenna");
    lua::stop();
}

#[test]
fn standing_modifiers_are_set_by_actions_and_read_anywhere() {
    let mut w = world();
    scripted(
        &mut w,
        "sm.on('cover', function(p) p:set_mod('resist', 25) return p:mod('resist') end)
         sm.on('too_much', function(p) p:set_mod('resist', 500) return p:mod('resist') end)
         sm.on('blow_try', function(p) p:set_mod('resist', 5) end)
         sm.on('nope', function(p) p:set_mod('speed', 5) end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let fire = |w: &mut World, e: &str, t: Tier| {
        lua::fire(w, e, t, |h, lua| h.player(k)?.into_lua_multi(lua))
    };
    assert!(matches!(
        fire(&mut w, "cover", Tier::Action)[0],
        Value::Integer(25)
    ));
    let userid = w.session(k).unwrap().player().unwrap().userid.clone();
    assert_eq!(w.script_mods[&userid].resist, 25);
    assert!(matches!(
        fire(&mut w, "too_much", Tier::Action)[0],
        Value::Integer(100)
    ));
    // a blow hook may not change standing numbers; an unknown one is an error
    assert!(fire(&mut w, "blow_try", Tier::Blow).is_empty());
    assert!(fire(&mut w, "nope", Tier::Action).is_empty());
    assert_eq!(w.script_mods[&userid].resist, 100);
    lua::stop();
}

// ---- the combat API ----

fn fire_with(
    w: &mut World,
    event: &str,
    tier: Tier,
    k: silvermere_engine::SessionId,
    rat: ActiveMonsterId,
) -> Vec<Value> {
    lua::fire(w, event, tier, |h, lua| {
        (h.player(k)?, h.monster(rat)?).into_lua_multi(lua)
    })
}

#[test]
fn a_stunned_monster_loses_its_attacks() {
    let mut w = world();
    scripted(&mut w, "sm.on('stun', function(p, m) m:stun(2) end)");
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    fire_with(&mut w, "stun", Tier::Action, k, rat);
    assert!(monster_round(&mut w, rat, k).is_none());
    assert!(monster_round(&mut w, rat, k).is_none());
    // the third attack comes
    assert!(monster_round(&mut w, rat, k).is_some());
    lua::stop();
}

#[test]
fn knock_down_and_monster_handles() {
    let mut w = world();
    scripted(
        &mut w,
        "sm.on('trip', function(p, m) m:knock_down(1) return { m.down, m.name, #p:monsters_here() } end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    let out = fire_with(&mut w, "trip", Tier::Blow, k, rat);
    let Value::Table(t) = &out[0] else {
        panic!("{out:?}")
    };
    assert!(t.get::<bool>(1).unwrap());
    assert_eq!(t.get::<String>(2).unwrap(), "giant rat");
    assert_eq!(t.get::<i64>(3).unwrap(), 1);
    lua::stop();
}

#[test]
fn elemental_damage_can_kill_and_gives_the_experience() {
    let mut w = world();
    scripted(
        &mut w,
        "sm.on('burn', function(p, m) local d, dead = m:damage{ amount = 3, element = 'fire', by = p } return { d, dead } end)
         sm.on('roast', function(p, m) local d, dead = m:damage{ amount = 9999, element = 'fire', by = p } return { d, dead } end)
         sm.on('bad', function(p, m) m:damage{ amount = 1, element = 'plasma' } end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    let before = rat_hp(&w, rat);
    let out = fire_with(&mut w, "burn", Tier::Action, k, rat);
    let Value::Table(t) = &out[0] else {
        panic!("{out:?}")
    };
    assert_eq!(t.get::<i64>(1).unwrap(), 3);
    assert_eq!(rat_hp(&w, rat), before - 3);
    assert!(
        fire_with(&mut w, "bad", Tier::Action, k, rat).is_empty(),
        "an unknown element is an error"
    );
    let exp_before = w.session(k).unwrap().player().unwrap().exp;
    let out = fire_with(&mut w, "roast", Tier::Action, k, rat);
    let Value::Table(t) = &out[0] else {
        panic!("{out:?}")
    };
    assert!(t.get::<bool>(2).unwrap());
    assert!(!alive(&w, rat));
    assert!(w.session(k).unwrap().player().unwrap().exp > exp_before);
    lua::stop();
}

#[test]
fn armoured_damage_is_cut_as_a_blow_is() {
    let mut w = world();
    w.monsters.get_mut(&RAT).unwrap().dr = 3;
    scripted(
        &mut w,
        "sm.on('pummel', function(p, m) return { m:damage{ amount = 10, armour = true, by = p } } end)
         sm.on('graze', function(p, m) return { m:damage{ amount = 2, armour = true, by = p } } end)
         sm.on('bare', function(p, m) return { m:damage{ amount = 10, by = p } } end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    w.active_monsters.peek_mut(rat).unwrap().hp = 500;
    let dealt = |w: &mut World, name: &str| -> i64 {
        let out = fire_with(w, name, Tier::Action, k, rat);
        let Value::Table(t) = &out[0] else {
            panic!("{out:?}")
        };
        t.get::<i64>(1).unwrap()
    };
    let before = rat_hp(&w, rat);
    assert_eq!(
        dealt(&mut w, "pummel"),
        7,
        "the rat's 3 damage resistance comes off"
    );
    assert_eq!(rat_hp(&w, rat), before - 7);
    assert_eq!(dealt(&mut w, "graze"), 0, "never below nothing");
    assert_eq!(dealt(&mut w, "bare"), 10, "without armour, all of it");
    lua::stop();
}

#[test]
fn an_extra_blow_hits_outside_the_round() {
    let mut w = world();
    scripted(
        &mut w,
        "sm.on('throw', function(p, m)
           local r = p:extra_blow{ target = m, hit_pct = 1000, damage_pct = 100 }
           return { r.outcome, r.damage, r.killed }
         end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    let energy = w.session(k).unwrap().player().unwrap().energy;
    let before = rat_hp(&w, rat);
    let out = fire_with(&mut w, "throw", Tier::Action, k, rat);
    let Value::Table(t) = &out[0] else {
        panic!("{out:?}")
    };
    let outcome: String = t.get(1).unwrap();
    let damage: i64 = t.get(2).unwrap();
    assert!(["hit", "nodamage", "dodged", "miss"].contains(&outcome.as_str()));
    assert_eq!(i64::from(before - rat_hp(&w, rat)), damage);
    assert_eq!(
        w.session(k).unwrap().player().unwrap().energy,
        energy,
        "no energy spent"
    );
    lua::stop();
}

/// A script's kill is finished when its call returns: its own line for the blow comes
/// before the drops, the death line and the experience, as a round's blow's does.
#[test]
fn a_scripts_kill_is_told_after_its_own_line() {
    let mut w = world();
    scripted(
        &mut w,
        "sm.on('smite', function(p, m)
           local name = m.name
           local d, dead = m:damage{ amount = 9999, by = p }
           p:tell('Your smite hits ' .. name .. ' for ' .. d .. ' damage!')
           -- down already: no more blows or damage
           local again = p:extra_blow{ target = m, hit_pct = 1000 }
           local d2 = m:damage{ amount = 5, by = p }
           p:tell('dead ' .. tostring(dead) .. ' again ' .. again.outcome .. ' ' .. d2)
         end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    lines(&mut w, k);
    fire_with(&mut w, "smite", Tier::Action, k, rat);
    let out = lines(&mut w, k);
    let at = |pre: &str| {
        out.iter()
            .position(|l| l.starts_with(pre))
            .unwrap_or_else(|| panic!("no {pre:?} in {out:?}"))
    };
    assert!(at("Your smite hits") < at("You gain"), "{out:?}");
    assert!(
        out.contains(&"dead true again none 0".to_owned()),
        "{out:?}"
    );
    assert_eq!(
        out.iter().filter(|l| l.starts_with("You gain")).count(),
        1,
        "{out:?}"
    );
    assert!(!alive(&w, rat));
    assert!(w.script_kills.is_empty() && w.script_depth == 0);
    lua::stop();
}

#[test]
fn an_extra_blows_kill_is_told_after_the_scripts_line() {
    let mut w = world();
    scripted(
        &mut w,
        "sm.on('throw', function(p, m)
           local name = m.name
           local r = p:extra_blow{ target = m, hit_pct = 1000, damage_pct = 10000 }
           if r.killed then p:tell('Your throw kills ' .. name .. '!') end
         end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    for i in 0..50 {
        let rat = spawn(&mut w, RAT, ARENA, 1 + i);
        lines(&mut w, k);
        fire_with(&mut w, "throw", Tier::Action, k, rat);
        let out = lines(&mut w, k);
        if let Some(said) = out.iter().position(|l| l.starts_with("Your throw kills")) {
            let gain = out
                .iter()
                .position(|l| l.starts_with("You gain"))
                .expect("experience");
            assert!(said < gain, "{out:?}");
            assert!(!alive(&w, rat));
            lua::stop();
            return;
        }
    }
    panic!("no throw killed");
}

#[test]
fn a_counter_is_made_after_the_monsters_attack() {
    let mut w = world();
    scripted(
        &mut w,
        "countered = 0
         sm.on('blow', function(att, def, b)
           if def.name == 'Kasimir' and b.outcome == 'hit' then def:counter{ target = att, hit_pct = 1000 } end
         end)
         sm.on('counter', function(p, m, outcome, damage, killed)
           countered = countered + 1
           p:tell('You strike back!')
         end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    for _ in 0..10 {
        if !alive(&w, rat) {
            break;
        }
        monster_round(&mut w, rat, k);
    }
    let countered: i64 = lua::host().unwrap().global("countered").unwrap();
    assert!(
        countered > 0,
        "the rat hit at least once in ten rounds and was countered"
    );
    assert!(w.script_counters.is_empty());
    lua::stop();
}

#[test]
fn a_counters_kill_is_told_after_the_counter_hooks_line() {
    let mut w = world();
    scripted(
        &mut w,
        "sm.on('blow', function(att, def, b)
           if def.name == 'Kasimir' and b.outcome == 'hit' then
             def:counter{ target = att, hit_pct = 1000, damage_pct = 10000 }
           end
         end)
         sm.on('counter', function(p, m, outcome, damage, killed)
           if killed then p:tell('You strike back at ' .. m.name .. ' and fell it!') end
         end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    for i in 0..50 {
        let rat = spawn(&mut w, RAT, ARENA, 1 + i);
        lines(&mut w, k);
        for _ in 0..10 {
            if !alive(&w, rat) {
                break;
            }
            let c = w.session_mut(k).unwrap().character.as_mut().unwrap();
            c.hp = c.maxhp;
            monster_round(&mut w, rat, k);
        }
        let out = lines(&mut w, k);
        if let Some(said) = out.iter().position(|l| l.starts_with("You strike back at")) {
            let gain = out
                .iter()
                .position(|l| l.starts_with("You gain"))
                .expect("experience");
            assert!(said < gain, "{out:?}");
            assert!(w.script_kills.is_empty() && w.script_depth == 0);
            lua::stop();
            return;
        }
    }
    panic!("no counter killed");
}

#[test]
fn blow_hooks_cannot_deal_damage_directly() {
    let mut w = world();
    scripted(
        &mut w,
        "sm.on('blow', function(att, def, b) if att.name == 'Kasimir' then def:damage(50) end end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    round(&mut w, k, rat);
    let h = lua::host().unwrap();
    assert!(h.stats.borrow().hooks[&("fight.lua".to_string(), "blow".to_string())].errors >= 1);
    lua::stop();
}

#[test]
fn a_swing_hook_that_changes_nothing_leaves_the_fight_roll_for_roll() {
    let mut stock = world();
    stock.rng = silvermere_engine::SeededRng::new(7);
    let a = fight(&mut stock, 12);
    let mut w = world();
    w.rng = silvermere_engine::SeededRng::new(7);
    scripted(
        &mut w,
        "swings = 0 sm.on('swing', function(p, m, n) swings = swings + 1 end)",
    );
    let b = fight(&mut w, 12);
    assert_eq!(a, b);
    let swings: i64 = lua::host().unwrap().global("swings").unwrap();
    assert!(swings > 0);
    lua::stop();
}

#[test]
fn a_swing_hook_ends_the_round_before_a_blow() {
    let mut w = world();
    scripted(
        &mut w,
        "seen = {}
         sm.on('swing', function(p, m, n)
           seen[#seen + 1] = n
           if n == 2 then return false end
         end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    if let Some(m) = w.active_monsters.values_mut().find(|m| m.number == rat) {
        m.hp = 30000;
        m.maxhp = 30000;
    }
    round(&mut w, k, rat);
    let seen: Vec<i64> = lua::host().unwrap().global("seen").unwrap();
    assert_eq!(seen, vec![1, 2], "one blow, then the round ended");
    let c = w.session(k).unwrap().player().unwrap();
    assert_eq!(c.energy, 0, "with its energy spent");
    assert!(w.autocombat.queued(k), "the fight goes on");
    lua::stop();
}

#[test]
fn a_player_handle_reads_the_target_and_the_pronoun() {
    let mut w = world();
    scripted(
        &mut w,
        "sm.on('look', function(p) return { p.target or 0, p.his } end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    let look = |w: &mut World| -> (i64, String) {
        let out = lua::fire(w, "look", Tier::Event, |h, lua| {
            h.player(k)?.into_lua_multi(lua)
        });
        let Value::Table(t) = &out[0] else {
            panic!("{out:?}")
        };
        (t.get(1).unwrap(), t.get(2).unwrap())
    };
    let (target, his) = look(&mut w);
    assert_eq!(target, 0, "no fight, no target");
    assert!(["his", "her", "its"].contains(&his.as_str()), "{his}");
    silvermere_engine::commands::input::execute_input(&mut w, k, "a rat", false);
    assert_eq!(look(&mut w).0, i64::from(rat.0));
    // the fight over, its entry keeps the rat: the handle doesn't, as the rat's number may
    // be a later monster's
    silvermere_engine::combat::kill_autocombat(&mut w, k);
    assert_eq!(
        w.autocombat.entry(k).target,
        Some(silvermere_engine::combat::AutoTarget::Monster(rat))
    );
    assert_eq!(look(&mut w).0, 0, "no fight, no target");
    lua::stop();
}

/// `struck` hears each blow of the player's round that landed, at the action tier: a hook
/// deals elemental damage of its own and says so after the hit's line.
#[test]
fn a_struck_hook_adds_damage_after_each_landed_blow() {
    let mut w = world();
    scripted(
        &mut w,
        "struck = 0
         sm.on('fighter', function(att, def, a, d, mv)
           if att.name == 'Kasimir' then a.hit_pct = 1000 end
         end)
         sm.on('blow', function(att, def, b)
           if att.name == 'Kasimir' and b.outcome == 'hit' then b.damage = 1 end
         end)
         sm.on('struck', function(p, m, b, mv)
           struck = struck + 1
           assert(b.damage == 1 and b.critical ~= nil and mv == 'attack')
           local d = m:damage{ amount = 2, element = 'fire', by = p }
           p:tell('Your strike burns ' .. m.name .. ' for ' .. d .. '!')
         end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    w.active_monsters.peek_mut(rat).unwrap().hp = 100;
    lines(&mut w, k);
    round(&mut w, k, rat);
    let struck: i64 = lua::host().unwrap().global("struck").unwrap();
    assert!(struck >= 1);
    assert_eq!(
        i64::from(100 - rat_hp(&w, rat)),
        3 * struck,
        "1 a hit and 2 burning"
    );
    let said = lines(&mut w, k);
    let burns: Vec<usize> = said
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("Your strike burns"))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(burns.len() as i64, struck, "{said:?}");
    assert!(burns[0] > 0, "after the hit's line: {said:?}");
    lua::stop();
}

/// A monster the hook's damage kills is the round's kill: its experience goes to the
/// player, the round ends there and auto-combat doesn't go on against it.
#[test]
fn a_struck_hook_that_kills_ends_the_round() {
    let mut w = world();
    scripted(
        &mut w,
        "struck = 0
         sm.on('fighter', function(att, def, a, d, mv)
           if att.name == 'Kasimir' then a.hit_pct = 1000 end
         end)
         sm.on('blow', function(att, def, b)
           if att.name == 'Kasimir' and b.outcome == 'hit' then b.damage = 1 end
         end)
         sm.on('struck', function(p, m, b)
           struck = struck + 1
           m:damage{ amount = 9999, element = 'fire', by = p }
         end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    let exp = w.session(k).unwrap().player().unwrap().exp;
    let last = round(&mut w, k, rat);
    assert!(!alive(&w, rat));
    // the round's last blow is the killing hit
    assert!(
        matches!(last, Some(silvermere_rules::combat::Outcome::Hit { .. })),
        "{last:?}"
    );
    let struck: i64 = lua::host().unwrap().global("struck").unwrap();
    assert_eq!(struck, 1, "no blow after the kill");
    assert!(w.session(k).unwrap().player().unwrap().exp > exp);
    assert!(!w.autocombat.queued(k), "nothing left to fight");
    lua::stop();
}

#[test]
fn a_struck_hook_that_changes_nothing_leaves_the_fight_roll_for_roll() {
    let mut stock = world();
    stock.rng = silvermere_engine::SeededRng::new(11);
    let a = fight(&mut stock, 12);
    let mut w = world();
    w.rng = silvermere_engine::SeededRng::new(11);
    scripted(&mut w, "n = 0 sm.on('struck', function() n = n + 1 end)");
    let b = fight(&mut w, 12);
    assert_eq!(a, b);
    let n: i64 = lua::host().unwrap().global("n").unwrap();
    assert!(n > 0);
    lua::stop();
}

/// `m:add_spell(n, rounds, value)` puts a lasting spell on a monster as a cast would (a
/// stock confusion here), renewing one already there; it works through the monster's
/// abilities and runs out with its rounds.
#[test]
fn a_spell_put_on_a_monster_confuses_it_and_runs_out() {
    use silvermere_types::enums::{Ability, Magery, SpellTarget, SpellType};
    use silvermere_types::ids::SpellNo;
    let mut w = world();
    let conf = crate::fixtures::casting::spell(
        63,
        "confusion",
        "conf",
        SpellType::General,
        SpellTarget::MonsterOrSingle,
        Magery::Mage,
        14,
        0,
        12,
        (25, 25),
        (0, 0, 0, 0),
        -30,
        10,
        0,
        &[(Ability::Confusion, 0)],
    );
    w.spells.insert(conf.number, conf);
    scripted(
        &mut w,
        "sm.on('confuse', function(p, m) return m:add_spell(63, 3) end)
         sm.on('daze', function(p, m) return m:add_spell(63, 2, 100) end)
         sm.on('nothing', function(p, m) return pcall(m.add_spell, m, 9999, 1) end)
         sm.on('bad', function(p, m) return pcall(m.add_spell, m, 63, 0) end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    let slot = |w: &World| {
        w.active_monsters
            .peek(rat)
            .unwrap()
            .spells
            .iter()
            .find(|s| s.spell == SpellNo(63))
            .map(|s| (s.value, s.rounds))
    };
    assert!(fire_with(&mut w, "confuse", Tier::Blow, k, rat).is_empty());
    assert_eq!(slot(&w), None);
    assert_eq!(
        fire_with(&mut w, "confuse", Tier::Action, k, rat),
        vec![Value::Boolean(true)]
    );
    // the spell's own strength
    assert_eq!(slot(&w), Some((25, 3)));
    fire_with(&mut w, "daze", Tier::Action, k, rat);
    assert_eq!(slot(&w), Some((100, 2)), "renewed");
    assert!(silvermere_engine::spells::active::check_monster_confusion(
        &mut w, rat
    ));
    for _ in 0..2 {
        silvermere_engine::spells::active::tick_monster_spells(&mut w, rat);
    }
    assert_eq!(slot(&w), None, "run out");
    assert!(!silvermere_engine::spells::active::check_monster_confusion(
        &mut w, rat
    ));
    assert_eq!(
        fire_with(&mut w, "nothing", Tier::Action, k, rat)[0],
        Value::Boolean(false)
    );
    assert_eq!(
        fire_with(&mut w, "bad", Tier::Action, k, rat)[0],
        Value::Boolean(false)
    );
    lua::stop();
}

/// `m:resist(element)`: the monster's resistance to an element in percent, as `m:damage`
/// cuts it.
#[test]
fn a_monsters_resistance_can_be_read() {
    use silvermere_types::enums::Ability;
    let mut w = world();
    w.monsters.get_mut(&RAT).unwrap().abilities[0] = (Ability::HotDefence, 50);
    scripted(
        &mut w,
        "sm.on('resist', function(p, m) return { m:resist('fire'), m:resist('cold') } end)
         sm.on('bad', function(p, m) return pcall(m.resist, m, 'plasma') end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    let out = fire_with(&mut w, "resist", Tier::Blow, k, rat);
    let Value::Table(t) = &out[0] else {
        panic!("{out:?}")
    };
    assert_eq!(
        (t.get::<i64>(1).unwrap(), t.get::<i64>(2).unwrap()),
        (50, 0)
    );
    assert_eq!(
        fire_with(&mut w, "bad", Tier::Blow, k, rat)[0],
        Value::Boolean(false)
    );
    lua::stop();
}

#[test]
fn a_player_is_healed_up_to_their_most_and_not_from_death() {
    let mut w = world();
    scripted(
        &mut w,
        "healed = {}
         sm.command{ word = 'mend', min = 4, run = function(p, words, rest)
           healed[#healed + 1] = p:heal(tonumber(rest))
         end }",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let plr = |w: &mut World| {
        w.session_mut(k)
            .and_then(|s| s.character.as_mut())
            .map(|c| (c.hp, c.maxhp))
            .unwrap()
    };
    let max = plr(&mut w).1;
    w.session_mut(k).unwrap().character.as_mut().unwrap().hp = 10;
    for line in ["mend 5", "mend 1000", "mend 3"] {
        silvermere_engine::commands::input::execute_input(&mut w, k, line, false);
    }
    assert_eq!(plr(&mut w).0, max);
    w.session_mut(k).unwrap().character.as_mut().unwrap().hp = 0;
    silvermere_engine::commands::input::execute_input(&mut w, k, "mend 10", false);
    assert_eq!(plr(&mut w).0, 0);
    let healed: Vec<i64> = lua::host().unwrap().global("healed").unwrap();
    assert_eq!(healed, vec![5, i64::from(max) - 15, 0, 0]);
    lua::stop();
}

/// `n` extra blows by Kasimir at a rat that can't die, with `spec` (a Lua table's
/// fields): each one's outcome, damage and critical.
fn blows(spec: &str, n: usize) -> Vec<(String, i64, bool)> {
    let mut w = world();
    w.rng = silvermere_engine::SeededRng::new(17);
    scripted(
        &mut w,
        &format!(
            "sm.on('strike', function(p, m)
               local r = p:extra_blow{{ target = m, {spec} }}
               return {{ r.outcome, r.damage, r.critical }}
             end)"
        ),
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    let mut out = Vec::new();
    for _ in 0..n {
        if let Some(m) = w.active_monsters.peek_mut(rat) {
            (m.hp, m.maxhp) = (30_000, 30_000);
        }
        let r = fire_with(&mut w, "strike", Tier::Action, k, rat);
        let Value::Table(t) = &r[0] else {
            panic!("{r:?}")
        };
        out.push((t.get(1).unwrap(), t.get(2).unwrap(), t.get(3).unwrap()));
    }
    lua::stop();
    out
}

#[test]
fn an_extra_blow_with_a_flat_hit_chance_lands_that_often_and_is_never_dodged() {
    let sure = blows("hit_chance = 100", 200);
    assert!(
        sure.iter().all(|(o, ..)| o == "hit" || o == "nodamage"),
        "{sure:?}"
    );
    let never = blows("hit_chance = 1", 200);
    assert!(never.iter().all(|(o, ..)| o == "miss"), "{never:?}");
    // 95: the hit roll of 1..=99 is under it 94 times in 99
    let mostly = blows("hit_chance = 95", 2000);
    let landed = mostly.iter().filter(|(o, ..)| o != "miss").count();
    assert!((1840..=1960).contains(&landed), "{landed} of 2000");
    assert!(!mostly.iter().any(|(o, ..)| o == "dodged"));
}

#[test]
fn an_extra_blow_reports_a_critical_and_deals_its_share() {
    let full = blows("hit_chance = 100, crit_add = 1000, damage_pct = 100", 60);
    let quarter = blows(
        "hit_chance = 100, crit_add = 1000, damage_pct = 100, dealt_pct = 25",
        60,
    );
    assert!(full.iter().all(|&(_, d, c)| c && d > 0), "{full:?}");
    // the same rolls, the monster taking a quarter of each (at least a point)
    for (f, q) in full.iter().zip(&quarter) {
        assert_eq!(q.1, (f.1 / 4).max(1), "{f:?} {q:?}");
        assert!(q.2);
    }
}

#[test]
fn extra_blow_options_out_of_range_are_errors() {
    let mut w = world();
    scripted(
        &mut w,
        "sm.on('bad', function(p, m)
           local a = pcall(function() p:extra_blow{ target = m, hit_chance = 101 } end)
           local b = pcall(function() p:extra_blow{ target = m, dealt_pct = -1 } end)
           local c = pcall(function() p:extra_blow{ target = m, dealt_pct = 2.5 } end)
           return { a, b, c }
         end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    let r = fire_with(&mut w, "bad", Tier::Action, k, rat);
    let Value::Table(t) = &r[0] else {
        panic!("{r:?}")
    };
    for i in 1..=3 {
        assert!(!t.get::<bool>(i).unwrap(), "option {i} was let through");
    }
    lua::stop();
}

#[test]
fn a_monsters_respawn_wait_can_be_read() {
    let mut w = world();
    scripted(
        &mut w,
        "sm.on('wait', function(p, m) return { m.regenhrs } end)",
    );
    let k = kang(&mut w, "Kasimir", MessageLevel::High);
    let rat = spawn(&mut w, RAT, ARENA, 1);
    let read = |w: &mut World| -> i64 {
        let r = fire_with(w, "wait", Tier::Blow, k, rat);
        let Value::Table(t) = &r[0] else {
            panic!("{r:?}")
        };
        t.get(1).unwrap()
    };
    assert_eq!(read(&mut w), 0);
    w.monsters.get_mut(&RAT).unwrap().regenhrs = 24;
    assert_eq!(read(&mut w), 24);
    lua::stop();
}
