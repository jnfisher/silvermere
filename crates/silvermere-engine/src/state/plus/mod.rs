//! MajorMUD Plus, the official add-on: the `*` menu, player-written character descriptions,
//! character registries and the sysop's description tools.
//!
//! The long screens are the add-on's package text. The short menu lines and prompts are the
//! catalogue's. The state is [`SessionState::Plus`], with the add-on's own steps, so none of
//! the stock 1.11p substates is reused.

pub mod editor;
pub mod registry;
pub mod sysop;

use silvermere_text::Msg;
use silvermere_text::cp437;
use silvermere_text::prompt::prompt_text;
use silvermere_text::render::finish;
use silvermere_text::strip::strip_ansi_str;

use silvermere_types::enums::{PlusStep, SessionState};
use silvermere_types::ids::SessionId;
use silvermere_types::records::Description;

use crate::state::login::show_menu;
use crate::state::{Input, Outcome};
use crate::world::World;

/// The NT build's version line, as the add-on's menu prints it.
pub const BUILDVER: &str = "1.0e-WG3NT (Feb 17 2005 11:12:51)";

fn push(world: &mut World, id: SessionId, msg: Msg) {
    if let Some(s) = world.session_mut(id) {
        s.output.push(msg);
    }
}

fn push_prompt_text(world: &mut World, id: SessionId, key: &str) {
    let bytes = finish(&cp437::encode(prompt_text(key)), None);
    if let Some(s) = world.session_mut(id) {
        s.output.push_raw(bytes);
    }
}

/// The Plus main menu, with the life and sysop lines the settings allow.
pub fn open(world: &mut World, id: SessionId) {
    let plus = world.config.plus.clone();
    let sysop = world.session(id).is_some_and(|s| s.flags.sysop);
    push(
        world,
        id,
        Msg::PlusMainMenu {
            version: BUILDVER.to_string(),
        },
    );
    if plus.buy_life {
        push_prompt_text(world, id, "plus_life_option");
    }
    if sysop {
        push_prompt_text(world, id, "plus_sysop_option");
    }
    push_prompt_text(world, id, "plus_menu_prompt");
    if let Some(s) = world.session_mut(id) {
        s.state = SessionState::Plus(PlusStep::MainMenu);
    }
}

/// One line in a Plus state.
pub fn on_line(world: &mut World, input: Input<'_>) -> Outcome {
    let id = input.id;
    let Some(step) = world.session(id).and_then(|s| match s.state {
        SessionState::Plus(step) => Some(step),
        _ => None,
    }) else {
        return Outcome::Continue;
    };
    match step {
        PlusStep::MainMenu => main_menu(world, id, input.line),
        PlusStep::DescriptionMenu => description_menu(world, id, input.line),
        PlusStep::DescriptionConfirm => description_confirm(world, id, input.line),
        PlusStep::LifeConfirm => life_confirm(world, id, input.line),
        PlusStep::DescriptionEditor => return editor::on_line(world, input),
        PlusStep::SysopMenu
        | PlusStep::SysopView
        | PlusStep::SysopDelete
        | PlusStep::SysopApprove
        | PlusStep::SysopList => sysop::on_line(world, input, step),
        PlusStep::RegistryMenu
        | PlusStep::RegistryLookup
        | PlusStep::RegistryEdit
        | PlusStep::RegistryField
        | PlusStep::RegistrySearch
        | PlusStep::RegistryListing
        | PlusStep::RegistryRemove => registry::on_line(world, input, step),
        _ => open(world, id),
    }
    Outcome::Continue
}

fn main_menu(world: &mut World, id: SessionId, line: &str) {
    let first = line
        .split_whitespace()
        .next()
        .and_then(|w| w.chars().next())
        .map(|c| c.to_ascii_uppercase());
    let sysop = world.session(id).is_some_and(|s| s.flags.sysop);
    match first {
        None => open(world, id),
        Some('D') => enter_desc_menu(world, id),
        Some('R') => registry::open(world, id),
        Some('I') => {
            push(world, id, Msg::PlusInfo);
            push_prompt_text(world, id, "plus_menu_prompt");
        }
        Some('X') => {
            if let Some(s) = world.session_mut(id) {
                s.state = SessionState::MainMenu;
            }
            show_menu(world, id);
        }
        Some('A') => {
            if sysop {
                push(world, id, Msg::PlusNotImplemented);
            } else {
                open(world, id);
            }
        }
        Some('S') => {
            if sysop {
                sysop::open(world, id);
            } else {
                open(world, id);
            }
        }
        Some('L') => {
            if world.config.plus.buy_life {
                start_life(world, id);
            } else {
                push(world, id, Msg::PlusInvalidEntry);
                push_prompt_text(world, id, "plus_menu_prompt");
            }
        }
        Some(_) => {
            push(world, id, Msg::PlusInvalidEntry);
            push_prompt_text(world, id, "plus_menu_prompt");
        }
    }
}

