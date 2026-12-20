//! The reference's permutation: `randperm_new`, `randperm_bound` and their two paths
//! (lib/randperm.c:30-243, GNU coreutils 9.4) — the partial Fisher-Yates over the whole
//! range for small ranges, and the `sparse_map` self-swap for large ones.
//!
//! A port, not a copy: the reference is C and its `hash` module (lib/randperm.c:75-113)
//! has no uutils equivalent — upstream shuf's own shuffling (`src/uu/shuf/src/shuf.rs`,
//! `nonrepeating_iterator.rs`) permutes a loaded slice with `rand`'s shuffle and has no
//! `-i` path, so there is nothing here to copy (`UPSTREAM.md`, and the same treatment as
//! `seq`'s `numfmt.rs`). What is kept exactly is the *sequence of draws*, which is what a
//! `--random-source` file decides, and in particular the sparse path's self-swap — which
//! the dense path deliberately does not do, and which upstream's `NonrepeatingIterator`
//! (a `HashSet` of what was already drawn) does not have either.
//! The reference's `randint_source` is this applet's [`Rand`](crate::rand::Rand).

use std::collections::HashMap;

use crate::rand::{Rand, RandErr};

/// Why the permutation stopped. `RandErr` is the reference's `randread_error` (it exits
/// through the handler); `Memory` is its `xalloc_die` (`xalloc.c:73-84`), which reaches
/// `shuf` as `shuf: memory exhausted` with exit 1 — measured on
/// `shuf -i 1-18446744073709551614`.
#[derive(Debug)]
pub enum PermError {
    Rand(RandErr),
    Memory,
}

/// `randperm_bound (h, n)` (lib/randperm.c:48-59): an upper bound on the number of random
/// *bytes* the first `h` elements of a permutation of `n` need.
///
/// `run` asks for it because `shuf.c:543-546` does: it is `randint_all_new`'s
/// `bytes_bound`, and `randread.c:174-176` treats 0 as a *hard* bound — a source with
/// nothing opened, which is why `shuf -n 0 --random-source=MISSING` exits 0 (measured).
/// `floor_lg` (lib/randperm.c:34-44) returns -1 for 0, which is what makes the whole
/// expression 0 when there is nothing to permute; the arithmetic is the C's `uintmax_t`
/// wrapping.
pub fn randperm_bound(h: u64, n: u64) -> u64 {
    // `floor_lg (n) + 1`: the bit width of `n`, and 0 when `n` is 0.
    let lg_n = u64::from(64 - n.leading_zeros());
    let ar = lg_n.wrapping_mul(h);
    ar.wrapping_add(7) / 8
}

/// The memory one permutation may ask for, in bytes.
///
/// G9 fuzzes with `-malloc_limit_mb=256 -rss_limit_mb=1024` — "a GiB of RSS, or one
/// 256 MiB allocation, is memory scaling with an argument" (docs/05 §G9) — and gives one
/// input 5 s. Half that allocation is this budget, so the largest permutation is also
/// near one second of work: a fifth of what an input may take, which is the margin the
/// gate's own parallel workers need on a busy host. A thirteen-byte argument must not be
/// able to ask for more than this.
const PERM_BUDGET: u64 = 128 << 20;

/// The largest dense array [`rand_perm`] will build, in elements: [`PERM_BUDGET`] of
/// `u64`s, so `2^27 / 2^3 = 2^24 = 16_777_216`.
///
/// The reference's dense path is `xnmalloc (n, sizeof *v)` (lib/randperm.c:219), `8n`
/// bytes, and `xalloc_die` answers `memory exhausted` when it fails — a limit that
/// depends on the machine. Above this budget we answer the same message, before asking
/// for the array. Measured here (release build, a loaded host, output stopped at 1 MiB as
/// the fuzz harness stops it): at `n = MAX_DENSE` a whole permutation is 138 MB and 1.1 s,
/// where the reference takes 130 MB and 1.6 s for the same command. At `n = 90_229_401`,
/// what the mutation `-i99-90229499` asks for, it is 715 MB and over 3 s of draw alone —
/// the input that went past the 5 s budget at `541d0697`. The reference has no such limit
/// (the same command measured 707 MB and 7 s): `NOTES.md` records where it goes further
/// than we do.
pub const MAX_DENSE: u64 = PERM_BUDGET / (size_of::<u64>() as u64);

