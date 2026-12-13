//! The host's ANSI key translator: the cursor keys, Home and End from `ESC [`, F1 to F8
//! from `ESC O`; `ESC` and another byte is that byte, so `ESC ESC` is Escape.

use crate::key::{CRSRDN, CRSRLF, CRSRRT, CRSRUP, END, F1, F2, F3, F4, F5, F6, F7, F8, HOME};

/// The state of one escape sequence.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Ain {
    /// Nothing pending.
    #[default]
    WaitEsc,
    /// An `ESC` arrived.
    WaitBracket,
    /// `ESC [` arrived.
    WaitAlpha,
    /// `ESC O` arrived.
    WaitO,
}

impl Ain {
    /// One byte in; the key code out, 0 for none yet.
    pub fn chr(&mut self, c: u8) -> u16 {
        let c16 = u16::from(c);
        match *self {
            Ain::WaitEsc => {
                if c != 0x1B {
                    return c16;
                }
                *self = Ain::WaitBracket;
                0
            }
            Ain::WaitBracket => match c {
                b'[' => {
                    *self = Ain::WaitAlpha;
                    0
                }
                b'O' => {
                    *self = Ain::WaitO;
                    0
                }
                _ => {
                    *self = Ain::WaitEsc;
                    c16
                }
            },
            Ain::WaitAlpha => {
                if c.is_ascii_digit() || c == b';' {
                    return 0;
                }
                *self = Ain::WaitEsc;
                match c {
                    b'A' => CRSRUP,
                    b'B' => CRSRDN,
                    b'C' => CRSRRT,
                    b'D' => CRSRLF,
                    b'H' | b'f' => HOME,
                    b'K' => END,
                    _ => 0,
                }
            }
            Ain::WaitO => {
                *self = Ain::WaitEsc;
                match c {
                    b'P' => F1,
                    b'Q' => F2,
                    b'W' => F3,
                    b'x' => F4,
                    b't' => F5,
                    b'u' => F6,
                    b'q' => F7,
                    b'r' => F8,
                    _ => 0,
                }
            }
        }
    }
}
