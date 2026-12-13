//! One blow: [`resolve`].

use crate::rng::Rng;

use super::Move;
use super::fighter::Fighter;

/// What a blow did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The roll was not under the hit chance.
    Miss,
    /// Landed for `damage` after damage reduction and the BASH/SMASH multiplier.
    Hit {
        damage: i32,
        /// The critical roll came under the (compressed) crit chance.
        critical: bool,
    },
    /// Landed, but the defender's dodge roll came under the dodge chance.
    Dodged,
    /// Landed, but damage reduction left nothing.
    NoDamage,
}

/// The result of one blow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttackResult {
    pub outcome: Outcome,
    /// The damage figure the messages show. It is the damage, so 0 for a miss, a dodge and
    /// an absorbed blow.
    pub rolled: i32,
    /// Poison given; always 0.
    pub poison: i32,
    /// The defender's `expval`, on a real hit only; else 0.
    pub exp: u32,
    /// The attacker's energy for the blow. The fighter keeps it in 32 bits; only the low
    /// word survives. With the 1000 cap on a player's blow the two never differ.
    pub energy: u16,
}

/// A row of the move table: the hit modifier, the damage-range
/// percentage and whether the move can critical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveMods {
    pub hitmod: i32,
    /// Percent added to both ends of the damage range.
    pub dmgpct: i32,
    /// `false` zeroes the attacker's critical chance.
    pub can_crit: bool,
}

/// The move table: a plain attack and any other value get no
/// modifier; kick and jumpkick hit harder; bash, smash and move 8 hit harder but less
/// often; backstab, bash, smash and move 8 can never be critical hits.
pub const fn move_mods(mv: Move) -> MoveMods {
    let (hitmod, dmgpct, can_crit) = match mv {
        Move::Attack | Move::Punch => (0, 0, true),
        Move::Kick => (0, 33, true),
        Move::JumpKick => (0, 66, true),
        Move::Bash => (-15, 10, false),
        Move::Smash => (-25, 20, false),
        Move::Unused8 => (-75, 125, false),
        Move::Backstab => (0, 0, false),
    };
    MoveMods {
        hitmod,
        dmgpct,
        can_crit,
    }
}

/// `chance` changed by `pct` percent of itself, kept within 10..=99 when changed; an
/// unchanged chance is returned as it is.
pub fn scaled_hit_chance(chance: i32, pct: i32) -> i32 {
    if pct == 0 {
        return chance;
    }
    let scaled = i64::from(chance) * (100 + i64::from(pct)) / 100;
    scaled.clamp(10, 99) as i32
}

/// The hit chance of a blow without the negative-dodge roll (see [`resolve`]): a backstab
/// is `av - dv`; otherwise `atkpower = (av+hitmod)^2/14/10` (two integer divisions in 32
/// bits) and
/// `hitchance = 100 - (dv+defalign)^2/atkpower`, or 5 without any attack
/// power. There is always at least a 10% chance to hit, and never 100%.
/// The hit roll is 1..=99, so 99 is `98/99` and 10 is `9/99`.
pub fn hit_chance(av: i32, hitmod: i32, dv: i32, defalign: i32, backstab: bool) -> i32 {
    let hitchance = if backstab {
        i64::from(av) - i64::from(dv)
    } else {
        let power = i64::from(av) + i64::from(hitmod);
        let atkpower = power * power / 14 / 10;
        if atkpower == 0 {
            5
        } else {
            let def = i64::from(dv) + i64::from(defalign);
            100 - def * def / atkpower
        }
    };
    hitchance.clamp(10, 99) as i32
}

/// The most rolls [`Fighter::crit_rolls`] makes of a critical hit's damage.
pub const MAX_CRIT_ROLLS: i32 = 5;

/// The critical chance a blow rolls against: over 40 only a third
/// of the excess counts.
pub const fn effective_crit(crit: i32) -> i32 {
    if crit > 40 {
        (crit - 40) / 3 + 40
    } else {
        crit
    }
}

