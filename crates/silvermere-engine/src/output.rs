//! `OutputBatch`: what one session will receive at the end of the current event.
//!
//! A player receives an event's messages in the order the handler produced them. The
//! engine never writes to sockets: a handler appends
//! messages here, `tell_*` appends to other sessions' batches, and the event loop renders
//! each touched batch with `silvermere-text` and sends it as one write.

use silvermere_text::colour::{Palette, tell_colour};
use silvermere_text::{Msg, render};
use silvermere_types::ids::SessionId;

use crate::tell::PromptState;
use crate::world::World;

/// One queued item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// A catalogue message, with the `tell_*` colour row (by sound and the listener's
    /// palette) sent before it, or none.
    Msg {
        msg: Box<Msg>,
        /// The row as a `clrtbl` index; `None` is `TELL_NOCOLOR`.
        colour: Option<u8>,
    },
    /// Bytes already rendered (a banner, a menu, the login dialogue's lines).
    Raw(Vec<u8>),
    /// The listener's prompt (the prompt before the send), with the state it was
    /// queued with, so each prompt shows the hit points of its own line, as the original's
    /// prompts do. `None` for a session without a
    /// character (an empty prompt).
    Prompt(Option<Box<PromptState>>),
}

/// The batch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutputBatch {
    items: Vec<Item>,
    /// Append the session's own prompt after everything else at flush time.
    pub reprompt: bool,
    /// The prompts sent together with the item before them, as one message (a
    /// `tell_room` with its prompt), by index into `items`.
    joined: Vec<usize>,
}

impl OutputBatch {
    /// Appends a message with no colour prefix.
    pub fn push(&mut self, msg: Msg) {
        self.items.push(Item::Msg {
            msg: Box::new(msg),
            colour: None,
        });
    }

    /// Appends a message preceded by `clrtbl[row][palette]` (`None`: no prefix).
    pub fn push_coloured(&mut self, msg: Msg, colour: Option<u8>) {
        self.items.push(Item::Msg {
            msg: Box::new(msg),
            colour,
        });
    }

    /// Appends bytes that are already rendered.
    pub fn push_raw(&mut self, bytes: impl Into<Vec<u8>>) {
        self.items.push(Item::Raw(bytes.into()));
    }

    /// Appends a prompt captured by [`PromptState::capture`]; handlers call
    /// [`PlayerSession::push_prompt`](crate::player_session::PlayerSession::push_prompt).
    pub fn push_prompt(&mut self, state: Option<PromptState>) {
        self.items.push(Item::Prompt(state.map(Box::new)));
    }

    /// Keeps the first `len` items (clearing back to a mark); captured prompts stay as
    /// they were queued.
    pub fn truncate(&mut self, len: usize) {
        self.items.truncate(len);
        self.joined.retain(|&i| i < len);
    }

    /// Drops everything queued.
    pub fn clear(&mut self) {
        self.items.clear();
        self.joined.clear();
        self.reprompt = false;
    }

    /// Whether the last item queued is a prompt: text sent now would follow it on its line.
    pub fn ends_with_prompt(&self) -> bool {
        matches!(self.items.last(), Some(Item::Prompt(_)))
    }

    /// Appends a prompt sent as one message with the item before it.
    pub fn push_joined_prompt(&mut self, state: Option<PromptState>) {
        self.joined.push(self.items.len());
        self.push_prompt(state);
    }

