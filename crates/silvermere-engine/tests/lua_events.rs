//! Pack events (design/module-hooks.md): `sm.event` declares an event a pack fires, and
//! other packs subscribe with `sm.on('pack:name', fn)`.

use crate::common;

use std::sync::Arc;

use common::{enter, tiny_world};
use silvermere_engine::World;
use silvermere_engine::lua::{self, ScriptSetup};
use silvermere_script::mlua::IntoLuaMulti;
use silvermere_script::{IdLock, Tier};
use silvermere_types::enums::MessageLevel;

const ROOMS: u16 = 1;

fn scripted(world: &mut World, sources: &[(&str, &str)]) -> Result<(), String> {
    world.script_setup = Some(Arc::new(ScriptSetup {
        sources: sources
            .iter()
            .map(|(p, s)| ((*p).to_string(), (*s).to_string()))
            .collect(),
        memory: 16 * 1024 * 1024,
        budgets: Default::default(),
        lock: IdLock::default(),
    }));
    lua::start(world).map(|_| ()).map_err(|e| e.to_string())
}

/// Fires `login` for a player, which the war pack's hook turns into its own event.
fn login(world: &mut World) {
    let id = enter(world, "Aria", 1, MessageLevel::High);
    lua::fire(world, "login", Tier::Event, |h, lua| {
        h.player(id)?.into_lua_multi(lua)
    });
}

fn log(_: &World) -> Vec<String> {
    lua::host().unwrap().global("log").unwrap()
}

