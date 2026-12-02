//! Layer 1 tests for the `Rng` trait: the `genrdn` range semantics and its edges,
//! the distribution, and the pinned seeded stream.

use silvermere_rules::rng::{chi_square_critical_001, chi_square_uniform, genrdn};
use silvermere_rules::{Rng, SeededRng};

// Host `genrdn(lo,hi)`: [lo, hi), never hi.
#[test]
fn range_1_100_never_returns_100_and_is_uniform() {
    let mut rng = SeededRng::new(0x5EED);
    let mut counts = [0u64; 99];
    for _ in 0..100_000 {
        let r = rng.range(1, 100);
        assert!((1..100).contains(&r), "genrdn(1,100) gave {r}");
        counts[(r - 1) as usize] += 1;
    }
    let chi = chi_square_uniform(&counts);
    let crit = chi_square_critical_001(98);
    assert!(chi < crit, "chi-square {chi} >= {crit}");
}

#[test]
fn same_seed_same_sequence() {
    let mut a = SeededRng::new(42);
    let mut b = SeededRng::new(42);
    let xs: Vec<i32> = (0..1000).map(|_| a.range(0, 1000)).collect();
    let ys: Vec<i32> = (0..1000).map(|_| b.range(0, 1000)).collect();
    assert_eq!(xs, ys);
    let mut c = SeededRng::new(43);
    let zs: Vec<i32> = (0..1000).map(|_| c.range(0, 1000)).collect();
    assert_ne!(xs, zs);
}

// Training a level with a negative hit-point gain draws from an empty range; it gives 0.
#[test]
fn empty_range_gives_lo() {
    let mut rng = SeededRng::new(1);
    assert_eq!(rng.range(0, 0), 0);
    assert_eq!(rng.range(5, 3), 5);
    assert_eq!(rng.long(7, 7), 7);
}

#[test]
fn long_and_pct_stay_in_range() {
    let mut rng = SeededRng::new(7);
    for _ in 0..10_000 {
        let l = rng.long(-5_000_000_000, 5_000_000_000);
        assert!((-5_000_000_000..5_000_000_000).contains(&l));
        assert!(rng.pct() < 100);
    }
}

#[test]
fn chi_square_critical_matches_tables() {
    // Tabulated 0.99 quantiles: df 6 -> 16.812, df 98 -> 133.476.
    assert!((chi_square_critical_001(6) - 16.812).abs() < 0.2);
    assert!((chi_square_critical_001(98) - 133.476).abs() < 0.5);
}

/// The golden below was taken from this on the first run. Re-run it only
/// when the RNG change is deliberate:
/// `cargo test -p silvermere-rules --test all rng::print_the_stream -- --ignored --nocapture`
#[test]
#[ignore = "prints the stream for re-blessing"]
fn print_the_stream() {
    let mut rng = SeededRng::new(1);
    let rands: Vec<u16> = (0..8).map(|_| rng.rand()).collect();
    let mut rng = SeededRng::new(1);
    let pcts: Vec<u8> = (0..8).map(|_| rng.pct()).collect();
    let mut rng = SeededRng::new(1);
    let longs: Vec<i64> = (0..4).map(|_| rng.long(0, 1_000)).collect();
    println!("rands = {rands:?}");
    println!("pcts  = {pcts:?}");
    println!("longs = {longs:?}");
}

// The rules' stream, not the original game's: ChaCha8 seeded through
// rand_core's pcg32 expansion, each draw mapped into the 15-bit range the
// game's rand() returns. A change here is a migration; re-bless deliberately
// with print_the_stream, and say why in the commit.
#[test]
fn seed_one_draws_the_pinned_stream() {
    let mut rng = SeededRng::new(1);
    let rands: Vec<u16> = (0..8).map(|_| rng.rand()).collect();
    assert_eq!(rands, [18002, 13188, 32263, 2634, 6915, 19548, 12676, 7186]);
    assert_eq!(rng.draws(), 8, "one draw per rand()");

    let mut rng = SeededRng::new(1);
    let pcts: Vec<u8> = (0..8).map(|_| rng.pct()).collect();
    assert_eq!(pcts, [2, 88, 63, 34, 15, 48, 76, 86]);
    assert_eq!(rng.draws(), 8, "pct is one range call");

    let mut rng = SeededRng::new(1);
    let longs: Vec<i64> = (0..4).map(|_| rng.long(0, 1_000)).collect();
    assert_eq!(longs, [2, 188, 263, 634]);
    assert_eq!(rng.draws(), 4, "long is one genrdn call");

    let mut rng = SeededRng::new(1);
    let ranges: Vec<i32> = (0..4).map(|_| rng.range(10, 20)).collect();
    assert!(ranges.iter().all(|v| (10..20).contains(v)));
}

#[test]
fn genrdn_follows_its_documented_edges() {
    // max == 0 returns 0 before anything else
    assert_eq!(genrdn(5, 0, || 1), 0);
    // min >= max returns min
    assert_eq!(genrdn(10, 10, || 1), 10);
    assert_eq!(genrdn(11, 10, || 1), 11);
    // a negative min never comes out: the first draw is already >= it
    assert_eq!(genrdn(-5, 10, || 7), 7);
    // max above one rand()'s reach: the result stays under 32768
    assert_eq!(genrdn(0, 50_000, || 0x7fff), 32_767);
}

#[test]
fn genrdn_redraws_below_min() {
    // 3 % 10 = 3 < 5, then 3 + 2 % 7 = 5: two draws, then the loop stops
    let mut seq = [3u16, 2].into_iter();
    assert_eq!(genrdn(5, 10, || seq.next().unwrap()), 5);
    assert_eq!(seq.next(), None, "the closure was drawn exactly twice");
}
