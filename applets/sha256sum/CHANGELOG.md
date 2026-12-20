# `sha256sum` changelog

## 0.1.0 — unreleased

- Initial implementation: digest mode (`-b`/`-t`/`--tag`/`-z`) and check mode (`-c` with
  GNU and BSD format lists, `--quiet`/`--status`/`--strict`/`-w`/`--ignore-missing`),
  `coreutils.sha256sum@1` rows, and the card's text for every one of them.

### Review round 1

- A failed write to stdout is answered the way `close_stdout` does (`<prog>: write error`,
  exit 1, after every per-file message of the run) instead of the core's
  `<prog>: write error: <strerror>`. With `--status` nothing is written, so there is no
  such report and the status stays the tally's; a stopped row that keeps no error is still
  the end of the run. Five golden cases, recorded from GNU.
- `-c ""` and an empty file name come from the core now (api-0.63): the applet's
  `empty_name` guard and its three call sites are gone; the four cases that pin the
  messages are unchanged.
- A checksum list line costs the line rather than seven copies of it: the line is borrowed
  where the core's line reader put it, a name is a range of that line or of one reused
  unescape buffer, and the verdict is written to the port in pieces (measured x7.3 → x5.2
  at a 20 MiB line; NOTES.md "Check-mode memory" gives the rest, and the two copies still
  left are a core request, CONTRACT_REQUEST.md §2).
- `benches/bench.yaml` guards a 64 MiB list line under G10's RSS limit.

### Review round 2

- A name whose escaped form is longer than one buffer is printed once. `write_escaped`
  escapes a name a piece at a time into a reused buffer, and the buffer was never cleared,
  so a 200 025-byte escaped name printed 593 244 bytes; both the digest line and the
  verdict line share it. Unit tests at 65 535, 65 536, 65 537 and 200 000 bytes, each
  compared with `escape_name` over the whole name, one of them across the piece boundary.
- A failed write no longer ends the run. `take_error` hands the error over once, so the
  *second* `Flow::Stop` read as "the reader went away" and the run dropped the kept
  error, every later message, the tally and the status: a checksum run onto a full disk
  reported success. The state now answers three ways — a write that failed carries on and
  is reported at the end, as `close_stdout` does; `EPIPE` on the process's own stdout ends
  the run there with 141 and no message, as GNU's death of `SIGPIPE` does; a stop with no
  error ever kept ends it silently (04 §4). Two golden cases recorded from GNU, whose
  output is longer than one buffer, a unit test of the three answers, and one that runs
  the applet behind a closed stdout and expects 141.
- The memory rule is re-measured with the core's answer to CONTRACT_REQUEST.md §2
  (api-0.78, one copy of a name in an error) in the tree: 4.1-4.3x a list line instead
  of 5.1x, at 20 MiB and 80 MiB, plain and escaped; NOTES.md "Check-mode memory" carries
  the new table. A pipeline case adds the guard that was missing: a 64 MiB line that *is*
  a checksum line, so the name reaches the open and the message.

### Review round 3

- Every row reaches its reader as it is made: `emit_digest` and `emit_verdict` are
  followed by a flush, as GNU's `setvbuf (stdout, nullptr, _IOLBF, 0)` is
  (`src/digest.c:1363-1365`, whose comment gives the reason — lines written
  atomically and immediately, so parallel runs do not intersperse their output). The
  port's 64 KiB buffer is some 900 digest rows, so `xargs -P4 gvnix sha256sum >> sums`
  had written 272 torn, mixed lines in ten runs where GNU writes none, a `-c` run
  showed nothing while its list waited, and a list kept being read for thousands of
  rows after its reader left, with messages for operands GNU never reaches. Measured
  with the review's own probes: `parallel.sh` 272 wrong lines → 0, `live.py`
  live=13 differ=11 → differ=0; the cost on 200 000 `-c` lines into a pipe is
  2.25 s → 2.45 s in the debug build.
- A closed pipe ends the run with 141 whatever the run earned before it:
  `run_end` returns `Status::code(141)` as the core does (`registry.rs:361`), where
  `io.set_failed(141)` kept an earlier 1 — `sha256sum nope a… | true` and
  `sha256sum -c nope l5.sum | true` exited 1 against GNU's 141.
- Tests: a stdin that records what had reached the output at each of its reads
  (one row before the next operand is opened, one verdict before the next list
  line is read), a writer that keeps every `write` call apart (each of 2000 rows
  arrives whole), a reader that counts the bytes a closed stdout left unread at each
  of the verdicts that write a line, and 141 after an earlier error in both paths.
  `--ignore-missing` measures the other way: a missing line writes nothing at all
  (GNU's empty branch), so no closed stdout is met and the list is read to the end.
