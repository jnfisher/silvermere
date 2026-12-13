//! Scripts in the fight: shaping a blow's two sides before it's rolled (`fighter`), changing
//! its result after (`blow`), and weighing a monster's choice of target (`monster_choice`).
//!
//! Each runs at the blow tier: it fires for every blow, so its budget is the smallest and it
//! may only read, change the blow and send combat lines. With no scripts, or none for the
//! event, nothing is built and the blow is exactly the game's.

use silvermere_rules::combat::{AttackResult, Fighter, Move, Outcome};
use silvermere_script::Tier;
use silvermere_script::mlua::{IntoLuaMulti, Lua, Table, Value};

use super::{Host, fire, has_hooks};
use crate::World;
use silvermere_types::ids::{ActiveMonsterId, SessionId, SpellNo};

use crate::spells::cast::{CastOpts, CastOutcome, CastResult, CastTarget};
use silvermere_types::records::ActiveMonster;

/// One side of a blow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Player(SessionId),
    Monster(ActiveMonsterId),
}

impl Side {
    fn handle(self, h: &Host) -> silvermere_script::mlua::Result<Value> {
        match self {
            Side::Player(id) => h.player(id),
            Side::Monster(n) => h.monster(n),
        }
    }
}

fn move_name(mv: Move) -> String {
    format!("{mv:?}").to_ascii_lowercase()
}

fn to_table(lua: &Lua, f: &Fighter) -> silvermere_script::mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("av", f.av)?;
    t.set("dv", f.dv)?;
    t.set("defalign", f.defalign)?;
    t.set("dr", f.dr)?;
    t.set("energy", f.energy)?;
    t.set("mindmg", f.mindmg)?;
    t.set("maxdmg", f.maxdmg)?;
    t.set("dodge", f.dodge)?;
    t.set("crit", f.crit)?;
    t.set("defmod", f.defmod)?;
    t.set("hit_pct", f.hit_pct)?;
    t.set("crit_rolls", f.crit_rolls.max(1))?;
    // how much of `crit` a fast blow added (read only: changing it changes nothing)
    t.set("fast_bonus", f.fast_bonus)?;
    Ok(t)
}

fn from_table(t: &Table, f: &mut Fighter) {
    let get = |k: &str, cur: i32| {
        t.get::<Option<i64>>(k).ok().flatten().map_or(cur, |v| {
            v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        })
    };
    f.av = get("av", f.av);
    f.dv = get("dv", f.dv);
    f.defalign = get("defalign", f.defalign);
    f.dr = get("dr", f.dr);
    // a blow costs at least one point of energy
    f.energy = get("energy", f.energy as i32).max(1) as u32;
    f.mindmg = get("mindmg", f.mindmg).max(0);
    f.maxdmg = get("maxdmg", f.maxdmg).max(f.mindmg);
    f.dodge = get("dodge", f.dodge);
    f.crit = get("crit", f.crit).max(0);
    f.defmod = get("defmod", f.defmod);
    f.hit_pct = get("hit_pct", f.hit_pct).max(-100);
    let rolls = get("crit_rolls", f.crit_rolls.max(1));
    // left at one roll, a blow keeps the game's own rolls
    f.crit_rolls = if rolls > 1 {
        rolls.min(silvermere_rules::combat::MAX_CRIT_ROLLS)
    } else {
        f.crit_rolls
    };
}

/// `fighter(attacker, defender, a, d, move)`: scripts change the two sides of a blow before
/// it's rolled; `a` and `d` are tables of the sides' numbers, read back after.
pub fn shape(
    world: &mut World,
    attacker: Side,
    defender: Side,
    mv: Move,
    atk: &mut Fighter,
    def: &mut Fighter,
) {
    if !has_hooks("fighter") {
        return;
    }
    let tables: std::cell::RefCell<Option<(Table, Table)>> = std::cell::RefCell::new(None);
    let (a0, d0) = (atk.clone(), def.clone());
    fire(world, "fighter", Tier::Blow, |h, lua| {
        // one pair of tables for every hook, so each sees the last one's changes
        let mut cell = tables.borrow_mut();
        if cell.is_none() {
            *cell = Some((to_table(lua, &a0)?, to_table(lua, &d0)?));
        }
        let (a, d) = cell.clone().expect("just set");
        (
            attacker.handle(h)?,
            defender.handle(h)?,
            a,
            d,
            move_name(mv),
        )
            .into_lua_multi(lua)
    });
    if let Some((a, d)) = tables.into_inner() {
        from_table(&a, atk);
        from_table(&d, def);
    }
}

// ---------------------------------------------------------------------------------------
// Roll hooks: a blow's rolls offered to scripts as they're made (design/script-library.md).