/// The largest number of values the sparse path draws.
///
/// Its memory is the map, not the range: one live entry per drawn value (index `i` is
/// never read again — see [`sparse`]), and `HashMap` rounds the bucket array up to a
/// power of two at a 7/8 load, 16 B per bucket: measured here, `2^22` draws is a 128 MiB
/// table, 178 MB and about 1 s for the run. The reference names no limit and spends more
/// for the same command: `shuf -i 1-4000000000 -n 4194304` measured 514 MB and 3.7 s on
/// the loaded host, where this port stops at `h > MAX_SPARSE` and says `memory exhausted`.
pub const MAX_SPARSE: u64 = 1 << 22;

/// `randperm_new (r, h, n)` (lib/randperm.c:159-241) with the reference's memory limit
/// where its `xalloc_die` is. The two paths and their thresholds are `randperm`'s.
pub fn rand_perm(r: &mut dyn Rand, h: u64, n: u64) -> Result<Vec<u64>, PermError> {
    // The reference's `case 0` (lib/randperm.c:165-167) and its `n == 0` input
    // (`shuf.c:567` is only reached with `ahead_lines <= n_lines`) draw nothing.
    if h == 0 || n == 0 {
        return Ok(Vec::new());
    }
    // `case 1` (lib/randperm.c:170-173): one `randint_choose (r, n)`, one element, and no
    // array of `n` — so it is below the memory limit below as well.
    if h == 1 {
        return draw(r, n).map(|v| vec![v]).map_err(PermError::Rand);
    }
    // The reference's sparse test (lib/randperm.c:204) decides whether `n` is allocated;
    // ask for the same answer, and refuse the work before asking for it: the dense path
    // would allocate the whole range, the sparse one fills a map with an entry per drawn
    // value. `h <= n` as it is at `shuf.c:567` (`ahead_lines <= n_lines`).
    let sparse = sparse_path(h, n);
    if (sparse && h > MAX_SPARSE) || (!sparse && n > MAX_DENSE) {
        return Err(PermError::Memory);
    }
    randperm(r, h, n).map_err(PermError::Rand)
}

/// The reference's choice of path, `bool sparse = (n >= (128 * 1024)) && (n / h >= 32)`
/// (lib/randperm.c:204). The dense path's memory is the whole range, which is why the
/// caller asks.
fn sparse_path(h: u64, n: u64) -> bool {
    n >= 128 * 1024 && n / h.max(1) >= 32
}

/// The first `h` values of a random permutation of `0..n`, in the order the reference's
/// `randperm_new` produces them: `v[i]` is set once, at the draw `i`. `h == n` gives the
/// full permutation; `h < n` gives the prefix (the reference's `randperm` is always used
/// by `shuf` with `h <= n`).
///
/// A `--random-source` run stops when `r` runs out (`Err`), exactly where the reference's
/// `randread_error` reports it.
fn randperm(r: &mut dyn Rand, h: u64, n: u64) -> Result<Vec<u64>, RandErr> {
    if h == 0 || n == 0 {
        return Ok(Vec::new());
    }
    // "H must not exceed N" (lib/randperm.c:156). `run` keeps that promise — `ahead` is
    // `head` or `n_lines` (`shuf.c:541`), and the reservoir's count is below its `k` — so
    // this only stops a caller's mistake from reading `n - i` below zero.
    let h = h.min(n);
    // The reference takes the sparse path only when the range is large *and* the drawn
    // fraction is small (lib/randperm.c:177-204, and the measurement that led to it at
    // lib/randperm.c:183-201). A range below 128 Ki, or a draw of more than 1/32 of it,
    // takes the dense path, which allocates `n`.
    if sparse_path(h, n) {
        sparse(r, h, n)
    } else {
        dense(r, h, n)
    }
}

