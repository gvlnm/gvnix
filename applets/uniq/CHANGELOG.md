# `uniq` changelog

## 0.1.1 — regression tests for the uutils CVEs and audit findings (job 386)

- `docs/etc/cve1.md`'s Zellic row for `uniq` becomes a permanent test:
  `zellic-w-c-locale-counts-bytes` (text) — `-w 3 -c` under `LC_ALL=C` counts bytes, because
  in that locale a byte is a character. The two input lines share their first three bytes
  (`C3 A9 C3`) but not their first three characters (`ééx` / `ééy`), so they are ONE group of
  two; an implementation that counts characters keeps them apart. The expectation is GNU
  uniq 9.4's, recorded with `--record-from-gnu`.
- No behaviour changed: gvnix already answered like GNU. Only the test is new.

## 0.1.0 — unreleased

- The applet. One schema (`coreutils.uniq@1`: `line`, `count`, both `Free`), two actions
  (`uniq.read` always, `uniq.write` for a second operand), text mode byte-for-byte GNU 9.4
  (`printf "%7ju "` counts, the `--all-repeated`/`--group` delimiter placement, the trailing
  delimiter, a line always terminated even when the input's last one is not), and one
  `Renderer` behind both output paths (04 §9.1) so `--emit jsonl` and the plain text cannot
  drift apart.
- Bounded by construction (card pitfall 5, `bounded_memory: true`): a group's row is written
  when the group ends, and only the group's FIRST line is held. `-D` over a million identical
  lines, and a single 64 MiB line with no delimiter, stay in one line's memory (G7
  `uniq-bounded-mem`, G9 `edge-*`).
- `count` is computed only when something asks for it — `-c`, or a query, route or `fmt:`
  template that names it (card §4.1/§4.3). `gvnix uniq --sql "WHERE count > 1"` answers `uniq`
  text with no counts shown; `describe` and `explain` report the mask they settled. Plan
  lowering stays `Opaque` (card §4.2): adjacent-duplicate collapsing is not a `GROUP BY`, and
  no filter can precede a group's end.
- `AppletImpl::OPTIONS_IN_ORDER` is set: `uniq.c` checks its option *values* inside the option
  loop (`size_opt` at `uniq.c:600-603`, `:610-612`, `:620-622`; the two METHOD arguments
  through `XARGMATCH` at `uniq.c:585-587`, `:591-597`), so with `ctx.options_cut` the replay
  already answers the reference's message and the core's getopt error at a later argument never
  reaches the user (`uniq -f x -Q` says `x: invalid number of fields to skip`). The three
  conflict checks sit after the loop (`uniq.c:642-660`) and are skipped on a cut. The list with
  its line numbers is NOTES.md §7; the pairs are the `uniq-order-*` goldens, recorded from GNU.
- The obsolete `-N`/`+N` spellings follow the reference's accumulation and reset (a digit after
  a documented `-f` restarts the count, `-1 -0` is ten fields), which uutils' argument
  pre-filter does not do; its two tests that assert the other behaviour are excluded in
  UPSTREAM.md with the measurement that shows the reference disagreeing.
- Upstream reuse (08 §1.1): the comparison's data and rules come from `uutils/coreutils`
  0.12.0 `src/uu/uniq` — `Delimiters`, `Meta`, `keys_are_equal`, `should_print_delimiter`,
  `build_count_prefix` verbatim; the field/key bounds adapted into one `key_range`. Two upstream
  behaviours are NOT the reference's and are not used: the field separator (`isblank || '\n'`,
  `system.h:159-163`, not `is_ascii_whitespace`) and character counting for `-s`/`-w` (the
  reference counts bytes in every locale). Both are measured in NOTES.md §4-§5, and G5's matrix
  (1680 cases) is green with them.
- G10: the three rows of the spec card (`uniq`, `uniq -c` over `sorted-dups-1e6`, and `-D` over
  a million identical lines through a pipeline) run under the thresholds; the loop takes each
  line from the input's own buffer and copies only the line it holds, and the renderer holds no
  line, no key bounds and no comparison state for any run (`text.rs` writes what it is told),
  which is the case the card's first row measures.
- Group separators (`--group`, and `--all-repeated[=separate|prepend]`) are placed by the
  INPUT, not by the output: `run` keeps the reference's two flags over the lines it reads
  (`first_group_printed`, `uniq.c:344-349`/`:385`; `first_delimiter`, `uniq.c:431-443`) and
  hands the answer to the renderer — as an argument on the byte path, as a side row of
  `coreutils.uniq.sep@1` on the row path (`Output::side_row`, the mechanism `ls` and `comm`
  use; `--emit` never shows it). A group starts at every line that differs from the line before
  it, printed or not, so `a a b a a` with `--all-repeated=separate` puts its blank line between
  the two groups although the `b` between them is never printed; four equal rows cannot say
  which input they came from, so `text.rs::Renderer` writes and does not decide (review 1).
- `USAGE.md` (every option with its example and real output, the fields, `--sql`/`--emit`/
  routing/pipelines on them, what is planned), `NOTES.md` (each open question with its measured
  pair or source line), `UPSTREAM.md` (the approach per function, the excluded tests, the two
  upstream bugs).