/// Which roll hooks scripts registered.
#[derive(Debug, Clone, Copy, Default)]
struct RollHooks {
    hit: bool,
    crit: bool,
    damage: bool,
    dodge: bool,
}

impl RollHooks {
    fn now() -> Self {
        Self {
            hit: has_hooks("hit_roll"),
            crit: has_hooks("crit_roll"),
            damage: has_hooks("damage_roll"),
            dodge: has_hooks("dodge_roll"),
        }
    }

    fn any(self) -> bool {
        self.hit || self.crit || self.damage || self.dodge
    }
}

/// A blow rolled by the rules ([`silvermere_rules::combat::resolve_with`]) with each roll
/// offered to the roll hooks: `hit_roll`, `crit_roll`, `damage_roll` and `dodge_roll`
/// (attacker, defender, r), at the blow tier. `extra` for a script's extra blow (`r.extra`).
/// A blow that won't happen (`happens` false: the attacker's energy can't pay for it, which
/// the caller finds after the roll) is rolled as the game rolls it and offered to nobody.
/// With no roll hooks, it's the game's roll exactly.
pub fn resolve(
    world: &mut World,
    sides: (Side, Side),
    mv: Move,
    atk: &mut Fighter,
    def: &Fighter,
    extra: bool,
    happens: bool,
) -> AttackResult {
    let hooks = RollHooks::now();
    if !happens || !hooks.any() {
        return silvermere_rules::combat::resolve(atk, def, mv, &mut world.rng);
    }
    let mut rolls = Hooked {
        world,
        sides,
        mv,
        extra,
        hooks,
    };
    silvermere_rules::combat::resolve_with(atk, def, mv, &mut rolls)
}

/// The world's random source, and the roll hooks a blow's rolls are offered to.
struct Hooked<'w> {
    world: &'w mut World,
    sides: (Side, Side),
    mv: Move,
    extra: bool,
    hooks: RollHooks,
}

impl silvermere_rules::Rng for Hooked<'_> {
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        self.world.rng.range(lo, hi)
    }

    fn long(&mut self, lo: i64, hi: i64) -> i64 {
        self.world.rng.long(lo, hi)
    }

    fn pct(&mut self) -> u8 {
        self.world.rng.pct()
    }
}

impl Hooked<'_> {
    /// Fires `event` with a table `fill` sets (and `move`, `extra`), shared by its hooks;
    /// the table as they left it, or `None` when no hook ran.
    fn offer(
        &mut self,
        event: &str,
        fill: impl Fn(&Table) -> silvermere_script::mlua::Result<()>,
    ) -> Option<Table> {
        let table: std::cell::RefCell<Option<Table>> = std::cell::RefCell::new(None);
        let (a, d) = self.sides;
        let (mv, extra) = (self.mv, self.extra);
        fire(self.world, event, Tier::Blow, |h, lua| {
            let mut cell = table.borrow_mut();
            if cell.is_none() {
                let t = lua.create_table()?;
                t.set("move", move_name(mv))?;
                t.set("extra", extra)?;
                fill(&t)?;
                *cell = Some(t);
            }
            let t = cell.clone().expect("just set");
            (a.handle(h)?, d.handle(h)?, t).into_lua_multi(lua)
        });
        table.into_inner()
    }
}

/// A field a hook set, as `T`; `None` when it's unset or not a `T`.
fn set<T: silvermere_script::mlua::FromLua>(t: &Table, key: &str) -> Option<T> {
    t.get::<Option<T>>(key).ok().flatten()
}

impl silvermere_rules::combat::Rolls for Hooked<'_> {
    fn hit(&mut self, roll: i32, chance: &mut i32, hit: &mut Option<bool>) {
        if !self.hooks.hit {
            return;
        }
        let c = *chance;
        let Some(t) = self.offer("hit_roll", |t| {
            t.set("roll", roll)?;
            t.set("chance", c)
        }) else {
            return;
        };
        if let Some(n) = set::<i64>(&t, "chance") {
            *chance = n.clamp(0, 100) as i32;
        }
        if let Some(b) = set::<bool>(&t, "hit") {
            *hit = Some(b);
        }
    }

    fn crit(&mut self, chance: i32, critical: &mut bool) {
        if !self.hooks.crit {
            return;
        }
        let was = *critical;
        let Some(t) = self.offer("crit_roll", |t| {
            t.set("chance", chance)?;
            t.set("critical", was)
        }) else {
            return;
        };
        if let Some(b) = set::<bool>(&t, "critical") {
            *critical = b;
        }
    }

    fn damage(&mut self, damage: &mut i32, min: i32, max: i32, critical: bool) {
        if !self.hooks.damage {
            return;
        }
        let rolled = *damage;
        let Some(t) = self.offer("damage_roll", |t| {
            t.set("damage", rolled)?;
            t.set("min", min)?;
            t.set("max", max)?;
            t.set("critical", critical)
        }) else {
            return;
        };
        if let Some(n) = set::<i64>(&t, "damage") {
            *damage = n.clamp(0, i64::from(MAX_ROLLED)) as i32;
        }
    }

    fn dodge(&mut self, chance: i32, dodged: &mut bool) {
        if !self.hooks.dodge {
            return;
        }
        let was = *dodged;
        let Some(t) = self.offer("dodge_roll", |t| {
            t.set("chance", chance)?;
            t.set("dodged", was)
        }) else {
            return;
        };
        if let Some(b) = set::<bool>(&t, "dodged") {
            *dodged = b;
        }
    }
}

