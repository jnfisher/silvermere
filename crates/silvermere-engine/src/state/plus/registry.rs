//! MajorMUD Plus character registries: the menu, the field editor, the card and its
//! first-name lookup. The card is committed layout; the ten labels and prompts and the value
//! colour come from `[game.plus]`.

use silvermere_text::render::finish;
use silvermere_text::{Msg, cp437};

use silvermere_types::config::PlusConfig;
use silvermere_types::enums::{PlusStep, SessionState};
use silvermere_types::ids::SessionId;
use silvermere_types::records::{Character, Registry};

use crate::display::who::{eye_colour_name, hair_colour_name, hair_length_name, reputation};
use crate::state::Input;
use crate::world::World;

fn text(world: &mut World, id: SessionId, msg: Msg) {
    super::push(world, id, msg);
}

fn prompt(world: &mut World, id: SessionId, key: &str) {
    super::push_prompt_text(world, id, key);
}

fn registry_prompt(world: &mut World, id: SessionId) {
    text(world, id, Msg::PlusRegistryPrompt);
}

fn raw(world: &mut World, id: SessionId, text: &str) {
    let bytes = finish(&cp437::encode(text), None);
    if let Some(s) = world.session_mut(id) {
        s.output.push_raw(bytes);
    }
}

/// The registry menu.
pub fn open(world: &mut World, id: SessionId) {
    text(world, id, Msg::PlusRegistryMenu);
    if world.session(id).is_some_and(|s| s.flags.sysop) {
        prompt(world, id, "plus_registry_sysop_option");
    }
    registry_prompt(world, id);
    if let Some(s) = world.session_mut(id) {
        s.state = SessionState::Plus(PlusStep::RegistryMenu);
    }
}

/// The in-realm `MUDREG` command: ask the store for the card.
pub fn command(world: &mut World, id: SessionId, name: &str) {
    world.outbox.push(crate::EngineOutput::RegistryLookup {
        id,
        name: name.trim().to_string(),
        command: true,
    });
}

/// One line in a registry step.
pub fn on_line(world: &mut World, input: Input<'_>, step: PlusStep) {
    let id = input.id;
    match step {
        PlusStep::RegistryMenu => menu(world, id, input.line),
        PlusStep::RegistryLookup => lookup(world, id, input.line),
        PlusStep::RegistryEdit => edit_menu(world, id, input.line),
        PlusStep::RegistryField => field(world, id, input.line),
        PlusStep::RegistrySearch => search(world, id, input.line),
        PlusStep::RegistryListing => {
            // an empty answer already went out; the next line is the one the stock listing
            // answers again, as the plus-registry-search-empty capture shows
            if world.session(id).is_some_and(|s| s.registry_empty_reported) {
                text(world, id, Msg::PlusNoRegistries);
                registry_prompt(world, id);
                if let Some(s) = world.session_mut(id) {
                    s.registry_empty_reported = false;
                    s.state = SessionState::Plus(PlusStep::RegistryMenu);
                }
            }
        }
        PlusStep::RegistryRemove => remove(world, id, input.line),
        _ => open(world, id),
    }
}

fn menu(world: &mut World, id: SessionId, line: &str) {
    let first = line
        .split_whitespace()
        .next()
        .and_then(|w| w.chars().next())
        .map(|c| c.to_ascii_uppercase());
    let sysop = world.session(id).is_some_and(|s| s.flags.sysop);
    match first {
        None => open(world, id),
        Some('E') => show_own_registry(world, id),
        Some('S') => {
            text(world, id, Msg::PlusRegistrySearchPrompt);
            if let Some(s) = world.session_mut(id) {
                s.state = SessionState::Plus(PlusStep::RegistrySearch);
            }
        }
        Some('L') => {
            text(world, id, Msg::PlusRegistryLookupPrompt);
            if let Some(s) = world.session_mut(id) {
                s.state = SessionState::Plus(PlusStep::RegistryLookup);
            }
        }
        Some('X') => super::open(world, id),
        Some('R') if sysop => {
            text(world, id, Msg::PlusRegistryRemovePrompt);
            if let Some(s) = world.session_mut(id) {
                s.state = SessionState::Plus(PlusStep::RegistryRemove);
            }
        }
        Some(_) => {
            text(world, id, Msg::PlusInvalidEntry);
            registry_prompt(world, id);
        }
    }
}