/// The description menu with the stored text.
pub fn enter_desc_menu(world: &mut World, id: SessionId) {
    if let Some(s) = world.session_mut(id) {
        s.desc_charge = 0;
    }
    let desc = world.session(id).and_then(|s| s.description.clone());
    show_desc_text(
        world,
        id,
        desc.as_ref().map(|d| display_text(&d.text)),
        desc.as_ref().is_some_and(|d| d.approved),
    );
}

fn display_text(text: &str) -> String {
    text.replace('\n', "\r")
}

/// The description menu with a given text and approval; `approved` false adds the warning.
fn show_desc_text(world: &mut World, id: SessionId, text: Option<String>, approved: bool) {
    let text = text.unwrap_or_else(|| "<None>".to_string());
    push(world, id, Msg::PlusCharDesc { description: text });
    if !approved {
        push(world, id, Msg::PlusNotApproved);
    }
    push_prompt_text(world, id, "plus_menu_prompt");
    if let Some(s) = world.session_mut(id) {
        s.state = SessionState::Plus(PlusStep::DescriptionMenu);
    }
}

/// An invalid entry in the description menu: no warning when there is no record.
fn show_desc_invalid(world: &mut World, id: SessionId) {
    let desc = world.session(id).and_then(|s| s.description.clone());
    let text = desc.as_ref().map(|d| display_text(&d.text));
    let warning = desc.as_ref().is_some_and(|d| !d.approved);
    let text = text.unwrap_or_else(|| "<None>".to_string());
    push(world, id, Msg::PlusCharDesc { description: text });
    if warning {
        push(world, id, Msg::PlusNotApproved);
    }
    push_prompt_text(world, id, "plus_menu_prompt");
    if let Some(s) = world.session_mut(id) {
        s.state = SessionState::Plus(PlusStep::DescriptionMenu);
    }
}

fn description_menu(world: &mut World, id: SessionId, line: &str) {
    let first = line
        .split_whitespace()
        .next()
        .and_then(|w| w.chars().next())
        .map(|c| c.to_ascii_uppercase());
    match first {
        None => enter_desc_menu(world, id),
        Some('D') => {
            let plus = world.config.plus.clone();
            let desc = world.session(id).and_then(|s| s.description.clone());
            // an unapproved text that was already paid for is not charged again
            let free = plus.need_approval && desc.as_ref().is_some_and(|d| !d.approved);
            let charge = if plus.desc_copper != 0 && !free {
                plus.desc_copper
            } else {
                0
            };
            if let Some(s) = world.session_mut(id) {
                s.desc_charge = charge;
            }
            if charge != 0 {
                push(
                    world,
                    id,
                    Msg::PlusDescCostConfirm {
                        copper: i64::from(charge),
                    },
                );
                if let Some(s) = world.session_mut(id) {
                    s.state = SessionState::Plus(PlusStep::DescriptionConfirm);
                }
            } else {
                open_editor(world, id);
            }
        }
        Some('A') => {
            push(world, id, Msg::PlusAboutDesc);
            push_prompt_text(world, id, "plus_menu_prompt");
        }
        Some('X') => open(world, id),
        Some(_) => show_desc_invalid(world, id),
    }
}

/// A case-insensitive word prefix of `yes`: `Y`, `Ye` and `Yes` all continue.
fn is_yes(line: &str) -> bool {
    let word = line
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    !word.is_empty() && "yes".starts_with(&word)
}

fn description_confirm(world: &mut World, id: SessionId, line: &str) {
    if is_yes(line) {
        open_editor(world, id);
    } else {
        enter_desc_menu(world, id);
    }
}

/// The price and confirmation for an additional life. The price is fixed here, so the amount
/// shown is the amount charged.
fn start_life(world: &mut World, id: SessionId) {
    let price = world.config.plus.life_copper;
    push(
        world,
        id,
        Msg::PlusLifeConfirm {
            copper: i64::from(price),
        },
    );
    if let Some(s) = world.session_mut(id) {
        s.life_price = price;
        s.state = SessionState::Plus(PlusStep::LifeConfirm);
    }
}

fn life_confirm(world: &mut World, id: SessionId, line: &str) {
    if is_yes(line) {
        purchase_life(world, id);
    } else {
        if let Some(s) = world.session_mut(id) {
            s.life_price = 0;
        }
        open(world, id);
    }
}

enum LifePurchase {
    NoCharacter,
    AtCap,
    NoCopper,
    Bought,
}

