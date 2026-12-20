# `factor` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/factor` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/factor`, vendored 2026-12-06)

Everything copied lives in `src/upstream/mod.rs` under `// upstream: <path>@<commit>` markers,
with the adaptations listed in that file's header. Behaviour reference: GNU coreutils 9.4.
Below is that list per item, with what a reviewer cannot see from the file headers.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `Number` (`U64`/`U128`/`BigUint`) | `src/uu/factor/src/factor.rs` (`enum Number`) | verbatim | The same three widths, same tier boundaries; the variants differ only in what the caller may assume about the value. |
| `NumError` (the octal-escaped form of an invalid token for the message) | `factor.rs` (`NumError`) | verbatim | Its `\377`-style escaping of non-UTF-8 bytes is what GNU's message shows; the core's locale quoting adds the `‘…’` around it. |
| `Parsed`, `parse_num` | `factor.rs` (`parse_num`) | adapted | Same widening parse (`u64` → `u128` → `BigUint`, decided by Rust's own parse, the way upstream's is), but GNU's accepted spellings (pitfall 4): leading spaces skipped, one leading `+` accepted; and `Parsed` carries the display name instead of panicking, so a bad operand reports and the run continues (GNU `factor a 4` still factors the 4). |
| `factorize` (the dispatch) | `factor.rs` (`write_factors_str`'s dispatch) | adapted | Same `factorize64`/`factorize128`/`factors` calls into `num-prime`, minus upstream's one bug: upstream answers `factorization incomplete` when `num_prime::factors` leaves a remainder (08 §1.1 "Known difference to fix"); GNU never gives up (pitfall 2), so the remainder goes to `factorize_big`. Adds the `cancelled` callback so Ctrl-C answers within ~100 ms between rounds. |
| `factorize_big` (trial division, then rho, then a primality-proof finish) | — (upstream stops at `factorization incomplete`) | fresh | Pitfall 2. The card prescribes the shape: trial division, then Pollard's rho (Brent), then `is_prime`/rho to exhaustion; `cancelled` is checked between rounds. |
| `Mont3`, `rho_mont`, `sub3_wrap`, `big_from_limbs3`, `limbs3_of` | — | fresh | Brent's rho over a 3-limb Montgomery domain: `BigUint`'s allocating modular arithmetic made 2^128+1 minutes slow; the fixed 192-bit path is ~3e8 squarings in seconds. `u64_of`/`u128_of` drop back to `num-prime` once the remainder fits. |
| `rho`, `gcd` (`BigUint` fallback) | — | fresh | The same Brent rho at arbitrary width, for remainders past 192 bits, so no input is ever left unfinished (pitfall 2). |
| `write_result` | `factor.rs` (`write_factors_str`) | adapted | The same bytes — `N:` then ` p` per factor ascending and repeated, ` p^e` with `--exponents`, a bare `N:` for 0 and 1 (pitfalls 3 and 7) — into the caller's `Vec<u8>` for the stage's output port instead of a `BufWriter` on stdout. |
| `TokenScanner` | `factor.rs` (`uumain`'s stdin loop) | adapted | Same delimiters (space, tab, newline) and the same NUL rule: a NUL ends the token and the rest of that token is dropped, and the empty string before a NUL is a token of its own (GNU and upstream agree; `handles_non_unicode_data` pins it). Adapted to hand tokens out one at a time (the applet streams: one token factored and written before the next is read) and to scan a borrowed line. |
| `args::command`, `args::options`, `args::parse` | `factor.rs` (`uu_app`, `mod options`) | adapted | Ids, long names, `infer_long_args(true)` (glibc matches `--exp`), the `Append` NUMBER operand and the `-h`/`--exponents` flag kept; GNU 9.4's texts and usage line, and `--help`/`--version` as long-only flags the core's option loop answers (upstream hands them to clap, which cannot answer glibc's order — pitfall 5). A leading `-` is refused by the core's option check with getopt's message before `parse()` is reached (pitfall 5). |
| `run.rs` (stdin loop, operand loop, error texts, exit codes, per-line writes) | `uumain`'s loops | fresh | `StageIo` is the core's vocabulary (04 §9); upstream's are `uucore`'s `show!`/`map_err_context`. Each line is written as it is computed (card §7 pitfall 6). |
| `text.rs`, `plan.rs`, `schema.rs`, `actions.rs`, `lib.rs`, `platform/*` | — | fresh | Linkage (04 §2–§9): the row's `line` carries GNU's text (04 §9 formatter), card §4–§6. |
| the vendored `mod tests` of `factor.rs` | `src/uu/factor/src/factor.rs` (`mod tests`) | adapted | `test_correct_parsing` and `test_incorrect_parsing` ported into `tests/uutils.rs`: ours assert per input against `Parsed` (upstream's `#[should_panic]` body would only ever exercise its first input). |

## Excluded upstream tests

| Test | Reason |
|---|---|

None: all 23 test functions of `tests/by-util/test_factor.rs` are ported into
`tests/uutils.rs` under their upstream names and all run
(`cargo xtask uutils-tests factor`: *23 upstream tests, 23 ported, 0 excluded, 0 unaccounted*),
plus the two unit tests of the vendored `mod tests`.

## Ported tests whose assertions follow the reference

Four are ported against the reference's
expectation rather than upstream's, each marked `// gvnix:` at the assertion:

- `test_invalid_negative_arg_shows_tip` — upstream asserts clap's message and tip; ours
  refuses a leading `-` the way GNU 9.4 does (`invalid option -- '1'`, exit 1), which
  `tests/golden/errors.yaml` pins as `factor-negative-option`.
- `handles_non_unicode_data`, `invalid_cmdline_arg_continues` — GNU 9.4 quotes with the
  locale's `‘…’` (factor.c:2511 `quote (input)`), not upstream's straight quotes; the
  `\377`-style escapes are the same. (Upstream's straight-quote expectation would only hold
  under `LC_ALL=C` with an older quotearg; the golden `factor-invalid-escapes` pins the
  quoted forms.)
- `test_stdin_clean_error_message` — GNU's wording is `factor: read error: Is a directory`
  (factor.c: `error (EXIT_FAILURE, errno, _("read error"))`), not uutils' `error reading
  input`.

Mechanical adaptations, no behavioural change: `hex_literal::hex!` digests are byte arrays
(no `hex-literal` in the workspace); `pipe_in` takes `Into<Vec<u8>>`; the debug `println!`s
of STDIN/expected output are dropped; `test_random`/`test_random_big` seed from a fixed
constant instead of the wall clock so a failing run reproduces; `TempDir` is the scenario's
own dir; `sort` is always linked (upstream gates `test_parallel` on a cargo feature).

Dependency deviations (job 241; the lint allows no dev-dependencies, and none of these
crates is in the card's §11 for tests). No test is dropped — each check upstream makes is
kept with a fixed expected output instead:

| Upstream test machinery | Stand-in | What the test still proves |
|---|---|---|
| `rand`'s `SmallRng` (`test_random`, `test_random_big`) | a seeded xorshift64* of the port's own (`XorShift` in `tests/uutils.rs`, `Uniform::new(a,b).sample` → `rng.uniform(a, b)`), fixed seed as before | Products above 2^63 built from known primes, factored and compared against the chosen factors; the bit-budget construction of `test_random_big` unchanged. |
| `num_prime::nt_funcs::nprimes(10000)` as `test_random`'s prime table | the port's own `PRIMES_BY_BITS` tables, log-distributed over their flattened length | The same log distribution over a table of known primes; expected output still built from the chosen factors. |
| sha1 of the output: `test_parallel` (`hex!` `73f1…`), `test_first_1000_integers` (`c734…`), `test_first_1000_integers_with_exponents` (`45f5…`) | fixed expected outputs: `test_parallel` sums the sorted leading integers and pins the line count (the digest's meaning is exactly "every number written once"); the two 1000-integer tests build the expected text from an independent trial division in the test | The digests were re-measured against GNU 9.4 (`seq 0 1000 \| factor[ -h] \| sha1sum` gives the pinned values) and are recorded in the test comments; the byte-for-byte text is also pinned by the golden suites. |

## Upstream bugs found

1. **`factorization incomplete` on the remainder** (pitfall 2, 08 §1.1 "Known difference to
   fix"): upstream answers this when `num_prime::factors` leaves a composite remainder —
   GNU never gives up. Fixed here by `factorize_big` (trial division → Brent's rho →
   primality-proof finish), with cancellation checked between rounds.
2. Upstream's `test_parallel` asserts "factor should only flush the buffer at line breaks"
   — i.e. it exists because upstream once buffered. Ours streams per line (card pitfall 6),
   and the ported test (8 children, one output file, sha1 of the sorted result) passes.