fn show_own_registry(world: &mut World, id: SessionId) {
    if world.session(id).is_some_and(|s| s.registry_loaded) {
        open_own_registry(world, id);
        return;
    }
    // A new character's registry has not been read yet (a reroll or a reused first name):
    // read it first, then open the editor on the answer, so an empty cache cannot
    // overwrite the row the name already has.
    let Some(name) = world
        .session(id)
        .and_then(|s| s.character.as_ref().map(|c| c.firstname.clone()))
    else {
        // no character to key a registry by: answer the key rather than leaving the menu
        // silent
        registry_prompt(world, id);
        return;
    };
    let Some(seq) = world.session_mut(id).map(|s| {
        s.registry_edit_pending = true;
        s.next_registry_load()
    }) else {
        return;
    };
    world
        .outbox
        .push(crate::EngineOutput::RegistryLoad { id, name, seq });
}

fn open_own_registry(world: &mut World, id: SessionId) {
    let draft = world
        .session(id)
        .and_then(|s| s.registry.clone())
        .unwrap_or_default();
    if let Some(s) = world.session_mut(id) {
        s.registry_draft = Some(draft);
        s.registry_field = None;
    }
    text(world, id, Msg::PlusRegistryCurrentSettings);
    display_editor(world, id);
}

/// A `RegistryLoad` answer: cache the row for the current first name, and open an editor
/// that was waiting for it. An answer for a request a newer one, a save, a rename or a
/// deletion has overtaken is ignored, so it cannot overwrite a fresher cache; a late answer
/// for a name the session no longer holds is ignored too.
pub fn on_load(world: &mut World, id: SessionId, name: &str, registry: Option<Registry>, seq: u64) {
    let editing = {
        let Some(s) = world.session_mut(id) else {
            return;
        };
        if s.registry_load_seq != seq {
            return;
        }
        if !s
            .character
            .as_ref()
            .is_some_and(|c| c.firstname.eq_ignore_ascii_case(name))
        {
            return;
        }
        s.registry = registry;
        s.registry_loaded = true;
        std::mem::take(&mut s.registry_edit_pending)
            && s.state == SessionState::Plus(PlusStep::RegistryMenu)
    };
    if editing {
        open_own_registry(world, id);
    }
}

/// A `RegistryLoad` the store could not answer. The cache stays as it was, so a later `E`
/// or lookup reads again instead of treating a failed read as an empty row; an `E` that
/// was waiting is answered and the registry prompt returns. A player who left the registry
/// menu before the answer came is left where they are, as a successful load is, and so is
/// one whose request a newer one has overtaken.
pub fn on_load_failed(world: &mut World, id: SessionId, name: &str, seq: u64) {
    let waiting = {
        let Some(s) = world.session_mut(id) else {
            return;
        };
        if s.registry_load_seq != seq {
            return;
        }
        if !s
            .character
            .as_ref()
            .is_some_and(|c| c.firstname.eq_ignore_ascii_case(name))
        {
            return;
        }
        std::mem::take(&mut s.registry_edit_pending)
            && s.state == SessionState::Plus(PlusStep::RegistryMenu)
    };
    if waiting {
        text(world, id, Msg::StoreReadFailed);
        registry_prompt(world, id);
        if let Some(s) = world.session_mut(id) {
            s.state = SessionState::Plus(PlusStep::RegistryMenu);
        }
    }
}

/// The draft with every field numbered, then the choice prompt.
fn display_editor(world: &mut World, id: SessionId) {
    let Some(draft) = world.session(id).and_then(|s| s.registry_draft.clone()) else {
        return;
    };
    let plus = world.config.plus.clone();
    show_lines(world, id, &draft, true, &plus);
    text(world, id, Msg::PlusRegistryEditPrompt);
    if let Some(s) = world.session_mut(id) {
        s.state = SessionState::Plus(PlusStep::RegistryEdit);
        s.registry_field = None;
    }
}

