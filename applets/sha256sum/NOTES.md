# `sha256sum` notes

Every claim here is one of two things: a line of a file that was read — GNU 9.4 at
the unpacked reference tree's `src/digest.c` (`digest.c:<line>`), uutils at
`vendor/uutils-coreutils/…`, the core at `crates/…` — or a measurement marked *measured*,
run with `cargo xtask gnu-run sha256sum -- …` / `cargo xtask gvnix-run sha256sum -- …` (both
in the pinned reference container, same cwd and environment), or by the same pair through
a comparison script in the review's scratch (not shipped), which ran the ~180-case list in
`cases1.sh` and the
1320-case `tests/gnu-diff.yaml`.

## Known differences from GNU

**None for an in-scope flag.** All of GNU's options are in scope (card §3 is empty), and the
differential matrix — 66 argument vectors × 10 corpus items × {stdin, operand} — is
identical: `gnu-diff sha256sum: 1320 cases, 1320 identical, 0 different`. The golden suites
are recorded from the reference (70 text, 49 errors) rather than written by hand.

## Deliberate deviations

1. **`--version` names gvnix.** GNU prints `sha256sum (GNU coreutils) 9.4` and its copyright;
   we print `sha256sum (gvnix 0.1.0)` with the GPL licence line and
   "Written to match GNU coreutils 9.4, from uutils/coreutils." (`args::version_text`).
   `date`, `uname`, `sleep` and `echo` deviate the same way, and for the same reason: we are
   not that package and must not claim to be. It is the only argument vector in the whole
   matrix that differs, and `tests/gnu-diff.yaml` leaves `--version` out on purpose; no
   golden case pins it against GNU (the text suite has `sha256sum-help`, which is GNU's
   text). Measured both sides: `cargo xtask gnu-run sha256sum -- --version` and
   `cargo xtask gvnix-run sha256sum -- --version`.

2. **`-b`/`-t` are listed in `command()`, where upstream hides them** (`cli.rs:134,143`).
   GNU's `--help` prints both, and G11 asks for every in-scope option to be listed; our
   `--help` prints GNU's text, so this changes nothing that the reference can see — it is
   only noted because the copied builder says otherwise.

## What is hard here, and where it is

### 1. The option loop is a sequence, not a set

`-b`, `-t` and `--tag` all write GNU's one `int binary` (`digest.c:1415-1420`, `1448-1451`), and
`--status`/`-w`/`--quiet` each clear the other two (1420-1441). So the meaning of an argument
vector depends on the *order* those flags appear in, and the nine checks after the loop fire
in a fixed order (1520-1591). Measured set:

| arguments | the reference prints | why |
|---|---|---|
| `-tb f` | `… *f` | the last of the cluster writes `binary = 1` |
| `-bt f` | `…  f` | the last writes `0` |
| `--tag -t f` | error `--tag does not support --text mode` | `--tag` set 1, `-t` set 0 afterwards |
| `-t --tag f` | `SHA256 (f) = …` | `--tag` is last |
| `-t --tag -t f` | the error | `-t` last again |
| `-c --quiet --status l` | the `WARNING:` line, no OK lines | `--status` cleared `quiet`, `-w`… see below |
| `-c --status --quiet l` | nothing on stdout, the `WARNING:` line | `--quiet` cleared `status_only` |
| `-z -c l` | error `--zero … not supported when verifying` | check #2 precedes check #3 |
| `-c --tag l` | error `--tag … meaningless when verifying` | check #3 |
| `--tag --text -z -c l` | error `--tag does not support --text mode` | check #1 first |

`args::at()` takes each flag's last occurrence index, and `parse()` replays the loop in that
order. Two clap behaviours had to be pinned down to do it: a repeated flag is a clap
*conflict* unless the command sets `args_override_self(true)` (measured with `-c -c l`, which
GNU accepts), and a flag that was never given still has an index — clap's own default
occurrence, placed after every real argument — which is why `at()` gates on `get_flag`.