/// `randperm_new`'s non-sparse branch (lib/randperm.c:216-236): `v = xnmalloc (n, sizeof
/// *v)`, `v[i] = i`, then the partial Fisher-Yates with `swap` (lib/randperm.c:62-68).
/// `v[i]` and `v[j]` are both real, so a self-swap keeps the element in
/// place and nothing is re-seeded.
fn dense(r: &mut dyn Rand, h: u64, n: u64) -> Result<Vec<u64>, RandErr> {
    let mut v: Vec<u64> = (0..n).collect();
    let h = h as usize;
    for i in 0..h {
        // randint_choose (r, n - i): a value in [0, n - i) (lib/randint.h:50).
        let d = draw(r, n - i as u64)?;
        let j = i as u64 + d;
        v.swap(i, j as usize);
    }
    v.truncate(h);
    Ok(v)
}

/// `randperm_new`'s sparse branch (lib/randperm.c:209-215 and 224-231) with `sparse_swap`
/// (lib/randperm.c:119-146): a `HashMap` standing in for the reference's `sparse_map`
/// (`Hash_table` of index -> value, an entry present only where a swap put it there; an
/// absent index means its own value).
/// `sparse_swap` is transcribed exactly — both operands removed, defaulted to their index
/// when absent, their values swapped, both re-inserted, and the new value of index `i`
/// returned — including the self-swap (`i == j`), where the reference reads the value out,
/// replaces the index with it, and hands the index to the output, so a drawn index can
/// repeat in the output.
///
/// One difference, which cannot be seen: with `i == j` the reference's second
/// `hash_insert` (lib/randperm.c:142) meets a key that is already there and is dropped by
/// gnulib, while a `HashMap` keeps the later value. Index `i` is an operand only at step
/// `i` (as `i`) or at an earlier step (as `j`, which is always `>= i`), so after step `i`
/// nothing reads it, and the value it holds is not used again.
///
/// The same argument is why this port does not put index `i` back at all: it is the entry
/// nothing reads again, and leaving it out halves what the map holds — measured here on
/// `-i 1-4000000000 -n 10000000`, 903 MB as the reference's two inserts stand against
/// 486 MB without the dead entry, and 178 MB once `h` is inside [`MAX_SPARSE`] and the
/// table is reserved (the reference asks for 1.25 GB of gnulib table for the first of
/// those). The value the dead entry would have held is `v1`, which goes to index `j`
/// instead; the value handed to the output, `v2`, is unchanged.
fn sparse(r: &mut dyn Rand, h: u64, n: u64) -> Result<Vec<u64>, RandErr> {
    // At most one entry is live per step, so ask for it once: the doubling growth of an
    // empty map would hold the old and the new table at the same time, which is what
    // makes the peak twice what the run needs.
    let mut m: HashMap<u64, u64> = HashMap::with_capacity(h as usize);
    let mut out: Vec<u64> = Vec::with_capacity(h as usize);
    for i in 0..(h as usize) {
        let i64 = i as u64;
        // randint_choose (r, n - i): a value in [0, n - i).
        let d = draw(r, n - i as u64)?;
        let j = i64 + d;
        // sparse_swap (&m, v, i, j): both operands are removed first, defaulted to their
        // index when absent, their values swapped, then re-inserted; v[i] = the new value
        // of index i. Only index `j` is put back: index `i` is never read again (above).
        let v1 = m.remove(&i64).unwrap_or(i64);
        let v2 = m.remove(&j).unwrap_or(j);
        if j != i64 {
            m.insert(j, v1);
        }
        out.push(v2);
    }
    Ok(out)
}

