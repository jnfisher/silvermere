//! The Lua host on the engine thread: hooks registered with `sm.on` fire with the world
//! lent, player handles read the world, budgets and the circuit breaker hold, and with no
//! scripts nothing happens.

use crate::common;

use std::sync::Arc;

use common::{enter, tiny_world};
use silvermere_engine::lua::{self, ScriptSetup};
use silvermere_engine::tell::palette_of;
use silvermere_engine::{SessionId, World};
use silvermere_script::mlua::{IntoLuaMulti, Value};
use silvermere_script::{IdLock, Tier};
use silvermere_types::enums::MessageLevel;

const ROOM: u32 = 1;

/// Starts `sources` (path, text) as the world's scripts on this thread.
fn scripted(world: &mut World, sources: &[(&str, &str)]) {
    scripted_with_lock(world, sources, IdLock::default());
}

fn scripted_with_lock(world: &mut World, sources: &[(&str, &str)], lock: IdLock) {
    world.script_setup = Some(Arc::new(ScriptSetup {
        sources: sources
            .iter()
            .map(|(p, t)| ((*p).to_string(), (*t).to_string()))
            .collect(),
        memory: 16 * 1024 * 1024,
        budgets: Default::default(),
        lock,
    }));
    lua::start(world).expect("scripts start");
}

fn text_of(world: &mut World, id: SessionId) -> String {
    let palette = palette_of(world, id);
    let s = world.session_mut(id).unwrap();
    let out = s.output.render(palette, b"");
    s.output.clear();
    String::from_utf8_lossy(&silvermere_text::strip_ansi(&out)).into_owned()
}

/// Fires `event` with the player handle for `id` as the one argument.
fn fire_for(world: &mut World, event: &str, tier: Tier, id: SessionId) -> Vec<Value> {
    lua::fire(world, event, tier, |h, lua| {
        h.player(id)?.into_lua_multi(lua)
    })
}

#[test]
fn with_no_scripts_nothing_fires() {
    let mut w = tiny_world(4);
    lua::start(&mut w).unwrap();
    assert!(lua::host().is_none());
    assert!(!lua::has_hooks("anything"));
    let id = enter(&mut w, "Aldric", ROOM, MessageLevel::High);
    assert!(fire_for(&mut w, "anything", Tier::Event, id).is_empty());
}

#[test]
fn a_hook_reads_the_player_and_tells_them() {
    let mut w = tiny_world(4);
    scripted(
        &mut w,
        &[(
            "greet.lua",
            "sm.on('greet', function(p) p:tell('Hail, ' .. p.name .. ' of level ' .. p.level .. '!') return p.hp end)",
        )],
    );
    let id = enter(&mut w, "Aldric", ROOM, MessageLevel::High);
    assert!(lua::has_hooks("greet"));
    let out = fire_for(&mut w, "greet", Tier::Event, id);
    assert_eq!(out.len(), 1);
    assert!(matches!(out[0], Value::Integer(10)), "{out:?}");
    let text = text_of(&mut w, id);
    assert!(text.contains("Hail, Aldric of level"), "{text}");
    lua::stop();
}

#[test]
fn say_room_reaches_the_others_but_not_the_speaker() {
    let mut w = tiny_world(4);
    scripted(
        &mut w,
        &[(
            "shout.lua",
            "sm.on('shout', function(p) p:say_room(p.name .. ' stamps the ground!') end)",
        )],
    );
    let a = enter(&mut w, "Aldric", ROOM, MessageLevel::High);
    let b = enter(&mut w, "Brenna", ROOM, MessageLevel::High);
    fire_for(&mut w, "shout", Tier::Event, a);
    assert!(text_of(&mut w, b).contains("Aldric stamps the ground!"));
    assert!(!text_of(&mut w, a).contains("stamps the ground"));
    lua::stop();
}

