//! The MajorMUD Plus description editor: a `desclen` by 80 buffer full screen on an ANSI
//! terminal of at least 80x23, else line by line.
//!
//! Ctrl-G saves, Ctrl-O aborts; Escape aborts once it is not the start of a cursor or
//! function-key sequence. The buffer is fixed-width text, padded with blanks, and only the
//! final save trims its end and strips control bytes.

use silvermere_fsd::Ain;
use silvermere_fsd::key::{BS, CR, CRSRDN, CRSRLF, CRSRRT, CRSRUP, CTRL_G, CTRL_O, DEL, END, HOME};
use silvermere_text::cp437;

use silvermere_types::enums::{PlusStep, SessionState};
use silvermere_types::ids::SessionId;

use crate::state::Input;
use crate::state::Outcome;
use crate::world::World;

/// One description being edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescriptionEditor {
    /// The rows of the buffer, each at most 80 characters.
    lines: Vec<Vec<char>>,
    row: usize,
    column: usize,
    full_screen: bool,
    pending_escape: bool,
    ain: Ain,
}

impl DescriptionEditor {
    /// A buffer of `desclen` rows filled from `text`.
    pub fn new(text: &str, desclen: usize) -> Self {
        let desclen = desclen.clamp(1, 10);
        let mut lines: Vec<Vec<char>> = text
            .split('\n')
            .take(desclen)
            .map(|line| line.chars().take(80).collect())
            .collect();
        lines.resize(desclen, Vec::new());
        Self {
            lines,
            row: 0,
            column: 0,
            full_screen: false,
            pending_escape: false,
            ain: Ain::default(),
        }
    }

    /// Whether the full-screen editor runs.
    pub fn is_full_screen(&self) -> bool {
        self.full_screen
    }

    /// The buffer as text, its lines separated by `\n` and trailing padding removed.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for (i, line) in self.lines.iter().enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.extend(line);
        }
        while out.ends_with([' ', '\n']) {
            out.pop();
        }
        out
    }

    /// The buffer as it is shown: every row padded to 80 blanks. A row is 80 characters,
    /// not 80 bytes: a CP437 character can take two or three bytes of UTF-8.
    fn row_text(&self, row: usize) -> String {
        let mut line: String = self.lines[row].iter().collect();
        line.extend(std::iter::repeat_n(' ', 80 - line.chars().count()));
        line
    }

    /// The full screen: title, the rows, the status line and the cursor.
    fn screen(&self) -> Vec<u8> {
        let mut out = b"\x1B[0m\x1B[2J".to_vec();
        out.extend_from_slice(b"\x1B[1;1H\x1B[1;36mCharacter Description\x1B[0m");
        for row in 0..self.lines.len() {
            out.extend(format!("\x1B[{};1H", row + 2).into_bytes());
            out.extend(cp437::encode(&self.row_text(row)));
        }
        let status = self.lines.len() + 2;
        out.extend(format!("\x1B[{status};1H\x1B[0m").into_bytes());
        out.extend_from_slice(
            format!(
                "Ctrl-G Save   Ctrl-O Abort   {}/{}",
                self.row + 1,
                self.lines.len()
            )
            .as_bytes(),
        );
        out.extend(format!("\x1B[{};{}H", self.row + 2, self.column + 1).into_bytes());
        out
    }

    /// Moves the cursor to `(row, column)`, clamped to the buffer.
    fn place(&mut self, row: usize, column: usize) {
        self.row = row.min(self.lines.len().saturating_sub(1));
        self.column = column.min(80).min(self.lines[self.row].len());
    }

    fn insert(&mut self, c: char) {
        if self.lines[self.row].len() >= 80 {
            return;
        }
        self.lines[self.row].insert(self.column, c);
        self.column += 1;
    }

    fn newline(&mut self) -> bool {
        if self.row + 1 >= self.lines.len() {
            return false;
        }
        // a break in the middle moves the rest down when the next row is empty; a row
        // with text in it is left alone and the cursor simply goes on to it
        if self.lines[self.row + 1].is_empty() {
            let tail: Vec<char> = self.lines[self.row].split_off(self.column);
            self.lines[self.row + 1] = tail;
        }
        self.row += 1;
        self.column = 0;
        true
    }

    fn backspace(&mut self) {
        if self.column > 0 {
            self.column -= 1;
            self.lines[self.row].remove(self.column);
        } else if self.row > 0 {
            let line = self.lines.remove(self.row);
            self.row -= 1;
            self.column = self.lines[self.row].len().min(80);
            self.lines[self.row].extend(line);
            self.lines[self.row].truncate(80);
            self.lines.push(Vec::new());
        }
    }

    fn delete(&mut self) {
        if self.column < self.lines[self.row].len() {
            self.lines[self.row].remove(self.column);
        }
    }

    /// Takes a translated key; `None` saves, `Some(false)` aborts, `Some(true)` continues.
    fn key(&mut self, key: u16) -> Option<bool> {
        if key >= 0x100 {
            match key {
                CRSRUP => self.place(self.row.saturating_sub(1), self.column),
                CRSRDN => self.place(self.row + 1, self.column),
                CRSRLF => self.column = self.column.saturating_sub(1),
                CRSRRT => self.column = (self.column + 1).min(self.lines[self.row].len()),
                HOME => self.column = 0,
                END => self.column = self.lines[self.row].len(),
                DEL => self.delete(),
                _ => {}
            }
            return Some(true);
        }
        let b = u8::try_from(key).ok()?;
        if key == CTRL_G {
            return None;
        }
        if key == CTRL_O {
            return Some(false);
        }
        if key == BS {
            self.backspace();
        } else if key == CR {
            self.newline();
        } else if b >= 0x20 && b != 0x7f {
            let c = if b.is_ascii() {
                char::from(b)
            } else {
                cp437::decode_byte(b)
            };
            self.insert(c);
        }
        Some(true)
    }
}

