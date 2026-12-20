# `true` notes

Everything below was measured in the GNU 9.4 reference image (`cargo xtask gnu-run true --
<args>`) and against our own binary (`./target/debug/gvnix-dev true …`, the build `cargo xtask
gate`/`gnu-diff` uses).

## Known differences from GNU

**A write error is the core's, not the applet's.** GNU's `true --help > /dev/full` reports the
failed write itself and exits 1:

```
$ /bin/true --help > /dev/full; echo "exit $?"     # /bin/true is coreutils 9.4 on this host
true: write error: No space left on device
exit 1
$ ./target/debug/gvnix-dev true --help > /dev/full; echo "exit $?"
true: write error: No space left on device
exit 1
```

The message and the status match, but they come from different places: a gvnix stage does not
own its stdout, so `run()` ignores the result of `io.out().bytes()` (except `Flow::Stop`) and
the core's stage writer notices the failed write. Consequences worth knowing at review:

- `run()` can never return a `RunError`, and no argument or environment makes `true` exit
  non-zero. GNU's only non-zero exit is that write error, which is the core's to report here.
  That is what `tests/uutils.rs::test_full` pins from the outside (see UPSTREAM.md).
- uutils' own message differs (`true: No space left on device`, from `show_error!` +
  `strip_errno`). GNU's wording wins, so the ported test expects GNU's, not upstream's.

**`true` never reads stdin** (spec card header, `Input: None`), so `cat big | true | cat`
behaves as `sh` does: the bytes in front of it are dropped. The pipeline suite pins three of
those shapes, two of them compared live against `sh` in the container.

**The container's `sh` builtin is not the reference** (spec card §7.4). `sh`'s builtin `true`
ignores `--help` too, so every pipeline case that asks for the help text is `skip_gnu` with
expectations taken from the GNU *program's* bytes (recorded as `true-help`).

## Deliberate deviations (approved by Claude)

**`--version` prints gvnix's banner, not GNU's.** GNU:

```
$ cargo xtask gnu-run true -- --version
true (GNU coreutils) 9.4
Copyright (C) 2023 Free Software Foundation, Inc.
…
Written by Jim Meyering.
```

Ours: `true (gvnix 0.1.0)` + gvnix's copyright/license lines and the "Written to match GNU
coreutils 9.4, from uutils/coreutils." line — the same banner as every other applet (`echo`,
`dirname`, `nl`, `cut`), because the version is `AppletMeta.version` and the authorship is not
GNU's. The behaviour is GNU's exactly: only a lone `--version` prints it, on stdout, exit 0.
The golden case `true-version` therefore pins `stderr` and `code` but not `stdout`;
`true-help` pins all of stdout, because GNU's help text *is* reproduced byte for byte.

## Things that surprised me

- **`--help`/`--version` are only special as the *sole* argument** (GNU: `argc == 2 && STREQ
  (argv[1], …)`). `true --help --help` prints nothing, and GNU does not abbreviate: `true
  --vers` prints nothing (§7.2). Upstream's `uumain` copies that exactly, and our
  `upstream::uumain::request` copies it from there.
- An **empty argument is an argument**: `true ""` has `argc == 2`, so `--help` is not in play
  and nothing prints. Same for a lone `--` (§8 case `true-only-dashdash`): one of the ignored
  arguments, not an option terminator that would leave zero arguments. Both are covered in
  `args::tests` and in `upstream::uumain::tests`.
- **`VERBATIM_ARGS` costs `true` nothing and buys everything.** Because GNU ignores every
  word, our parser ignoring every word is exactly right — but it means `command()` may not
  declare `--help`/`--version` at all: clap would then consume them (`ArgAction::Help` prints
  and exits inside the core's parse pass), which breaks §7.2. `echo` has the same shape and
  the same reason; the option spellings live in the pinned `HELP` text instead, where G11 can
  check them.
- Because of `VERBATIM_ARGS`, a reserved name before the marker is data: `true --sql x`,
  `true --emit jsonl` and `true --out_x=y` all print nothing and exit 0 (cases
  `true-reserved-words-are-data`, `true-reserved-word-alone`). The marker costs `true` nothing
  that GNU would notice — a lone `--gvnix` is one more ignored argument either way — so unlike
  `echo` (NOTES.md there, "Limits of the marker") there is no word `true` cannot print: it
  never prints a word at all.
- `-h` and `-V` are **not** options of GNU `true` (they are ignored, §7.1) — the pitfall that
  makes `test_short_options` in the upstream suite a real test rather than a formality.

## Open questions for review

None. Two things a reviewer may want to confirm are recorded above rather than asked: the
`--version` banner deviation (matching every other applet) and where the `/dev/full` message
comes from (the core, so `true` itself can never exit non-zero).