/// The stock order: no character, the life cap, then the copper, and only after a yes.
fn purchase_life(world: &mut World, id: SessionId) {
    let price = world.session(id).map_or(0, |s| s.life_price);
    let outcome = match world.session_mut(id).and_then(|s| s.character.as_mut()) {
        None => LifePurchase::NoCharacter,
        Some(c) if c.lives >= crate::player::MAXLIVES => LifePurchase::AtCap,
        Some(c) if c.coins.copper < price => LifePurchase::NoCopper,
        Some(c) => {
            c.coins.copper -= price;
            c.lives += 1;
            LifePurchase::Bought
        }
    };
    match outcome {
        LifePurchase::NoCharacter => push(world, id, Msg::PlusLifeNoCharacter),
        LifePurchase::AtCap => push(world, id, Msg::PlusLifeNoMore),
        LifePurchase::NoCopper => push(world, id, Msg::PlusLifeNoCopper),
        LifePurchase::Bought => {
            push(world, id, Msg::PlusLifeSuccess);
            crate::player::save::save_at(world, id, crate::player::save::SavePoint::AddonWealth);
        }
    }
    // A yes answers and prompts again; only the `N` decline repaints the menu. The
    // plus-life and plus-life-purchase captures show the answer followed by `[MUDENT]: `
    // and no menu, while plus-life's decline redraws it.
    if let Some(s) = world.session_mut(id) {
        s.state = SessionState::Plus(PlusStep::MainMenu);
    }
    push_prompt_text(world, id, "plus_menu_prompt");
}

fn open_editor(world: &mut World, id: SessionId) {
    let text = world
        .session(id)
        .and_then(|s| s.description.as_ref())
        .map_or_else(String::new, |d| d.text.clone());
    let full_screen = world.session(id).is_some_and(|s| {
        crate::state::newchar::form::fits(
            &s.caps,
            s.gmcp
                .as_ref()
                .is_some_and(crate::gmcp::Gmcp::scrolling_client),
        )
    });
    editor::open(world, id, &text, full_screen);
}

/// Strips ANSI and C0 controls, keeps line structure, and refuses text outside CP437.
fn clean_description(text: &str) -> Result<String, ()> {
    let mut out = String::new();
    for line in text.split('\n') {
        let line = strip_ansi_str(line);
        for c in line.chars() {
            if c.is_control() {
                continue;
            }
            if cp437::encode_char(c).is_none() {
                return Err(());
            }
            out.push(c);
        }
        out.push('\n');
    }
    out.pop();
    while out.ends_with([' ', '\n']) {
        out.pop();
    }
    Ok(out)
}

/// Saves the editor's text: charges first, then stores, or deletes when it is empty.
pub fn save_description(world: &mut World, id: SessionId, raw: &str) {
    let Ok(text) = clean_description(raw) else {
        push(world, id, Msg::PlusDescBadCharacters);
        enter_desc_menu(world, id);
        return;
    };
    let plus = world.config.plus.clone();
    let Some(account) = world
        .session(id)
        .and_then(|s| s.account.as_ref().map(|a| a.id))
    else {
        return;
    };
    // the charge was fixed and confirmed when the editor opened
    let cost = world.session(id).map_or(0, |s| s.desc_charge);
    if cost != 0 {
        let paid = world
            .session_mut(id)
            .and_then(|s| s.character.as_mut())
            .is_some_and(|c| {
                if c.coins.copper < cost {
                    false
                } else {
                    c.coins.copper -= cost;
                    true
                }
            });
        if !paid {
            if let Some(s) = world.session_mut(id) {
                s.desc_charge = 0;
            }
            push(world, id, Msg::PlusDescNoCopper);
            show_desc_text(world, id, Some(display_text(&text)), false);
            return;
        }
        crate::player::save::save_at(world, id, crate::player::save::SavePoint::AddonWealth);
    }
    // An empty save clears the row instead of storing an empty one, so the description
    // menu keeps saying `<None>` and a sysop's approval list has nothing to approve.
    if text.is_empty() {
        if let Some(s) = world.session_mut(id) {
            s.description = None;
        }
        world.outbox.push(crate::EngineOutput::Persist(
            crate::event_loop::PersistRequest::DeleteDescription { account },
        ));
        enter_desc_menu(world, id);
        return;
    }
    let record = Description {
        text,
        approved: !plus.need_approval,
        updated: world.wall,
    };
    if !record.approved {
        let character = world
            .session(id)
            .and_then(|s| s.character.as_ref())
            .map(|c| c.firstname.clone())
            .unwrap_or_default();
        tracing::info!(
            account = account.0,
            character,
            "MajorMUD Plus description awaits approval"
        );
    }
    if let Some(s) = world.session_mut(id) {
        s.description = Some(record.clone());
    }
    world.outbox.push(crate::EngineOutput::Persist(
        crate::event_loop::PersistRequest::Description {
            account,
            record: Box::new(record),
        },
    ));
    enter_desc_menu(world, id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_tidied_and_controls_go() {
        assert_eq!(
            clean_description("one  \n\x1b[31mtwo\x1b[0m\x07\n\n").unwrap(),
            "one  \ntwo"
        );
        assert_eq!(clean_description("   \n \n").unwrap(), "");
    }

    #[test]
    fn a_character_outside_cp437_is_refused() {
        assert!(clean_description("fine").is_ok());
        assert!(clean_description("snowman \u{2603}").is_err());
    }
}
