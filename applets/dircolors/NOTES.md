# `dircolors` notes

## Known differences from GNU

Two, both outside real use:

- One diagnostic, deferred to an API change: an **unrecognised keyword that is not
  UTF-8** is printed by GNU as its raw bytes, but `ErrRecord.message` is a `String`, so the
  bytes go through `String::from_utf8_lossy` and print as the replacement character
  (parse.rs; noted for the round 1 review).
- **TERM globs in corners no terminal or database uses** (12 of 1,377 TERM × glob pairs,
  measured in the round 1 and round 2 reviews against GNU 9.4 on Ubuntu 24.04): with a
  non-ASCII `$TERM`, glibc's `fnmatch` matches `??` and `[[:alpha:]]` against `TERM=é`
  (two bytes), the port's matcher does not; and POSIX collating symbols and equivalence
  classes (`[[.a.]]`, `[[=a=]]`, `[[.-.]]`) are not supported: GNU matches `a` and `-`,
  the port matches the literal `[]`.

Every other measured difference from round 1 is fixed: the `--version` text (B2, now gvnix's own), the last-of-`-b`/`-c` order (S1, now
clap's `indices_of`), the unterminated `[` and the unknown `[:foo:]` class (S3), the
`SHELL` trailing-slash rule, and the memory a large config costs (below).

`cargo xtask gnu-diff dircolors`: see the case count in PR.md — the matrix grew in round 1
(`--`-through rows, `-c --sh`, the `SHELL` trailing-slash envs, the odd-keyword and
odd-glob config fixtures). Every golden expectation was recorded from the reference with
`--record-from-gnu`, not written by hand.

The subtleties the spec card §7 measures are all in the ports, each pinned by a named case:

1. the shell comes from `$SHELL` only when neither `-b` nor `-c` was given, and the basename
   must be exactly `csh`/`tcsh` (`/bin/xcsh` is Bourne); with neither, exit 1 with the
   `no SHELL environment variable…` message (`dircolors-shell-missing`);
2. entries after a `TERM`/`COLORTERM` line apply only while `$TERM` (resp. `$COLORTERM`)
   matches one of its globs, and unset or empty `TERM` is `none` (`dircolors-file-term`,
   `dircolors-no-term`, `test_term_matching`);
3. with no matching section, the built-in database still answers, with `LS_COLORS='';`
   (`dircolors-no-term`);
4. `--print-ls-colors` writes `ESC[<value>m<key>\t<value>ESC[0m` per line and never escapes
   inside it (`dircolors-print-ls`);
5. an unknown keyword is reported only inside an *applying* section — outside one it is
   skipped silently (`dircolors-bad-keyword`, `dircolors-bad-keyword-silent`);
6. `-p` with an operand reports both the extra-operand error and the
   `file operands cannot be combined…` line, exit 1 (`dircolors-p-with-file`);
7. the last of `-b`/`-c` wins by *position in argv* — across `--`, through operands and
   short clusters (`-b -c -- f` is C shell, `-c -b -- -x.conf` is Bourne), by clap's
   `indices_of` rather than a token rescan (round 1, S1);
8. the `$SHELL` basename is GNU's `last_component`: trailing slashes are part of it, so
   `/bin/csh/` and `/usr/local/bin/tcsh//` name the empty string and are **Bourne**
   (round 1); the gnu-diff envs pin both.

## Deliberate deviations

None from GNU's bytes. These are gvnix-side decisions the card left to us, recorded for
review:

- **The schema fields are `StrOrBytes`, and the mask is constant.** Card §4.1: `line`,
  `key`, `value` are present in every row of every invocation. The reference's input can
  hold bytes that are not text (config files are read as bytes, and 04 §7 forbids lossy
  conversion), so the fields carry `Value` rather than `String`; the three `describe`/
  `--emit jsonl` structured cases pin the shape.
- **`-p` describes the text schema, not the row schema.** `--print-database` emits the
  database verbatim as `OutputKind::Bytes` (`-p` output is one text stream with no rows —
  the `TERM`/comment lines are not LS_COLORS entries), so `gvnix describe dircolors -p`
  answers with the text schema's fields `line`, `lineno` (`dircolors-describe-db`).
  `gvnix describe dircolors -b` answers with `line`, `key`, `value`.
- **`describe` cases carry an explicit `-b`.** `gvnix describe` parses with an empty
  environment (`crates/gvnix-cli/src/query.rs`), and a bare `dircolors` needs `$SHELL` to
  know which syntax to describe; `-b` makes the invocation answerable without one. This is
  a property of the harness, not of the applet.
- **`--help` carries GNU's text verbatim** (`src/gnu_help.txt`, recorded with `gnu-run`,
  compared byte-for-byte by a `src` unit test), where `printenv` writes gvnix's own.
  Rationale: this applet's help is a table of GNU's keywords and the reference's wording is
  the contract users diff against, and the bytes are small and frozen by golden comparison
  anyway. The alignment quirks (two spaces before `display`/`output`, the blank line before
  the Try line's spacing) are GNU's and stay GNU's. **`--version` is gvnix's own text**
  (`args::version_text()`, the `yes`/`expr` shape with the GPL-3.0-or-later licence line):
  08 §2 forbids printing GNU's version/authorship text, and `cargo xtask lint-applet`
  enforces it (review round 1, B2 — this answers the open question below).
- **The empty-database wrapper is written by `run`, not by the `TextFormatter`.** A failed
  config prints *nothing at all* (measured: `TERM *` + a bad keyword on stdin → empty
  stdout, exit 1), but an empty-but-successful database prints the wrapper
  (`LS_COLORS='';` + `export LS_COLORS`). `TextFormatter::header_without_rows` is consulted
  on every rowless finish — including failures — and cannot tell the two apart, so
  `header_without_rows` returns `false` and `run` writes `text::empty_run_bytes` itself
  when a successful run accumulated no entries. The formatter's hook is unused elsewhere.
- **An iterative `fnmatch` backtracker instead of a crate.** Card §11 forbids new
  dependencies (`glob`/`fnmatch` crates are out); `src/glob.rs` is the same shape as
  `applets/du/src/exclude.rs`'s matcher — a fresh iterative backtracker, *not* a port of
  `lib/fnmatch_loop.c` (round 1, S3 corrected the comments that claimed one) — with GNU's
  `fnmatch` corner cases measured against the reference (bracket negation with `!` and `^`,
  ranges, an unterminated `[` matching a literal `[`, an unknown `[:name:]` class matching
  nothing).
- **The applied entries live in one blob, not per-entry `Vec`s** (round 1: the review
  measured 139 MB RSS on a 1M-line config against GNU's 30 MB). Diagnostics stream out as
  their line is read, and `ParseOutcome` keeps the applied `key=value` regions in one
  growing buffer with `(offset, len)` spans — the same shape as GNU's single `LS_COLORS`
  string. The same 1M-line config now costs 60 MB (baseline 30 MB, so within the 64 MiB
  growth a `bounded_memory: true` applet allows), and a 2M-line config of nothing but bad
  lines holds no entries at all; the output is byte-identical to before.

## Open questions for review

None. Round 1 answered the `--help`/`--version` one: `--help` keeps GNU's text (house
style), `--version` is gvnix's own (08 §2).