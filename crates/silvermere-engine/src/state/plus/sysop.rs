//! The sysop's MajorMUD Plus tools: view, delete, approve and list descriptions. The target
//! is an account user-id, so the work is offline-capable; the store answers a lookup or the
//! unapproved list, and a write goes back through persistence.

use silvermere_text::{Msg, cp437};

use silvermere_types::enums::{PlusStep, SessionState};
use silvermere_types::ids::{AccountId, SessionId};
use silvermere_types::records::Description;

use crate::state::Input;
use crate::world::World;

fn prompt(world: &mut World, id: SessionId) {
    super::push_prompt_text(world, id, "plus_menu_prompt");
}

fn text(world: &mut World, id: SessionId, msg: Msg) {
    super::push(world, id, msg);
}

fn raw(world: &mut World, id: SessionId, text: &str) {
    let bytes = silvermere_text::render::finish(&cp437::encode(text), None);
    if let Some(s) = world.session_mut(id) {
        s.output.push_raw(bytes);
    }
}

pub fn open(world: &mut World, id: SessionId) {
    text(world, id, Msg::PlusSysopMenu);
    prompt(world, id);
    if let Some(s) = world.session_mut(id) {
        s.state = SessionState::Plus(PlusStep::SysopMenu);
    }
}

/// One line in a sysop step.
pub fn on_line(world: &mut World, input: Input<'_>, step: PlusStep) {
    let id = input.id;
    match step {
        PlusStep::SysopMenu => menu(world, id, input.line),
        PlusStep::SysopView => ask(
            world,
            id,
            input.line,
            PlusStep::SysopView,
            Msg::PlusViewDescPrompt,
        ),
        PlusStep::SysopDelete => ask(
            world,
            id,
            input.line,
            PlusStep::SysopDelete,
            Msg::PlusDeleteDescPrompt,
        ),
        PlusStep::SysopApprove => {
            if input.line.trim().is_empty() {
                text(world, id, Msg::PlusApproveDescReprompt);
                return;
            }
            request(world, id, input.line, PlusStep::SysopApprove);
        }
        PlusStep::SysopList => {
            // the answer is still on its way; the listing itself arrives in one burst
        }
        _ => open(world, id),
    }
}

fn menu(world: &mut World, id: SessionId, line: &str) {
    let first = line
        .split_whitespace()
        .next()
        .and_then(|w| w.chars().next())
        .map(|c| c.to_ascii_uppercase());
    match first {
        None => open(world, id),
        Some('X') => super::open(world, id),
        Some('V') => {
            text(world, id, Msg::PlusViewDescPrompt);
            if let Some(s) = world.session_mut(id) {
                s.state = SessionState::Plus(PlusStep::SysopView);
            }
        }
        Some('D') => {
            text(world, id, Msg::PlusDeleteDescPrompt);
            if let Some(s) = world.session_mut(id) {
                s.state = SessionState::Plus(PlusStep::SysopDelete);
            }
        }
        Some('A') => {
            text(world, id, Msg::PlusApproveDescPrompt);
            if let Some(s) = world.session_mut(id) {
                s.state = SessionState::Plus(PlusStep::SysopApprove);
            }
        }
        Some('L') => begin_listing(world, id),
        Some(_) => open(world, id),
    }
}

fn ask(world: &mut World, id: SessionId, line: &str, step: PlusStep, prompt: Msg) {
    if line.trim().is_empty() {
        text(world, id, prompt);
        return;
    }
    request(world, id, line, step);
}

fn request(world: &mut World, id: SessionId, name: &str, step: PlusStep) {
    let name = name.trim().to_string();
    if let Some(s) = world.session_mut(id) {
        s.state = SessionState::Plus(step);
    }
    world
        .outbox
        .push(crate::EngineOutput::DescriptionLookup { id, name });
}

fn begin_listing(world: &mut World, id: SessionId) {
    if let Some(s) = world.session_mut(id) {
        s.state = SessionState::Plus(PlusStep::SysopList);
    }
    world
        .outbox
        .push(crate::EngineOutput::DescriptionListing { id });
}

/// A lookup's answer: view, delete or approve according to the step the sysop is in.
pub fn on_description_lookup(
    world: &mut World,
    id: SessionId,
    name: &str,
    found: Option<(AccountId, Description)>,
) {
    let Some(step) = world.session(id).and_then(|s| match s.state {
        SessionState::Plus(step) => Some(step),
        _ => None,
    }) else {
        return;
    };
    match step {
        PlusStep::SysopView => {
            if let Some((_, desc)) = &found {
                raw(world, id, &super::display_text(&desc.text));
                raw(world, id, "\r");
                if !desc.approved {
                    text(world, id, Msg::PlusDescNotValidated);
                }
            } else {
                text(world, id, Msg::PlusNoDescription);
            }
        }
        PlusStep::SysopDelete => {
            if let Some((account, desc)) = found {
                text(
                    world,
                    id,
                    Msg::PlusDeletingDesc {
                        name: name.to_string(),
                    },
                );
                raw(world, id, &super::display_text(&desc.text));
                raw(world, id, "\r");
                world.outbox.push(crate::EngineOutput::Persist(
                    crate::event_loop::PersistRequest::DeleteDescription { account },
                ));
                update_online(world, account, &None);
            } else {
                text(world, id, Msg::PlusNoDescForUser);
            }
        }
        PlusStep::SysopApprove => {
            if let Some((account, desc)) = found {
                let approved = Description {
                    approved: true,
                    updated: world.wall,
                    ..desc
                };
                world.outbox.push(crate::EngineOutput::Persist(
                    crate::event_loop::PersistRequest::Description {
                        account,
                        record: Box::new(approved.clone()),
                    },
                ));
                update_online(world, account, &Some(approved));
            }
            text(world, id, Msg::PlusDone);
        }
        _ => {}
    }
    prompt(world, id);
    if let Some(s) = world.session_mut(id) {
        s.state = SessionState::Plus(PlusStep::SysopMenu);
    }
}

/// The unapproved list arrived: the hint, every user-id, the count and the prompt, in one
/// burst, as the plus-describe-approval capture shows. An answer that reaches a session which
/// has left the listing step, or has gone, is dropped.
pub fn on_description_listing(world: &mut World, id: SessionId, names: Vec<String>) {
    let still_listing = world
        .session(id)
        .is_some_and(|s| s.state == SessionState::Plus(PlusStep::SysopList));
    if !still_listing {
        return;
    }
    text(world, id, Msg::PlusListStop);
    if names.is_empty() {
        text(world, id, Msg::PlusNoDescriptions);
        prompt(world, id);
        if let Some(s) = world.session_mut(id) {
            s.state = SessionState::Plus(PlusStep::SysopMenu);
        }
        return;
    }
    for name in &names {
        raw(world, id, &format!("{name}\r"));
    }
    text(
        world,
        id,
        Msg::PlusDescriptionsFound {
            count: i64::try_from(names.len()).unwrap_or(i64::MAX),
        },
    );
    prompt(world, id);
    if let Some(s) = world.session_mut(id) {
        s.state = SessionState::Plus(PlusStep::SysopMenu);
    }
}

fn update_online(world: &mut World, account: AccountId, record: &Option<Description>) {
    for s in world.sessions.values_mut() {
        if s.account.as_ref().is_some_and(|a| a.id == account) {
            s.description = record.clone();
        }
    }
}