/// Opens the editor on `text` for `id`.
pub fn open(world: &mut World, id: SessionId, text: &str, full_screen: bool) {
    let desclen = world.config.plus.desclen as usize;
    let mut editor = DescriptionEditor::new(text, desclen);
    editor.full_screen = full_screen;
    let Some(s) = world.session_mut(id) else {
        return;
    };
    if full_screen {
        s.output.push_raw(editor.screen());
        s.desc_editor = Some(editor);
        s.state = SessionState::Plus(PlusStep::DescriptionEditor);
        world
            .outbox
            .push(crate::EngineOutput::SetCharMode { id, on: true });
    } else {
        if !text.is_empty() {
            let mut out = Vec::new();
            for line in text.split('\n') {
                out.extend(cp437::encode(line));
                out.extend_from_slice(b"\r\n");
            }
            s.output.push_raw(out);
        }
        // the fallback has no key bar, so it says how to finish
        s.output.push(silvermere_text::Msg::PlusEditorLineHelp {
            lines: i64::try_from(desclen.clamp(1, 10)).unwrap_or(10),
        });
        s.output.push_raw(b":".to_vec());
        s.desc_editor = Some(editor);
        s.state = SessionState::Plus(PlusStep::DescriptionEditor);
        world
            .outbox
            .push(crate::EngineOutput::SetCharMode { id, on: false });
    }
}

/// One byte of a full-screen edit.
pub fn on_key(world: &mut World, id: SessionId, byte: u8) -> Outcome {
    let Some(editor) = world.session_mut(id).and_then(|s| s.desc_editor.as_mut()) else {
        return Outcome::Continue;
    };
    // Escape is a prefix of the arrow and function keys; a lone one aborts on the next key
    // that does not continue the sequence.
    if editor.pending_escape {
        editor.pending_escape = false;
        if matches!(byte, b'[' | b'O') {
            editor.ain.chr(0x1B);
            editor.ain.chr(byte);
            return Outcome::Continue;
        }
        close(world, id, false);
        return Outcome::Continue;
    }
    if byte == 0x1B {
        editor.pending_escape = true;
        return Outcome::Continue;
    }
    let key = editor.ain.chr(byte);
    if key == 0 {
        return Outcome::Continue;
    }
    match editor.key(key) {
        None => close(world, id, true),
        Some(false) => close(world, id, false),
        Some(true) => {
            if editor.is_full_screen() {
                let screen = editor.screen();
                if let Some(s) = world.session_mut(id) {
                    s.output.push_raw(screen);
                }
            }
        }
    }
    Outcome::Continue
}

