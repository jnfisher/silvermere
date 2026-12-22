//! The `tell_*` family: fan-out of one message to a filtered set of sessions.
//!
//! Each function picks its listeners as the original does for that kind of message, in
//! channel order, appending to each listener's [`OutputBatch`] the colour prefix, the
//! message and the prompt. The message is a `Msg` value here; nothing is formatted twice.

use silvermere_rules::progression::calc_exp_needed_old;
use silvermere_text::colour::{Palette, TELL_NOCOLOR};
use silvermere_text::prompt::{DebugInfo, PromptInput};
use silvermere_text::{Msg, StatlineCtx, render_prompt};
use silvermere_types::enums::{DebugLevel, MessageLevel, trb, trn};
use silvermere_types::flags::{PlayerFlags, PlayerStatus, PlayerStatus2};
use silvermere_types::ids::{ClassNo, RaceNo, RoomKey, SessionId};

use crate::world::World;

/// `tell_room` noise: how minor a room message is (`TRN_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Noise {
    /// `TRN_ALWAYS`: every listener gets it.
    Always,
    /// `TRN_MEDIUM`: not for players at `MLV_LOW`.
    Medium,
    /// `TRN_HIGH`: only for players at `MLV_HIGH`.
    High,
}

impl Noise {
    /// The `TRN_` value.
    pub const fn code(self) -> u16 {
        match self {
            Self::Always => trn::ALWAYS,
            Self::Medium => trn::MEDIUM,
            Self::High => trn::HIGH,
        }
    }
}

/// `tell_room` blindness filter (`TRB_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TellBlind {
    /// `TRB_SIGHT`: the message describes something seen; `ST_BLIND` listeners skip it.
    Sight,
    /// `TRB_ALL`: blinded players get it too.
    All,
}

impl TellBlind {
    /// The `TRB_` value.
    pub const fn code(self) -> u16 {
        match self {
            Self::Sight => trb::SIGHT,
            Self::All => trb::ALL,
        }
    }
}

/// The `sound` argument: a `clrtbl` row, or `None` for `TELL_NOCOLOR`.
pub type Sound = Option<u8>;

/// The message goes to one session, with no
/// prompt and no colour. The split-screen and client/server paths are not carried.
pub fn tell_user(world: &mut World, id: SessionId, msg: Msg) {
    if let Some(s) = world.session_mut(id) {
        s.output.push(msg);
    }
}

/// Every player in the game standing in `room`, except up to two sessions, who can see it (or
/// `blind` is `All`) and whose message level admits `noise`: noise at or below ALWAYS, or at or
/// below MEDIUM when the listener's level is MEDIUM or lower, or at or below HIGH when the
/// listener's level is HIGH or lower. With `prompt`, each listener's prompt follows the message;
/// `sound` picks the colour prefix in the listener's palette.
/// Returns the listeners told who are not hidden: hidden listeners
/// receive the text but are not counted.
// Eight arguments; the 188 call sites keep this order.
#[allow(clippy::too_many_arguments)]
pub fn tell_room(
    world: &mut World,
    room: RoomKey,
    except: [Option<SessionId>; 2],
    noise: Noise,
    blind: TellBlind,
    prompt: bool,
    sound: Sound,
    msg: &Msg,
) -> usize {
    let mut cnt = 0;
    for id in world.session_ids() {
        if except.contains(&Some(id)) || !world.is_in_game(id) {
            continue;
        }
        let Some(plr) = world.sessions.get(&id).and_then(|s| s.player()) else {
            continue;
        };
        let here = plr.room == room.room && plr.map == room.map;
        let sees = blind == TellBlind::All || !plr.status.contains(PlayerStatus::BLIND);
        let n = noise.code();
        let lvl = plr.msglevel.code();
        // `noise <= TRN_ALWAYS` with TRN_ALWAYS 0 is equality.
        let loud = n == trn::ALWAYS
            || (n <= trn::MEDIUM && lvl <= MessageLevel::Medium.code())
            || (n <= trn::HIGH && lvl <= MessageLevel::High.code());
        if !(here && sees && loud) {
            continue;
        }
        let hidden = plr.hidden != 0;
        deliver(world, id, msg, prompt, sound);
        if !hidden {
            cnt += 1;
        }
    }
    cnt
}