#[test]
fn say_room_takes_a_colour_as_tell_does() {
    let mut w = tiny_world(4);
    scripted(
        &mut w,
        &[(
            "shout.lua",
            "sm.on('shout', function(p)\n\
               p:say_room(p.name .. ' hits hard!', 'red')\n\
               p:say_room(p.name .. ' stamps the ground!')\n\
             end)",
        )],
    );
    let a = enter(&mut w, "Aldric", ROOM, MessageLevel::High);
    let b = enter(&mut w, "Brenna", ROOM, MessageLevel::High);
    fire_for(&mut w, "shout", Tier::Event, a);
    let palette = palette_of(&w, b);
    let s = w.session_mut(b).unwrap();
    let out = String::from_utf8_lossy(&s.output.render(palette, b"")).into_owned();
    // the game's bright red, ended with the line; the plain line has no colour of its own
    assert!(
        out.contains("\x1b[1;31mAldric hits hard!\x1b[0;37;40m"),
        "{out:?}"
    );
    let plain = out.split("hits hard!").nth(1).unwrap();
    assert!(!plain.contains("\x1b[1;31m"), "{out:?}");
    assert!(plain.contains("Aldric stamps the ground!"), "{out:?}");
    lua::stop();
}

#[test]
fn hooks_run_in_registration_order_across_files() {
    let mut w = tiny_world(4);
    scripted(
        &mut w,
        &[
            ("a.lua", "sm.on('e', function() return 1 end)"),
            ("b.lua", "sm.on('e', function() return 2 end)"),
        ],
    );
    let id = enter(&mut w, "Aldric", ROOM, MessageLevel::High);
    let out = fire_for(&mut w, "e", Tier::Event, id);
    let got: Vec<i64> = out
        .into_iter()
        .map(|v| if let Value::Integer(n) = v { n } else { -1 })
        .collect();
    assert_eq!(got, vec![1, 2]);
    lua::stop();
}

#[test]
fn a_hook_rolls_the_worlds_dice() {
    let roll = |seed: u64| {
        let mut w = tiny_world(4);
        scripted(
            &mut w,
            &[(
                "r.lua",
                "sm.on('roll', function() return math.random(1, 1000000) end)",
            )],
        );
        w.rng = silvermere_engine::SeededRng::new(seed);
        let id = enter(&mut w, "Aldric", ROOM, MessageLevel::High);
        let v = fire_for(&mut w, "roll", Tier::Blow, id);
        lua::stop();
        v
    };
    assert_eq!(format!("{:?}", roll(5)), format!("{:?}", roll(5)));
    assert_ne!(format!("{:?}", roll(5)), format!("{:?}", roll(6)));
}

#[test]
fn a_greedy_blow_hook_is_stopped_then_switched_off() {
    let mut w = tiny_world(4);
    scripted(
        &mut w,
        &[
            (
                "greedy.lua",
                "sm.on('blow', function() while true do end end)",
            ),
            ("fine.lua", "sm.on('blow', function() return 'fine' end)"),
        ],
    );
    let id = enter(&mut w, "Aldric", ROOM, MessageLevel::High);
    for _ in 0..lua::stats_trip_after() {
        let out = fire_for(&mut w, "blow", Tier::Blow, id);
        // the greedy hook returns nothing; the other one still runs
        assert_eq!(out.len(), 1);
    }
    let host = lua::host().unwrap();
    assert!(host.stats.borrow().is_off("greedy.lua"));
    assert!(!host.stats.borrow().is_off("fine.lua"));
    let s = host.stats.borrow().hooks[&("greedy.lua".to_string(), "blow".to_string())];
    assert_eq!(s.budget_stops, u64::from(lua::stats_trip_after()));
    // switched off: skipped without being called
    fire_for(&mut w, "blow", Tier::Blow, id);
    let s2 = host.stats.borrow().hooks[&("greedy.lua".to_string(), "blow".to_string())];
    assert_eq!(s2.calls, s.calls);
    // and back on
    assert!(host.stats.borrow_mut().switch_on("greedy.lua"));
    fire_for(&mut w, "blow", Tier::Blow, id);
    let s3 = host.stats.borrow().hooks[&("greedy.lua".to_string(), "blow".to_string())];
    assert_eq!(s3.calls, s.calls + 1);
    lua::stop();
}

