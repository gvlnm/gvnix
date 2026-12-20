# `unexpand` upstream notes

Vendored: `vendor/uutils-coreutils` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`.
Vendored and read: `src/uu/unexpand/src/unexpand.rs` (805 lines) and
`tests/by-util/test_unexpand.rs` (44 tests). Line numbers below are in the vendored file at
that pin.

The **behaviour** reference is GNU coreutils 9.4, not uutils: `src/unexpand.c` and
`src/expand-common.c` of `coreutils-9.4.tar.xz`. The worktree keeps no copy of that source and
the pinned container image installs only the Ubuntu *binary* package `coreutils=9.4-3ubuntu6.3`
(`tests/gnu-ref/Dockerfile`), so the C line numbers cited in NOTES.md and here were read against
that tarball on 2026-12-04, and every *behaviour* claim was measured in the pinned reference
container with `cargo xtask gnu-run`. Upstream's Rust is the model for the *shape* of the code;
wherever its behaviour is not the reference's, the reference wins and the difference is listed
under "Upstream behaviour that is not GNU's".

## Approach

| Upstream item (file:line) | Our code | Approach | Reason |
|---|---|---|---|
| `mod options` (`FILE`, `ALL`, `FIRST_ONLY`, `TABS`, `NO_UTF8`) :139 | `src/upstream/unexpand.rs::options` | adapted | the same ids minus `NO_UTF8`: `--no-utf8` is a uutils extension every applet gets, and GNU's unexpand has no such option (its optstring is `",0123456789at:"`, `unexpand.c:272`), so the port refuses it like any other unknown option |
| `const DEFAULT_TABSTOP: usize = 8` :20 | `upstream/unexpand.rs::DEFAULT_TAB_SIZE: u64` | adapted | GNU has no named default: the 8 is the literal at the end of `finalize_tab_stops` (`expand-common.c:263-266`), where `tab_size`, `extend_size` and `increment_size` are `uintmax_t` (`expand-common.c:32-38`) and so is the column (`unexpand.c:134`) — one `u64` each here |
| `expand_shortcuts` + `is_digit_or_comma` :198, :191 | `upstream/unexpand.rs::option_events` | rewritten | upstream rewrites an argument that starts with `-` and holds digits and commas into `--tabs=…` before clap sees it. That is not glibc's rule: the optstring `",0123456789at:"` makes every digit and `,` a *valueless option character*, `main` accumulates the digit run (`DECIMAL_DIGIT_ACCUMULATE`, `unexpand.c:296-306`) and hands `parse_tab_stops` the remainder at `,`, so `-4,8` is one token with a list, `-at4` is `-a` then the stop 4, and `-t --help` hands `--help` to `-t` as its *value* instead of printing help. `option_events` replays that scan in glibc's order |
| `TabConfig { increment_size, extend_size }` :147 | `upstream/unexpand.rs::TabStops::{extend, increment}` | adapted | the same two optional values, but upstream refuses a second qualifier *inside* `parse_tabstops` with `InvalidCharacter("+")` (:100-103, :66), while GNU keeps both until after the option loop and refuses there with `'/' specifier is mutually exclusive with '+'` (`expand-common.c:247`); and GNU's `+0`/`/0` leave the specifier **unset** (C truthiness, measured), which an `Option<usize>` set to `Some(0)` cannot express |
| `parse_tab_num` :36 | — | not ported | one `usize::parse` per word with `ParseError::{TabSizeCannotBeZero, TabSizeTooLarge, InvalidCharacter}`; GNU's `parse_tab_stops` (`expand-common.c:128-230`) is a byte machine that keeps scanning after an overflowing digit run (`99999999999999999999x` prints *two* messages), clears `have_tabval` at a separator (so `4,+/` sets no increment), accepts blank as well as comma separators, and quotes *from the offending byte to the end of the argument* (`-t 1,5x,9` names `‘x,9’`). `Err(Vec<String>)` carries the messages GNU printed before its `exit (EXIT_FAILURE)` |
| `parse_tabstops` :49 | `upstream/unexpand.rs::TabStops::parse_list` | rewritten | same surface as the row above, at the level of the whole argument |
| `struct Options` + `Options::new` :153, :160 | `src/args.rs::UnexpandArgs`, `parse` | rewritten | the row model splits `parse` (plan-time) from the run (`04 §3`); the repeated `-t`/obsolete digits reach `parse` as `option_events`, because each occurrence *appends* to one list (`-t 4 -t 8` uses stops 4 and 8, `-t 8 -t 4` is refused) rather than overriding |
| `validate`/`finalize` (no separate upstream counterpart; `expand-common.c` `validate_tab_stops` :232, `finalize_tab_stops` :259) | `upstream/unexpand.rs::TabStops::{validate, finish}` | fresh | upstream folds the ascending check into the tail of `parse_tabstops` (:124); GNU runs them once, after the whole option loop (`unexpand.c:313`), which is why `-t 0 -t x` prints only the in-loop message and why `--help` can be reached before them |
| `uu_app()` :238 | `src/args.rs::command()` | adapted | the same two options as upstream minus `-f`, plus the obsolete surface, but the usage line and help rows are GNU's (`unexpand.c:76-97`), the digits and `,` are declared as *valueless* short flags (mirroring the optstring) with `args_override_self(true)` so a repeated `-t` is not a clap error, `-t`'s value takes `allow_hyphen_values` (measured: `-t -4`, `-t --help` are tab lists), and no clap help/version handling: `--help`/`--version` are answered in `run` in glibc's order |
| `uumain` :231 + `unexpand` :673 | `src/lib.rs` + `src/run.rs` | rewritten | the plan/run split and `Status`/`RunError` of `04 §3`; exit status comes from `io.status()` |
| `open(path)` :298 | `src/run.rs` via `StageIo` operands | rewritten | the core opens operands and authorizes them (`unexpand.read`); `-` is stdin and no operands means the stage input, as in `set_file_list` (`expand-common.c:309-320`) |
| `next_tabstop` :319 | `upstream/unexpand.rs::TabStops::next_tab_column` | rewritten | GNU's `get_next_tab_column` (`expand-common.c:275-303`) returns an absolute column and keeps a `tab_index` the line walks forward (and `\b` walks back); upstream searches from 0 per tab. The saved index is what makes a long stop list linear — bench `unexpand-2` |
| `write_tabs` :368 | `upstream/unexpand.rs::Unexpander::{write_pending, put}` | adapted | the same idea — a pending blank run is emitted as tabs where it reaches a stop — but GNU's run buffer is one blank (`pending_blank`, `unexpand.c:119,185-231`) and the decision of *swallow* or *emit as itself* is `one_blank_before_tab_stop` (`unexpand.c:191-231`), which the port transcribes branch for branch |
| `CharType` + `classify_char_at` :428, :453, `is_multibyte_blank` :440 | — | not ported | upstream decodes UTF-8 (`char_info_at`, :466) and advances the column by *display width*, and treats U+3000-class characters as blanks. GNU's `unexpand.c` tests `isblank(c)` per **byte** and never converts anything else: U+3000's bytes E3 80 80 are copied through (measured, golden `unexpand-multibyte`, uutils tests `unexpand_ideographic_space_*`, `unexpand_multibyte_utf8_gnu_compat`, `unexpand_wide_multibyte_char_width`) |
| `unexpand_buf` :504 | `upstream/unexpand.rs::Unexpander::feed` | rewritten | GNU's per-line state is `column`, `tab_index`, `prev_blank` (starting **true**, `unexpand.c:148`) and `convert` (`unexpand.c:152-250`); upstream's loop tracks its own width state and converts every blank-classified byte. The port transcribes the C, including the EOF pass (`unexpand.c:158` via `next_file`) that replays one `getc` before the last line goes out |
| `unexpand_file` :641 | `src/run.rs` operand loop | rewritten | upstream reads per file and returns on the first error; we drive `Input::chunks()`, report with `soft_error` and continue to the next operand. One `Unexpander` spans the whole run because GNU calls `next_file (fp)` from inside the line loop (`unexpand.c:158`) — and so does upstream: `unexpand` :687 carries `lastcol` across files. An operand ending without a newline carries its column to the next operand (golden `unexpand-backspace-between-operands`) |
| `mod tests` :697 (5 tests) | `src/upstream/unexpand.rs::tests` (23 tests) | ported + extended | upstream's module tests are re-pointed at the rewritten API in the file that owns the code; the measured behaviours (stop lists, `prev_blank`, the EOF pass, the grammar's messages) join them as unit tests |

`tests/by-util/test_unexpand.rs` — 43 of 44 upstream tests are ported to `tests/uutils.rs`
under their upstream names; one is excluded (below). `cargo xtask uutils-tests unexpand`
accounts for all 44.

## Upstream tests

44 upstream, 43 ported, 1 excluded (08 §1.1). Six of the ported tests carry expectations
that are **GNU's, not upstream's**, and each says so in the test:

| Test | Upstream's assertion at the pin | What the port asserts |
|---|---|---|
| `unexpand_init_0` | `-t4` behaves like the `-t2,4` *list* (` 1\n\t2\n\t 3\n\t\t4\n`) | the single stop 4: only the fourth line converts (` 1\n  2\n   3\n\t4\n`), measured with the pinned binary |
| `unexpand_first_only_2` / `unexpand_first_only_3` | `-f` is a short `--first-only` (:262) | GNU has no `-f`: `unexpand: invalid option -- 'f'`, exit 1 (measured; also golden `unexpand-err-first-only-short`) |
| `unexpand_ideographic_space_absorbed_into_tab` | four U+3000 are a blank run reaching a stop, converted to one tab | GNU counts bytes and only SP/HT are blanks: the run is copied through unchanged (measured) |
| `unexpand_multibyte_utf8_gnu_compat` | `1ΔΔΔ5   99999` converts to `1ΔΔΔ5\t99999` (5 display columns + 3 blanks reach the stop at 8) | byte columns: `1ΔΔΔ5` is 8 bytes, the blanks sit at 8..10, the next stop is 16 — unchanged (measured) |
| `unexpand_wide_multibyte_char_width` | U+FF0D is one width-2 column, so all six spaces convert: `．\tX` | U+FF0D is 3 bytes: only five of the six spaces reach the stop at 8, the sixth stays — `．\t X` (measured) |
| `test_tabs_with_invalid_chars` | Rust-style quotes (`'x'`) | the reference's `quotearg` in the C.UTF-8 locale: `‘x’` (U+2018/U+2019); `gvnix-test` pins `LC_ALL=C.UTF-8` |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_extended_tabstop_increment_overflow` | asserts `--tabs=<usize::MAX>,+1` is refused with `tab stop value is too large` — uutils' own overflow check (`parse_tabstops` :118). GNU 9.4 accepts the value (it fits `uintmax_t`) and later dies with `memory exhausted` because it preallocates a `max_column_width`-byte `pending_blank` buffer (`unexpand.c:141-143`): a host-dependent outcome (measured: stops up to 2^37 succeed on this 187 GB host; 2^38 and above die). This port has no preallocation (NOTES.md, "Known differences from GNU"), so it neither refuses the value nor exhausts memory, and there is no reference expectation to port against |