/// `randint_choose (r, count)` = a uniform value in `[0, count)` (lib/randint.h:50).
fn draw(r: &mut dyn Rand, count: u64) -> Result<u64, RandErr> {
    debug_assert!(
        count >= 1,
        "randint_choose is called with at least one choice"
    );
    r.choose_from_range(0..=count - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ops::RangeInclusive;

    /// A `Rand` that answers from a script and records what it was asked. The draws are the
    /// only choice `randperm_new` makes, so pinning them pins the whole permutation — which
    /// is what makes the two paths, and the reference's self-swap, checkable at all.
    struct Script {
        answers: Vec<u64>,
        at: usize,
        /// one entry per draw: how many choices that draw was asked for
        asked: Vec<u64>,
    }

    impl Script {
        fn new(answers: &[u64]) -> Script {
            Script {
                answers: answers.to_vec(),
                at: 0,
                asked: Vec::new(),
            }
        }
    }

    impl Rand for Script {
        fn choose_from_range(&mut self, range: RangeInclusive<u64>) -> Result<u64, RandErr> {
            assert!(self.at < self.answers.len(), "the script ran out");
            let v = self.answers[self.at];
            self.at += 1;
            self.asked
                .push(range.end().wrapping_sub(*range.start()).wrapping_add(1));
            assert!(range.contains(&v), "{v} is not in {range:?}");
            Ok(v)
        }
    }

    /// `randperm_bound (h, n)` = `(lg_n * h + CHAR_BIT - 1) / CHAR_BIT` with `lg_n` the bit
    /// width of `n` (lib/randperm.c:48-59 with `floor_lg` at lib/randperm.c:34-44),
    /// computed by hand from that expression. It is `randint_all_new`'s byte bound, so a
    /// `--random-source` file of that size is enough for the run: `shuf -i 1-16000 -n 100`,
    /// the golden case `shuf-i-sql`, asks for 14 bits 100 times — 175 bytes.
    #[test]
    fn the_bound_is_the_bit_width_times_the_swaps_in_bytes() {
        for (h, n, want) in [
            (1, 1, 1),          // 1 bit, one draw: (1 + 7) / 8
            (2, 2, 1),          // 2 bits, two draws: (4 + 7) / 8
            (3, 3, 1),          // (6 + 7) / 8
            (5, 5, 2),          // 3 bits: (15 + 7) / 8
            (20, 20, 13),       // 5 bits: (100 + 7) / 8
            (100, 16_000, 175), // 14 bits: (1400 + 7) / 8
            (1, u64::MAX, 8),   // 64 bits, one draw
        ] {
            assert_eq!(randperm_bound(h, n), want, "h={h} n={n}");
        }
    }

    /// The bound is 0 exactly when nothing is drawn — `floor_lg (0) = -1` makes `lg_n` 0,
    /// and `h = 0` zeroes the product. `run` uses that as the signal to open no random
    /// source at all (`randread.c:174-176`), which is why `shuf -n 0
    /// --random-source=MISSING` exits 0 (measured).
    #[test]
    fn nothing_to_draw_has_no_bound() {
        for n in [0, 1, 100, u64::MAX] {
            assert_eq!(randperm_bound(0, n), 0, "h=0 n={n}");
        }
        for h in [0, 1, 100] {
            assert_eq!(randperm_bound(h, 0), 0, "h={h} n=0");
        }
        for (h, n) in [(1, 1), (3, 20), (100, 16_000)] {
            assert!(randperm_bound(h, n) > 0, "h={h} n={n}");
        }
    }

    /// The dense path, `randperm.c:216-231`: the draws are `randint_choose (r, n - i)` for
    /// `i` in `[0, h)` — one fewer choice each time — and each is swapped into place `i`.
    #[test]
    fn the_dense_path_draws_n_minus_i_and_swaps() {
        let mut s = Script::new(&[4, 3, 2, 1, 0]);
        let v = rand_perm(&mut s, 5, 5).expect("a permutation");
        assert_eq!(v, vec![4, 0, 1, 2, 3]);
        assert_eq!(s.asked, vec![5, 4, 3, 2, 1], "one fewer choice each draw");

        // A prefix of the permutation: `h < n` draws the same sequence for `h` steps and
        // keeps the first `h` values (`shuf.c:541` keeps `ahead` at or below `n`).
        let mut s = Script::new(&[4, 0]);
        let v = rand_perm(&mut s, 2, 5).expect("a prefix");
        assert_eq!(v, vec![4, 1]);
        assert_eq!(s.asked, vec![5, 4]);
    }

    /// The sparse path, `randperm.c:209-215,224-231` with `sparse_swap`
    /// (`randperm.c:119-146`): the same draws, but the operands are index entries of a
    /// map that defaults them to their own index. Nothing is allocated, and the values are
    /// the same permutation the dense path would give.
    #[test]
    fn the_sparse_path_swaps_index_entries() {
        // `n >= 128 * 1024 && n / h >= 32` (lib/randperm.c:204) is what selects it.
        let n = 128 * 1024;
        let mut s = Script::new(&[3, 3, 3, 3]);
        let v = rand_perm(&mut s, 4, n).expect("a permutation");
        assert_eq!(v, vec![3, 4, 5, 6]);
        assert_eq!(s.asked, vec![n, n - 1, n - 2, n - 3]);
    }

    /// The one place the sparse path is not a permutation of distinct values: `i == j`,
    /// where `sparse_swap` takes the value out of index `i`, puts `i` there, and hands the
    /// index to the output — so an index already output can be output again. The dense
    /// path cannot do this, because `swap (v, i, i)` (`randperm.c:62-68`) is a no-op.
    /// Reproduced here from the C, and by `shuf-i-sparse-source` against the reference.
    #[test]
    fn a_sparse_self_swap_repeats_an_index() {
        let n = 128 * 1024;
        // draw 2 into place 0 (so index 2 holds the value 0 and index 0 the value 2),
        // then at step 2 draw `j = 2` again: a self-swap of a present entry.
        let mut s = Script::new(&[2, 0, 0]);
        let v = rand_perm(&mut s, 3, n).expect("a permutation");
        assert_eq!(v, vec![2, 1, 2], "the value at index 2 came back twice");
    }

    /// `case 1` (lib/randperm.c:170-173): one draw of the whole range, one element, and no
    /// array of `n` — so `-i 1-<huge> -n 1` is not the memory case below.
    #[test]
    fn one_element_is_one_draw() {
        for n in [1_u64, 2, 1000, u64::MAX] {
            let mut s = Script::new(&[n - 1]);
            let v = rand_perm(&mut s, 1, n).expect("one element");
            assert_eq!(v, vec![n - 1], "n={n}");
            assert_eq!(s.asked, vec![n], "one draw of the whole range");
        }
    }

    /// Nothing to permute draws nothing: `case 0` (`randperm.c:165-168`) and `n == 0`,
    /// which is what `-n 0`, `-i 5-4` and an empty input reach (`shuf.c:541`).
    #[test]
    fn nothing_to_permute_draws_nothing() {
        for (h, n) in [(0, 0), (0, 10), (5, 0)] {
            let mut s = Script::new(&[]);
            assert_eq!(rand_perm(&mut s, h, n).expect("empty"), Vec::<u64>::new());
            assert!(s.asked.is_empty(), "h={h} n={n} drew anyway");
        }
    }

    /// The memory limit: a dense array of `MAX_DENSE` elements is what this port builds at
    /// most, and above it the answer is the reference's `xalloc_die` message (`run` turns
    /// it into `shuf: memory exhausted`, exit 1 — measured against the reference for
    /// `-i 1-18446744073709551614`). `NOTES.md` says where the reference goes further.
    #[test]
    fn a_dense_range_above_the_budget_is_refused_before_allocating() {
        // The budget is half the allocation G9 flags for an argument (05 §G9:
        // `-malloc_limit_mb=256`), spelled in elements of the array the dense path builds.
        assert_eq!(MAX_DENSE * size_of::<u64>() as u64, 128 << 20);
        let n = MAX_DENSE + 1;
        let mut s = Script::new(&[]);
        // `n / h == 1`, so this is the dense path, and it needs `n` elements.
        assert!(
            matches!(rand_perm(&mut s, n, n), Err(PermError::Memory)),
            "a dense range above the budget"
        );
        assert!(s.asked.is_empty(), "it must not draw first");

        // The same `n` with a small `h` is the sparse path: no array, no refusal. This is
        // `shuf -i 1-200000000 -n 3`, which the reference answers.
        let mut s = Script::new(&[0, 0, 0]);
        let big = 200_000_000_u64;
        assert_eq!(rand_perm(&mut s, 3, big).expect("sparse").len(), 3);
    }

    /// A `Rand` that always answers the first choice: an endless script, for the cases
    /// where only the refusal matters, not the permutation.
    struct Zeros;
    impl Rand for Zeros {
        fn choose_from_range(&mut self, range: RangeInclusive<u64>) -> Result<u64, RandErr> {
            Ok(*range.start())
        }
    }

    /// The same bound on the other path: the sparse map holds an entry per drawn value,
    /// so it is `h`, not `n`, that has to fit. Both refusals come before any draw.
    #[test]
    fn a_sparse_draw_above_the_budget_is_refused_before_drawing() {
        // A map entry costs more than an array slot, which is why the sparse
        // bound is the smaller number; `MAX_DENSE * 8` is pinned above.
        const _: () = assert!(MAX_SPARSE < MAX_DENSE);
        let mut s = Script::new(&[]);
        assert!(
            matches!(
                rand_perm(&mut s, MAX_SPARSE + 1, u64::MAX),
                Err(PermError::Memory)
            ),
            "a sparse draw above the budget"
        );
        assert!(s.asked.is_empty(), "it must not draw first");
        // `MAX_SPARSE` itself is inside the budget, and `h == 1` is `case 1`: one draw,
        // no map, at any `n`.
        assert_eq!(
            rand_perm(&mut Zeros, MAX_SPARSE, 32 * MAX_SPARSE)
                .expect("at the budget")
                .len(),
            MAX_SPARSE as usize
        );
        for n in [1_u64, 1000, u64::MAX] {
            assert_eq!(rand_perm(&mut Zeros, 1, n).expect("case 1").len(), 1);
        }
    }

    /// The map's dead entry is not observable: `sparse` leaves out the entry for index
    /// `i`, which nothing reads again (its comment says why). The verbatim transcription
    /// of `sparse_swap` — both operands re-inserted, as the C does — is the oracle here,
    /// over the shapes the map takes: a self-swap at every step, a drawn index one ahead
    /// each time, index values that land back on earlier steps, and a spread.
    #[test]
    fn dropping_the_dead_map_entry_changes_nothing() {
        fn verbatim(answers: &[u64], h: u64, n: u64) -> Vec<u64> {
            let mut m: HashMap<u64, u64> = HashMap::new();
            let mut r = Script::new(answers);
            let mut out = Vec::new();
            for i in 0..h {
                let d = draw(&mut r, n - i).expect("a draw");
                let j = i + d;
                let v1 = m.remove(&i).unwrap_or(i);
                let v2 = m.remove(&j).unwrap_or(j);
                m.insert(i, v2);
                m.insert(j, v1);
                out.push(v2);
            }
            out
        }
        fn drawn(answers: &[u64], h: u64, n: u64) -> Vec<u64> {
            let mut r = Script::new(answers);
            sparse(&mut r, h, n).expect("the sparse path")
        }

        let n = 128 * 1024_u64; // the smallest `n` the reference takes sparse
        for h in [1_u64, 2, 3, 8, 64, 512] {
            // A self-swap at every step, one step ahead at every step, and a spread that
            // lands back on earlier steps as often as it reaches forward.
            for what in ["zeros", "one ahead", "wrapped"] {
                let answers: Vec<u64> = (0..h)
                    .map(|i| match what {
                        "zeros" => 0,
                        "one ahead" => 1.min(n - i - 1),
                        _ => (i * 7919 + 31) % (n - i),
                    })
                    .collect();
                assert_eq!(
                    drawn(&answers, h, n),
                    verbatim(&answers, h, n),
                    "{what} at h={h}"
                );
            }
        }
        // The same through `rand_perm`, which is what `run` calls, at the widest `h` the
        // sparse test still selects.
        let h = n / 32;
        let answers: Vec<u64> = (0..h).map(|i| (i * 104_729 + 7) % (n - i)).collect();
        let mut r = Script::new(&answers);
        assert_eq!(
            rand_perm(&mut r, h, n).expect("sparse through rand_perm"),
            verbatim(&answers, h, n)
        );
    }
}