#[test]
fn a_failing_hook_is_counted_and_the_game_goes_on() {
    let mut w = tiny_world(4);
    scripted(
        &mut w,
        &[(
            "bad.lua",
            "sm.on('e', function(p) error('oops') end) sm.on('e', function(p) return p:nope() end)",
        )],
    );
    let id = enter(&mut w, "Aldric", ROOM, MessageLevel::High);
    assert!(fire_for(&mut w, "e", Tier::Event, id).is_empty());
    let host = lua::host().unwrap();
    let s = host.stats.borrow().hooks[&("bad.lua".to_string(), "e".to_string())];
    assert_eq!((s.calls, s.errors), (2, 2));
    assert!(
        !host.stats.borrow().is_off("bad.lua"),
        "errors alone don't switch a script off"
    );
    lua::stop();
}

#[test]
fn session_state_lasts_until_the_session_is_forgotten() {
    let mut w = tiny_world(4);
    scripted(
        &mut w,
        &[(
            "count.lua",
            "sm.on('tick', function(p) local s = sm.session(p) s.n = (s.n or 0) + 1 return s.n end)",
        )],
    );
    let id = enter(&mut w, "Aldric", ROOM, MessageLevel::High);
    fire_for(&mut w, "tick", Tier::Event, id);
    let out = fire_for(&mut w, "tick", Tier::Event, id);
    assert!(matches!(out[0], Value::Integer(2)));
    lua::forget_session(id);
    let out = fire_for(&mut w, "tick", Tier::Event, id);
    assert!(matches!(out[0], Value::Integer(1)));
    lua::stop();
}

#[test]
fn names_give_the_same_numbers_at_run_time() {
    let mut w = tiny_world(4);
    let lock = IdLock::parse("item knife = 9000\n").unwrap();
    scripted_with_lock(
        &mut w,
        &[(
            "ids.lua",
            "sm.on('n', function() return sm.id.item('knife') end)",
        )],
        lock,
    );
    let id = enter(&mut w, "Aldric", ROOM, MessageLevel::High);
    let out = fire_for(&mut w, "n", Tier::Event, id);
    assert!(matches!(out[0], Value::Integer(9000)), "{out:?}");
    lua::stop();
}

#[test]
fn a_player_who_left_reads_as_nil() {
    let mut w = tiny_world(4);
    scripted(
        &mut w,
        &[(
            "gone.lua",
            "sm.on('e', function(p) return p.name == nil end)",
        )],
    );
    let id = enter(&mut w, "Aldric", ROOM, MessageLevel::High);
    w.sessions.remove(&id);
    let out = fire_for(&mut w, "e", Tier::Event, id);
    assert!(matches!(out[0], Value::Boolean(true)));
    lua::stop();
}

#[test]
fn player_fields_cannot_be_written() {
    let mut w = tiny_world(4);
    scripted(
        &mut w,
        &[("w.lua", "sm.on('e', function(p) p.level = 99 end)")],
    );
    let id = enter(&mut w, "Aldric", ROOM, MessageLevel::High);
    fire_for(&mut w, "e", Tier::Event, id);
    let host = lua::host().unwrap();
    assert_eq!(
        host.stats.borrow().hooks[&("w.lua".to_string(), "e".to_string())].errors,
        1
    );
    lua::stop();
}

/// The engine runs hooks under the budgets its setup gives (`[scripts.budgets]`): a hook
/// the default Blow budget lets finish is stopped under a lower one.
#[test]
fn hooks_run_under_the_setup_budgets() {
    let spin =
        "sm.on('blow', function() local x = 0 for i = 1, 1000 do x = x + i end return x end)";
    for (blow, finishes) in [
        (silvermere_script::Budgets::default().blow, true),
        (1_000, false),
    ] {
        let mut w = tiny_world(4);
        w.script_setup = Some(Arc::new(ScriptSetup {
            sources: vec![("spin.lua".into(), spin.into())],
            memory: 16 * 1024 * 1024,
            budgets: silvermere_script::Budgets {
                blow,
                ..Default::default()
            },
            lock: IdLock::default(),
        }));
        lua::start(&mut w).expect("scripts start");
        let id = enter(&mut w, "Aldric", ROOM, MessageLevel::High);
        let out = fire_for(&mut w, "blow", Tier::Blow, id);
        assert_eq!(out.len() == 1, finishes, "blow budget {blow}");
    }
}

