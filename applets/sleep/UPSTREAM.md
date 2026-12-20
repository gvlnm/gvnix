# `sleep` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/sleep` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/sleep`), plus the interval reader it calls: `src/uucore/src/lib/features/parser/parse_time.rs` at the same commit.

`sleep` is two things: an argument program and one call to a time-interval parser. Both are
reused as far as the contract allows. Upstream's own `sleep.rs` is 70 lines, and everything
in it that is not I/O or a `uucore` call is copied; the parser is reused **with its numeric
core replaced**, because the crates it sits on are not ones an applet may take. Nothing else
in this applet is fresh except the two doc helpers the contract requires (`help_text`,
`version_text`) and `Sleep::planned_interval` (the G9 wall-clock guard, see below).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `mod options::{NUMBER}` | `src/uu/sleep/src/sleep.rs` | **verbatim** (id `NUMBER`, same value name) | so `command()`/`parse()` read as upstream's. `HELP`/`VERSION` ids are ours: upstream gets those from clap |
| `uu_app()` → `args::command()` | same | **adapted** | same `infer_long_args(true)`, `args_override_self(true)`, the `Append` NUMBER argument with its `NUMBER` value name and the same help text role. Changed: `--help`/`--version` declared as long-only `SetTrue` flags with clap's automatic `-h`/`-V` disabled (GNU has no short options here — "Upstream bugs found" 2), no `.required(true)` on NUMBER (GNU's message is `missing operand`, "Upstream bugs found" 1), GNU's English text instead of `uucore::translate!`/`format_usage!`, and GNU's `long_options` order so the core's ambiguity wording matches glibc |
| `uumain()` (get the NUMBER list, hand it to `sleep()`) → `args::parse()` | same | **adapted** | the same operand collection; the missing-operand check is upstream's `UUsageError::new(1, "missing operand")` turned into a `UsageError` whose text is GNU's exactly (the core adds the program name, the "Try …" line, and exit 1, which is GNU's code here, so `USAGE_EXIT` stays at its default) |
| `sleep()` (the error list and the fold) → `parse()` + `SleepArgs::total()` | same | **adapted** | the same algorithm: parse every operand, report **each** failure (`show_error!` → one `invalid time interval …` line each, each naming the program), and only then sum with `Duration::saturating_add` (upstream's fold) — so an invalid operand means no delay at all, as in GNU. Upstream's `UUsageError::new(1, "")` becomes the multi-line `UsageError` |
| `thread::sleep(sleep_dur)` → `run::run` | same | **adapted** | `ctx.sleep(d)` instead (spec card §7.1): the core's sleep is cancellable, and an applet thread that sleeps unconditionally cannot answer SIGINT (G7.5). `Flow::Stop` → `Status::cancelled()` (130), which is what a SIGINT-killed GNU `sleep` gives. Upstream writes nothing to stdout; so do we, and `--help`/`--version` are printed through `io.out()` instead of clap writing to the process's stdout |
| `parse_time::from_str` → `upstream/parse_time.rs::from_str` | `src/uucore/src/lib/features/parser/parse_time.rs` | **adapted** (approach 2: the interface and the rules are upstream's, the numeric core is not) | kept: the name and signature shape (`from_str`, no unit-suffix flag), the suffix table `[('s',1),('m',60),('h',3600),('d',86400)]`, the `Duration::MAX` saturation on overflow, the "not zero but below 1 ns → 1 ns" floor, the `0` answer for `-0`, the accept/reject set, and the message text `invalid time interval …`. Replaced: everything that turns the text into a number — see the next row |
| `num_parser::parse` + `extendedbigdecimal` (the numeric core upstream calls, 1480 lines) | `src/uucore/src/lib/features/parser/num_parser.rs`, `src/uucore/src/lib/features/extendedbigdecimal.rs` | **fresh** in `upstream/parse_time.rs` | those two files sit on the `bigdecimal`, `num-bigint`, `num-traits` and `num-derive` crates, which are not dependencies an applet may take (04 §1; spec card §11 allows nothing beyond `gvnix-applet-api` and its re-exports), and none of them is in the workspace tree. The replacement reads the same grammar — glibc `strtod`'s: leading C whitespace, an optional sign, a decimal or hexadecimal float with the C99 exponent rules, the `inf`/`infinity`/`nan` words, longest match — and then computes the interval **exactly in integer arithmetic** (a `u128` mantissa and a base-10 or base-2 scale) instead of over a BigDecimal. The accept/reject set and the sign rule were pinned against the pinned GNU with a 91-row `gnu-diff` matrix, all identical |
| the sign rule (`x < 0` → invalid) | `parse_time::from_str` (`if !bd.is_negative()`) | **adapted** | GNU tests the sign of the *parsed double*, so `-1e-500` is valid (its magnitude rounds to `0.0`) and `-0.0000000001` is not. That needs the IEEE round-to-nearest-even tie point 2⁻¹⁰⁷⁵, which the fresh code compares exactly with integers (`at_or_below_double_tie`); proven row by row in `tests/gnu-diff.yaml` (`-2e-324` accepted, `-3e-324` rejected, `-0x1p-1075` accepted, `-0x1p-1074` rejected) |
| `uucore::display::Quotable` (operand quoting in the message) | — | not used | the applet uses the contract's `quote_name(.., QuoteStyle::Locale)`, which is GNU's ‘…’ with C escapes ("Upstream bugs found" 3) |
| `#[uucore::main]`, `uucore::clap_localization::handle_clap_result`, `crate_version!`, locales | `src/uu/sleep/src/{sleep.rs,main.rs}`, `src/uu/sleep/locales/*.toml` | not needed / **fresh** | the multicall binary is the core's dispatcher, exit codes are `Status`, help/version text names gvnix (as `echo`/`basename`/`dirname` do), and gvnix has no message catalogue yet — the same choice the other applet branches made |
| uucore's own `#[test]`s for `parse_time` (`test_no_units`, `test_units`, `test_overflow`, `test_underflow`, `test_zero`, `test_hex_float`, `test_infinity`, `test_nan`, `test_no_capital_letters`, …) | `parse_time.rs` (their `mod tests`) | **not copied**; equivalent assertions written in `upstream/parse_time.rs` with GNU as the source of truth | they are uucore's unit tests, not part of `tests/by-util/test_sleep.rs`, so `xtask uutils-tests` does not count them. The ones that matter (suffixes, the overflow/underflow saturation, hex floats, `inf`/`nan`, the capital-letter rules) are re-stated against recorded GNU output instead. Our `from_str` has no `allow_suffixes` flag either: `sleep` always allows them, and the uucore-internal callers that pass `false` (and the octal/binary bases they exist for) are not part of this applet |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_sleep_stops_after_sigsegv` | Upstream kills the child with `kill_with_custom_signal(SIGSEGV)`, whose argument is `nix::sys::signal::Signal`. `nix` is not a dependency an applet may take (04 §1), and `gvnix-test` does not re-export it (it re-exports `rlimit` only), so the test cannot be written in this crate without a new dependency. `CONTRACT_REQUEST.md` asks for that re-export. The behaviour itself is covered: `sleep-cancel`, `sleep-cancel-infinite`, `sleep-cancel-upstream` and `sleep-panic-isolation` in the pipeline suite send a real signal to a real process during a long or endless interval and require it to stop, with no output, within the stated budget. |
| `test_sleep_stops_after_sigbus` | same |

All 23 remaining upstream tests in `tests/by-util/test_sleep.rs` are ported to
`tests/uutils.rs` with their upstream names and pass
(`cargo xtask uutils-tests sleep` → "25 upstream tests, 23 ported, 2 excluded, 0
unaccounted", 31 passed, 0 failed — the count is above the 23 because the five
`#[rstest]`-only tests, which `xtask upstream` does not list, were ported as well).

## Adapted upstream tests

Ported tests whose text or attributes changed; each change is marked `// gvnix:` in the file.

| Test | Change | Why |
|---|---|---|
| `test_invalid_time_interval`, `test_negative_interval`, `test_sleep_when_input_has_trailing_whitespace_then_error`, `test_sleep_when_input_has_only_whitespace_then_error`, `test_sleep_when_multiple_input_some_with_error_then_shows_all_errors`, `test_invalid_duration` | `'x'` → `‘x’` in the expected message | GNU coreutils 9.4 quotes an operand with U+2018/U+2019 (recorded from the reference container as `sleep-invalid`, `sleep-err-*`), upstream's tests carry ASCII quotes ("Upstream bugs found" 3) |
| `test_sleep_no_argument` | `stderr_contains("the following required arguments were not provided")` → `stderr_contains("missing operand")` + `code_is(1)` | GNU's message and exit code ("Upstream bugs found" 1) |
| `test_sleep_when_input_has_leading_whitespace_then_no_error`, `test_sleep_when_input_has_trailing_whitespace_then_error`, `test_sleep_when_input_has_only_whitespace_then_error`, `test_valid_hex_duration`, `test_invalid_duration` | `#[rstest]` case tables become explicit loops with the case names kept as comments | gvnix does not take the `rstest` dev-dependency (04 §1). Values and assertions unchanged |
| `test_cmd_result_signal_when_invalid_signal_name_then_panic` | `#[rstest]` + `#[should_panic]` → `catch_unwind` per case | a single `#[should_panic]` would stop at the first case; each case must actually be checked |
| `test_uchild_when_kill_and_timeout_higher_than_kill_time_then_no_panic`, `test_ucommand_when_run_with_timeout_higher_then_execution_time_then_no_panic` | `#[rstest] #[timeout(..)]` → plain `#[test]` | no `rstest`; the child is killed immediately / the ceiling cannot be reached for another reason |

## Upstream bugs found

Differences between the vendored upstream and the pinned GNU coreutils 9.4, each proven by
running GNU in the reference container (`cargo xtask gnu-run sleep -- …`) and recorded as a
golden case. Nothing here is a bug in *our* copy: we follow GNU.

1. **`sleep` with no operand: clap's message, not GNU's.** `uu_app()` marks NUMBER with
   `.required(true)`, so upstream fails inside clap with "the following required arguments
   were not provided:" plus a usage block; its own test asserts that text. GNU's `sleep.c`
   checks `optind == argc` and prints `sleep: missing operand` + the "Try …" line, exit 1.
   We match GNU (`parse()` produces it; golden `sleep-missing-operand`).
2. **A vertical tab before the number.** Upstream trims the operand with
   `trim_ascii_start()` — Rust's ASCII whitespace, which does **not** include 0x0B — while
   GNU lets `strtod` skip C `isspace`, which does. `sleep $'\v0.1'` exits 0 in the reference
   container (golden case `sleep-leading-vt-tab-nl`, recorded from GNU); ours accepts it
   because `skip_space` lists 0x0B and 0x0C. No upstream test covers a VT.
3. **The quotes in `invalid time interval …`.** Upstream's expected text (in its own tests)
   uses ASCII `'x'`; GNU quotes the operand as `‘x’` in a UTF-8 locale, escaping control
   bytes (`‘\t0.1s \n ’`) and invalid bytes (`‘\377’`). We use the contract's
   `quote_name(…, QuoteStyle::Locale)`, whose output the recorded GNU bytes match exactly —
   including the backslash and control-byte escapes, which upstream's tests never show.
4. **`sleep -1` is an option error, not an interval error.** Upstream's
   `test_sleep_negative_duration` passes `-1` and only requires failure, which is true for
   both readings; GNU's optstring has no `-1`, so `sleep -1` is
   `sleep: invalid option -- '1'` and a *negative interval* is only reachable through `--`
   (`test_invalid_time_interval` and `test_negative_interval` do use `--`, correctly). Not a
   code bug, but the reason our tests pin the message rather than just the failure, and the
   reason `04 §2`'s option check (not the applet) produces it.
5. Not a difference, but worth recording because it decided an implementation choice:
   upstream's parser accepts octal and binary integer literals (`0b`, `0o`) only for
   `ParseTarget::Integral`, and `sleep` asks for `Duration`, so `0b1`/`0o17` are invalid
   there too — the same answer GNU gives (rows in `tests/gnu-diff.yaml`). Had the shared
   parser been reusable, that was the trap to watch.