/// The most damage a `damage_roll` hook may set: far past any stock blow's, short of an
/// overflow when a bash triples it or a smash multiplies it by five.
pub const MAX_ROLLED: i32 = 100_000;

fn outcome_name(o: &Outcome) -> &'static str {
    match o {
        Outcome::Hit { .. } => "hit",
        Outcome::Miss => "miss",
        Outcome::Dodged => "dodged",
        Outcome::NoDamage => "nodamage",
    }
}

/// `blow(attacker, defender, b, move)`: scripts see a rolled blow (`b.outcome`, `b.damage`,
/// `b.critical`) and may change a hit's damage; a hit brought to 0 damage becomes one the
/// armour stopped.
pub fn after_blow(
    world: &mut World,
    attacker: Side,
    defender: Side,
    mv: Move,
    res: AttackResult,
) -> AttackResult {
    if !has_hooks("blow") {
        return res;
    }
    let table: std::cell::RefCell<Option<Table>> = std::cell::RefCell::new(None);
    let (damage, critical) = match res.outcome {
        Outcome::Hit { damage, critical } => (damage, critical),
        _ => (0, false),
    };
    let name = outcome_name(&res.outcome);
    fire(world, "blow", Tier::Blow, |h, lua| {
        let mut cell = table.borrow_mut();
        if cell.is_none() {
            let t = lua.create_table()?;
            t.set("outcome", name)?;
            t.set("damage", damage)?;
            t.set("critical", critical)?;
            *cell = Some(t);
        }
        let t = cell.clone().expect("just set");
        (attacker.handle(h)?, defender.handle(h)?, t, move_name(mv)).into_lua_multi(lua)
    });
    let Some(t) = table.into_inner() else {
        return res;
    };
    let Outcome::Hit { critical, .. } = res.outcome else {
        return res;
    };
    let new: i64 = t
        .get::<Option<i64>>("damage")
        .ok()
        .flatten()
        .unwrap_or(i64::from(damage));
    let new = new.clamp(0, i64::from(i32::MAX)) as i32;
    if new == damage {
        return res;
    }
    let mut out = res;
    if new == 0 {
        out.outcome = Outcome::NoDamage;
        out.rolled = 0;
        out.exp = 0;
    } else {
        out.outcome = Outcome::Hit {
            damage: new,
            critical,
        };
        out.rolled = new;
    }
    out
}

/// `struck(player, monster, b, move)`: a player's blow in their round landed and was told,
/// and the monster lives (`b.damage`, `b.critical`). At the action tier, so a hook may deal
/// damage of its own (`m:damage`), with its own line. True when the monster died of it.
pub fn struck(
    world: &mut World,
    id: SessionId,
    mon: ActiveMonsterId,
    mv: Move,
    damage: i32,
    critical: bool,
) -> bool {
    if !has_hooks("struck") {
        return false;
    }
    fire(world, "struck", Tier::Action, |h, lua| {
        let t = lua.create_table()?;
        t.set("damage", damage)?;
        t.set("critical", critical)?;
        (h.player(id)?, h.monster(mon)?, t, move_name(mv)).into_lua_multi(lua)
    });
    world.active_monsters.peek(mon).is_none_or(|m| m.hp <= 0)
}

/// `monster_choice(monster, player)`: what scripts add to the odds of `mon` attacking the
/// player on `target` this round (the sum of every hook's number).
pub fn monster_draw(world: &mut World, mon: ActiveMonsterId, target: SessionId) -> i32 {
    let answers = fire(world, "monster_choice", Tier::Blow, |h, lua| {
        (h.monster(mon)?, h.player(target)?).into_lua_multi(lua)
    });
    answers
        .into_iter()
        .filter_map(|v| match v {
            Value::Integer(n) => Some(n),
            Value::Number(x) => Some(x as i64),
            _ => None,
        })
        .sum::<i64>()
        .clamp(-1000, 1000) as i32
}