/// One line of the fallback editor.
pub fn on_line(world: &mut World, input: Input<'_>) -> Outcome {
    let id = input.id;
    let Some(editor) = world.session_mut(id).and_then(|s| s.desc_editor.as_mut()) else {
        return Outcome::Continue;
    };
    // the fallback's commands are whole lines, so a description line that begins with the
    // same letter is text: "Xavier is my home." must not save, and "Quiet and tall" must
    // not abort
    let command = input.line.trim();
    if command.eq_ignore_ascii_case("Q") {
        close(world, id, false);
        return Outcome::Continue;
    }
    if command.eq_ignore_ascii_case("X") || command == "." {
        // the lines typed are the new description: the old text's rows below them, which
        // this editor printed but never showed as part of the edit, go
        let row = editor.row;
        for line in &mut editor.lines[row..] {
            line.clear();
        }
        close(world, id, true);
        return Outcome::Continue;
    }
    let row = editor.row;
    editor.lines[row] = input.line.chars().take(80).collect();
    editor.column = editor.lines[row].len();
    if row + 1 < editor.lines.len() {
        editor.row += 1;
        editor.column = 0;
        if let Some(s) = world.session_mut(id) {
            s.output.push_raw(b"\r\n:".to_vec());
        }
    } else {
        close(world, id, true);
    }
    Outcome::Continue
}

/// Closes the editor: `save` hands its text to the add-on's save, otherwise nothing changes.
fn close(world: &mut World, id: SessionId, save: bool) {
    let Some(editor) = world.session_mut(id).and_then(|s| s.desc_editor.take()) else {
        return;
    };
    world
        .outbox
        .push(crate::EngineOutput::SetCharMode { id, on: false });
    if save {
        super::save_description(world, id, &editor.text());
    } else {
        super::enter_desc_menu(world, id);
    }
}

/// Renders `text` as the editor does, for tests.
pub fn screen_text(text: &str, desclen: usize) -> String {
    let editor = DescriptionEditor::new(text, desclen);
    let mut out = Vec::new();
    for row in 0..editor.lines.len() {
        out.extend(cp437::encode(&editor.row_text(row)));
        out.push(b'\n');
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use silvermere_fsd::key::{CRSRDN, CRSRUP, END, HOME};

    fn keys(editor: &mut DescriptionEditor, bytes: &[u8]) {
        for &b in bytes {
            let key = editor.ain.chr(b);
            if key != 0 && editor.key(key).is_none() {
                break;
            }
        }
    }

    #[test]
    fn typing_and_cursor_keys_stay_in_the_buffer() {
        let mut e = DescriptionEditor::new("", 2);
        keys(&mut e, b"abc");
        assert_eq!(e.text(), "abc");
        e.key(HOME);
        keys(&mut e, b"X");
        assert_eq!(e.text(), "Xabc");
        e.key(END);
        keys(&mut e, b"yz");
        assert_eq!(e.text(), "Xabcyz");
        e.key(CRSRUP);
        e.key(CRSRDN);
        assert_eq!((e.row, e.column), (1, 0));
    }

    #[test]
    fn newlines_stop_at_the_last_row() {
        let mut e = DescriptionEditor::new("one", 2);
        e.place(0, 3);
        e.key(CR);
        assert_eq!(e.row, 1);
        assert_eq!(e.text(), "one");
        e.key(CR);
        assert_eq!(e.row, 1);

        let mut e = DescriptionEditor::new("one two", 2);
        e.place(0, 3);
        e.key(CR);
        assert_eq!(e.text(), "one\n two");
    }

    #[test]
    fn backspace_at_the_start_joins_the_previous_row() {
        let mut e = DescriptionEditor::new("one\ntwo", 3);
        e.place(1, 0);
        e.key(BS);
        assert_eq!(e.text(), "onetwo");
        assert_eq!((e.row, e.column), (0, 3));
    }

    #[test]
    fn a_row_is_capped_at_eighty_columns() {
        let mut e = DescriptionEditor::new("", 1);
        keys(&mut e, &[b'x'; 100]);
        assert_eq!(e.lines[0].len(), 80);
    }

    // a CP437 row is 80 columns, not 80 bytes: the redraw must not slice a character
    #[test]
    fn a_multibyte_row_renders_without_slicing_a_character() {
        let rows = screen_text(&"│".repeat(40), 1);
        assert_eq!(rows.trim_end_matches('\n').chars().count(), 80);
    }

    #[test]
    fn ctrl_g_saves_and_ctrl_o_aborts() {
        let mut e = DescriptionEditor::new("", 1);
        assert_eq!(e.key(CTRL_G), None);
        let mut e = DescriptionEditor::new("", 1);
        assert_eq!(e.key(CTRL_O), Some(false));
    }

    #[test]
    fn trailing_padding_goes_on_save() {
        let e = DescriptionEditor::new("one   \ntwo   \n   ", 3);
        assert_eq!(e.text(), "one   \ntwo");
    }
}