### 2. A checksum line is C, not a grammar

`split_3` (`digest.c:763-912`) modifies the line in place and reads it both as bytes with a
length and as NUL-terminated strings. Three consequences, each pinned by a case:

* a NUL byte *ends* the name (`n1.txt`: `HASH  a\0b.txt` names `a`), but a NUL anywhere in an
  **escaped** name rejects the line (`filename_unescape`, `digest.c:613-616`);
* the length test `s_len - i < min_digest_line_length` uses the raw length, so a line of 65
  bytes with a space after the digest is "too short" while the same line with two spaces is a
  name of one space (`r1.txt` vs `r7.txt`);
* the digest's separator byte is consumed unconditionally, which is why `HASH\ta.txt` works
  and leaves the name `a.txt`.

The one rule that is easy to get wrong is `bsd_reversed` (`digest.c:885-901`). It is a
three-state value (`-1` unknown, `0` standard, `1` reversed), one line can set it, and the
state decides what the *next* line's name is. Measured with the eight lists `r1`…`r8`:

| list | GNU's result |
|---|---|
| `HASH a.txt` (one space) | `a.txt: OK` — one space *is* the reversed form: the separator is consumed, the next byte is a name byte, so `bsd_reversed = 1` |
| `HASH  ` (two spaces, 66 bytes) | ` : FAILED open or read` — the name is the one remaining space |
| `HASH a.txt` then `HASH  b.txt` | the second names ` b.txt` (reversed already, so the marker test is skipped) |
| `HASH  a.txt` then `HASH\tb.txt` | the second line is `improperly formatted` (reversed after standard) |
| `HASH ` (65 bytes) then `HASH\ta.txt` | line 1 is too short, so it never set the state; line 2 sets `1` and checks `a.txt` |