// ---------------------------------------------------------------------------------------
// The combat API scripts call: knock-downs, stuns, extra blows, counters, elemental damage.

/// Options for an extra blow (`p:extra_blow`, a counter).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlowOpts {
    /// The item the blow is made with instead of the wielded weapon (a thrown weapon).
    pub weapon: Option<silvermere_types::ids::ItemNo>,
    /// A change to the hit chance, in percent of it.
    pub hit_pct: i32,
    /// A change to the damage, in percent of it.
    pub damage_pct: i32,
    /// Points added to the critical chance.
    pub crit_add: i32,
    /// A flat chance to land in percent (1-100), in place of the hit roll and the dodge;
    /// 0 rolls as usual.
    pub hit_chance: i32,
    /// The share of the rolled damage the monster takes, in percent (1-100); 0 is all of
    /// it.
    pub dealt_pct: i32,
}

/// What an extra blow did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlowDone {
    pub outcome: &'static str,
    pub damage: i32,
    pub killed: bool,
    /// Whether the blow was a critical hit.
    pub critical: bool,
}

/// Knocks `mon` down for at least `rounds` of its own rounds (the game's knock-down: it
/// fights badly while down and says so as it rises).
pub fn knock_down(world: &mut World, mon: ActiveMonsterId, rounds: i16) {
    if let Some(m) = world.active_monsters.peek_mut(mon) {
        m.flags
            .insert(silvermere_types::flags::ActiveMonsterFlags::DOWN);
        m.downrounds = m.downrounds.max(rounds.max(1));
    }
    world.active_monsters.mark_dirty(mon);
}

/// Stuns `mon`: it loses its next `rounds` attacks.
pub fn stun(world: &mut World, mon: ActiveMonsterId, rounds: i16) {
    let e = world.script_stuns.entry(mon).or_insert(0);
    *e = (*e).max(rounds.max(1));
}

/// Whether `mon` is stunned this round; counts the round off and spends its energy, so it
/// makes no attack until its pool fills again.
pub fn take_stun(world: &mut World, mon: ActiveMonsterId) -> bool {
    let Some(left) = world.script_stuns.get_mut(&mon) else {
        return false;
    };
    *left -= 1;
    if *left <= 0 {
        world.script_stuns.remove(&mon);
    }
    if let Some(m) = world.active_monsters.peek_mut(mon) {
        m.energy = 0;
    }
    true
}

/// The resistance ability for an element by its name, as scripts give it.
fn element_ability(element: &str) -> Option<silvermere_types::enums::Ability> {
    use silvermere_types::enums::Ability;
    Some(match element.to_ascii_lowercase().as_str() {
        "cold" => Ability::ColdDefence,
        "fire" | "hot" => Ability::HotDefence,
        "stone" => Ability::ResistStone,
        "poison" => Ability::PoisonImmune,
        "water" => Ability::ResistWater,
        "lightning" => Ability::ResistLightning,
        _ => return None,
    })
}

/// `mon`'s resistance to `element` in percent, as damage of it is cut (100 and above: none
/// gets through); nil for a monster that's gone.
pub fn monster_resist(
    world: &World,
    mon: ActiveMonsterId,
    element: &str,
) -> Result<Option<i32>, String> {
    let ability = element_ability(element).ok_or_else(|| format!("no element `{element}`"))?;
    Ok(world
        .active_monsters
        .peek(mon)
        .map(|m| crate::combat::monster_ability(world, m, ability)))
}

/// Deals `amount` damage to `mon`, cut by a tenth of its damage resistance as a weapon blow
/// is when `armour`, then by its resistance to `element` when one is given; a kill by `by` gives the experience and ends the fights against it as a blow's kill would.
/// Returns the damage dealt and whether it died.
pub fn damage_monster(
    world: &mut World,
    mon: ActiveMonsterId,
    amount: i32,
    element: Option<&str>,
    by: Option<SessionId>,
    armour: bool,
) -> Result<(i32, bool), String> {
    let Some(m) = world.active_monsters.peek(mon).cloned() else {
        return Ok((0, false));
    };
    // already down, its kill waiting for the script call to return
    if m.hp <= 0 {
        return Ok((0, false));
    }
    let mut dealt = amount.max(0);
    if armour {
        dealt = (dealt - monster_dr(world, &m) / 10).max(0);
    }
    if let Some(e) = element {
        let ability = element_ability(e).ok_or_else(|| format!("no element `{e}`"))?;
        let resist = crate::combat::monster_ability(world, &m, ability);
        dealt = silvermere_rules::spells::resist::apply_element_resistance(dealt, resist).max(0);
    }
    dealt = dealt.min(i32::from(m.hp).max(0));
    if let Some(mm) = world.active_monsters.peek_mut(mon) {
        mm.hp -= dealt as i16;
    }
    world.active_monsters.mark_dirty(mon);
    let killed = finish_kill(world, mon, &m, by);
    Ok((dealt, killed))
}

