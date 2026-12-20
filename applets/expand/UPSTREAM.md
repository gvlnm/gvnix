# `expand` upstream notes

Vendored: `vendor/uutils-coreutils` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`.
Vendored and read: `src/uu/expand/src/expand.rs` (523 lines) and
`tests/by-util/test_expand.rs` (46 tests). Line numbers below are in the vendored file at
that pin.

The **behaviour** reference is GNU coreutils 9.4, not uutils: `src/expand.c` and
`src/expand-common.c` of `coreutils-9.4.tar.xz`. The worktree keeps no copy of that source and
the pinned container image installs only the Ubuntu *binary* package `coreutils=9.4-3ubuntu6.3`
(`tests/gnu-ref/Dockerfile`), so the C line numbers cited in NOTES.md and here were read against
that tarball on 2026-12-04, and every *behaviour* claim was measured in the container
`gvnix-gnu-ref:02f2fcaa4b95`. Upstream's Rust is the model
for the *shape* of the code; wherever its behaviour is not the reference's, the reference
wins and the difference is listed under "Upstream behaviour that is not GNU's".

## Approach

| Upstream item (file:line) | Our code | Approach | Reason |
|---|---|---|---|
| `pub mod options` (`INITIAL`, `TABS`, `FILES`, `NO_UTF8`) :21 | `src/upstream/expand.rs::options` | adapted | same ids; `FILES` is `FILE` here, the name `fold`, `rev` and `nl` use; `NO_UTF8` dropped — `-U`/`--no-utf8` is upstream's extension and out of scope (card §3), so we reject it like GNU (`expand-err-no-utf8`) |
| `static DEFAULT_TABSTOP: usize = 8` :28 | `upstream/expand.rs::DEFAULT_TAB_SIZE: u64` | adapted | GNU has no named default: the 8 is the literal at the end of `finalize_tab_stops` (`expand-common.c:263-266`), where `tab_size`, `extend_size` and `increment_size` are `uintmax_t` (`expand-common.c:32-38`) and so is the column (`expand.c:115`) — one `u64` each here, never a `usize`-typed display width |
| `expand_shortcuts` + `is_digit_or_comma` :40, :189 | `upstream/expand.rs::option_events` | rewritten | upstream rewrites "an argument that starts with `-` and holds only digits and commas" into `--tabs=…` before clap sees it. That is not glibc's rule: the optstring is `"it:0::1::2::…::9::"`, so a digit takes the rest of *its own token* as an optional argument and `main` puts the digit back (`if (optarg) parse_tab_stops (optarg - 1)`). `-i4` (clustered flag + obsolete stop) and `-4x` (obsolete stop whose list is invalid) are mis-parsed by upstream's version, and the in-loop order of `-t`, the obsolete form and `--help` decides which message a run prints (the `expand-order-*` goldens, gnu-diff row `["-i4"]`, golden `expand-bad-list-attached` for `-4x`). `option_events` replays the scan in glibc's order instead of pre-rewriting argv |
| `enum RemainingMode` :33 | `upstream/expand.rs::TabStops::{extend, increment}` | rewritten | GNU keeps two separate file-scope values (`extend_size`, `increment_size`) and validates that both are not set ("`'/' specifier is mutually exclusive with '+'`"), which one enum cannot express |
| `tabstops_parse` :71 | `upstream/expand.rs::TabStops::parse_list` (+ `add_tab_stop`, `set_extend`, `set_increment`) | rewritten | upstream parses a joined string with `usize::parse` per word and returns the **first** `ParseError`; GNU's `parse_tab_stops` is a byte machine that keeps scanning after an overflowing digit run (`99999999999999999999x` prints *two* messages — golden `expand-tab-stop-too-large-then-invalid`), clears only `have_tabval` at a separator (so `4,+/` sets no increment — `expand-trailing-specifier-without-a-number`), accepts blank as well as comma separators, and quotes *from the offending byte to the end of the argument* (`-t 1,5x,9` names `‘5x,9’` — `expand-bad-list-in-the-middle`). `Err(Vec<String>)` carries the messages GNU printed before its `exit (EXIT_FAILURE)` |
| `struct Options` + `Options::new` :150 | `src/args.rs::ExpandArgs`, `parse` | rewritten | the row model splits `parse` (plan-time) from the run (`04 §3`); `Options`' `utf8` flag has no counterpart because `-U` is refused |
| `validate`/`finalize` (no upstream counterpart; `src/expand-common.c` `validate_tab_stops`, `finalize_tab_stops`) | `upstream/expand.rs::TabStops::{validate, finish}` | fresh | upstream folds both into `tabstops_parse`/`next_tabstop`; GNU runs them once, after the whole option loop, which is why `-t 0 -t x` prints only the in-loop message (`expand-order-zero-then-bad-list`) and why `--help` can be reached before them |
| `uu_app()` :217 | `src/args.rs::command()` | adapted | the same two options (`-i/--initial`, `-t/--tabs`) with `ArgAction::Append` for the repeated `-t`, but the usage line and the help rows are GNU's, the obsolete digits are declared `TakesValue` + optional so `-40` parses (see `OBS_LETTERS`), and no clap help/version handling: `--help`/`--version` are answered in `run` in glibc's order |
| `uumain`/`expand` :210, :465 | `src/lib.rs` + `src/run.rs` | rewritten | the plan/run split and `Status`/`RunError` of `04 §3`; exit status comes from `io.status()`, not `set_exit_code` |
| `open(path)` :258 | `src/run.rs` via `StageIo::open_operands` | rewritten | the core opens operands, authorizes them (`expand.read`) and hands us `Input`; `-` is stdin and no operands means the stage input, as in `set_file_list (optind < argc ? … : nullptr)` |
| `next_tabstop` :287 | `upstream/expand.rs::TabStops::next_tab_column` | rewritten | GNU's `get_next_tab_column` returns an absolute column and keeps a `tab_index` that the line walks forward (and `\b` walks back); upstream searches from 0 for every tab and re-derives the `+N` step from `tabstops[len-1]`/`tabstops[len-2]`. The index is what makes `expand -t 2,5,9,17,…` linear rather than quadratic — bench `expand-2` |
| `enum CharType` + `classify_char` :322, :332 | — | not ported | upstream decodes UTF-8 and counts the *display width* of every character (`char_width_at`), so a CJK character moves the column by 2 and an invalid byte by 1. GNU's `expand.c` counts bytes (`column++` for every byte that is not a tab or backspace). The reference is byte-wise, so we are byte-wise: `expand-high-bytes`, `expand-nul-only-line`, and the `utf8-multibyte`/`invalid-utf8` corpus rows of gnu-diff |
| `write_spaces` :353 | `upstream/expand.rs::Expander::spaces` | adapted | the same loop of bounded runs (a 256-byte `SPACES` table there, `PART_LIMIT` here), but the run goes into the line buffer and that buffer is handed to the port in pieces as it fills, in the text path: `printf 'a\\tb\\n' \| expand -t 1000000000` peaks at 5 888 KiB (measured, release binary). Upstream's own `test_large_tab_stop_without_tabs_does_not_allocate` (ported, passes) pins the other half — a huge stop with no tab in the line allocates nothing |
| `expand_buf` :365 | `upstream/expand.rs::Expander::feed` | rewritten | GNU's per-line state is `column`, `tab_index` and `convert` (`convert &= convert_entire_line \|\| !! isblank (c)`), with `c = ' '` assigned to the tab it expanded; upstream's `-i` test is a separate `init` flag and it re-scans the stop list per tab. The fast path (no tab, no backspace → write the buffer) is not ported: our buffer is a `Vec<u8>` line either way, so it would only copy twice |
| `expand_file` :443 | `src/run.rs` chunk loop | rewritten | upstream reads 4096-byte reads per file and returns on the first error (`show!`, `set_exit_code (1)`); we drive `Input::chunks()`, report with `soft_error` and continue to the next operand, and one `Expander` spans the whole run because GNU calls `next_file (fp)` from inside the line loop (`expand-backspace-between-operands`) |
| `mod tests` :482 | `src/upstream/expand.rs::tests` | ported | upstream's five module tests are re-pointed at the rewritten API, in the file that owns the code: `test_next_tabstop_remaining_mode_none`/`_plus`/`_slash` and `_plus_does_not_overflow` (which asserts a `+N` step never wraps) become `a_single_size_and_a_list_of_stops`, `beyond_the_last_stop_a_tab_is_one_space` and `a_slash_repeats_and_a_plus_restarts_from_the_last_stop`, driven through `next_tab_column` by `Expander::feed`; `test_is_digit_or_comma` becomes the separator asserts of `finalize_follows_the_three_rules_of_the_c_source` (`one("2 5")`, `one(",5,")`, `one("")`). The overflow rule those module tests guard is pinned again at `Step::TooLong` level by `a_stop_behind_the_column_is_input_line_is_too_long`; see "Upstream tests" |

`tests/by-util/test_expand.rs` — all 46 tests are ported to `tests/uutils.rs` (plus one of
our own, `test_tabs_shortcut_on_indented_file`, which is the operand half of the same
surface run against this applet's fixture). `cargo xtask uutils-tests expand` accounts for
46 upstream tests, 46 ported, 0 excluded, 0 unaccounted.

## Upstream tests

46 upstream, 46 ported, 0 excluded (08 §1.1). Three of them carry expectations that are
**GNU's, not upstream's**, and each says so in the test:

| Test | Upstream's assertion at the pin | What the port asserts |
|---|---|---|
| `test_wide_multibyte_char_width` | a full-width character moves the column by its **display width** (中 pads 6 spaces to column 8) | GNU's byte column: 中 is 3 columns, so 5 spaces; 😀 is 4, so 4 spaces. The same claim against the reference is golden `expand-high-bytes` and the `utf8-multibyte` gnu-diff rows |
| `test_tabs_with_invalid_chars` | `stderr_contains` with Rust-style quotes (`'x2'`) and `fails()` | the reference's whole stderr line: GNU's `quotearg` quotes (`‘x2’`), the `expand: ` prefix and exit 1 |
| `test_tabs_with_too_large_size` | `stderr_contains` with `'…'`, one message because `tabstops_parse` returns on the overflow | the whole line with GNU's quotes and exit 1; that GNU *keeps scanning* after an overflowing run is pinned separately, in `expand-tab-stop-too-large-then-invalid` and `expand-too-large-in-a-list` |

Two more were re-pointed at the API they actually test, and say so in a comment:
`test_args_override` (upstream's name is about its clap `args_override_self(true)`; the case
pins `-i` twice) and the five `mod tests` unit tests of `next_tabstop`/`is_digit_or_comma`,
ported to `next_tab_column` and `parse_list`.

## Upstream behaviour that is not GNU's

Found by reading the pinned source; each line says how we know, and every one of them is a
case in the golden suite or the gnu-diff matrix rather than an opinion.

- **A bare `-` disappears from argv.** `expand_shortcuts` (:189) rewrites any argument
  whose bytes after `-` are all digits or commas — and `"".chars().all(…)` is true — so for
  `expand -` the operand is dropped and only `FILES`' `default_value("-")` saves it. The
  accident is invisible in the output and fatal for `expand - -` (GNU reads standard input
  twice, the second read at EOF: golden `expand-operand-dash-twice`).
- **`-i4` is refused.** `is_digit_or_comma('i')` is false, so nothing is rewritten and clap
  sees `-i4` as a cluster whose second short is `4` — which `uu_app()` never declares
  (source, not measurement). glibc's optstring makes it `-i` plus the obsolete
  stop `4`, and two such arguments append to one list (goldens `expand-obsolete-two-digits-clustered`,
  gnu-diff row `["-i4"]`).
- **`-4x` is refused differently.** `-4x` is not all-digits-or-commas either, so upstream
  hands it to clap; GNU's `parse_tab_stops (optarg - 1)` reports
  `tab size contains invalid character(s): ‘x’` (golden `expand-bad-list-attached`).
- **One error per tab list.** Every refusal is a `ParseError` returned from
  `tabstops_parse`, so a list that overflows and then has a bad character reports one
  message where GNU reports two (`expand-tab-stop-too-large-then-invalid`), and a `5/6/7`
  list reports the first of GNU's two messages (`expand-slash-not-at-start`).
- **Repeated `-t` values are joined with `,`** in `Options::new` (:162) and re-parsed as one
  string. That agrees with GNU's append semantics for `-t 4 -t 8`, but it loses the fact
  that GNU's `extend_size`/`increment_size` are *file-scope globals*: for `-t 3,/4 -t 9`
  upstream's `is_specifier_already_used` is per-call state, so which of the two orders
  errors depends on the join, not on where the `/` was typed.
- **Columns are display widths** (see the `classify_char` row above).
- **A directory operand is checked with `path.is_dir()` on Windows and WASI only** (:258);
  on Linux it depends on the read failing. Ours goes through the core's `open_operands`,
  which is the same failure GNU has on the reference (goldens `expand-operand-is-a-directory*`).
- **`-U`/`--no-utf8` is accepted** and turns the decoder off. The reference has no such
  option, so accepting it would be a silently different tool; we refuse it as an unknown
  option like GNU does (`expand-err-no-utf8`, `expand-err-no-utf8-long`).

## Deliberately not ported

- `uucore` (`#[uucore::main]`, `UError`, `show!`, `set_exit_code`), the localization
  helpers (`clap_localization`, the `locales/*.ftl` strings) and `clap`'s `Command`
  machinery: the contract is `gvnix-applet-api` (04 §2) and the messages are compared
  byte for byte against GNU's, so the translated strings are only ever a template here.
  The error texts are re-spelled from the reference's output, and the `.ftl` file's wording
  is what told us the texts were meant to be GNU's.
- `char_width_at`/`icu` display widths (see above).
- Upstream's `BufWriter<Stdout>` and its `open()`; the core owns both ends (04 §3).
