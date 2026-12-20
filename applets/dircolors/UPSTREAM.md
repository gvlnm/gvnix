# `dircolors` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/dircolors` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/dircolors`, vendored 2026-12-07). Behaviour reference: GNU coreutils 9.4 (`src/dircolors.c`, `lib/fnmatch_loop.c`).

## Derived files (08 §2, gvnix is GPL-3.0-or-later since 2026-12-07)

- **`src/parse.rs` is derived from GNU coreutils 9.4 `src/dircolors.c`**
  (`parse_line`, `dc_parse_stream`, `append_quoted`, the `slack_codes`/`ls_codes` tables),
  Copyright (C) Free Software Foundation, Inc., GPL-3.0-or-later. The file carries the
  derivation header 08 §2 asks for. Review round 1 (B1) accepted it now that gvnix itself
  is GPL-3.0-or-later.
- **`src/gnu_db.txt` is GNU's built-in database, recorded from the reference.** It is the
  `G_line` array of coreutils 9.4 `src/dircolors.c:266-315` as `dircolors -p` prints it
  (byte-checked), 5481 bytes, including its FSF header — the all-permissive "Copying and
  distribution of this file … permitted provided the copyright notice and this notice are
  preserved" notice, which is kept intact, verbatim. This is the S2 credit the review asked
  for; THIRD-PARTY.md gains it at merge (its generator, `tools/release/third-party.py`, has
  no per-applet extra section to add it to).
- Everything else in `src/` is a fresh implementation measured against the reference, not
  derived code; `src/gnu_help.txt` is GNU's `--help` text (an interface text, house style),
  and `--version` prints gvnix's own (08 §2: never the upstream program's text).

Nothing in `src/` is copied from the vendored tree — `src/upstream/` is an empty placeholder, and G2's lint confirms no file there claims a vendor marker. `dircolors` is one of the few coreutils where upstream is *not* the closer source: its 548-line `dircolors.rs` reimplements the tool against its own copy of GNU's database (`src/uucore/src/lib/features/colors.rs`), and that copy is measurably older than the pinned reference (below). So the port follows **GNU 9.4's `dircolors.c`** (and, for the matcher, glibc `fnmatch`
semantics — see the glob row), with upstream read alongside as a second opinion on the pieces the reference leaves implicit — and where the two disagreed, `cargo xtask gnu-run dircolors -- …` decided.

## Approach per function

