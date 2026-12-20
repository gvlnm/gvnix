# `false` notes

Everything below was measured in the GNU 9.4 reference image (`cargo xtask gnu-run false --
<args>`) and against our own binary (`./target/debug/gvnix-dev false …`, the build `cargo xtask
gate`/`gnu-diff` uses).

## Known differences from GNU

**A write error is the core's, not the applet's.** GNU's `false --help > /dev/full` reports the
failed write itself:

```
$ /bin/false --help > /dev/full; echo "exit $?"     # /bin/false is coreutils 9.4 on this host
false: write error: No space left on device
exit 1
$ ./target/debug/gvnix-dev false --help > /dev/full; echo "exit $?"
false: write error: No space left on device
exit 1
```

The message and the status match, but they come from different places: a gvnix stage does not
own its stdout, so `run()` ignores the result of `io.out().bytes()` and the core's stage writer
notices the failed write. For `false` this is invisible in the status — GNU's `false.c` reaches
`exit (EXIT_FAILURE)` whatever the write did, so the code is 1 on every path — which is exactly
why the applet has nothing to report. Consequences worth knowing at review:

- `run()` can never return a `RunError` and never computes a status: it returns
  `run::FAILURE`, the applet's one number. The only status `false` can be part of that is not
  1 is one the core raises around it — 126 (policy), 130 (cancelled), 70 (panicked stage),
  127 (not found). `false-auth-denied` pins the 126 case.
- uutils' own message differs (`false: No space left on device`, from `show_error!` +
  `strip_errno`). GNU's wording wins, so the ported test expects GNU's, not upstream's.

**`Flow::Stop` does not change the status** (08 §3 says a stage that is done early returns
`Status::OK`). It returns 1: `false`'s status is not a fact about its output. `true` returns 0
on the same path, and the difference cannot be seen from a pipeline (`false --help | head -n 1`
reports `head`'s status, measured 0), only from the single-stage run — so the choice is stated
here and in `run.rs` rather than hidden in an unreachable branch.

**`false` never reads stdin** (spec card header, `Input: None`), so `cat big | false | cat`
behaves as `sh` does: the bytes in front of it are dropped. The pipeline suite pins three of
those shapes, two of them compared live against `sh` in the container.

**The container's `sh` builtin is not the reference** (spec card §7). `sh`'s builtin `false`
ignores `--help` too, so every pipeline case that asks for the help text is `skip_gnu` with
expectations taken from the GNU *program's* bytes (recorded as `false-help`).

## Deliberate deviations (approved by Claude)

**`--version` prints gvnix's banner, not GNU's.** GNU:

```
$ cargo xtask gnu-run false -- --version
false (GNU coreutils) 9.4
Copyright (C) 2023 Free Software Foundation, Inc.
…
Written by Jim Meyering.
```

Ours: `false (gvnix 0.1.0)` + gvnix's copyright/license lines and the "Written to match GNU
coreutils 9.4, from uutils/coreutils." line — the same banner as every other applet (`true`,
`echo`, `dirname`, `nl`, `cut`), because the version is `AppletMeta.version` and the authorship
is not GNU's. The behaviour is GNU's exactly: only a lone `--version` prints it, on stdout, and
the run still exits 1. The golden case `false-version` therefore pins `stderr` and `code` but
not `stdout`; `false-help` pins all of stdout, because GNU's help text *is* reproduced byte for
byte (675 bytes — `true`'s is 670, the difference is the word `failure` for `success`).

## Things that surprised me

- **`--help`/`--version` print and still fail.** `false.c` is `exit (EXIT_FAILURE)` after the
  optional text, so the two displays are not exits — they are prints. That is the only
  behavioural difference from `true`, and it is why `command()` may not delegate to clap's
  `ArgAction::Help`: that action exits 0 inside the core's parse pass. Upstream's `uu_app()`
  does declare both options (with `disable_help_flag`/`disable_version_flag`), and its
  `uumain` still returns 1 afterwards, so upstream is correct; the shape is just not available
  to a `VERBATIM_ARGS` applet whose parser must never see those words as options.
- **`--help`/`--version` are only special as the *sole* argument** (GNU: `argc == 2 && STREQ
  (argv[1], …)`). `false --help --help` prints nothing, and GNU does not abbreviate: `false
  --vers` prints nothing. Upstream's `uumain` copies that exactly, and our
  `upstream::uumain::request` copies it from there — the two functions are now the same code,
  which is the cleanest evidence that `true` and `false` differ only in their status.
- An **empty argument is an argument**: `false ""` has `argc == 2`, so `--help` is not in play
  and nothing prints. Same for a lone `--`: one of the ignored arguments, not an option
  terminator that would leave zero arguments. Both are covered in `args::tests` and in
  `upstream::uumain::tests`.
- **A pipeline's status is the last stage's**, so `false | cat` succeeds. `false-last-stage`
  (`cat a.txt | false` → 1) and `false-pipefail` (`GVNIX_PIPEFAIL=1 false | cat - nope`) are the
  two cases that keep the 1 visible; without them a reader could believe `false` returns 0 in a
  pipeline.
- Because of `VERBATIM_ARGS`, a reserved name before the marker is data: `false --sql x`,
  `false --emit jsonl` and `false --out_x=y` all print nothing and exit 1 (cases
  `false-reserved-words-are-data`, `false-reserved-word-alone`). The marker costs `false`
  nothing that GNU would notice — a lone `--gvnix` is one more ignored argument either way.
- `-h` and `-V` are **not** options of GNU `false` (they are ignored) — upstream's
  `test_short_options` asserts exactly that, and it is a real test of our parser rather than a
  formality.

## Open questions for review

None. Three things a reviewer may want to confirm are recorded above rather than asked: the
`--version` banner deviation (matching every other applet), where the `/dev/full` message comes
from (the core), and `Flow::Stop` keeping status 1 instead of the 08 §3 default.