fn edit_menu(world: &mut World, id: SessionId, line: &str) {
    if line.trim().is_empty() {
        display_editor(world, id);
        return;
    }
    let first = line.trim().chars().next().map(|c| c.to_ascii_uppercase());
    match first {
        Some('X') => {
            save_registry(world, id);
            open(world, id);
        }
        Some('Q') => {
            discard_registry(world, id);
            open(world, id);
        }
        _ => match leading_number(line) {
            Some(field @ 1..=10) => {
                let plus = world.config.plus.clone();
                let prompt = plus
                    .registry_prompts
                    .get(field as usize - 1)
                    .cloned()
                    .unwrap_or_default();
                raw(world, id, &format!("{prompt}{}", plus.registry_colour));
                if let Some(s) = world.session_mut(id) {
                    s.registry_field = Some(field as u8);
                    s.state = SessionState::Plus(PlusStep::RegistryField);
                }
            }
            Some(11) => {
                text(world, id, Msg::PlusRegistryAgePrompt);
                if let Some(s) = world.session_mut(id) {
                    s.registry_field = Some(11);
                    s.state = SessionState::Plus(PlusStep::RegistryField);
                }
            }
            _ => {
                // the stock editor says nothing about a number it does not know: it redraws
                // the settings and the choice, as the plus-registry-invalid-entry capture
                // shows for `99`, `12` and `Z`
                display_editor(world, id);
            }
        },
    }
}

fn field(world: &mut World, id: SessionId, line: &str) {
    let Some(field) = world.session(id).and_then(|s| s.registry_field) else {
        display_editor(world, id);
        return;
    };
    let value = line.trim_end();
    if !value.trim().is_empty()
        && let Some(draft) = world
            .session_mut(id)
            .and_then(|s| s.registry_draft.as_mut())
    {
        if field == 11 {
            let age = leading_number(value).unwrap_or(0);
            draft.age = u16::try_from(age).unwrap_or(u16::MAX);
        } else if (1..=10).contains(&field) {
            let text = if value == "." {
                String::new()
            } else {
                value.chars().take(60).collect()
            };
            draft.lines[field as usize - 1] = text;
        }
    }
    if let Some(s) = world.session_mut(id) {
        s.registry_field = None;
    }
    display_editor(world, id);
}

fn save_registry(world: &mut World, id: SessionId) {
    let Some(firstname) = world
        .session(id)
        .and_then(|s| s.character.as_ref().map(|c| c.firstname.clone()))
    else {
        return;
    };
    let Some(draft) = world.session(id).and_then(|s| s.registry_draft.clone()) else {
        return;
    };
    let record = Registry {
        updated: world.wall,
        ..draft
    };
    world.outbox.push(crate::EngineOutput::Persist(
        crate::event_loop::PersistRequest::Registry {
            firstname,
            record: Box::new(record.clone()),
        },
    ));
    if let Some(s) = world.session_mut(id) {
        s.registry = Some(record);
        s.registry_loaded = true;
        s.invalidate_registry_load();
        s.registry_draft = None;
        s.registry_field = None;
    }
}

fn discard_registry(world: &mut World, id: SessionId) {
    if let Some(s) = world.session_mut(id) {
        s.registry_draft = None;
        s.registry_field = None;
    }
}

fn lookup(world: &mut World, id: SessionId, line: &str) {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("x") {
        open(world, id);
        return;
    }
    let name = line.split_whitespace().next().unwrap_or("").to_string();
    world.outbox.push(crate::EngineOutput::RegistryLookup {
        id,
        name,
        command: false,
    });
}