| Function / item | Upstream file | Reference source | Approach | Reason |
|---|---|---|---|---|
| `uumain` — the three output formats, the flag checks, the config sources | `src/dircolors.rs` (`uumain`) | `dircolors.c:420-560` | fresh port → `args.rs`, `run.rs` | The decision shape is upstream's too (`enum OutputFmt { Shell, CShell, Display }` and its prefixes/suffixes match GNU's), but the check order and the error texts are GNU's, and the reference's output is what the goldens record. |
| `parse_line`, `dc_parse_stream`, `dc_parse_file`, the keyword tables (`slack_codes`/`ls_codes`), `append_entry`, `append_quoted`, `guess_shell_syntax` | — (upstream has its own, with the keyword tables in `uucore::colors`) | `dircolors.c:60-160,280-400` | fresh port → `parse.rs`, `glob.rs` | Byte-for-byte against GNU: the two-space `invalid line;  missing second token`, the `'\''` quoting of `'`, the escape-carrying `^`/`\` alternation, the display lines that never escape. Upstream's tables and its `OutputFmt` suffixes were read and agree; its `parse_ls_colors` handling and its older database do not (see "Upstream bugs found"). |
| the `TERM`/`COLORTERM` glob match | `uucore::glob` use in `colors.rs` | glibc `fnmatch(3)` (measured; `lib/fnmatch_loop.c` was *not* ported) | fresh iterative backtracker → `glob.rs` | Spec card §11 forbids new dependencies, so no `glob`/`fnmatch` crate: `glob.rs` is an iterative backtracker written here (the same shape as `applets/du/src/exclude.rs`'s matcher), **not a port of `fnmatch_loop.c`** (round 1, S3: the doc comments used to claim one). Its corner semantics are measured against the reference: bracket expressions with `!`/`^` negation and ranges, `*`/`?` matching everything, an unterminated `[` matching a literal `[` (`TERM=[` against pattern `[`, and `x[` against `x[`, match in GNU 9.4 — pinned by `glob.rs`'s unit tests and the gnu-diff fixture `globs.cfg`; the ported `test_invalid_term_glob` runs with `TERM` unset and cannot see the difference), and a `[:name:]` whose name is not a known class making the whole bracket match nothing (`[[:foo:]]`, GNU included). |
| the built-in database | `uucore::colors::LS_COLORS` constants | GNU's compiled-in `G_line` array | recorded → `src/gnu_db.txt` (`-p` output) | 5481 bytes recorded from the reference with `cargo xtask golden dircolors --record-from-gnu dircolors-print-db`, not from upstream's constants — which are a different, older text (3450 bytes, missing three entries). |
| `--help`/`--version` texts | clap-generated (upstream) | `dircolors.c`'s `usage()`; `--version` is gvnix's own | `--help` recorded → `src/gnu_help.txt`; `--version` generated → `args::version_text()` | `--help` stays GNU's text verbatim (house style, every applet's `--help` is allowed to be), alignment quirks and all, printed before any other work as GNU does. `--version` is gvnix's text (`dircolors (gvnix 0.1.0)` + the GPL-3.0-or-later licence line), as `yes`/`expr` print it (round 1, B2 and 08 §2: it must never carry GNU's authorship claim; `cargo xtask lint-applet` enforces it). |
| `options`/`uu_app()` equivalent | `src/dircolors.rs` | GNU's `long_options` | adapted → `args::command` | Flags in GNU's `long_options` order; the optstring is `bcp` only, so there is no `-h` and no `-V` (measured: `invalid option -- 'h'`), and every long option is readable anywhere in argv, which is what an optstring without `+` means. |
| tests | `tests/by-util/test_dircolors.rs` | — | ported, 17 of 19 | See the two lists below. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_extra_operand` | Upstream expects straight quotes: `dircolors: extra operand 'file2'`. GNU 9.4 quotes in the locale's style — measured `cargo xtask gnu-run dircolors -- -p nope`: `dircolors: extra operand ‘nope’`, then the `file operands cannot be combined…` line and the Try line, exit 1. The reference wins; the shape is pinned by the golden `dircolors-p-with-file` and by the gnu-diff rows `-b nope.txt extra` / `-p nope.txt extra`. |
| `test_dircolors_for_dir_as_file` | Upstream's own message: `dircolors: expected file, got directory '/'`. GNU 9.4 has no such check — it opens the directory, the read fails and it reports `dircolors: /: read error: Is a directory`, exit 1 (measured). The reference wins; nothing of upstream's message is ported. |

Upstream's `test_print_ls_colors` is commented out in the tree (`/* … */`) and so is not one
of the 19; the behaviour it wanted is the golden `dircolors-print-ls` (and the gnu-diff
`--print-ls-colors` rows).

Four *fixtures* were excluded rather than their tests: `bash_def.expected`,
`csh_def.expected`, `ls_colors.expected` and `internal.expected` encode uutils' database,
not the reference's (measured: GNU 9.4's `TERM=screen -b` carries `*.crdownload=00;90`,
`*.dpkg-new=00;90` and `*.dpkg-tmp=00;90`, which upstream's copy does not, and `-p`
differs in whole). `test_internal_db`, `test_bash_default`, `test_csh_default`,
`test_overridable_args` and `test_ls_colors` are ported against GNU 9.4's own recordings
(`*.gnu94.expected` in `tests/fixtures/dircolors/`). `test1.*` and `keywords.*` are
verbatim upstream copies — measured byte-for-byte equal to GNU 9.4's output.

## Upstream bugs found

- **uutils' built-in database lags GNU's.** `uucore::colors`' database is missing
  `*.crdownload`, `*.dpkg-new` and `*.dpkg-tmp` (all `00;90`), and its `-p` text is a
  3450-byte rewrite rather than GNU's 5481-byte file. This is why the database here is a
  recording of the reference and why the four fixtures above were replaced. It is the one
  place where a user of uutils' `dircolors -p` would see different bytes from GNU's.