/// The monster's damage resistance in tenths, as its side of a blow has it (its kind's, its
/// abilities' and its bonus).
fn monster_dr(world: &World, m: &ActiveMonster) -> i32 {
    world
        .monsters
        .get(&m.knownnum)
        .and_then(|k| {
            crate::combat::monster_side(world, m, 0, Move::Attack, crate::combat::monster_group(k))
        })
        .map_or(0, |(f, _)| f.dr)
}

/// A kill a script dealt, waiting for the script call to return (`World::script_kills`).
#[derive(Debug, Clone)]
pub struct PendingKill {
    mon: ActiveMonsterId,
    before: ActiveMonster,
    by: Option<SessionId>,
}

/// The game's end of a monster brought to 0 hit points: experience to the killer and the
/// fights against it over. Inside a script call it waits for the call to return (the
/// script tells its blow first, then the game the death, as a round's blow does), and the
/// answer is whether the monster is down.
fn finish_kill(
    world: &mut World,
    mon: ActiveMonsterId,
    before: &ActiveMonster,
    by: Option<SessionId>,
) -> bool {
    let alive = world.active_monsters.peek(mon).is_some_and(|m| m.hp > 0);
    if alive {
        return false;
    }
    if world.script_depth > 0 {
        if !world.script_kills.iter().any(|k| k.mon == mon) {
            world.script_kills.push(PendingKill {
                mon,
                before: before.clone(),
                by,
            });
        }
        return world.active_monsters.peek(mon).is_some();
    }
    finish_kill_now(world, mon, before, by)
}

/// Finishes the kills scripts dealt during the script call that just returned.
pub(crate) fn finish_pending_kills(world: &mut World) {
    while !world.script_kills.is_empty() {
        for k in std::mem::take(&mut world.script_kills) {
            finish_kill_now(world, k.mon, &k.before, k.by);
        }
    }
}

fn finish_kill_now(
    world: &mut World,
    mon: ActiveMonsterId,
    before: &ActiveMonster,
    by: Option<SessionId>,
) -> bool {
    let alive = world.active_monsters.peek(mon).is_some_and(|m| m.hp > 0);
    if alive {
        return false;
    }
    let exp = world
        .monsters
        .get(&before.knownnum)
        .and_then(|k| {
            crate::combat::monster_side(
                world,
                before,
                0,
                Move::Attack,
                crate::combat::monster_group(k),
            )
        })
        .map_or(0, |(f, _)| f.expval);
    let key = silvermere_types::ids::RoomKey {
        map: before.map,
        room: before.room,
    };
    if crate::combat::kill_monster::check_kill_monster(world, mon, by) {
        crate::combat::kill_monster::distribute_experience(world, by, exp, None, Some(mon), key);
        crate::combat::autocombat::kill_autocombat_against_monster(world, mon);
        return true;
    }
    false
}

/// One blow by the player on `id` at `mon`, outside the round and its energy (a throw, a
/// counter, a sweep): the player's blow built as usual (with `opts.weapon` in hand when
/// given), changed by `opts`, then rolled. The damage is dealt and a kill finished; the
/// lines are the script's to send.
pub fn extra_blow(
    world: &mut World,
    id: SessionId,
    mon: ActiveMonsterId,
    opts: BlowOpts,
) -> Option<BlowDone> {
    let mut plr = crate::combat::player(world, id)?.clone();
    let m = world.active_monsters.peek(mon)?.clone();
    if m.room != plr.room || m.map != plr.map || m.hp <= 0 {
        return None;
    }
    if let Some(w) = opts.weapon {
        plr.weapon = w;
    }
    let (mut atk, _) = crate::combat::player_side(
        world,
        id,
        &plr,
        Move::Attack,
        Move::Attack,
        silvermere_rules::combat::AlignGroup::Neutral,
    )?;
    let (def, _) =
        crate::combat::monster_side(world, &m, 0, Move::Attack, crate::combat::user_group(&plr))?;
    atk.hit_pct += opts.hit_pct;
    atk.crit += opts.crit_add;
    atk.flat_hit = opts.hit_chance.clamp(0, 100);
    if opts.damage_pct != 0 {
        let scale =
            |v: i32| (i64::from(v) * (100 + i64::from(opts.damage_pct)) / 100).max(0) as i32;
        atk.mindmg = scale(atk.mindmg);
        atk.maxdmg = scale(atk.maxdmg).max(atk.mindmg);
    }
    let res = resolve(
        world,
        (Side::Player(id), Side::Monster(mon)),
        Move::Attack,
        &mut atk,
        &def,
        true,
        true,
    );
    let critical = matches!(res.outcome, Outcome::Hit { critical: true, .. });
    let (outcome, damage) = match res.outcome {
        Outcome::Hit { damage, .. } => ("hit", damage),
        Outcome::Miss => ("miss", 0),
        Outcome::Dodged => ("dodged", 0),
        Outcome::NoDamage => ("nodamage", 0),
    };
    let mut killed = false;
    let mut dealt = 0;
    // the share the monster takes, never below a point of a hit
    let damage = if opts.dealt_pct > 0 && damage > 0 {
        (i64::from(damage) * i64::from(opts.dealt_pct.min(100)) / 100).max(1) as i32
    } else {
        damage
    };
    if damage > 0 {
        dealt = damage.min(i32::from(m.hp).max(0));
        if let Some(mm) = world.active_monsters.peek_mut(mon) {
            mm.hp -= dealt as i16;
        }
        world.active_monsters.mark_dirty(mon);
        killed = finish_kill(world, mon, &m, Some(id));
    }
    Some(BlowDone {
        outcome,
        damage: dealt,
        killed,
        critical,
    })
}