fn remove(world: &mut World, id: SessionId, line: &str) {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("x") {
        open(world, id);
        return;
    }
    let name = line.split_whitespace().next().unwrap_or("").to_string();
    world.outbox.push(crate::EngineOutput::Persist(
        crate::event_loop::PersistRequest::DeleteRegistry {
            firstname: name.clone(),
        },
    ));
    clear_online_registry(world, &name);
    text(world, id, Msg::PlusRemovedRegistry { name: name.clone() });
    registry_prompt(world, id);
    if let Some(s) = world.session_mut(id) {
        s.state = SessionState::Plus(PlusStep::RegistryMenu);
    }
}

fn search(world: &mut World, id: SessionId, line: &str) {
    let from = line
        .split_whitespace()
        .next()
        .and_then(|w| w.chars().next())
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or('A');
    begin_listing(world, id, from);
}

fn begin_listing(world: &mut World, id: SessionId, from: char) {
    if let Some(s) = world.session_mut(id) {
        s.state = SessionState::Plus(PlusStep::RegistryListing);
        s.registry_empty_reported = false;
    }
    world
        .outbox
        .push(crate::EngineOutput::RegistryListing { id, from });
}

/// The search names arrived: the hint, every name, the count and the prompt, in one burst, as
/// the plus-registry-stop-early capture shows (the stock listing has no stop to wait for).
pub fn on_listing(world: &mut World, id: SessionId, names: Vec<String>) {
    if !world
        .session(id)
        .is_some_and(|s| s.state == SessionState::Plus(PlusStep::RegistryListing))
    {
        return;
    }
    if names.is_empty() {
        text(world, id, Msg::PlusNoRegistries);
        registry_prompt(world, id);
        if let Some(s) = world.session_mut(id) {
            s.registry_empty_reported = true;
        }
        return;
    }
    text(world, id, Msg::PlusListStop);
    for name in &names {
        raw(world, id, &format!("{name}\r"));
    }
    text(
        world,
        id,
        Msg::PlusRegistriesFound {
            count: i64::try_from(names.len()).unwrap_or(i64::MAX),
        },
    );
    registry_prompt(world, id);
    if let Some(s) = world.session_mut(id) {
        s.registry_empty_reported = false;
        s.state = SessionState::Plus(PlusStep::RegistryMenu);
    }
}

/// A lookup's answer: the card, then the lookup prompt (or the game prompt for `MUDREG`).
pub fn on_lookup(
    world: &mut World,
    id: SessionId,
    name: &str,
    found: Option<(Character, Option<Registry>)>,
    command: bool,
) {
    if !command
        && !world
            .session(id)
            .is_some_and(|s| s.state == SessionState::Plus(PlusStep::RegistryLookup))
    {
        return;
    }
    // An online character answers from its live record. Its cached registry wins only when
    // it was loaded for this name; a new character whose row has not been read yet takes
    // the store's registry instead of shadowing it with an empty cache.
    let found = match online_card(world, name) {
        Some((character, cached, loaded)) => {
            let registry = if loaded {
                cached
            } else {
                found.and_then(|(_, registry)| registry).or(cached)
            };
            Some((character, registry))
        }
        None => found,
    };
    match found {
        Some((character, registry)) => show_card(world, id, &character, registry.as_ref()),
        None => text(world, id, Msg::PlusUserNotFound),
    }
    if command {
        if let Some(s) = world.session_mut(id) {
            s.push_prompt();
        }
    } else {
        text(world, id, Msg::PlusRegistryLookupPrompt);
        if let Some(s) = world.session_mut(id) {
            s.state = SessionState::Plus(PlusStep::RegistryLookup);
        }
    }
}

