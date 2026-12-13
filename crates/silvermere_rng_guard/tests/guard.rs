//! The guard swaps the script stream in and out of the server's place, and leaves the
//! server's stream as if the script's draws never happened.

use silvermere_rng_guard::Guard;
use silvermere_rules::{Rng, SeededRng};

fn draws(rng: &mut SeededRng, n: usize) -> Vec<i32> {
    (0..n).map(|_| rng.range(0, 1000)).collect()
}

#[test]
fn the_servers_stream_skips_nothing_while_a_script_draws() {
    let stock = draws(&mut SeededRng::new(7), 6);
    let mut server = SeededRng::new(7);
    let mut guard = Guard::seeded(99);
    let mut seen = draws(&mut server, 3);
    // a script's call: its draws come from the guard's stream
    assert!(guard.enter(&mut server));
    let script = draws(&mut server, 5);
    guard.leave(&mut server);
    seen.extend(draws(&mut server, 3));
    assert_eq!(seen, stock, "the server's stream goes on where it left off");
    assert_eq!(
        script,
        draws(&mut SeededRng::new(99), 5),
        "the script's is its own"
    );
    assert_eq!(guard.draws(&server), 5);
}

#[test]
fn a_call_inside_a_call_keeps_the_script_stream() {
    let mut server = SeededRng::new(7);
    let mut guard = Guard::seeded(99);
    assert!(guard.enter(&mut server));
    let a = draws(&mut server, 2);
    // a hook a script's call fired: already in place, and its leave is the outer one's
    assert!(!guard.enter(&mut server));
    let b = draws(&mut server, 2);
    assert!(guard.inside());
    guard.leave(&mut server);
    assert!(!guard.inside());
    let mut both = a;
    both.extend(b);
    assert_eq!(both, draws(&mut SeededRng::new(99), 4));
    assert_eq!(draws(&mut server, 2), draws(&mut SeededRng::new(7), 2));
}

#[test]
fn a_leave_without_an_enter_changes_nothing() {
    let mut server = SeededRng::new(7);
    let mut guard = Guard::seeded(99);
    guard.leave(&mut server);
    assert_eq!(draws(&mut server, 3), draws(&mut SeededRng::new(7), 3));
}

#[test]
fn guards_from_the_os_differ_and_keep_their_seed() {
    let (a, b) = (Guard::from_os(), Guard::from_os());
    assert_ne!(a.seed(), b.seed());
    assert_eq!(Guard::seeded(5).seed(), 5);
}