/// Queues a counter by the player on `id` at `mon`, made after the monster's attack ends.
pub fn queue_counter(world: &mut World, id: SessionId, mon: ActiveMonsterId, opts: BlowOpts) {
    world.script_counters.push((id, mon, opts));
}

/// Makes the counters queued during a monster's attack, then fires `counter` hooks with
/// what each did so scripts can tell the room. A counter's kill is finished after its hooks,
/// as a script's own blow's is.
pub fn run_counters(world: &mut World) {
    // a script's counters: RNG_guard's stream, when it's on
    super::with_script_rng(world, run_counters_now);
}

fn run_counters_now(world: &mut World) {
    let queued = std::mem::take(&mut world.script_counters);
    for (id, mon, opts) in queued {
        world.script_depth += 1;
        let done = extra_blow(world, id, mon, opts);
        world.script_depth -= 1;
        if let Some(done) = done {
            fire(world, "counter", Tier::Action, |h, lua| {
                (
                    h.player(id)?,
                    h.monster(mon)?,
                    done.outcome,
                    done.damage,
                    done.killed,
                )
                    .into_lua_multi(lua)
            });
        }
        if world.script_depth == 0 {
            finish_pending_kills(world);
        }
    }
}

// ---------------------------------------------------------------------------------------
// Pre-hooks on a player's cast and weapon blows: a class whose rounds work differently
// (the War Mage casting through a weapon, the Armsman's Sweep) changes the round the game
// makes instead of making its own.

/// What the `cast` hooks made of a cast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CastPlan {
    chance_add: i32,
    energy: i32,
    energy_if_failed: i32,
    then_melee: bool,
    cancel: bool,
}