/// The defender's chance to dodge a landed blow: ten times its
/// dodge rating divided by an eighth of the attacker's attack value (0 when the attack
/// value is 8 or less), at most 95%, and a fifth of that against a backstab.
pub fn dodge_chance(dodge: i32, av: i32, backstab: bool) -> i32 {
    let mut chance = if av > 8 { dodge * 10 / (av / 8) } else { 0 };
    if chance > 95 {
        chance = 95;
    }
    if backstab {
        chance /= 5;
    }
    chance
}

/// One blow of `atk` on `def` with move `mv` (`atkmove`). As in the game the attacker's
/// damage range and critical chance are changed in place; the builders are called before
/// every blow, so nothing compounds. The rolls are made in the game's order: hit, negative
/// dodge, critical, damage, dodge. The game's random move and random percentage have no
/// effect and are not rolled.
pub fn resolve(atk: &mut Fighter, def: &Fighter, mv: Move, rng: &mut impl Rng) -> AttackResult {
    resolve_with(atk, def, mv, &mut Stock(rng))
}

/// A blow's rolls as they're made, for something that may change each after it's drawn
/// (the engine's roll hooks). Every method's default changes nothing, and the numbers are
/// drawn from the source ([`Rng`]) as the stock game draws them whatever a method does: it
/// sees a roll after the draw, never in its place.
pub trait Rolls: Rng {
    /// The hit roll (`1..100`) against the chance it had to be under: `chance` may change,
    /// or `hit` may say whether it hits whatever the roll.
    fn hit(&mut self, roll: i32, chance: &mut i32, hit: &mut Option<bool>) {
        let _ = (roll, chance, hit);
    }

    /// Whether a blow that hit is a critical, at a `chance` in percent.
    fn crit(&mut self, chance: i32, critical: &mut bool) {
        let _ = (chance, critical);
    }

    /// The damage rolled in `min..=max` (a critical's range when `critical`), before the
    /// defender's damage resistance.
    fn damage(&mut self, damage: &mut i32, min: i32, max: i32, critical: bool) {
        let _ = (damage, min, max, critical);
    }

    /// Whether the defender dodged, at a `chance` in percent (0 for one who can't).
    fn dodge(&mut self, chance: i32, dodged: &mut bool) {
        let _ = (chance, dodged);
    }
}

/// The stock rolls: a source and nothing that changes them ([`resolve`]).
pub struct Stock<'a, R: Rng>(pub &'a mut R);

impl<R: Rng> Rng for Stock<'_, R> {
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        self.0.range(lo, hi)
    }

    fn long(&mut self, lo: i64, hi: i64) -> i64 {
        self.0.long(lo, hi)
    }

    fn pct(&mut self) -> u8 {
        self.0.pct()
    }
}

impl<R: Rng> Rolls for Stock<'_, R> {}

