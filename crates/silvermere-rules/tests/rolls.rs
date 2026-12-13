//! The `Rolls` seam in a blow (`resolve_with`): something that changes nothing leaves the
//! blow and its draws as the stock game's; each method changes its own roll's result.

use silvermere_rules::combat::{Fighter, Move, Outcome, Rolls, resolve, resolve_with};
use silvermere_rules::{Rng, SeededRng};

fn fighter(av: i32, dodge: i32, min: i32, max: i32) -> Fighter {
    Fighter {
        av,
        dv: 20,
        mindmg: min,
        maxdmg: max,
        dodge,
        crit: 10,
        energy: 200,
        ..Fighter::default()
    }
}

/// A source that changes the rolls as set, and counts what it was shown.
#[derive(Default)]
struct Script {
    rng: Option<SeededRng>,
    hit: Option<bool>,
    chance: Option<i32>,
    crit: Option<bool>,
    damage: Option<i32>,
    dodged: Option<bool>,
    seen: Vec<&'static str>,
}

impl Rng for Script {
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        self.rng.as_mut().unwrap().range(lo, hi)
    }
    fn long(&mut self, lo: i64, hi: i64) -> i64 {
        self.rng.as_mut().unwrap().long(lo, hi)
    }
}

impl Rolls for Script {
    fn hit(&mut self, _roll: i32, chance: &mut i32, hit: &mut Option<bool>) {
        self.seen.push("hit");
        if let Some(c) = self.chance {
            *chance = c;
        }
        if self.hit.is_some() {
            *hit = self.hit;
        }
    }
    fn crit(&mut self, _chance: i32, critical: &mut bool) {
        self.seen.push("crit");
        if let Some(c) = self.crit {
            *critical = c;
        }
    }
    fn damage(&mut self, damage: &mut i32, min: i32, max: i32, _critical: bool) {
        self.seen.push("damage");
        assert!((min..=max).contains(damage));
        if let Some(d) = self.damage {
            *damage = d;
        }
    }
    fn dodge(&mut self, _chance: i32, dodged: &mut bool) {
        self.seen.push("dodge");
        if let Some(d) = self.dodged {
            *dodged = d;
        }
    }
}

fn script(seed: u64) -> Script {
    Script {
        rng: Some(SeededRng::new(seed)),
        ..Script::default()
    }
}

#[test]
fn rolls_that_change_nothing_leave_the_blows_and_their_draws_alone() {
    let (atk, def) = (fighter(60, 0, 5, 15), fighter(0, 30, 0, 0));
    let mut stock = SeededRng::new(5);
    let mut seen = script(5);
    for _ in 0..2000 {
        let a = resolve(&mut atk.clone(), &def, Move::Attack, &mut stock);
        let b = resolve_with(&mut atk.clone(), &def, Move::Attack, &mut seen);
        assert_eq!(a, b);
    }
    assert_eq!(stock.draws(), seen.rng.as_ref().unwrap().draws());
}

#[test]
fn each_roll_is_offered_after_its_draw_in_the_stock_order() {
    let (atk, def) = (fighter(500, 0, 5, 15), fighter(0, 30, 0, 0));
    let mut s = script(1);
    s.hit = Some(true);
    resolve_with(&mut atk.clone(), &def, Move::Attack, &mut s);
    assert_eq!(s.seen, ["hit", "crit", "damage", "dodge"]);
    // a miss is offered only its hit roll
    let mut s = script(1);
    s.hit = Some(false);
    let r = resolve_with(&mut atk.clone(), &def, Move::Attack, &mut s);
    assert_eq!(r.outcome, Outcome::Miss);
    assert_eq!(s.seen, ["hit"]);
}

#[test]
fn each_roll_can_be_changed() {
    let (atk, def) = (fighter(1, 0, 5, 15), fighter(0, 0, 0, 0));
    // a hit chance of 100 lands a blow an AV of 1 never would
    let mut s = script(2);
    s.chance = Some(100);
    s.crit = Some(false);
    assert!(matches!(
        resolve_with(&mut atk.clone(), &def, Move::Attack, &mut s).outcome,
        Outcome::Hit {
            critical: false,
            ..
        }
    ));
    // a sure critical: the range doubles to quadruples the maximum
    let mut s = script(2);
    s.hit = Some(true);
    s.crit = Some(true);
    let Outcome::Hit { critical, damage } =
        resolve_with(&mut atk.clone(), &def, Move::Attack, &mut s).outcome
    else {
        panic!()
    };
    assert!(critical && (30..=60).contains(&damage), "{damage}");
    // the damage itself, before the defender's resistance (dr 50: 5 off)
    let mut s = script(2);
    (s.hit, s.crit, s.damage) = (Some(true), Some(false), Some(400));
    let mut tough = def.clone();
    tough.dr = 50;
    assert_eq!(
        resolve_with(&mut atk.clone(), &tough, Move::Attack, &mut s).outcome,
        Outcome::Hit {
            damage: 395,
            critical: false
        }
    );
    // a dodge where the defender can't
    let mut s = script(2);
    (s.hit, s.dodged) = (Some(true), Some(true));
    assert_eq!(
        resolve_with(&mut atk.clone(), &def, Move::Attack, &mut s).outcome,
        Outcome::Dodged
    );
}