fn show_card(world: &mut World, id: SessionId, plr: &Character, registry: Option<&Registry>) {
    let plus = world.config.plus.clone();
    let age = registry
        .map(|r| r.age)
        .filter(|age| *age != 0)
        .unwrap_or_else(|| default_age(&plus, plr));
    let race = world
        .races
        .get(&plr.race)
        .map(|r| r.name.as_str())
        .unwrap_or("");
    let gang = if plr.gang.is_empty() {
        "None"
    } else {
        plr.gang.as_str()
    };
    text(
        world,
        id,
        Msg::RegistryCard {
            first: plr.firstname.clone(),
            last: plr.lastname.clone(),
            race: pad15(race),
            title: plr.title.clone(),
            sex: pad15(if plr.sex == b'M' { "Male" } else { "Female" }),
            age,
            hair_colour: pad15(hair_colour_name(plr.haircol)),
            reputation: reputation(world, plr).to_string(),
            hair_length: pad15(hair_length_name(plr.hairlen)),
            gang: gang.to_string(),
            eye_colour: pad15(eye_colour_name(plr.eyecol)),
        },
    );
    if let Some(registry) = registry {
        show_lines(world, id, registry, false, &plus);
    }
}

/// The ten custom lines (only the non-empty ones when viewing), then the age when editing.
fn show_lines(
    world: &mut World,
    id: SessionId,
    registry: &Registry,
    editing: bool,
    plus: &PlusConfig,
) {
    for (i, line) in registry.lines.iter().enumerate() {
        if !editing && line.is_empty() {
            continue;
        }
        let label = plus.registry_labels.get(i).map_or("", String::as_str);
        let mut out = String::new();
        if editing {
            out.push_str(&format!("\x1b[0;37m{:>2}->", i + 1));
        }
        out.push_str(label);
        out.push_str(&plus.registry_colour);
        out.push_str(line);
        out.push('\r');
        raw(world, id, &out);
    }
    if editing {
        raw(world, id, "\x1b[0;37m11->");
        text(world, id, Msg::PlusRegistryAgeLabel);
        if registry.age == 0 {
            text(world, id, Msg::PlusRegistryDefaultAge);
        } else {
            raw(
                world,
                id,
                &format!("{}{}\r", plus.registry_colour, registry.age),
            );
        }
    }
}

fn default_age(plus: &PlusConfig, plr: &Character) -> u16 {
    let years = plr.lifemins / plus.min_year.max(1);
    u16::try_from(years.saturating_add(plus.start_age)).unwrap_or(u16::MAX)
}

/// Cut at 15 characters, then pad with blanks.
fn pad15(text: &str) -> String {
    let mut out: String = text.chars().take(15).collect();
    let len = out.chars().count();
    out.extend(std::iter::repeat_n(' ', 15 - len));
    out
}

/// The number a field answer starts with.
fn leading_number(text: &str) -> Option<u32> {
    let digits: String = text
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

fn online_card(world: &World, name: &str) -> Option<(Character, Option<Registry>, bool)> {
    world.sessions.values().find_map(|s| {
        let character = s.character.as_ref()?;
        character
            .firstname
            .eq_ignore_ascii_case(name)
            .then(|| (character.clone(), s.registry.clone(), s.registry_loaded))
    })
}

fn clear_online_registry(world: &mut World, name: &str) {
    for s in world.sessions.values_mut() {
        if s.character
            .as_ref()
            .is_some_and(|c| c.firstname.eq_ignore_ascii_case(name))
        {
            s.registry = None;
            // The row is gone, so the empty cache is the current answer, not "not loaded".
            s.registry_loaded = true;
            // A read that was already under way holds the row the sysop just removed.
            s.invalidate_registry_load();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fixed_width_fields_are_cut_and_padded() {
        assert_eq!(pad15("Human"), "Human          ");
        assert_eq!(pad15(""), "               ");
        assert_eq!(pad15("123456789012345678"), "123456789012345");
    }

    #[test]
    fn a_field_answer_takes_its_leading_number() {
        assert_eq!(leading_number("3"), Some(3));
        assert_eq!(leading_number("11 words"), Some(11));
        assert_eq!(leading_number("nope"), None);
    }

    #[test]
    fn the_default_age_is_minutes_over_the_year_plus_the_start() {
        let plus = PlusConfig::default();
        let mut character = crate::player_session::clear_player();
        assert_eq!(default_age(&plus, &character), 17);
        character.lifemins = 2_500;
        assert_eq!(default_age(&plus, &character), 19);
    }
}