## Upstream behaviour that is not GNU's

1. **`-f` for `--first-only`** (:262): upstream declares a short `-f`. GNU's optstring is
   `",0123456789at:"` — no `f` — so `unexpand -f` is `invalid option -- 'f'` (measured). The
   port refuses it (golden `unexpand-err-first-only-short`); the two upstream tests that rely
   on it are ported as the reference's failure.
2. **Column by display width** (`char_info_at`, `is_multibyte_blank`): every multibyte case
   above. GNU is byte-wise; the port is byte-wise; the difference is pinned by the ported
   tests and golden `unexpand-multibyte`.
3. **Its own tab-value overflow refusal** (`parse_tab_num` → `TabSizeTooLarge`, and the
   `checked_add` at :118): upstream refuses values that do not fit `usize` inside its parser;
   GNU refuses only what does not fit `uintmax_t` (the quoted `tab stop is too large ‘…’`,
   measured) and then dies of allocation on hosts that cannot give it the buffer.
4. **`unexpand_init_0`'s expectation**: upstream's test expects the `-t2,4` list output for
   `-t4`. Whatever uutils computes there, the pinned GNU does not (measured), and the port
   carries the reference's output.

## Deliberately not ported

- Upstream's `mod tests` unit tests for `parse_tabstops`' error *text* (Rust-style quotes,
  `ParseError::Overflow`): the port's grammar tests assert the reference's messages instead
  (golden `unexpand-bad-list`, `unexpand-tab-stop-too-large`).
- Upstream's file plumbing (`open` :298, `unexpand_file` :641's per-file error return): the
  core owns operand opening and authorization (`04 §3`); `run.rs` drives the stage input.