# `factor` notes

## Known differences from GNU

- **Output order for mixed sizes, when stdout is not a terminal** (job 348 F3, measured
  2026-12-10): GNU 9.4 flushes its lines of numbers above 2^128 (its GMP path) before the
  buffered lines of the smaller numbers, so `factor 4 340282366920938463463374607431768211456 6`
  piped to a file or a pipe prints the 39-digit line first. We keep argument order (on
  purpose: it is the order the numbers were given, and the same on a terminal, on stdin and
  in a pipe). The two orders are identical once sorted.

- **Balanced semiprimes far above 192 bits** (job 348, review round 1): our finisher above
  192 bits is Pollard–Brent rho, so a number whose *smallest* prime factor is large (say a
  product of two ~100-bit primes) takes time proportional to the square root of that factor
  — minutes and more where GNU's GMP-backed finisher (trial division, then Pollard p−1 and
  ECM) finds it in milliseconds. Numbers with any factor near or below the trial-division
  limit (2^20), or with a moderate smallest factor (a few tens of bits), finish as fast as
  GNU within the card's budget. Pitfall 2 still holds — a hard number takes as long as it
  takes, and Ctrl-C answers — but the 10× wall budget cannot hold for balanced semiprimes
  until a stronger finisher (Montgomery arithmetic over N limbs, or ECM) replaces plain
  `BigUint` rho; that is a follow-up, not scheduled.

## Deliberate deviations (approved by Claude)

None.

## Fuzz targets (G9): taming hard numeric operands

The targets run every fuzzed byte through `fuzz/tame.rs` first, which replaces a digit
run only when its value cannot be proven to factorize fast: not a `u64`, and neither
emptied by trial division below 2^16 nor prime after that. Everything else — every
other byte, token separator and structure — reaches the applet untouched. Why: the fuzz
budget is 5 s per unit (05 §G9), and a random 20+-digit composite can carry a 45+ bit
prime factor, so Pollard's rho needs seconds on *any* implementation; GNU is just as
slow (release GNU `factor` on the round-1 deep-failure shapes, measured 2026-12-08:
`11005555555520220210332116107131511` 2.4 s, `6161611161382611161383831593831492`
2.6 s, `8550685444486111111116138383118049` 6.1 s). The applet itself keeps its
promise — pitfall 2, a hard number takes as long as it takes; the goldens, the GNU
differential and the edge suite carry the hard numbers. Regression cases: the three
artifacts of the round-1 failure plus the keep/tame boundary, in `fuzz/tame.rs`
(via `tests/fuzz_tame.rs`).

## G10: the fast stage's bench rows, and what made them pass (job 274)

Deep round 2 failed G10 twice over. First, `factor-1..3` "did not run": `benches/bench.yaml`
handed the pipeline to the harness as plain `args`, so the `|` reached the container as a
literal argument. The rows now use `gvnix_stages`/`gnu_stages` like `base32`'s do (a `sh -c`
pipeline on both sides; the reported RSS is then the sum of both stages' peaks). Second,
with the rows running, the wall budget (≤ 1.5× GNU) failed on all three: the `factor` stage
spent 477 ms where GNU's whole pipeline spent 287 ms (row 1), 111 ms against 17 ms (row 2).

Two changes fixed it, both inside the applet:

- **A text fast path, the shape `seq` set** (04 §9.1, `Output::renders_text()`): when the
  consumer takes text — a pipe to a native program, a file, a terminal — `run` appends the
  line bytes to one buffer handed to `Output::bytes()` in 4 KiB batches and never allocates
  a row; under `GVNIX_TEST_FORCE_ROWS` (G4/G7) and for gvnix consumers that read rows, the
  row path runs unchanged. The row path was paying a `Value` per field, a row per number
  and, per factor, a `BigUint` map key — the 100 000-line rows spent a third of their wall
  on plumbing alone. Two more bytes-for-bytes wins on the same path: `parse_num` built the
  quoted error `String` for every token, valid ones included, and now builds it only on
  the invalid side; `push_u64` pushes single-digit factors — the majority on every row —
  as one byte.
- **The applet's own u64 factorizer** (`src/upstream/fast64.rs`), replacing `num-prime`'s
  `factorize64` on the U64 path: trial division by the 53 odd primes below 256 with a
  Granlund–Montgomery multiplication instead of a divide per prime, deterministic
  Miller–Rabin (Forišek–Jančina's seven bases), then Pollard's rho — Floyd with the 32
  differences of a batch multiplied into one Montgomery residue (gcd every 32 steps, a
  gcd of `n` walked back one difference at a time) — escalating to `factorize64` after
  eight polynomials, so "never give up" still holds. `num-prime`'s own rho is bounded and
  left balanced two-prime factors near 2^64 at 11 ms a number; the applet's does row 3 in
  42 ms against GNU's 45 ms.

Two traps worth remembering, both found by instrumentation rather than reading:

- Montgomery REDC overflows u128 in `t + m·n` when `n ≥ 2^63`; with the plain sum every
  product near 2^64 wrapped and rho spun forever on the semiprimes there. The reduce adds
  the halves separately.
- A rho batch whose gcd is `n` means the batch crossed a full factor; walking the same 32
  steps back one gcd at a time finds the difference that carried it.

The multiset of factors is the same for every method, so the bytes are unchanged; the
`fast64` unit tests pin them against `num-prime` over 2..200 000, the three bench rows'
own ranges and a seeded 2 000-number sweep, and `write_result_u64` against
`write_result`.

## Open questions for review

None.
