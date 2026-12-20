# `echo` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/echo` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/echo`)

Everything reusable was copied: the whole option scan (`Options`, `is_flag`,
`filter_flags`) is verbatim in `src/upstream/echo.rs`, and `run()` keeps the structure of
upstream `execute()`. What is not verbatim is only the I/O boundary, plus the argument
*parsing*, which upstream does not have (its `uumain` scans argv itself and uses clap only
for `--help`) while the gvnix core insists on running clap first (04 §2).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `Options` (+ `Default`) | `src/uu/echo/src/echo.rs` | verbatim (+ `PartialEq`/`Eq` derives) | pure; the derives are for the parse unit tests |
| `is_flag` | `src/uu/echo/src/echo.rs` | verbatim | pure; already uses `OsStr::as_encoded_bytes`, no uucore |
| `filter_flags` | `src/uu/echo/src/echo.rs` | verbatim | pure |
| `filter_flags_vec` | call site in `uumain` | fresh (3 lines) | `parse()` holds a `Vec<OsString>`; keeps `filter_flags` untouched |
| `filter_flags_posix` | `uumain`, the `POSIXLY_CORRECT` branch + `Options::posixly_correct_default` | adapted (extracted from `uumain`, same rules) | upstream inlines it; `parse()` has no environment (04 §2), so both readings are computed there and `run()` selects with `ctx.env()` |
| `uumain` → `args::parse` / `args::reading` | `src/uu/echo/src/echo.rs` | adapted (same shape as upstream: scan the arguments the program was given, from `ctx.args` since api-0.3) | typed `EchoArgs`; the `argc == 2 && (--help \|\| --version)` test from GNU `echo.c` is kept exactly, including "not in `POSIXLY_CORRECT` mode" |
| `uu_app()` → `args::command()` | `src/uu/echo/src/echo.rs` | fresh (one all-data positional, whose values are never read) | the core still calls `command()` on argv before `parse()` (04 §2, `registry::Adapter::parse`), so it must accept every argument vector instead of rejecting `-x`; declaring `-n/-e/-E` there would let clap consume `-E` after data, which GNU does not. 04 §8: a `VERBATIM_ARGS` applet "reads its arguments from `ctx.args` … and declares no options in `command()` beyond what `--help` needs". Upstream never parses with clap either. |
| `uu_app()` option definitions → `args::help_command()` | `src/uu/echo/src/echo.rs` | verbatim apart from uucore localization; long names omitted (GNU has none for `-n/-e/-E`), `--help`/`--version` rows added as GNU lists them | used only to render `echo --help` (G11); parsing never sees it |
| `uu_app().print_help()`, `crate_version!` | `src/uu/echo/src/echo.rs` | fresh (`help_text`, `version_text`) | gvnix's own banner and license line; wording may differ from GNU (05 G11), every in-scope option is listed |
| `execute()` → `run::run` | `src/uu/echo/src/echo.rs` | adapted | same order (space between operands, escapes, trailing newline unless `-n`, `\c` ends everything). Writes through `io.out().bytes()` and returns `Flow::Stop` instead of writing to a `StdoutLock`. |
| `parse_escape_only(bytes, OctalParsing::ThreeDigits, EscapeSet::WithoutUnicodeAndQuote)` | `src/uucore/src/lib/features/format/…` | not copied — the contract's own helper `EscapeDecoder::echo()` | 04 §1 forbids `uucore` as a dependency; 04 §4 lists `EscapeDecoder::{echo,…}` as the shared helper for exactly these dialects (`\0NNN`, `\xHH`, `\c`, no `\u`) |
| `env::var_os("POSIXLY_CORRECT")` | `uumain` | `ctx.env("POSIXLY_CORRECT")` | 04 §7 forbids `std::env` |
| upstream `#[test]`s in `src/uu/echo` | none exist | n/a | |
| unit tests for the scan | `tests/by-util/test_echo.rs` (argument cases) | adapted to call `filter_flags` directly | covers the pure logic on its own, independently of how the arguments reach `parse()` |

## Excluded upstream tests

None: all 65 tests in `tests/by-util/test_echo.rs` are ported to `tests/uutils.rs` under
their upstream names, and all 65 pass
(`cargo xtask uutils-tests echo` → 65 upstream, 65 ported, 0 excluded).

## Adapted upstream tests

One ported test was edited; the change is marked `// gvnix:` in the file:

| Test | Change | Why |
|---|---|---|
| `full_version_argument` | regex `^echo \(uutils coreutils\) …` → `^echo \(gvnix <version>\)` + `no_stderr()` | the banner names gvnix and `AppletMeta.version`; the behaviour (recognized only as the sole argument, stdout, exit 0) is unchanged |

The `posixly_correct` module (`ignore_options`, `process_n_option`, `process_escapes`) is
ported verbatim and passes: `filter_flags_posix` + `ctx.env("POSIXLY_CORRECT")` reproduce
GNU's rules, checked against the reference container and recorded as four golden cases
(`echo-posixly-correct-*`).

## The `--` gap and its resolution (api-0.3)

While the branch was based on `api-0.2`, four ported tests (`test_double_hyphens_at_start`,
`test_double_hyphens`, `test_flag_like_arguments_which_are_no_flags`,
`test_backslash_n_last_char_in_last_argument`), the G4 case `echo-double-dash`, and three
G5 rows failed: the core handed the arguments only to clap, and clap removes a *leading*
`--`. `CONTRACT_REQUEST.md` asked for the applet's argv in `ParseCtx`; api-0.3 added
`ParseCtx::args` (04 §8), `parse()` now calls upstream `filter_flags` on it, and everything
listed above passes. The request file was removed once resolved, as review asked.

## Upstream bugs found

None. (Upstream is right: its `uumain` scans argv itself and never lets a parser see `--`.
The gap was in our core, and api-0.3 closed it.)