    /// The attack interrupt's clear (the line's `btuclo`): every prompt ends its message
    /// with a mark that the clear keeps, so what is kept runs from the message of the first
    /// prompt to the last prompt; the rest goes.
    pub fn interrupt_clear(&mut self) {
        self.reprompt = false;
        let mut prompts = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| matches!(i, Item::Prompt(_)))
            .map(|(n, _)| n);
        let Some(first) = prompts.next() else {
            self.clear();
            return;
        };
        let last = prompts.next_back().unwrap_or(first);
        let start = if first > 0 && self.joined.contains(&first) {
            first - 1
        } else {
            first
        };
        self.items.truncate(last + 1);
        self.items.drain(..start);
        self.joined = self
            .joined
            .iter()
            .filter(|&&i| i >= start && i <= last)
            .map(|&i| i - start)
            .collect();
    }

    /// Drops the last item when it is `msg` with no colour. `true` when dropped.
    pub fn discard_last(&mut self, msg: &Msg) -> bool {
        let last = matches!(
            self.items.last(),
            Some(Item::Msg { msg: m, colour: None }) if m.as_ref() == msg
        );
        if last {
            self.items.pop();
        }
        last
    }

    /// Nothing queued and no re-prompt wanted.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && !self.reprompt
    }

    /// The queued items.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Takes the queued items, leaving the batch empty.
    pub fn take(&mut self) -> (Vec<Item>, bool) {
        let reprompt = std::mem::take(&mut self.reprompt);
        self.joined.clear();
        (std::mem::take(&mut self.items), reprompt)
    }

    /// Renders the batch as the bytes one write carries: each message through
    /// `silvermere-text` in `palette`, its colour prefix first, and each queued prompt as
    /// it was captured (the session's palette and class record from `world`); the
    /// session's prompt now once more at the end when `reprompt` is set.
    pub fn render_in(&self, world: &World, id: SessionId, palette: Palette) -> Vec<u8> {
        let mut out = Vec::new();
        render_items(&mut out, &self.items, palette, PromptText::Captured(world));
        if self.reprompt {
            out.extend_from_slice(&crate::tell::prompt_bytes(world, id));
        }
        out
    }

    /// Renders the batch with `marker` standing for every prompt (queued or `reprompt`):
    /// for tests that pin the order of the lines rather than the prompt text.
    pub fn render(&self, palette: Palette, marker: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        render_items(&mut out, &self.items, palette, PromptText::Marker(marker));
        if self.reprompt {
            out.extend_from_slice(marker);
        }
        out
    }
}

/// How [`render_items`] writes a queued prompt.
#[derive(Debug, Clone, Copy)]
pub enum PromptText<'a> {
    /// As captured when it was queued; `world` supplies the class record.
    Captured(&'a World),
    /// These bytes for every prompt.
    Marker(&'a [u8]),
}

/// Renders `items` into `out` (see [`OutputBatch::render_in`]).
pub fn render_items(out: &mut Vec<u8>, items: &[Item], palette: Palette, prompt: PromptText<'_>) {
    for item in items {
        match item {
            Item::Msg { msg, colour } => {
                if let Some(row) = colour {
                    out.extend_from_slice(tell_colour(*row, palette));
                }
                out.extend_from_slice(&render(msg.as_ref(), palette).bytes);
            }
            Item::Raw(bytes) => out.extend_from_slice(bytes),
            Item::Prompt(state) => match prompt {
                PromptText::Captured(world) => {
                    if let Some(state) = state {
                        out.extend_from_slice(&state.render(world));
                    }
                }
                PromptText::Marker(marker) => out.extend_from_slice(marker),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A flush forgets which prompts were joined to their lines: the interrupt's clear of
    // the next batch keeps a plain prompt alone, not the line before it
    #[test]
    fn a_flush_forgets_the_joined_prompts() {
        let mut b = OutputBatch::default();
        b.push(Msg::CmdNormal);
        b.push_joined_prompt(None);
        let (items, _) = b.take();
        assert_eq!(items.len(), 2);
        b.push(Msg::CmdNormal);
        b.push_prompt(None);
        b.interrupt_clear();
        assert_eq!(b.items().len(), 1);
        assert!(matches!(b.items()[0], Item::Prompt(_)));
    }

    // A prompt joined to its line keeps the line through the interrupt's clear
    #[test]
    fn the_interrupt_keeps_a_joined_line() {
        let mut b = OutputBatch::default();
        b.push(Msg::CmdNormal);
        b.push(Msg::CmdNormal);
        b.push_joined_prompt(None);
        b.interrupt_clear();
        assert_eq!(b.items().len(), 2);
    }
}
