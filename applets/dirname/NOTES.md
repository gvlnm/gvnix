# `dirname` notes

## Known differences from GNU

None for in-scope behaviour. Every case in the text suite (31), the errors suite (18), the
GNU differential matrix (62 argument vectors), the pipeline suite (11), and all 21 ported
uutils tests match the pinned GNU coreutils 9.4 in the reference container — including its
argument rules (options are parsed everywhere; `--` ends them), the glibc wording of every
usage error, and the exact bytes of every `-z` output.

## Deliberate deviations (approved by Claude)

- `dirname --help` and `dirname --version` print gvnix's text (`args::help_text()` renders
  `command()` with GNU's usage line, option rows and examples; `version_text()` is a
  `dirname (gvnix …)` banner like the `echo`/`basename` applets), not GNU's bytes. G11
  requires the in-scope options to be listed, not GNU's wording, so the two rows whose
  *bytes* are the help/version text are kept out of the G5 matrix; their **recognition** is
  GNU's exactly: any unambiguous long abbreviation works (`--z`, `--zer`, `--he`, `--ver`),
  and one of `--help`/`--version` ends option processing right there (api-0.4, 04 §2), so
  `dirname --help --definitely-invalid` prints the help and exits 0 as GNU does while
  `dirname --definitely-invalid --help` is an error in both. `-h` and `-V` are rejected, as
  in GNU 9.4 (UPSTREAM.md, "Upstream bugs found" 1).
- `dirname` is not a `VERBATIM_ARGS` applet, so the gvnix options (04 §8) are recognised
  anywhere in its arguments: `dirname /a/b --emit jsonl`. A consequence, shared with every
  non-verbatim applet: a NAME operand that happens to spell a reserved option belongs to the
  core, not to us — `dirname -- --sql` is a name (`.`), but `dirname --sql x` asks the core
  for a `--sql` (today: "not supported by this gvnix build yet", until M3). The G6 cases are
  written the gvnix way.
- Inside a gvnix pipeline a downstream stage that stops reading is not an error: `dirname`
  stops and succeeds (02 §8, the `dirname-early-close` case). Standalone, a stdout whose
  reader went away gives 141, as SIGPIPE does for GNU `dirname`.
- Windows: the applet compiles for the Windows targets (G1) and the copied algorithm is
  byte-oriented, but no Windows behaviour is claimed or tested — spec card §6 defers Windows
  separators, and upstream's `#[cfg(windows)] is_sep`/`root_prefix_len` are deliberately not
  copied (UPSTREAM.md). The two upstream `#[cfg(windows)]` tests are excluded for that
  reason.

## Timing (spec card §10: G10 waived, one timing recorded for information)

From `cargo xtask gate dirname` at this branch's tip (the run whose report is `GATES.md`),
in the reference container. Three consecutive runs; the wall time of a command this small is
process startup, so the ratio moves by ±15% between runs:

| Case | wall (gvnix) | wall (GNU) | ratio (max 1.5) | peak RSS (gvnix) | peak RSS (GNU) | limit |
|---|---|---|---|---|---|---|
| `dirname-single` (`/usr/bin/sed`) | 0.55–0.60 ms | 0.49–0.50 ms | ×1.13 (×1.12–1.20) | 3072 KiB | 1792 KiB | 11776 KiB |
| `dirname-many` (`-z`, 20 names) | 0.57–0.63 ms | 0.50–0.61 ms | ×1.24 (×0.96–1.24) | 2816–3072 KiB | 1792 KiB | 11776 KiB |

For a command this small the wall time is process startup; the applet is far under both
thresholds anyway, which is why the spec card waives G10 here.

## Open questions for review

- **`docs/04-linkage-contract.md` §2 lists `dirname` as a `+`-optstring example; GNU 9.4's
  `dirname` is not one.** Its optstring is plain `z`: option parsing does **not** stop at
  the first operand. Proven with the pinned tool:
  `cargo xtask gnu-run dirname -- a -z` prints `.` NUL-terminated (so `-z` was taken as an
  option after an operand, not as a name), and `cargo xtask gnu-run dirname -- x -q` reports
  `invalid option -- 'q'`, where a `+` applet would print `x` and take `-q` as an operand
  (compare `cargo xtask gnu-run basename -- x -q`, which prints `x`). `basename` and `head`
  really do use `+`; `dirname` does not. We therefore set **no** `trailing_var_arg` here and
  match GNU with no applet code — every glibc message still comes from the core. If the doc
  sentence is only meant to list applets where the question arises, it is fine as it is; if
  it is read as a claim about `dirname`, it should be corrected (nothing in this applet
  depends on the fix, and the golden cases `dirname-option-after-operand`,
  `dirname-option-between-operands` and `dirname-err-usage-bad-option-after-operand` plus
  the gnu-diff rows `["a/b","-z"]`, `["a","-x"]`, `["--zero","-h"]` pin the behaviour
  either way).
- **`cargo xtask gnu-run` cannot pass a non-UTF-8 argument**: it panics in
  `std::env::args()` (`called Result::unwrap() on an Err value: "a/x\xFF"`) before GNU runs.
  So the two non-UTF-8 operand behaviours could not be *recorded* from GNU; they are covered
  by the ported upstream tests `test_dirname_non_utf8_paths` and
  `test_trailing_dot_non_utf8` (which run the real binary with `OsString` arguments) and by
  a direct unit test of the copied algorithm. Tooling only — no contract change requested;
  `gvnix-test` already passes such arguments.
- The exit code question the spec card leaves open is settled by GNU and pinned by tests:
  `dirname` reports **every** usage error with exit 1 (its `usage()` calls
  `error (EXIT_FAILURE, …)`), so `AppletImpl::USAGE_EXIT` keeps the default 1. 05 G8.3's
  "exit code 2 (or GNU's exact code)" is the second case here; the errors suite pins it.