/// Every player in the game but `except` whose
/// `player.flags` do not include `mask`. For `PF_NOGOSSIP` and `PF_NOAUCTION` each
/// listener also has a per-period cap: the line is delivered and counted while
/// `gosscnt <= gossmax` (`auctcnt <= auctmax`); the test is `<=`, so a listener hears
/// `gossmax + 1` lines a period (sic). Returns the listeners told.
pub fn tell_game(
    world: &mut World,
    except: Option<SessionId>,
    mask: PlayerFlags,
    prompt: bool,
    sound: Sound,
    msg: &Msg,
) -> usize {
    let mut cnt = 0;
    for id in world.session_ids() {
        if except == Some(id) || !world.is_in_game(id) {
            continue;
        }
        let Some(plr) = world
            .sessions
            .get_mut(&id)
            .and_then(|s| s.character.as_mut())
        else {
            continue;
        };
        if plr.flags.intersects(mask) {
            continue;
        }
        let allowed = if mask == PlayerFlags::NOGOSSIP {
            if plr.gosscnt <= plr.gossmax {
                plr.gosscnt = plr.gosscnt.wrapping_add(1);
                true
            } else {
                false
            }
        } else if mask == PlayerFlags::NOAUCTION {
            if plr.auctcnt <= plr.auctmax {
                plr.auctcnt = plr.auctcnt.wrapping_add(1);
                true
            } else {
                false
            }
        } else {
            true
        };
        if allowed {
            deliver(world, id, msg, prompt, sound);
            cnt += 1;
        }
    }
    cnt
}

/// Every player in the game whose `player.gang` equals `gang` without regard to case
/// (`eq_ignore_case`), the speaker included; each gets the message followed by a fresh prompt
/// (always).
pub fn tell_gang(world: &mut World, gang: &str, msg: &Msg) -> usize {
    let mut cnt = 0;
    for id in world.session_ids() {
        if !world.is_in_game(id) {
            continue;
        }
        let same = world
            .sessions
            .get(&id)
            .and_then(|s| s.player())
            .is_some_and(|p| p.gang.eq_ignore_ascii_case(gang));
        if same {
            deliver(world, id, msg, true, None);
            cnt += 1;
        }
    }
    cnt
}

/// Every player in the game but `except` tuned to broadcast channel `channel`
/// (`player.bchannel`); each gets the message followed by a fresh prompt (always).
pub fn tell_group(world: &mut World, channel: i16, except: Option<SessionId>, msg: &Msg) -> usize {
    let mut cnt = 0;
    for id in world.session_ids() {
        if except == Some(id) || !world.is_in_game(id) {
            continue;
        }
        let tuned = world
            .sessions
            .get(&id)
            .and_then(|s| s.player())
            .is_some_and(|p| p.bchannel == channel);
        if tuned {
            deliver(world, id, msg, true, None);
            cnt += 1;
        }
    }
    cnt
}

/// One listener's share (the bytes one listener receives): the colour, the message and the
/// prompt if asked.
fn deliver(world: &mut World, id: SessionId, msg: &Msg, prompt: bool, sound: Sound) {
    let colour = sound.filter(|&row| row != TELL_NOCOLOR);
    let Some(s) = world.session_mut(id) else {
        return;
    };
    s.output.push_coloured(msg.clone(), colour);
    if prompt {
        let state = PromptState::capture(s);
        s.output.push_joined_prompt(state);
    }
}

/// The listener's palette: `player.palette`, repaired to 0 when out of range; palette 0
/// for a session with no character.
pub fn palette_of(world: &World, id: SessionId) -> Palette {
    world
        .sessions
        .get(&id)
        .and_then(|s| s.player())
        .map(|p| Palette::repaired(p.palette))
        .unwrap_or_default()
}

/// The listener's prompt as `prf_prompt(i)` produced it (T-020's renderer), or nothing
/// for a session without a character.
pub fn prompt_bytes(world: &World, id: SessionId) -> Vec<u8> {
    world
        .sessions
        .get(&id)
        .and_then(PromptState::capture)
        .map(|p| p.render(world))
        .unwrap_or_default()
}

/// `%X`: `calc_exp_needed(level, race.exp + class.exp)` (the old 32-bit formula);
/// `None` when either record is missing, which makes `%X` print a bare `X`.
pub(crate) fn exp_needed(world: &World, race: RaceNo, class: ClassNo, level: u16) -> Option<i32> {
    let rac = world.races.get(&race)?;
    let cls = world.classes.get(&class)?;
    Some(calc_exp_needed_old(level as i16, rac.exp.wrapping_add(cls.exp)) as i32)
}

/// What `prf_prompt` reads from the character and the channel, taken when the prompt is
/// queued, so two prompts in one batch show the hit points of their own moments, as the
/// original's do. The class's magery is
/// looked up when it is rendered (classes do not
/// change mid-event).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptState {
    hp: i32,
    maxhp: i32,
    mana: i32,
    maxmana: i32,
    class: ClassNo,
    race: RaceNo,
    level: u16,
    resting: bool,
    meditating: bool,
    mode: silvermere_types::enums::StatlineMode,
    template: String,
    palette: Palette,
    sysop_debug: Option<DebugInfo>,
    exp: u32,
    first_name: String,
    evil_warn: bool,
    sex: u8,
    title: String,
}

