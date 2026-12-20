//! The two random sources of one run, behind one interface (spec card §1.1).
//!
//! * **`--random-source=FILE`**: GNU's bytes, read as `readsource` reads them
//!   (lib/randread.c:232-250) and consumed as `randint_genmax` consumes them
//!   (lib/randint.c:114-174) — that is what makes the output byte-identical to the
//!   reference's. The implementation is upstream's port of that pair
//!   (`src/upstream/randread.rs`, 08 §1.1 approach 2: reuse with the I/O adapted).
//! * **without it**: `RunCtx::rng()` (api-0.37; the card's "ctx.rng() replaces upstream's
//!   rand"), which the core seeds from `--seed N`/`GVNIX_SEED` and from the OS otherwise.
//!   Seeded runs are gvnix's own and stable across builds and platforms; the card pins
//!   them only as `skip_gnu` goldens.
//!
//! Both answer the one question the reference asks — `randint_choose (s, n)`, a uniform
//! value in `[0, n)` (lib/randint.h:50) — spelled here as a range, the form upstream's
//! `NonrepeatingIterator` (the permutation) uses.

use gvnix_applet_api::prelude::*;
use std::io;
use std::ops::RangeInclusive;

/// Why a `--random-source` run stops: the reference's two messages from `randread_error`
/// (lib/randread.c:104-110), which is where `readsource` hands control when the bytes
/// run out or the read fails. `run.rs` prints them as GNU does.
#[derive(Debug)]
pub enum RandErr {
    /// The file ended: `shuf: ‘<file>’: end of file` (the reference's errno is 0).
    Eof,
    /// The read failed: `shuf: ‘<file>’: read error: <strerror>`.
    Read(io::Error),
}

/// A source of random integers for one run.
pub trait Rand {
    /// A uniform value in `range`, both ends included. Only the `--random-source` form
    /// can fail: it runs out of bytes.
    fn choose_from_range(&mut self, range: RangeInclusive<u64>) -> Result<u64, RandErr>;
}

/// `ctx.rng()`: SplitMix64 from the stage's seed, from the OS without one (api-0.37).
pub struct RngSource {
    r: Rng,
}

impl RngSource {
    /// The run's `Rng` (seeded by `--seed`, or the OS entropy when absent), as taken from
    /// `RunCtx::rng()`; tests pass a fixed `Rng::new(seed)`.
    pub fn new(r: Rng) -> RngSource {
        RngSource { r }
    }
}

impl Rand for RngSource {
    fn choose_from_range(&mut self, range: RangeInclusive<u64>) -> Result<u64, RandErr> {
        let lo = *range.start();
        // `count` is the reference's `choices = genmax + 1` (lib/randint.c:116). A range
        // covering every `u64` wraps it to 0, the one case `below` cannot answer: draw raw.
        let count = range.end() - lo + 1;
        let v = if count == 0 {
            self.r.next_u64()
        } else {
            self.r.below(count)
        };
        Ok(lo + v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(r: &mut RngSource, n: usize) -> Vec<u64> {
        let mut out: Vec<u64> = Vec::new();
        for _ in 0..n {
            match r.choose_from_range(0..=999) {
                Ok(v) => out.push(v),
                Err(e) => panic!("never: {e:?}"),
            }
        }
        out
    }

    /// The same seed gives the same sequence, and every value is in range: what the
    /// `skip_gnu` seeded goldens (`shuf-seeded`, `shuf-i-sql`) depend on.
    #[test]
    fn seeded_draws_are_reproducible() {
        let mut a = RngSource::new(Rng::new(7));
        let mut b = RngSource::new(Rng::new(7));
        let xs = draw(&mut a, 40);
        let ys = draw(&mut b, 40);
        assert_eq!(xs, ys);
        assert!(xs.iter().all(|&v| v < 1000));
        assert!(xs.iter().any(|&v| v != xs[0]), "not a constant sequence");
    }

    /// A range of one element answers that element, however it is drawn. The reference's
    /// `randint_choose (s, 1)` is `randint_genmax (s, 0)`, which takes `randnum` (0 with
    /// nothing buffered) and reads no byte (lib/randint.c:163-166, `randmax == genmax`);
    /// that byte count is `upstream::randread`'s, and its test is there.
    #[test]
    fn a_single_value_range_needs_no_randomness() {
        let mut r = RngSource::new(Rng::new(1));
        for _ in 0..3 {
            match r.choose_from_range(42..=42) {
                Ok(v) => assert_eq!(v, 42),
                Err(e) => panic!("never: {e:?}"),
            }
        }
    }

    /// `Rng::below` is uniform in `[0, n)`; the boundary values of a range are reachable,
    /// and nothing outside it is ever returned.
    #[test]
    fn draws_stay_in_the_range() {
        let mut r = RngSource::new(Rng::new(11));
        let mut seen_lo = false;
        let mut seen_hi = false;
        for _ in 0..2000 {
            match r.choose_from_range(5..=9) {
                Ok(v) => {
                    assert!((5..=9).contains(&v), "{v}");
                    if v == 5 {
                        seen_lo = true;
                    }
                    if v == 9 {
                        seen_hi = true;
                    }
                }
                Err(e) => panic!("never: {e:?}"),
            }
        }
        assert!(seen_lo && seen_hi);
    }
}