/// [`resolve`] with each roll offered to `rng` ([`Rolls`]) after it's drawn.
pub fn resolve_with(
    atk: &mut Fighter,
    def: &Fighter,
    mv: Move,
    rng: &mut impl Rolls,
) -> AttackResult {
    let mods = move_mods(mv);
    let backstab = mv == Move::Backstab;
    // the kind of blow; the moves that never critical zero the chance.
    if !mods.can_crit {
        atk.crit = 0;
    }
    // the defender's "Defence Modifier" is added to the attacker's modifier.
    let hitmod = mods.hitmod + def.defmod;
    // the damage bonus raises both ends of the damage range.
    if mods.dmgpct != 0 {
        atk.mindmg = (i64::from(atk.mindmg) * (i64::from(mods.dmgpct) + 100) / 100) as i32;
        atk.maxdmg = (i64::from(atk.maxdmg) * (i64::from(mods.dmgpct) + 100) / 100) as i32;
    }

    // the energy this blow costs (only the low word is kept), then the hit roll.
    let energy = atk.energy as u16;
    let roll = rng.range(1, 100);
    let result = |outcome, damage, exp| AttackResult {
        outcome,
        rolled: damage,
        poison: 0,
        exp,
        energy,
    };

    // a defender with a negative dodge rating is, with a chance of about that
    // many percent, caught off guard: then the blow is all but certain (99%).
    // a script's sure blow: its own chance, in place of the game's and the dodge
    let flat = atk.flat_hit > 0;
    let mut hitchance = if flat {
        atk.flat_hit.min(100)
    } else if def.dodge < 0 && i32::from(rng.pct()) > def.dodge + 100 {
        99
    } else {
        scaled_hit_chance(
            hit_chance(atk.av, hitmod, def.dv, def.defalign, backstab),
            atk.hit_pct,
        )
    };

    // critical hit chances over 40% count only a third above 40.
    if atk.crit > 40 {
        atk.crit = (atk.crit - 40) / 3 + 40;
    }

    // the roll decides whether the blow lands at all (or a script's say)
    let mut forced = None;
    rng.hit(roll, &mut hitchance, &mut forced);
    if !forced.unwrap_or(roll < hitchance) {
        return result(Outcome::Miss, 0, 0);
    }

    // a critical hit makes the damage range run from twice the old maximum to
    // four times the old maximum (bash and smash are checked again here, though their
    // critical chance was already set to 0 above).
    let mut critical = i32::from(rng.pct()) < atk.crit && !mv.is_bash_or_smash();
    rng.crit(atk.crit, &mut critical);
    if critical {
        atk.mindmg = atk.maxdmg * 2;
        atk.maxdmg *= 4;
    }
    // the range is never inverted: the maximum is raised to the minimum.
    if atk.mindmg > atk.maxdmg {
        atk.maxdmg = atk.mindmg;
    }

    // the damage roll in the range (genrdn(0,n) is 0..n-1, so min..max), less
    // a tenth of the defender's damage resistance (dr is kept in tenths).
    let mut damage = rng.range(0, atk.maxdmg - atk.mindmg + 1);
    damage += atk.mindmg;
    // a script's lucky crits: the critical damage rolled again, the best kept (no more
    // rolls than that, so a blow without them takes the game's rolls exactly)
    if critical {
        for _ in 1..atk.crit_rolls.min(MAX_CRIT_ROLLS) {
            let again = rng.range(0, atk.maxdmg - atk.mindmg + 1) + atk.mindmg;
            damage = damage.max(again);
        }
    }
    rng.damage(&mut damage, atk.mindmg, atk.maxdmg, critical);
    damage -= def.dr / 10;

    // the defender's chance to dodge.
    let dodgechance = dodge_chance(def.dodge, atk.av, backstab);

    // bash does triple damage, smash five times the damage.
    match mv {
        Move::Bash => damage *= 3,
        Move::Smash => damage *= 5,
        _ => {}
    }

    // a dodged blow does no damage at all.
    let mut dodged = !flat && def.dodge > 0 && i32::from(rng.pct()) < dodgechance;
    rng.dodge(if def.dodge > 0 { dodgechance } else { 0 }, &mut dodged);
    if dodged {
        return result(Outcome::Dodged, 0, 0);
    }
    // a blow the armour absorbs completely does no damage; a real hit copies
    // the defender's experience value into the result.
    if damage <= 0 {
        return result(Outcome::NoDamage, 0, 0);
    }
    result(Outcome::Hit { damage, critical }, damage, def.expval)
}

#[cfg(test)]
mod hit_pct_tests {
    use super::scaled_hit_chance;

    #[test]
    fn no_change_is_exactly_the_game_and_a_change_stays_in_range() {
        for c in [10, 37, 99] {
            assert_eq!(scaled_hit_chance(c, 0), c);
        }
        assert_eq!(scaled_hit_chance(40, 50), 60);
        assert_eq!(scaled_hit_chance(40, -20), 32);
        assert_eq!(scaled_hit_chance(90, 50), 99);
        assert_eq!(scaled_hit_chance(20, -90), 10);
        assert_eq!(scaled_hit_chance(50, -100), 10);
    }
}
