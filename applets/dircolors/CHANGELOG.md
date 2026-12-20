# `dircolors` changelog

## 0.1.0 — unreleased

- First implementation (M5.8, batch 8). Prints the shell commands that set `LS_COLORS` —
  from GNU's built-in database, or from a `FILE` operand (`-` for stdin) — matching GNU
  coreutils 9.4 byte for byte: `-b`/`--bourne-shell` and `-c`/`--csh`/`--c-shell` pick the
  syntax, the last of the two on the command line wins — by position in argv, through `--`
  and short clusters alike (round 1, S1: clap's `indices_of`) — and with neither the shell comes
  from `$SHELL`'s basename (`csh`/`tcsh` → C shell syntax, anything else → Bourne — the
  basename is GNU's `last_component`, so a trailing slash means Bourne; unset →
  the `no SHELL environment variable…` error, exit 1). Entries after a `TERM`/`COLORTERM`
  line apply only while the environment matches one of its globs; an unset or empty `TERM`
  is `none`. The escaping of `:`, `=`, `\`, `^` and `'` is GNU's `append_quoted`, the
  `--print-ls-colors` display lines (`ESC[<value>m<key>\t<value>ESC[0m`) never escape, and
  a config line without its second token reports `invalid line;  missing second token`
  with GNU's two spaces. A bad config prints nothing and exits 1; an empty good one still
  prints the wrapper (`LS_COLORS='';`).
- `-p`/`--print-database` prints GNU's 5481-byte built-in database verbatim;
  `--print-ls-colors` prints the display form. The pair is mutually exclusive, and either
  is mutually exclusive with a syntax flag — GNU's checks, in GNU's order, with GNU's
  wording (including the two-line `non shell syntax…` message and the curly-quoted
  `extra operand ‘f’`). `--help` carries the reference's text (NOTES.md); `--version`
  prints gvnix's own (08 §2, round 1: the licence line is gvnix's, never GNU's).
- Rows, not just bytes: kind `Source`, `InputKind::None`, schema `coreutils.dircolors@1`
  with `line`, `key` and `value` — all three present in every row of every invocation
  (spec card §4.1), all `StrOrBytes` so a config file that is not UTF-8 stays bytes (04
  §7). Lowering `opaque`, no pushdown. `-p` emits its verbatim bytes instead of rows.
- The database (`src/gnu_db.txt`, FSF's, header intact) is recorded from GNU 9.4; the
  parser (`src/parse.rs`) is derived from its `dircolors.c` under GPL-3.0-or-later (header
  on the file, 08 §2); the TERM globs are a fresh iterative `fnmatch` backtracker (spec
  card §11: no new dependencies — no `glob`, no `fnmatch` crate), with glibc's corner
  semantics: an unterminated `[` matches a literal `[` and an unknown `[:name:]` class
  matches nothing (round 1, S3). uutils' own database is a measurably older copy of GNU's
  and is not reused; UPSTREAM.md records where and why.
- Actions: one action, `dircolors.read` (class `Read`, no resources, no attributes),
  naming the `FILE` operands when there are any.
- Tests: 8 text + 4 errors golden cases recorded from the reference, 5 structured cases
  (`--emit jsonl`, `describe`), 4 pipeline cases, the edge suite (53 cases), a 31-row
  GNU differential matrix (**544/544 identical**), 26 unit tests, and 17 of the 19 upstream
  uutils tests ported (2 excluded with measurements, UPSTREAM.md).