// A hook's line between commands (a prompt waiting at the end of the batch) starts on a line
// of its own, as the game's own lines do, not after the prompt.
#[test]
fn a_tell_after_a_prompt_starts_its_own_line() {
    use crate::combat_flow::{kang, lines, world};
    let mut w = world();
    scripted(
        &mut w,
        &[("t.lua", "sm.on('ping', function(p) p:tell('Hello') end)")],
    );
    let id = kang(&mut w, "Kasimir", MessageLevel::High);
    lines(&mut w, id);
    w.session_mut(id).unwrap().push_prompt();
    lua::fire(&mut w, "ping", Tier::Event, |h, lua| {
        h.player(id)?.into_lua_multi(lua)
    });
    assert_eq!(lines(&mut w, id), ["Hello"]);
    // with no prompt waiting, nothing is cleared
    lua::fire(&mut w, "ping", Tier::Event, |h, lua| {
        h.player(id)?.into_lua_multi(lua)
    });
    let raw = crate::combat_flow::raw(&mut w, id);
    assert!(!raw.contains("\x1b[79D"), "{raw:?}");
    lua::stop();
}

// p:tell(text, colour) colours the line, and the colour ends with it; a colour the game
// doesn't offer is the script's error.
#[test]
fn a_tell_can_be_coloured() {
    use crate::combat_flow::{kang, lines, raw, world};
    let mut w = world();
    scripted(
        &mut w,
        &[(
            "t.lua",
            "sm.on('ping', function(p, colour) p:tell('No.', colour) end)",
        )],
    );
    let id = kang(&mut w, "Kasimir", MessageLevel::High);
    lines(&mut w, id);
    let ping = |w: &mut World, colour: Option<&'static str>| {
        lua::fire(w, "ping", Tier::Event, |h, lua| {
            (h.player(id)?, colour).into_lua_multi(lua)
        })
    };
    ping(&mut w, Some("red"));
    assert_eq!(raw(&mut w, id), "\x1b[1;31mNo.\x1b[0;37;40m\r\n");
    ping(&mut w, Some("green"));
    assert_eq!(raw(&mut w, id), "\x1b[0;32mNo.\x1b[0;37;40m\r\n");
    ping(&mut w, None);
    assert_eq!(raw(&mut w, id), "No.\r\n");
    // a misspelt colour: nothing is told, and the hook's error names the colour
    ping(&mut w, Some("crimson"));
    assert_eq!(raw(&mut w, id), "");
    lua::stop();
}

// p:tell(text, { tag, colour }): the line starts `[tag] ` exactly, coloured as asked; a
// bad tag is the script's error and nothing is told.
#[test]
fn a_tell_can_be_tagged() {
    use crate::combat_flow::{kang, lines, raw, world};
    let mut w = world();
    scripted(
        &mut w,
        &[(
            "t.lua",
            "sm.on('ping', function(p, tag, colour) p:tell('spawn ok', { tag = tag, colour = colour }) end)",
        )],
    );
    let id = kang(&mut w, "Kasimir", MessageLevel::High);
    lines(&mut w, id);
    let ping = |w: &mut World, tag: Option<&'static str>, colour: Option<&'static str>| {
        lua::fire(w, "ping", Tier::Event, |h, lua| {
            (h.player(id)?, tag, colour).into_lua_multi(lua)
        })
    };
    ping(&mut w, Some("dbg"), Some("cyan"));
    assert_eq!(raw(&mut w, id), "\x1b[0;36m[dbg] spawn ok\x1b[0;37;40m\r\n");
    ping(&mut w, Some("mark"), None);
    assert_eq!(raw(&mut w, id), "[mark] spawn ok\r\n");
    ping(&mut w, None, None);
    assert_eq!(raw(&mut w, id), "spawn ok\r\n");
    ping(&mut w, Some("Bad Tag"), None);
    assert_eq!(raw(&mut w, id), "");
    lua::stop();
}
