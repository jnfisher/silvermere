//! RNG_guard: a random stream for scripts, apart from the server's
//! ([design/script-library.md](../../../design/script-library.md#the-script-rng)).
//!
//! Without it, scripts draw from the server's stream, so a mod takes numbers the stock game
//! would have used and a seeded run comes out differently with the mod installed. With it,
//! everything a script does draws from the guard's own stream: the same generator
//! ([`SeededRng`]), seeded apart from the server's (from the OS, or by hand for tests), so
//! the server's stream sees only the stock game's draws.
//!
//! The engine swaps the guard's stream into the server's place while a script runs
//! ([`Guard::enter`]) and back when it returns ([`Guard::leave`]). A script can't tell which
//! stream it has. The RNG_guard mod pack switches it on; this crate is built into the engine
//! by its `rng_guard` feature.

#![forbid(unsafe_code)]

use silvermere_rules::SeededRng;

/// Scripts' own random stream, and whether it's in the server's place now.
#[derive(Debug)]
pub struct Guard {
    /// The script stream while it's out of the server's place; the server's stream while
    /// it's in (the two are swapped).
    held: SeededRng,
    inside: bool,
    seed: u64,
}

impl Guard {
    /// A guard seeded from the OS: nothing is drawn from the server's stream to seed it.
    pub fn from_os() -> Self {
        Self::seeded(rand::random::<u64>())
    }

    /// A guard with a seed of its own, for repeatable runs and tests.
    pub fn seeded(seed: u64) -> Self {
        Self {
            held: SeededRng::new(seed),
            inside: false,
            seed,
        }
    }

    /// The seed the stream started from.
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Puts the script stream in `server`'s place, for a script's call. Returns whether it
    /// did: `false` when a script is already running (a hook called from a script's own
    /// call), where the script stream is in place already. Pair a `true` with
    /// [`Guard::leave`].
    pub fn enter(&mut self, server: &mut SeededRng) -> bool {
        if self.inside {
            return false;
        }
        std::mem::swap(server, &mut self.held);
        self.inside = true;
        true
    }

    /// Puts the server's stream back, after a call [`Guard::enter`] answered `true` for.
    pub fn leave(&mut self, server: &mut SeededRng) {
        if !self.inside {
            return;
        }
        std::mem::swap(server, &mut self.held);
        self.inside = false;
    }

    /// Whether the script stream is in the server's place now.
    pub fn inside(&self) -> bool {
        self.inside
    }

    /// How many values the script stream has given (in place or not).
    pub fn draws(&self, server: &SeededRng) -> u64 {
        if self.inside {
            server.draws()
        } else {
            self.held.draws()
        }
    }
}