impl PromptState {
    /// The session's prompt state now; `None` without a character.
    pub fn capture(s: &crate::player_session::PlayerSession) -> Option<Self> {
        let plr = s.player()?;
        Some(Self {
            hp: i32::from(plr.hp),
            maxhp: i32::from(plr.maxhp),
            mana: i32::from(plr.mana),
            maxmana: i32::from(plr.maxmana),
            class: plr.class,
            race: plr.race,
            level: plr.level,
            resting: plr.status.contains(PlayerStatus::RESTING),
            meditating: plr.status2.contains(PlayerStatus2::MEDITATING),
            mode: plr.statline,
            template: s.ust.statline.clone(),
            palette: Palette::repaired(plr.palette),
            sysop_debug: (s.flags.sysop && s.flags.debug != DebugLevel::Off).then_some(DebugInfo {
                energy: i32::from(plr.energy),
                sneaking: plr.status.contains(PlayerStatus::SNEAKING),
                just_arrived: plr.status.contains(PlayerStatus::JUSTARRIVED),
                hidden: plr.hidden != 0,
            }),
            exp: plr.exp,
            first_name: plr.firstname.clone(),
            evil_warn: plr
                .settings
                .contains(silvermere_types::flags::PlayerSettings::EVILWARN),
            sex: plr.sex,
            title: plr.title.clone(),
        })
    }

    /// The prompt bytes (`prf_prompt`), with the class record from `world`.
    pub fn render(&self, world: &World) -> Vec<u8> {
        let input = PromptInput {
            hp: self.hp,
            maxhp: self.maxhp,
            mana: self.mana,
            maxmana: self.maxmana,
            magery: world.classes.get(&self.class).map(|c| c.magery),
            resting: self.resting,
            meditating: self.meditating,
            mode: self.mode,
            template: Some(self.template.as_str()),
            palette: self.palette,
            sysop_debug: self.sysop_debug,
        };
        let (possessive, object) = pronouns(self.sex);
        let ctx = StatlineCtx {
            hp: self.hp,
            maxhp: self.maxhp,
            mana: self.mana,
            maxmana: self.maxmana,
            exp: self.exp,
            exp_needed: exp_needed(world, self.race, self.class, self.level),
            // The currency total is T-030's; the custom statline's `%c` shows 0 until then.
            wealth_copper: 0,
            first_name: &self.first_name,
            evil_warn: self.evil_warn,
            resting: self.resting,
            meditating: self.meditating,
            pronoun_possessive: possessive,
            pronoun_object: object,
            title: (!self.title.is_empty()).then_some(self.title.as_str()),
            palette: self.palette,
        };
        render_prompt(&input, &ctx)
    }
}

/// The possessive and object pronouns by `player.sex`: `'F'` her/her, `'M'` his/him,
/// anything else its/it.
pub(crate) fn pronouns(sex: u8) -> (&'static str, &'static str) {
    match sex {
        b'F' => ("her", "her"),
        b'M' => ("his", "him"),
        _ => ("its", "it"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use silvermere_types::config::GameConfig;
    use silvermere_types::ids::RoomKey;

    use crate::world::{WorldSnapshot, blank};

    fn world_with(race_exp: i16, class_exp: i16) -> World {
        let mut s = WorldSnapshot::default();
        let g = GameConfig::default();
        for n in [g.start_room, g.reinc_room, g.evil_reinc_room, g.jail_room] {
            s.rooms.push(blank::clear_room(RoomKey::new(1, n)));
        }
        let mut race = blank::clear_race(RaceNo(1));
        race.exp = race_exp;
        let mut class = blank::clear_class(ClassNo(1));
        class.exp = class_exp;
        s.races.push(race);
        s.classes.push(class);
        World::load(g, 4, s, 0).expect("world loads")
    }

    // docs/text.md:160 and silvermere-rules' old-formula tests: `%X` uses the old formula and needs both records
    #[test]
    fn exp_needed_uses_the_old_formula_and_needs_both_records() {
        let w = world_with(25, 25);
        assert_eq!(
            exp_needed(&w, RaceNo(1), ClassNo(1), 2),
            Some(calc_exp_needed_old(2, 50) as i32)
        );
        assert_eq!(exp_needed(&w, RaceNo(1), ClassNo(1), 2), Some(3000));
        assert_eq!(exp_needed(&w, RaceNo(1), ClassNo(1), 3), Some(5500));
        assert_eq!(exp_needed(&w, RaceNo(2), ClassNo(1), 2), None);
        assert_eq!(exp_needed(&w, RaceNo(1), ClassNo(2), 2), None);
    }
}