// the scout pack subscribes first: it loads before the war pack declares the event
const SCOUT: &str = r#"
log = log or {}
sm.on('war:front_moved', function(where) log[#log + 1] = 'scout saw ' .. where end)
sm.on('war:front_moved', function() error('scout broke') end)
sm.on('war:front_moved', function(where) log[#log + 1] = 'scout again ' .. where end)
"#;

const WAR: &str = r#"
log = log or {}
local front_moved = sm.event{ name = 'front_moved' }
local ask = sm.event{ name = 'pick_side', returns = 'first' }
sm.on('login', function(p)
  front_moved('the ford')
  log[#log + 1] = 'side ' .. tostring(ask(p))
end)
"#;

const ARMY: &str = r#"
log = log or {}
sm.on('war:pick_side', function() return nil end)
sm.on('war:pick_side', function() return 'silvermere' end)
sm.on('war:pick_side', function() log[#log + 1] = 'never asked' return 'blackspire' end)
"#;

#[test]
fn subscribers_run_in_order_past_one_that_fails_and_first_stops_at_an_answer() {
    let mut w = tiny_world(ROOMS);
    scripted(
        &mut w,
        &[
            ("packs/scout/scout.lua", SCOUT),
            ("packs/war/war.lua", WAR),
            ("packs/army/army.lua", ARMY),
        ],
    )
    .expect("scripts start");
    login(&mut w);
    assert_eq!(
        log(&w),
        vec![
            "scout saw the ford",
            "scout again the ford",
            "side silvermere"
        ]
    );
}

#[test]
fn an_event_nobody_hears_answers_nil() {
    let mut w = tiny_world(ROOMS);
    scripted(&mut w, &[("packs/war/war.lua", WAR)]).expect("scripts start");
    login(&mut w);
    assert_eq!(log(&w), vec!["side nil"]);
}

#[test]
fn bad_declarations_stop_the_load() {
    for (src, why) in [
        ("sm.event{ name = 'Front' }", "lower-case"),
        (
            "sm.event{ name = 'front', returns = 'all' }",
            "returns is none, first or edit",
        ),
        (
            "sm.event{ name = 'front' } sm.event{ name = 'front' }",
            "`war:front` is declared twice",
        ),
        ("sm.event('front')", "sm.event{"),
    ] {
        let mut w = tiny_world(ROOMS);
        let err = scripted(&mut w, &[("packs/war/war.lua", src)]).unwrap_err();
        assert!(err.contains(why), "{src}: {err}");
    }
}

#[test]
fn events_are_declared_only_while_the_script_loads() {
    let mut w = tiny_world(ROOMS);
    scripted(
        &mut w,
        &[(
            "packs/war/war.lua",
            "log = {} sm.on('login', function() log[1] = tostring(pcall(sm.event, { name = 'late' })) end)",
        )],
    )
    .expect("scripts start");
    login(&mut w);
    assert_eq!(log(&w), vec!["false"]);
}

#[test]
fn events_nested_too_deep_are_not_fired() {
    let mut w = tiny_world(ROOMS);
    scripted(
        &mut w,
        &[(
            "packs/war/war.lua",
            r#"
log = { 0 }
local again
again = sm.event{ name = 'again' }
sm.on('war:again', function() log[1] = log[1] + 1 again() end)
sm.on('login', function() again() log[1] = tostring(log[1]) end)
"#,
        )],
    )
    .expect("scripts start");
    login(&mut w);
    assert_eq!(log(&w), vec!["8"]);
}

#[test]
fn events_list_by_pack_and_listening_says_who_has_subscribers() {
    let mut w = tiny_world(ROOMS);
    scripted(
        &mut w,
        &[
            ("packs/scout/scout.lua", SCOUT),
            ("packs/war/war.lua", WAR),
            (
                "packs/debug/debug.lua",
                r#"
sm.event{ name = 'feed', returns = 'edit' }
sm.on('login', function()
  log = {}
  for _, e in ipairs(sm.events()) do log[#log + 1] = e.name .. ' ' .. e.returns end
  for _, e in ipairs(sm.events('war')) do log[#log + 1] = 'war has ' .. e.event end
  log[#log + 1] = 'none ' .. #sm.events('nobody')
  for _, n in ipairs{ 'war:front_moved', 'war:pick_side', 'debug:feed', 'login', 'logout' } do
    log[#log + 1] = n .. ' ' .. tostring(sm.listening(n))
  end
end)
"#,
            ),
        ],
    )
    .expect("scripts start");
    let id = enter(&mut w, "Aria", 1, MessageLevel::High);
    // the war pack's login hook runs first; the debug pack's starts the log afresh
    lua::fire(&mut w, "login", Tier::Event, |h, lua| {
        h.player(id)?.into_lua_multi(lua)
    });
    assert_eq!(
        log(&w),
        vec![
            "debug:feed edit",
            "war:front_moved none",
            "war:pick_side first",
            "war has front_moved",
            "war has pick_side",
            "none 0",
            "war:front_moved true",
            "war:pick_side false",
            "debug:feed false",
            "login true",
            "logout false",
        ]
    );
}

// sm.debug_write: off (false) with no sink; on, lines go to `<pack>--<name>.log` under the
// sink's folder, rolling over to `.1` past the cap; a bad name is the script's error.
#[test]
fn debug_lines_go_to_the_packs_file_and_roll_over() {
    let dir = std::env::temp_dir().join(format!("sm-debug-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut w = tiny_world(ROOMS);
    scripted(
        &mut w,
        &[(
            "packs/war/war.lua",
            r#"
sm.on('login', function()
  log = { tostring(sm.debug_write('spawns', 'one')) }
  log[2] = tostring(sm.debug_write('spawns', 'two'))
  log[3] = tostring(sm.debug_write('spawns', 'three'))
  log[4] = tostring(pcall(sm.debug_write, '../etc', 'x'))
end)
"#,
        )],
    )
    .expect("scripts start");
    let id = enter(&mut w, "Aria", 1, MessageLevel::High);
    let login = |w: &mut World| {
        lua::fire(w, "login", Tier::Event, |h, lua| {
            h.player(id)?.into_lua_multi(lua)
        });
    };
    login(&mut w);
    assert_eq!(log(&w), vec!["false", "false", "false", "false"]);
    assert!(!dir.exists());

    w.script_debug = Some(lua::DebugSink {
        dir: dir.clone(),
        max_bytes: 50,
    });
    w.wall = 1_765_785_600;
    login(&mut w);
    assert_eq!(log(&w), vec!["true", "true", "true", "false"]);
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap();
    // each line is stamped with the time (25 bytes a line here): two fill the 50 bytes,
    // and the third rolls the file over
    assert_eq!(
        read("war--spawns.log.1"),
        "2025-12-15T08:00:00Z one\n2025-12-15T08:00:00Z two\n"
    );
    assert_eq!(read("war--spawns.log"), "2025-12-15T08:00:00Z three\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn now_is_the_servers_clock() {
    let mut w = tiny_world(ROOMS);
    scripted(
        &mut w,
        &[(
            "packs/war/war.lua",
            "sm.on('login', function() log = { tostring(sm.now()) } end)",
        )],
    )
    .expect("scripts start");
    w.wall = 1_765_785_600;
    login(&mut w);
    assert_eq!(log(&w), vec!["1765785600"]);
}
