# `tty` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/tty` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` — see
`vendor/UPSTREAM.md`; vendored at tag 0.12.0 in `vendor/uutils-coreutils/src/uu/tty`
(2026-12-05). Upstream tests: `vendor/uutils-coreutils/tests/by-util/test_tty.rs`; there
is no `tests/fixtures/tty/` (the file needs none), as the card's §1.1 asks to record.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uu_app()` | `src/uu/tty/src/tty.rs` | adapted | Kept upstream's `-s, --silent` with its `quiet` alias and `infer_long_args(true)`; `--help`/`--version` declared long-only with GNU's wording as in `applets/whoami` (upstream leaves them to clap, whose texts are not GNU's); the operand positional added only so `parse()` can print GNU's `extra operand` message with GNU's quoting (upstream's clap would answer with straight quotes). Marked `// upstream:` in `src/args.rs`. |
| the terminal look-up | `src/uu/tty/src/tty.rs` | fresh | Upstream calls `rustix::termios::ttyname(std::io::stdin())` and `IsTerminal` on the process's own stdin. The card (§1, api-0.122) makes the core do it — `RunCtx::stdin_tty_name(ParseCtx::stdin_tty)` — so the *stage* (not the process) decides, a pipe or `<` file behind the process's terminal is not one (pitfall 5), and `GVNIX_TEST_TTY` makes the cases replayable. Applet code is three lines over that call (08 §1.1 approach 4: upstream cannot be adapted to the stage boundary). |
| the write paths | `src/uu/tty/src/tty.rs` | fresh | Upstream writes to `std::io::stdout()` and calls `set_exit_code`; gvnix writes through `io.out()` and lets the core's `finish_run` report a failed write GNU-style (`<prog>: write error: …`, the applet's `FAILURE_EXIT` 3) and a broken pipe as 141 (08 §1.1 approach 2's I/O rules). |

## Upstream tests

All eleven of `tests/by-util/test_tty.rs` are ported under their upstream names
(`tests/uutils.rs`), none excluded. Two ports changed their expectation to the pinned
GNU's, each marked `// gvnix:` there:

* `test_stdout_fail`: upstream expects 3 (uucore disabled SIGPIPE and picked 3); GNU
  dies of SIGPIPE on a closed pipe — 141 as the shell reports it, and what the gvnix core
  answers a `BrokenPipe` write with.
* `test_write_error`: upstream expects `tty: No space left on device` (uucore's
  `show_error!` + `strip_errno`); GNU prints `tty: write error: No space left on device`
  (`error (0, errno, _("write error"))`, measured in the reference image) — the bytes
  and the status 3 are GNU's, and the golden `tty-write-error` pins them.

## Excluded upstream tests

None.

## Upstream bugs found

* `test_write_error`'s expectation `tty: No space left on device` is not GNU's message
  (GNU: `tty: write error: No space left on device`, coreutils 9.4 `tty.c`'s
  `error (0, errno, _("write error"))`). Claude may report it upstream.
* `test_stdout_fail`'s expectation (exit 3 on a closed stdout) is upstream's own choice
  after `uucore::signals::disable_pipe_errors()`; GNU `tty` dies of SIGPIPE there.