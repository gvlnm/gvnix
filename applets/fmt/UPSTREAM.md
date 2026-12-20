# `fmt` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/fmt` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/fmt`, vendored 2026-12-06).
Behaviour reference: GNU coreutils 9.4 `fmt` (`docs/applets/fmt.md`), whose `src/fmt.c`
is quoted in the port with the line range each item came from.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| The line-breaking engine (`fmt()`, `get_paragraph`, `copy_rest`, `flush_paragraph`, `fmt_paragraph`, `base_cost`, `line_cost`, `put_paragraph`, `put_line`, `put_word`, `put_space`, `get_line`, `get_word`, `get_prefix`, `set_prefix`, `format()`) | `src/uu/fmt/src/{fmt,linebreak,parasplit}.rs` | **not used** — everything below is **fresh**, transcribed from `src/fmt.c@9.4` | Upstream's engine is a Knuth–Plass implementation (cubic `BAD_MULT = 200` ratios, its own sentence model, no chunking) that does not reproduce GNU's quadratic costs, its widow/orphan/sentence bonuses or its `MAXWORDS`/`MAXCHARS` chunking, and no adaptation of it converges on the reference (measured: `fmt -w 20` on the card's pitfall-3 line and `seq 1 40` agree with GNU only under `fmt.c`'s own cost model). GNU wins wherever the two differ (card §1.1, §7). |
| `mod options` / the option surface | `src/uu/fmt/src/options.rs`, `src/fmt.c`'s `long_options` | **fresh** from `fmt.c@9.4` | Upstream declares `-P/-x/-X/-q` and GNU-long-name spellings GNU 9.4 does not have; the ids and long names here are GNU's optstring (`c sp t u w: g: p:` plus the long table `fmt.c:301-312`). |
| Width/goal parsing | `src/fmt.c`'s `xdectoint` calls | **fresh** (`args::check_width`, `upstream::options`) | The accept/reject set and the three message forms come from `xdectoumax/xdectoint` (`lib/xdectoint.c`): ERANGE past 2500 (`MAXCHARS/2`), EOVERFLOW past 2³⁰, and locale-quoted values. Upstream validates with `parse::<usize>()` and its own wording. |
| `uumain`/I/O | `src/uu/fmt/src/fmt.rs` | **not copied**, re-expressed in `src/run.rs` | Everything it does is I/O the stage owns (`io.open_operands`, `io.out()`, `io.status`, 04 §7); the *shape* is kept: operands in order, `-` and no operands mean stdin, a bad operand is reported (`cannot open %s for reading`, `quoteaf`) and skipped, a read error is `fmt: read error`, status 1 if any operand failed. |
| `tests/by-util/test_fmt.rs` (38 tests) | `tests/by-util/` | **31 ported, 7 excluded** | `applets/fmt/tests/uutils.rs`, same names. The bodies are upstream's except where upstream asserts what *uutils* does rather than what the pinned GNU does (error wording, ASCII quotes, display widths, its goal algorithm): those are ported with the expectation measured from the reference, each with a comment; the affected tests are listed below. The fixture `one-word-per-line.txt` is copied from `vendor/uutils-coreutils/tests/fixtures/fmt/`. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_fmt_quick` | `-q`/`--quick` does not exist in GNU coreutils 9.4 (`fmt -q` is `invalid option -- 'q'`, exit 1); uutils-only option. |
| `prefix_minus` | Exercises `--pref=-` against uutils' prefix fixture; the fixture encodes uutils' exact/skip-prefix semantics rather than the reference's, and only part of the vectors are GNU options. The GNU-overlapping part (`-p -`, `--prefix=-`, `--pref=-`) is covered by the G5 rows `-p '// '`/`-p '> '` and the golden `fmt-prefix`. |
| `prefix_equal` | Same: `-p '='`/`--prefix==` vectors read the uutils skip-prefix fixture (`prefixed-one-word-per-line_p=.txt`), which GNU does not produce. |
| `prefix_equal_skip_prefix_equal_two` | `-P`/`--skip-prefix`/`--skip-pref` do not exist in GNU 9.4; uutils-only option. |
| `exact_prefix_requires_the_prefix_to_start_the_line` | `-x`/`--exact-prefix` do not exist in GNU 9.4; uutils-only option. |
| `skip_prefix_ignores_leading_whitespace_without_exact_skip_prefix` | `-P`/`--skip-prefix` do not exist in GNU 9.4; uutils-only option. |
| `exact_skip_prefix_requires_the_prefix_to_start_the_line` | `-X`/`--exact-skip-prefix` do not exist in GNU 9.4; uutils-only option. |

## Deviations from upstream that the reference forced

Each of these is a case where upstream's own test asserts something the pinned GNU does
not do. The ported test keeps its upstream name and takes the reference's expectation.

| Ported test | Upstream expects | GNU 9.4 and we produce |
|---|---|---|
| `test_fmt_width_max_display_width` | `aa bb cc` / `dd ee` at `-w 8` (display columns) | `aa` / `bb cc` / `dd ee` at both 8 and 7 — bytes, and GNU's optimal cost prefers the break after `aa` |
| `test_fmt_goal`, `test_fmt_too_big_goal_sometimes_okay` | `#[ignore]`d upstream ("our 'goal' algorithm is very different") | ported unignored with the measured output; the second `-g76 -g10` case resolves the width to goal+10 = 20 and rewraps |
| `test_fmt_goal_too_big`, `test_fmt_goal_bigger_than_default_width_of_75` | `fmt: GOAL cannot be greater than WIDTH.` | `fmt: invalid width: ‘76’: Numerical result out of range` (GNU refuses the goal as a width) |
| `test_fmt_invalid_goal` | uutils intentionally prints `invalid goal: 'invalid'` | `fmt: invalid width: ‘invalid’` — GNU's own confusing wording, matched |
| `test_fmt_width_invalid`, `test_fmt_width_too_big`, `test_fmt_width_not_valid_number`, `test_fmt_invalid_goal_width_priority`, `test_fmt_width_multiplication_overflow` | ASCII `'…'` quotes, no errno text | locale quotes `‘…’`, and `: Numerical result out of range` / `: Value too large for defined data type` appended where `xdectoint` sets errno |
| `fmt_reflow_unicode`, `test_fmt_knuth_plass_line_breaking` | (uutils' own algorithm) | same text — measured byte-for-byte against the reference, so kept as upstream wrote it |

## Upstream bugs found

None.