`NameForm` in `src/line.rs` is that three-state value, and the golden cases
`sha256sum-c-one-space`, `sha256sum-c-reversed-then-standard` and
`sha256sum-c-standard-then-reversed` pin it. (Upstream models it as "which parser matched
last", `validate.rs:418-435`, which differs in the fourth row above — UPSTREAM.md.)

### 3. Warnings are not errors, and a failure is a tally

`digest_check` returns one boolean built from five counters (`digest.c:1331-1335`), so a
list of two good lines and one bad line **exits 0** while printing
`WARNING: 1 line is improperly formatted`; with `--strict` the same run exits 1; and
`--ignore-missing` with every file missing exits 1 because `matched_checksums` is false —
even though nothing failed. `Tally::ok` is that expression.

The gvnix trap is `StageIo::err_record`, which sets the status to 1 on the way to stderr
(`crates/gvnix-applet-api/src/stage.rs:377-381`). GNU's diagnostics split in two:

* the per-file `error (0, errno, …)` lines are real I/O failures → `soft_error`/`err_record`,
  status 1 and an `errno` for `--err_*` routing;
* the `WARNING:` lines, `-w`'s per-line notice, `no properly formatted checksum lines
  found`, `no file was verified` and `<list>: read error` are `error (0, 0, …)` with no
  errno → `run::warning`, which writes the error port directly and leaves the status to the
  tally. `sha256sum-warning-is-not-an-error-record` pins that a `--err_…=errno = 'ENOENT'`
  rule does not take a warning, because it has no errno to match.

Ordering is GNU's too: stdout is line-buffered (`digest.c:1365`), so a diagnostic follows the
line written before it, and a listed file that cannot be opened is reported **twice** — the
`error()` line on stderr, then `name: FAILED open or read` on stdout (`digest.c:1225-1234`).
`err_record` and `warning` flush stdout first, so a `2>&1` merge matches the reference
(`sha256sum-c-err-missing-entry`, `sha256sum-c-err-list-permission-status`). That comparison
has to be made inside the reference container, which is what `tests/tools/order-check.sh` does
for 15 cases: `xtask gnu-run`/`gvnix-run` funnel the child's two streams through docker's
multiplexer, and that reorders them, so it shows a difference that is not there.

One ordering fact is not ours to control: with `--sql "WHERE …"` on top, the core's query
stage holds the rows in its own buffer and renders them when our stage has finished, so
`sha256sum -c -w l --sql "WHERE file <> 'zzz'"` prints the `WARNING:` lines *above* the
`name: OK` lines. Our `out` port is flushed; the renderer after it belongs to the core. GNU has
no `--sql`, so there is nothing to match, and no golden case depends on it — the harness
compares the two streams separately. Recorded rather than worked around.

### 4. `-c` streams, and reads stdin at the right moment

The list is read line by line and each named file is hashed as its line is reached, so a list
of 1 GiB costs a buffer (`sha256sum-bounded-mem-check` measures it at 64 MiB of growth, with
the same bound for the two digest cases). A line naming `-` hashes the stage input — opened
once and kept, because GNU reads the same `FILE *` twice. When the list *itself* is the stage
input such a line is refused instead (`digest.c:1200-1201`), which is
`sha256sum-c-stdin-dash`; `sha256sum-c-dash-name` is the accepted case.

### 5. An empty name is ENOENT, not the directory

Answered by the core in api-0.63 (`docs/CHANGELOG.md`): every `AuthFs` call answers an
empty path with `ENOENT` before touching the file system, as `fopen ("", "r")` does
(`digest.c:987`; measured `cargo xtask gnu-run sha256sum -- ""` → `sha256sum: : No such
file or directory`). The applet's guard (`run::empty_name`) and its three call sites are
gone; the four golden cases that pin the message (`sha256sum-err-empty-operand`,
`sha256sum-err-empty-operand-mixed`, `sha256sum-c-err-empty-list-name`,
`sha256sum-c-err-empty-name`) are unchanged and pass. CONTRACT_REQUEST.md §1 records the
request and the answer.

### 6. `--status` hides stdout, not the run's knowledge

The rows still carry every verdict, so `-c --status --emit jsonl` prints one row per file
(`sha256sum-jsonl-check-status`). This is the card's §4.1 mask (`file, status`) with
`Report::shows` deciding the *text*; GNU's `--status` prints nothing because every print in
`digest_check` is guarded by `!status_only`.

**Review round 1 answered it:** keep them. `--status` and `--quiet` change what is *printed*;
the rows are data, and a user who asks for `--emit jsonl` or `--sql` wants them. USAGE.md
says so in the option's own entry.

### 7. A failed write to stdout is reported at the exit, not at the write

GNU never looks at the result of a `stdout` write: the digest stream is line-buffered
(`setvbuf (stdout, nullptr, _IOLBF, 0)`, `src/digest.c:1365`), so nothing notices until
`close_stdout` (`src/digest.c:1361`) prints `error (EXIT_FAILURE, 0, "write error")` — the
name, the words, no errno — after every per-file message of the run. So `src/run.rs` keeps
the first failed write (`Kept`) and answers it when the run is over. Measured against the
host's GNU 9.4 in `target/scratch/52w`:

| command | both sides |
|---|---|
| `sha256sum f > /dev/full` | `sha256sum: write error`, exit 1 |
| `sha256sum f nope > /dev/full` | `sha256sum: nope: No such file or directory` first, then `write error`, exit 1 |
| `sha256sum -c s > /dev/full` | `write error`, exit 1 |
| `sha256sum -c --status s > /dev/full` | nothing at all, exit 0 — `--status` writes no stdout, so there is no write to fail |
| `sha256sum -c -w bad.txt > /dev/full` | the two stderr messages, no `write error` (nothing was written), exit 1 |

The five lines are golden cases (`sha256sum-err-stdout-full`, `…-then-missing`,
`…-check`, `…-check-status`, `…-check-warn`), each recorded from GNU with
`cargo xtask golden sha256sum --suite errors --record-from-gnu <id>`.

**Round 2: the run does not stop at the first failed write.** At that tip a run wrote
into the port's 64 KiB buffer and met a failed write only at the end-of-run flush, so
the five cases above had exactly one failed write; with more output than one buffer a
*second* `Flow::Stop` follows the first, and `take_error` — which hands an error over
*once* — then answers nothing, which reads exactly like a reader that went away. (Since
round 3 every row is handed over at itself — see §8, "Line buffering" — the first failed
write is met at the first row, and a long run produces many `Flow::Stop`s; what this
round found, and the fix, are unchanged.) Measured at that tip (30be7a4) against the
host's GNU 9.4:

| command | GNU 9.4 | gvnix at 30be7a4 |
|---|---|---|
| `yes "$(sha256sum a)" \| head -20000 > l.sum; sha256sum -c l.sum > /dev/full` | `write error`, 1 | nothing, 0 |
| `sha256sum $(yes a \| head -2000) > /dev/full` | `write error`, 1 | nothing, 0 |
| `sha256sum -c l.sum nope > /dev/full` | `nope: No such file or directory`, then `write error`, 1 | nothing, 0 |
| `sha256sum -c big.sum > /dev/full \| true` | 141 (`SIGPIPE`), no message | 0, and the list was read to the end |
| `yes "$(sha256sum a)" \| sha256sum -c - \| head -1` | the first line, then 141 | the first line, then 0 |

So `Kept` answers a stopped output three ways, in this order:

1. a write that failed — keep the first error, carry on: the remaining operands and list
   lines are still opened, their stderr messages still printed, the tallies still counted,
   and `run_end` reports the write at the end, which is `close_stdout`'s position;
2. `EPIPE` on the process's own stdout — GNU dies of `SIGPIPE`, so the run *ends there*,
   with 141 and no message. A list that never ends must not be read on once its reader
   left, and neither must a thousand-operand digest run.
3. a stop with no error ever kept — a downstream gvnix stage stopped reading, which ends
   the run and is never an error (04 §4).

The distinction is state, not the error: `Output::io`
(`crates/gvnix-applet-api/src/output.rs:129-142`) keeps an `EPIPE` only for an output
marked `sigpipe` — the process's own stdout — and hands over `None` for a closed gvnix
reader, so once this run has kept an error, every later `Flow::Stop` is that same closed
output. Every early return in `compute` and `check` goes through `run_end`; the only
returns that do not are the three cancellation ones, whose status is the core's
(`Status::cancelled`), not a write answer. Tests: `a_stopped_stdout_is_answered_three_ways`
(the three answers of `Kept::observe`), `a_closed_stdout_ends_a_check_run_with_141`
(a `StageIo` wired with `sigpipe: true` and a stdout that fails from its first byte),
and the golden cases `sha256sum-err-stdout-full-check-many` and
`…-then-missing` (20 000 `a.txt: OK` lines, so the run meets a second `Flow::Stop`
after the first — from round 3 the rows are handed over one by one, so the first failed
write is at the first row and the second Stop at the second; the two cases pin that
the run carries on through them and reports the kept error once, at the end), both
recorded from the reference and both FAIL at 30be7a4.

**Round 3 changes what those two cases can see** (§8: every row is handed
over at itself). With `run_end` kept at every call site, dropping only `observe`'s
"an error was already kept, so this Stop is the same event" branch makes the second
Stop end the run and report the kept error anyway — so `…-check-many` PASSES under
that one mutation now, while `…-then-missing` still FAILS (the message for the
second, missing list operand is lost). Measured both ways. That branch is pinned
by `a_stopped_stdout_is_answered_three_ways`, and both cases still FAIL for the
round-1 mutation (letting the core report the write): at this round's tip the
five cases `…-stdout-full`, `…-then-missing`, `…-check`, `…-check-many` and
`…-check-many-then-missing` all FAIL for it, and the two negative guards
`…-check-status` and `…-check-warn` FAIL only for the opposite mutation
(reporting a write error when nothing was written).

`--version` and `--help` are not routed through that: with stdout on `/dev/full` the
reference prints `sha256sum: write error` **twice** for `--version` (measured, exit 1) and
nothing for `--help` (exit 1), because glibc's `version_etc`/`printf` look at their own
writes; gvnix's core reports one `<applet>: write error: <strerror>`. Under Open questions
below.

### 8. Line buffering: every row is handed over at the row

Round 3's item. GNU line-buffers stdout for a reason it gives in its own comment
(`src/digest.c:1363-1365`):

```c
  /* Line buffer stdout to ensure lines are written atomically and immediately
     so that processes running in parallel do not intersperse their output.  */
  setvbuf (stdout, nullptr, _IOLBF, 0);
```

The port's buffer is 64 KiB (`crates/gvnix-applet-api/src/output.rs:13`) — some 900
digest rows, some 6 500 verdict rows — so a row kept until the buffer fills is neither
atomic nor immediate. Three consequences, all measured at this branch's tip before the
fix (the review's own scripts, not shipped):

| probe | before | after |
|---|---|---|
| `parallel.sh` — `xargs -P4 … >> sums`, ten gvnix runs | **272 wrong lines** (torn, mixed rows: a checksum file that cannot be read back) against GNU's 0 | 0 |
| `live.py` — a reader that waits between operands, between list lines | **live=13 differ=11**: nothing reaches a reader while the list waits, and a list is read for thousands of lines after its reader left, where GNU ends with 141 | live=13 differ=0 |
| messages for operands GNU never reaches | `sha256sum a nope \| true` printed `sha256sum: nope: …` and exited 1 | silent, 141 |
| a soft error before a closed pipe | `sha256sum nope a… \| true` and `sha256sum -c nope l5.sum \| true` exited 1, keeping the earlier failure | 141, as GNU and as the core do (`st = Status::code(141)`, `crates/gvnix-applet-api/src/registry.rs:361`; `set_failed` keeps an earlier code, `stage.rs:438-441`) |

What the applet does: `run.rs`'s `hand_over` follows every `emit_digest` and
`emit_verdict` with `Output::flush()`, which covers every kind of output — an OS stream,
an in-process edge, a null sink. `applets/wc/src/run.rs:161` is the precedent in the
tree. Nothing in `compute` or `check` needs an end-of-run flush any more; a `flush`
that answers `Flow::Stop` is the same event as an `emit` that does (a stopped emit has
already closed the output), so the two loops test the flush's value.

Cost, measured here (debug build, 200 000 `-c` lines into a pipe, three runs each):
2.25 s without the handover, 2.45 s with it — about 9%, against the reviewer's 2.36 s
→ 2.53 s (7%) on their machine; `bench sha256sum` does not cover a many-row shape (G10's
cases are 1 GiB, 100 MiB and a 12-byte file), so this is recorded rather than gated. The
four golden suites, `cases.sh` (78/1) and `probes.sh` (17/0) are unchanged, and so are
G10's four ratios and the RSS figures.

Two things this does *not* change, both pinned:

* `--ignore-missing` and a missing file produce **no line at all** (GNU's empty branch,
  `src/digest.c:1239-1241`), so no write is attempted and a closed stdout cannot be
  met at a `missing` row: the run reads its list to the end and exits with the tally's
  answer. Measured (`sha256sum -c --ignore-missing l | true` → `l: no file was verified`
  on stderr, the whole list read), and `an_ignored_missing_line_does_not_stop_a_check_run`
  keeps it that way.
* A write that failed is still not the end of the run (§7 above): rows after it are
  attempted, and their messages and the tally are still produced. Only a closed *pipe*
  (the process's own stdout, `sigpipe`) ends the run there.

## Check-mode line forms, as measured

The table every `line.rs` test and golden case traces back to. *measured* with
`cargo xtask gnu-run sha256sum -- -c <file>`; `H` is a valid 64-hex-digit digest.

| line | verdict | name |
|---|---|---|
| `H  a` | ok | `a` (the standard form) |
| `H *a` | ok | `a`, binary marker |
| `H  *a` | ok | `*a` — the marker must follow the separator directly |
| `H a` | ok | `a`, reversed form |
| `H   a` | ok | ` a` |
| `\t  H  a` | ok | leading blanks skipped |
| `H\ta` | ok | `a`, reversed |
| `H` | bad | too short (66) |
| `H ` | bad | too short (65) |
| `H  ` | ok | ` ` (66 bytes exactly) |
| `H…H  a` (128 digits) | bad | `valid_digits` wants 64 |
| base64 field | bad | that arm is `#if HASH_ALGO_CKSUM` |
| `H  a` in upper case | ok | `hex_equal` ignores case |
| `SHA256 (a) = H` | ok | BSD form |
| `SHA256(a)= H`, `SHA256 (a) =H` | ok | blanks around `=` |
| `SHA256  (a) = H` | bad | one blank or none |
| `SHA256(a) =H ` | bad | a blank after the digest leaves the field wrong |
| `MD5 (a) = H`, `SHA256-256 (a) = H` | bad | only `SHA256` |
| `SHA256 (a)) = H` | ok | the last `)` ends the name: `a)` |
| `\SHA256 (a\nb) = H` | ok | escaped BSD name |
| `\H  a\qb`, `\H  a\`, `\H  a<NUL>b` | bad | `filename_unescape` |
| `H  trail\` | ok | `trail\` — literal, no leading `\` |
| `#x`, empty, `  ` | skipped | not counted as a line at all |
| a line with CRLF | ok | the CR goes with the NL |
| a last line with no NL | ok | `getline` returns it |

## Check-mode memory (the review's blocking item 2)

A `-c` list line may be any length, and the run must cost the line, not a multiple of it
(spec card `bounded_memory: true`, 08 §2). Measured the way the review asked, release
build (`target/x86_64-unknown-linux-gnu/release/gvnix-dev` with `--release`,
`/usr/bin/time -f %M`) on this branch merged with api-0.78, which answers CONTRACT_REQUEST.md
§2, on one list line naming a file that is not there: `plain` spells the name as one run
of `a`, `escaped` writes it as `\n` pairs behind the leading `\` of an escaped line, so
the *line* is the same length in both forms. Fixtures and runs in `target/scratch/52rss`;
every row measured twice.

| longest line | form | GNU 9.4 | gvnix, this branch | x of the line |
|---|---|---|---|---|
| 1 MiB | plain | 5,376 KB | 10,240 KB, 10,240 KB | x10.0 |
| 1 MiB | escaped | 5,376 KB | 9,472 KB, 9,896 KB | x9.7 |
| 20 MiB | plain | 44,288 KB | 87,808 KB, 87,808 KB | x4.3 |
| 20 MiB | escaped | 44,288 KB | 77,496 KB, 77,444 KB | x3.8 |
| 80 MiB | plain | 167,168 KB | 333,312 KB, 333,568 KB | x4.1 |
| 80 MiB | escaped | 166,912 KB | 251,780 KB, 251,648 KB | x3.1 |

The 1 MiB rows measure the process floor, not the line: both binaries hold
5-10 MB before reading anything (GNU's is x5.3 of the line at that size), so the ratio
there means nothing. The last four rows are the
rule: **x4.1-x4.3** where the same method gave x5.1-x5.2 before api-0.78, and
**x3.1-x3.8** for the escaped form, whose name is half the line. The review's own
figures are reproduced within 0.2% (88,320 KB / 333,568 KB / 75,524 KB / 251,976 KB
against 87,808 / 333,312-333,568 / 77,496 / 251,780).

Applet-side the copies are gone: the line is borrowed where the core's line reader put
it (`src/run.rs`), a name is a range of that line or of **one** buffer the unescape
writes into (`src/line.rs`: `filename_unescape` appends to the caller's buffer, as GNU
rewrites the one buffer of the list in place, `digest.c:577-632`), the `OsString` and
the resolved path live inside `open_and_digest` and end there, and the verdict is written
to the port in pieces (`src/text.rs` `verdict_line`, `write_escaped` with `ESCAPE_PIECE`).

What is left is what the open needs, all of it alive at once: the line, the `OsString`
a `Path` must be built from, the path the core resolves it to, and the C string the
syscall is given, plus one copy of the name in the message about a failure — which is
as much as the core does since api-0.78 holds a name once (`soft_error`/`err_record`,
docs/CHANGELOG.md; CONTRACT_REQUEST.md §2 is answered and its record kept). That is
the x4.1-x4.3 above, and it is the limit this applet works to: **4.5x the line**, not
the 3x the first review asked for before that answer existed. No `NAME_MAX`/`PATH_MAX`
guard: the kernel refuses a component over 255 bytes itself (`errno 36`, measured with
`python3 -c "open('a'*300)"` and the reference), and an earlier attempt at such a guard
measured no difference at all, because the peak is at the open, not at the message.

Three cases guard the rule from here on. `benches/bench.yaml` `sha256sum-line-64mib`
hashes the 64 MiB single-line corpus file through the digest path (G10's RSS ratio).
`tests/golden/pipeline.yaml` `sha256sum-check-long-line-64mib` reads the same file with
`-c` under `max_rss_growth_mib: 128` — it guards the **line reader** only: that line
has no digest field, so `split_3` refuses it and the run never reaches a name, an open
or a message. `sha256sum-check-long-name-64mib` is the case that was missing:
`printf` and `cat` (applets on main) put `<digest>  ` in front of the corpus line, so
the whole 64 MiB *is* a name, carried to the open and back in the message; `cat` is
what keeps the copy count to the applet's (it streams bytes, where a line-oriented
stage such as `sed` would hold the line again), and `max_rss_growth_mib: 288` —
4.5x — measured 271 MiB of growth over `gvnix --version` in the debug build the gate
runs, four runs, and refuses both the 5x the first review asked for (320 MiB) and
the 13x of the 0.1.0 check loop (832 MiB). None of the `-c` shapes can be a bench
row: hyperfine runs without `--ignore-failure` (`xtask/src/tools.rs:332`) and a list
whose lines are refused exits 1 (`src/digest.c:1331-1335`).


## Benchmarks (`cargo xtask bench sha256sum`)

| case | gvnix | GNU | ratio |
|---|---|---|---|
| 1 GiB as an operand | 641.06 ms | 604.10 ms | x1.06 |
| the same 1 GiB through stdin | 657.70 ms | 635.41 ms | x1.04 |
| a 12-byte file (the process floor) | 1.32 ms | 1.77 ms | x0.75 |
| 100 MiB | 70.37 ms | 64.82 ms | x1.09 |

The table is the run that produced the GATES.md above; the run before it gave x1.02, x1.05,
x0.84 and x1.07, so the spread between runs is a few percent and the small-file ratio is
noise-dominated on its own (both sides are under 2 ms). What does not move is RSS: 5888 KiB
against GNU's 3072-3584 KiB, under the x4 + 8 MiB budget, because 1 GiB streams through one
`ReadBuffer` rather than being held — that is the case the gate is really testing.

1.5-1.6 GB/s on the 1 GiB cases is `sha2`'s SHA-NI path: the vendored `sha2` 0.10 carries the
hardware implementation on x86-64 and aarch64, so `DigestError::Crypto` exists in the code but
is unreachable in practice here.

## Open questions for review

Round 1 of the review answered four of the five below; the answers are in the notes on
each item, and the two new questions this round raised are 6 and 7.

1. **`--status` and rows** (§6 above): rows kept or suppressed. Everything is pinned either
   way; the reviewer's call.
   **Answered (round 1):** keep them. `--status` and `--quiet` change what is *printed*; the
   rows are data, and a user who asks for `--emit jsonl` or `--sql` wants them. The sentence
   is in USAGE.md's `--status` entry.
2. **`Report::Warning` is a level, not a flag.** Reusing upstream's four-level
   `ChecksumVerbose` (`src/upstream/verbose.rs`) means `-c -w` is `Warning` rather than
   `Normal` + a bool. It matches GNU exactly (the option loop leaves one state), and it made
   `-w`'s rule — cleared by `--status` and by `--quiet` — fall out for free; but it is a
   different shape from `Mode::Check { warn: bool, quiet: bool, status: bool }`, which some
   readers may expect to see.
   **Answered (round 1):** accepted — upstream's shape, GNU's state.
3. **The `--tag`/`-t` order test uses clap occurrence indices** (`args::at`). It is the only
   place the applet depends on `indices_of` semantics, and those are documented in the
   function's comment with the measurement that justified the `get_flag` gate. A reviewer
   who would rather not depend on it can replay argv from `ParseCtx::args` instead; that
   needs a second getopt-shaped scanner, which looked worse than the index.
   **Answered (round 1):** accepted, with the comment as it stands.
4. **`fopen ("")` in the core** (CONTRACT_REQUEST.md §1): the guard can go away if the core
   adopts GNU's rule for an empty path. Nothing is waiting on it.
   **Answered (round 1):** the core adopted it, api-0.63; the guard and its three call sites
   are gone and the four golden cases that pinned the messages are unchanged.
5. **`--help`'s footer.** The recorded golden expectation includes GNU's
   "GNU coreutils online help: <https://www.gnu.org/software/coreutils/>" block, as `date`
   does. api-0.44 removed those lines from the *GNU side* of stderr comparisons for usage
   errors; `--help` is stdout and still carries them. Say the word and we print the body
   without the footer instead — it would make `--help` differ from the reference by the last
   four lines.
   **Answered (round 1):** keep GNU's footer, as `date` does.
6. **A `--version`/`--help` write error is the core's wording** (NOTES.md §7 above). The
   reference prints `sha256sum: write error` twice for `--version` and nothing for `--help`,
   both exit 1; the core prints one `<applet>: write error: <strerror>`. The digest and
   check paths are answered as GNU's are, because the review asked for those; if the
   doubled line is wanted, the applet can take the error on the `Display` path too
   (`Output::take_error`) and print GNU's words — it would be the reference's oddity, not
   its wording, that we copy. Say the word and it is two lines of code.
7. **The last three copies of a long list line are the core's** (NOTES.md "Check-mode
   memory", CONTRACT_REQUEST.md §2): `AuthFs::check` resolves every name even when the policy
   cannot refuse it, and one error record builds its message three times.
   **Answered (round 2): the second half is the core's now.** api-0.78 holds a name once
   (`StageIo::soft_error`/`err_record` grow the quoted text into the message and the
   message into the line, and `ErrRecord.path` is filled only for a router) — docs/CHANGELOG.md,
   the entry CONTRACT_REQUEST.md §2 cites. Re-measured with it in the tree, a 80 MiB line
   peaks at x4.1 (was x5.1) and a 20 MiB one at x4.3: what is left is what one open needs,
   the line, the `OsString`, the resolved path and the C string, plus the one copy in the
   message. The rule the applet keeps is therefore 4.5x the line, not the 3x asked for
   before that answer existed, and no `PATH_MAX`/`NAME_MAX` guard is wanted. The first
   half of the ask (`check` skipping `resolve` when nothing can refuse) is still open; it
   would be a further copy.