/// `cast(player, target, spell, c)`: before a player's cast is rolled, scripts may change
/// it through `c`: `chance_add` (on the success chance), `energy` and `energy_if_failed`
/// (what it costs from the round's energy), `then_melee` (in auto-combat, the round goes on
/// with weapon blows at a monster after the cast). `c.auto`, `c.at` ("monster", "player",
/// "room", "item"), `c.blow_energy` and `c.fast_bonus` (what one weapon blow would cost and
/// the critical chance its speed adds) are for reading. A hook returning `false` cancels the
/// cast: nothing is spent and, in auto-combat at a monster, the round is a melee round.
///
/// Then the game's cast (`cast`), with the energy and the chance as the hooks left them.
pub fn hooked_cast(
    world: &mut World,
    id: SessionId,
    spell: SpellNo,
    target: CastTarget,
    opts: CastOpts,
    cast: fn(&mut World, SessionId, SpellNo, CastTarget, CastOpts) -> CastResult,
) -> CastResult {
    let Some(plr) = crate::combat::player(world, id).cloned() else {
        return cast(world, id, spell, target, opts);
    };
    let Some(spl) = world.spells.get(&spell).cloned() else {
        return cast(world, id, spell, target, opts);
    };
    let (blow_energy, fast_bonus) = blow_numbers(world, id, &plr);
    let base = i32::from(spl.energy);
    let mut plan = CastPlan {
        chance_add: 0,
        energy: base,
        energy_if_failed: base,
        then_melee: false,
        cancel: false,
    };
    let (at, handle): (&str, Option<Side>) = match target {
        CastTarget::None => ("room", None),
        CastTarget::User(t) => ("player", Some(Side::Player(t))),
        CastTarget::Monster(m) => ("monster", Some(Side::Monster(m))),
        CastTarget::Item(_) => ("item", None),
    };
    let tables: std::cell::RefCell<Vec<Table>> = std::cell::RefCell::new(Vec::new());
    let answers = fire(world, "cast", Tier::Action, |h, lua| {
        let c = lua.create_table()?;
        c.set("chance_add", plan.chance_add)?;
        c.set("energy", plan.energy)?;
        c.set("energy_if_failed", plan.energy_if_failed)?;
        c.set("then_melee", plan.then_melee)?;
        c.set("auto", opts.autocombat)?;
        c.set("at", at)?;
        c.set("blow_energy", blow_energy)?;
        c.set("fast_bonus", fast_bonus)?;
        tables.borrow_mut().push(c.clone());
        let t = match handle {
            Some(s) => s.handle(h)?,
            None => Value::Nil,
        };
        (h.player(id)?, t, i64::from(spell.0), c).into_lua_multi(lua)
    });
    // each hook saw its own table: their changes add up in the order they ran
    for c in tables.into_inner() {
        let get = |k: &str, d: i32| c.get::<Option<i32>>(k).ok().flatten().unwrap_or(d);
        plan.chance_add += get("chance_add", 0);
        let e = get("energy", base);
        if e != base {
            plan.energy = e;
        }
        let e = get("energy_if_failed", base);
        if e != base {
            plan.energy_if_failed = e;
        }
        if c.get::<Option<bool>>("then_melee").ok().flatten() == Some(true) {
            plan.then_melee = true;
        }
    }
    plan.cancel = answers.iter().any(|v| matches!(v, Value::Boolean(false)));
    if plan.cancel {
        let mut r = CastResult::new(CastOutcome::Refused);
        r.cancelled = opts.autocombat;
        return r;
    }
    let priced = plan.energy != base || plan.energy_if_failed != base;
    let energy0 = plr.energy;
    if priced {
        // not enough for the cast's price: it waits for a fuller pool, as the game's own
        // shortage does
        if i32::from(energy0) < plan.energy.max(0) {
            let mut r = CastResult::new(CastOutcome::Refused);
            if opts.autocombat {
                r.engaged = Some(crate::spells::cast::Engage {
                    target: match target {
                        CastTarget::User(t) => Some(crate::combat::AutoTarget::Player(t)),
                        CastTarget::Monster(m) => Some(crate::combat::AutoTarget::Monster(m)),
                        _ => None,
                    },
                    spell,
                });
            }
            return r;
        }
        // the game's checks see enough for the spell itself; the price is charged after
        if let Some(p) = crate::combat::player_mut(world, id) {
            p.energy = p.energy.max(spl.energy);
        }
    }
    if plan.chance_add != 0
        && let Some(p) = crate::combat::player_mut(world, id)
    {
        p.spellcast = p
            .spellcast
            .saturating_add(plan.chance_add.clamp(-100, 100) as i16);
    }
    let hp_before = match target {
        CastTarget::Monster(m) => world.active_monsters.peek(m).map(|m| m.hp),
        _ => None,
    };
    world.cast_roll = None;
    let mut r = cast(world, id, spell, target, opts);
    let rolled = world.cast_roll.take().unwrap_or(0);
    if let Some(p) = crate::combat::player_mut(world, id) {
        p.spellcast = plr.spellcast;
        if priced {
            p.energy = match r.outcome {
                // nothing cast: the pool as it was, unless the game emptied it
                CastOutcome::Refused if p.energy == 0 => 0,
                CastOutcome::Refused => energy0,
                _ => {
                    // a success takes the full mana, a failed or resisted cast half
                    let spent = i32::from(plr.mana) - i32::from(p.mana);
                    let ok = spl.mana <= 0 || spent >= i32::from(spl.mana);
                    let cost = if ok {
                        plan.energy
                    } else {
                        plan.energy_if_failed
                    };
                    energy0.saturating_sub(cost.clamp(0, i32::from(u16::MAX)) as u16)
                }
            };
        }
    }
    r.then_melee = plan.then_melee && opts.autocombat && r.outcome != CastOutcome::Refused;
    // a hand cast that only started auto-combat cast nothing yet
    if matches!(r.outcome, CastOutcome::Cast | CastOutcome::KilledTarget) {
        cast_done(
            world,
            id,
            spell,
            target,
            &spl,
            &plr,
            hp_before,
            rolled,
            &r,
            opts.autocombat,
        );
    }
    r
}

