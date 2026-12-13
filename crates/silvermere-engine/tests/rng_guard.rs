//! RNG_guard (design/script-library.md, "The script RNG"): with it on, everything a script
//! does draws from the scripts' own stream, so the server's stream sees only the stock
//! game's draws; with it off, scripts draw from the server's stream as before. The tests
//! that need the stream run with the `rng_guard` feature (the server binary's default).

use silvermere_engine::lua;
use silvermere_engine::{SeededRng, World};
use silvermere_script::Tier;
use silvermere_script::mlua::{IntoLuaMulti, Value};

use crate::lua_movement::{kobold_in, standing, yard_world};

const DRAWS: &str = "
    sm.on('draw', function(p, n)
      local out = {}
      for i = 1, 5 do out[i] = math.random(1, 1000) end
      -- a primitive's draws: a whole blow
      p:extra_blow{ target = sm.monster(n) }
      return out
    end)
    sm.on('ask_late', function() return { sm.rng_guard() } end)
";

/// The yard with `source`, the server's stream seeded 3, a druid and a sturdy kobold in the
/// courtyard.
fn guarded_yard(source: &str) -> (World, silvermere_engine::SessionId, i32) {
    let (mut w, y) = yard_world(source);
    w.rng = SeededRng::new(3);
    let p = standing(&mut w, "Ayla", y.court);
    let k = kobold_in(&mut w, y.court, 40);
    if let Some(m) = w.active_monsters.peek_mut(k) {
        (m.hp, m.maxhp) = (30_000, 30_000);
    }
    (w, p, k.0)
}

/// The five numbers the `draw` hook's `math.random` gave.
fn draw(w: &mut World, p: silvermere_engine::SessionId, k: i32) -> Vec<i64> {
    let r = lua::fire(w, "draw", Tier::Action, |h, lua| {
        (h.player(p)?, i64::from(k)).into_lua_multi(lua)
    });
    let Value::Table(t) = &r[0] else {
        panic!("{r:?}")
    };
    (1..=5).map(|i| t.get(i).unwrap()).collect()
}

#[test]
fn without_the_guard_a_script_draws_from_the_servers_stream() {
    let (mut w, p, k) = guarded_yard(DRAWS);
    assert!(!lua::rng_guarded(&w));
    draw(&mut w, p, k);
    assert!(w.rng.draws() > 5, "the script's numbers and its blow's");
    lua::stop();
}

#[test]
fn a_hook_asking_for_the_guard_after_loading_fails() {
    let (mut w, _, _) = guarded_yard(DRAWS);
    let r = lua::fire(&mut w, "ask_late", Tier::Action, |_, lua| {
        ().into_lua_multi(lua)
    });
    assert!(r.is_empty(), "only while the scripts load: {r:?}");
    assert!(!lua::rng_guarded(&w));
    lua::stop();
}

#[cfg(feature = "rng_guard")]
mod on {
    use super::*;
    use silvermere_rules::Rng;

    #[test]
    fn with_the_guard_a_scripts_draws_leave_the_servers_stream_alone() {
        let (mut w, p, k) = guarded_yard(DRAWS);
        lua::rng_guard(&mut w, Some(Some(9)));
        assert!(lua::rng_guarded(&w));
        draw(&mut w, p, k);
        assert_eq!(
            w.rng.draws(),
            0,
            "math.random and the blow drew from the guard"
        );
        // the server's stream goes on as if the script never ran
        let mut fresh = SeededRng::new(3);
        assert_eq!(w.rng.range(0, 1000), fresh.range(0, 1000));
        // the same seed gives the script the same numbers
        let (mut w2, p2, k2) = guarded_yard(DRAWS);
        lua::rng_guard(&mut w2, Some(Some(9)));
        let (a, b) = (draw(&mut w2, p2, k2), {
            let (mut w3, p3, k3) = guarded_yard(DRAWS);
            lua::rng_guard(&mut w3, Some(Some(9)));
            draw(&mut w3, p3, k3)
        });
        assert_eq!(a, b);
        lua::stop();
    }

    #[test]
    fn a_pack_switches_the_guard_on_while_it_loads() {
        let src = format!("GUARD = sm.rng_guard{{ seed = 4 }}\n{DRAWS}");
        let (mut w, p, k) = guarded_yard(&src);
        assert!(lua::rng_guarded(&w));
        let host = lua::host().unwrap();
        assert!(host.global::<bool>("GUARD").unwrap(), "built in: true");
        let asked = draw(&mut w, p, k);
        assert_eq!(w.rng.draws(), 0);
        lua::stop();
        // the pack's seed is the stream's
        let (mut w2, p2, k2) = guarded_yard(DRAWS);
        lua::rng_guard(&mut w2, Some(Some(4)));
        assert_eq!(draw(&mut w2, p2, k2), asked);
        lua::stop();
    }

    #[test]
    fn a_bad_seed_is_an_error_at_load() {
        let mut w = crate::casting::world();
        w.script_setup = Some(std::sync::Arc::new(silvermere_engine::lua::ScriptSetup {
            sources: vec![("guard.lua".into(), "sm.rng_guard{ seed = 'four' }".into())],
            memory: 16 * 1024 * 1024,
            budgets: Default::default(),
            lock: silvermere_script::IdLock::default(),
        }));
        let err = lua::start(&mut w).expect_err("a seed is an integer");
        assert!(err.contains("sm.rng_guard"), "{err}");
        assert!(!lua::rng_guarded(&w));
        lua::stop();
    }

    // The twin run: the same seed, a stock round, once with a script drawing in every
    // blow's hook and once without. With the guard, the server's stream gives the round
    // the same numbers, and the round comes out the same.
    #[test]
    fn a_twin_round_comes_out_the_same_with_the_guard() {
        const BLOW: &str = "
            sm.on('blow', function(a, d, b) for _ = 1, 3 do math.random(1, 100) end end)";
        let run = |src: &str, guard: bool| {
            let (mut w, p, k) = guarded_yard(src);
            if guard {
                lua::rng_guard(&mut w, Some(Some(11)));
            }
            let k = silvermere_types::ids::ActiveMonsterId(k);
            for _ in 0..3 {
                crate::combat_flow::round(&mut w, p, k);
            }
            let hp = w.active_monsters.peek(k).unwrap().hp;
            let out = (w.rng.draws(), hp, crate::casting::lines(&mut w, p));
            lua::stop();
            out
        };
        let stock = run("", false);
        assert_eq!(
            run(BLOW, true),
            stock,
            "guarded: the same draws, the same round"
        );
        assert_ne!(
            run(BLOW, false).0,
            stock.0,
            "unguarded: the script took numbers"
        );
    }
}

#[cfg(not(feature = "rng_guard"))]
#[test]
fn without_the_feature_a_pack_is_told_the_guard_is_missing() {
    let (w, _) = yard_world("GUARD = sm.rng_guard{ seed = 4 }");
    assert!(!lua::host().unwrap().global::<bool>("GUARD").unwrap());
    assert!(!lua::rng_guarded(&w));
    lua::stop();
}
