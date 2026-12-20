# `tsort` changelog

## 0.1.0 — unreleased

- First implementation (M5.8). Reads pairs of tokens — each pair is one relation "the first
  name comes before the second" — from the single FILE operand, or from the stage input when
  there is none, and prints one name per line in GNU 9.4's order. Separators are space, tab
  and newline and nothing else (`\r`, `\v`, NUL and every multi-byte sequence are name bytes);
  names are bytes end to end, never decoded, so a name may be invalid UTF-8 and comes back as
  it went in. A repeated relation is one relation; a name related to itself (`a a`) is a node
  and no edge, so it is not a loop. An odd token count is
  `input contains an odd number of tokens` and prints nothing at all. A loop prints everything
  printable first, then `input contains a loop:` and the members, each on its own stderr line,
  exit 1; two loops are two reports, in the order GNU's T8 finds them.
- The sort is **GNU's Algorithm T, not upstream's DFS** (`upstream/graph.rs`). Which valid
  order is printed is decided by three things `tsort.c` does and upstream does not: the initial
  queue is in `strcmp` order of the names, a node's successors are *prepended* to the queue, and
  when the queue empties every node is rescanned for a zero-predecessor one — and a loop is
  found by walking the `qlink` chain, not by a depth-first search. All four are pinned by
  golden cases (`tsort-name-order`, `tsort-two-chains`, `tsort-branch`, `tsort-two-loops`,
  `tsort-loop-chain`), because a different-but-correct order is a behavioural difference.
  Node names live in a byte arena with an open-addressed FNV-1a lookup table that is dropped as
  soon as the input ends, as upstream's `ByteInterner` does; `hashbrown` is not a dependency
  (spec card §11).
- The tokenizer is upstream's `parser.rs` (delimiter set, `memchr3`-style search, a `pending`
  buffer across chunk boundaries), cut into `feed`/`finish` because a stage is handed chunks by
  `StageIo` rather than owning a `BufRead`. The algorithm reports through a `Sink` trait so
  printing, cancellation and a downstream that stopped stay in `run.rs`.
- Argument handling replays glibc's option loop, because GNU 9.4's `tsort` has **no
  one-letter options**: `-h` and `-V` are `invalid option -- 'h'` / `-- 'V'` with exit 1, not
  help and version, `-w` (uutils' hidden POSIX no-op) does not exist here, `--help`/`--version`
  beat an invalid option or an extra operand by appearing first in argv, `--` ends the options,
  and an option after an operand still acts. A second operand is
  `extra operand ‘g’` (GNU's `quote()`, not a shell-quoted name), and only the *first* operand
  is opened. Long-option prefixes are matched as `getopt_long` matches them (`--vers`).
  `UPSTREAM.md` records every item, its approach, and the six differences found against the
  pinned upstream source.
- `describe()`: the shared text schema with `line` present and `lineno` permanently absent (a
  node belongs to no input line, spec card §4.1); `lowering: opaque`, no pushdown, output kind
  bytes. `actions()`: one `tsort.read` (`Action::paths`, so `-` and the absent operand are not
  claimed as resources), and nothing at all for a `--help`/`--version` invocation, which opens
  no file.
- Tests: 69 unit tests (97.6% line coverage), 35 text and 31 error golden cases recorded from
  GNU (the gate runs each text case twice, once through the row model → 70), 14 structured
  cases (`--emit`, `--sql`, `--select`, routing), 15 pipeline cases (30 with the row model)
  including a loop report travelling beside a pipe and a downstream that stops after one node
  of a 500 000-edge graph, 21 edge cases, and `cargo xtask gnu-diff tsort` at **620 cases
  identical** (10 corpus items × 31 argument vectors × both operand forms). All
  **25/25** upstream tests are ported (`cargo xtask uutils-tests tsort`: 0 excluded, 0
  unaccounted); four assert the reference's answer rather than upstream's and one runs at
  3 000 nodes rather than 100 000, each marked and motivated in `UPSTREAM.md`.
- Memory: `bounded_memory` is false and cannot be otherwise — the first node is not printable
  before the last token is read. G10 measures 1 000 000 tokens (500 000 relations, 1 000 000
  nodes): **194.8 ms against GNU's 262.0 ms (×0.74)** and peak RSS **75.7 MiB against GNU's
  111.1 MiB**. On a single cycle through all N nodes both implementations are quadratic; the
  released build's constant is ~6× better than the reference's (NOTES.md, "the slope of a pure
  cycle").