/// `cast_done(player, target, spell, r)`: after a player's own cast went off, as a success
/// or a failure (a failed roll or a resist). `r.outcome` is "success" (the full mana spent)
/// or "failed"; `r.damage` is the hit points a monster target lost; `r.killed` whether it
/// died; `r.rolled` the strength the spell rolled, before resistance; `r.auto` whether
/// auto-combat cast it. A killed target's handle can't be read.
#[allow(clippy::too_many_arguments)]
fn cast_done(
    world: &mut World,
    id: SessionId,
    spell: SpellNo,
    target: CastTarget,
    spl: &silvermere_types::records::Spell,
    before: &silvermere_types::records::Character,
    hp_before: Option<i16>,
    rolled: i32,
    r: &CastResult,
    auto: bool,
) {
    if !has_hooks("cast_done") {
        return;
    }
    let spent =
        crate::combat::player(world, id).map_or(0, |p| i32::from(before.mana) - i32::from(p.mana));
    let success = spl.mana <= 0 || spent >= i32::from(spl.mana);
    let (damage, killed) = match target {
        CastTarget::Monster(m) => {
            let after = world.active_monsters.peek(m).map(|m| m.hp);
            let dead = r.outcome == CastOutcome::KilledTarget || after.is_none_or(|hp| hp <= 0);
            let lost = hp_before.map_or(0, |b| i32::from(b) - i32::from(after.unwrap_or(0).max(0)));
            (lost.max(0), dead)
        }
        _ => (0, r.outcome == CastOutcome::KilledTarget),
    };
    fire(world, "cast_done", Tier::Action, |h, lua| {
        let t = match target {
            CastTarget::User(t) => h.player(t)?,
            CastTarget::Monster(m) => h.monster(m)?,
            _ => Value::Nil,
        };
        let res = lua.create_table()?;
        res.set("outcome", if success { "success" } else { "failed" })?;
        res.set("damage", damage)?;
        res.set("killed", killed)?;
        res.set("rolled", rolled)?;
        res.set("auto", auto)?;
        (h.player(id)?, t, i64::from(spell.0), res).into_lua_multi(lua)
    });
}

/// The energy of the player's next weapon blow (no after-casting extra) and the critical
/// chance its speed adds; nothing random is drawn.
fn blow_numbers(
    world: &World,
    id: SessionId,
    plr: &silvermere_types::records::Character,
) -> (u32, i32) {
    let mut fresh = plr.clone();
    fresh
        .settings
        .insert(silvermere_types::flags::PlayerSettings::CANCAST);
    crate::combat::player_fighter_side(
        world,
        id,
        &fresh,
        Move::Attack,
        Move::Attack,
        silvermere_rules::combat::AlignGroup::Neutral,
    )
    .map_or((0, 0), |f| (f.energy, f.fast_bonus))
}

/// After an auto-combat cast a `cast` hook asked to go on (`after_cast`), the player's weapon
/// blows at `mon` with the energy left, without the after-casting extra; after one a hook
/// cancelled, an ordinary melee round. Either way the player keeps one place in the ring and
/// their entry goes on casting `spell`.
pub fn melee_after_cast(
    world: &mut World,
    id: SessionId,
    mon: ActiveMonsterId,
    spell: SpellNo,
    after_cast: bool,
) {
    let Some(p) = crate::combat::player(world, id) else {
        return;
    };
    if p.hp <= 0 || world.active_monsters.peek(mon).is_none() {
        return;
    }
    let settings = p.settings;
    let entry = world.autocombat.entry(id);
    if after_cast && let Some(p) = crate::combat::player_mut(world, id) {
        p.settings
            .insert(silvermere_types::flags::PlayerSettings::CANCAST);
    }
    let was = std::mem::replace(&mut world.script_round, true);
    crate::combat::attack_user_monster(
        world,
        id,
        mon,
        Move::Attack,
        Move::Attack,
        crate::combat::Mode::Auto,
    );
    world.script_round = was;
    if let Some(p) = crate::combat::player_mut(world, id) {
        p.settings = settings;
    }
    crate::combat::autocombat::keep_one_queued(world, id);
    if world.autocombat.queued(id) {
        crate::combat::autocombat::restore_entry(world, id, true, spell, entry.mv);
    }
}

/// `swing(player, monster, n)`: before the `n`th weapon blow of a player's auto-combat round
/// at a monster. A hook returning `false` ends the round there with its energy spent (the
/// Armsman's Sweep makes its own blows and ends the round). True when the round goes on.
pub fn swing(world: &mut World, id: SessionId, mon: ActiveMonsterId, n: u32) -> bool {
    if !has_hooks("swing") {
        return true;
    }
    let answers = fire(world, "swing", Tier::Action, |h, lua| {
        (h.player(id)?, h.monster(mon)?, n).into_lua_multi(lua)
    });
    if answers.iter().any(|v| matches!(v, Value::Boolean(false))) {
        if let Some(p) = crate::combat::player_mut(world, id) {
            p.energy = 0;
        }
        return false;
    }
    true
}
