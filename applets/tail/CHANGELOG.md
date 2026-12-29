# `tail` changelog

## 0.2.5 — a file deleted at the wrong moment

- `tail -F`: when a link stood at the name and was deleted just while `tail` looked at it, `tail` took it for a link to
  a missing file and did not say `'NAME' has become inaccessible`. Nothing of a file was lost.
- `tests/uutils.rs`: that, with the link deleted at random moments after it appears.

## 0.2.4 — links and FIFOs put in place of a followed file

- Security: `tail -F` and `--follow=name` no longer follow a symbolic link that replaces the file
  (CVE-2026-35345 is uutils' version of this). They say `'NAME' has been replaced with an
  untailable symbolic link`, as GNU does, and go on when a file is back at the name. A name that is
  a link from the start is still followed to its new target. On overlayfs and network file systems
  GNU follows a link put there later; gvnix does not.
- Security: a FIFO, or a link to one, put in place of a followed file no longer stops `tail -F` and
  every other file it follows. It is reported and skipped until a file is back; GNU's follows the
  FIFO.
- `tests/security.yaml`: that, raced at every look `tail` takes at the name.

## 0.2.3 — regression tests for the Zellic tail findings (job 386)

- `docs/etc/cve1.md`'s Zellic paragraph names two tail behaviours that upstream
  coreutils gets right; both are now pinned by a golden case in `tests/golden/text.yaml`,
  each recorded from GNU tail 9.4 with `--record-from-gnu`:
  - `zellic-c-beyond-file-size` — `-c 100` on a 16-byte file prints the WHOLE file: `-c N`
    counts back from the end and simply runs past the start. Only `-c +N` starts at N, so the
    pair `tail-c-past-end` / `zellic-c-beyond-file-size` is what keeps the two apart. This is
    a file operand, so it exercises the seek path, not the `-c` overflow of `tail-c-huge-count`.
  - `zellic-obsolete-zero` — the obsolete `-0` reads as `-n 0`: the file is opened, nothing is
    printed, exit 0. It is not the old "the whole file" meaning and not an error.
- No behaviour changed: gvnix already answered like GNU on both. Only the tests are new.

## 0.2.2 — `--p` abbreviates `--pid` (job 333)

- GNU tail's hidden hook is spelled `-presume-input-pipe` in `tail.c`'s
  `long_options` (typed `---presume-input-pipe`), so `--p` is a unique
  prefix of `--pid` there (measured, GNU 9.4). gvnix registered the hook
  with clap's bare name `--presume-input-pipe`, which made `--p` ambiguous
  and `--p=1` an error. clap will not take a long name starting with `-`,
  so the option's clap long is now a stand-in GNU has no option for
  (`xpresume-input-pipe`), which `scan` refuses like any other
  no-such-option; GNU's dashed name stays on as the hidden alias, so the
  getopt table carries `-presume-input-pipe` and not the bare spelling.
  `--p`, `--p=1` now behave as GNU's `--pid` (the `PID ignored` warning,
  exit 0); `--pr` is `unrecognized option` (GNU: also not an
  abbreviation); `---presume-input-pipe` and the bare spellings are
  unchanged. Goldens `tail-p-abbrev-pid`, `tail-p-inline-pid`,
  `tail-err-pr-abbrev`, `tail-err-standin-hidden-hook`, recorded from GNU.

## 0.2.1 — option values checked in GNU's order (api-0.80)

- `AppletImpl::OPTIONS_IN_ORDER` is set and `parse()` splits its checks where
  `tail.c` does: glibc reports a getopt error when its loop *reaches* the
  option, and `tail.c` refuses an option *value* inside that same loop
  (`case 'c': case 'n':` tail.c:2155-2165, `case 's':` 2206-2213,
  `case PID_OPTION:` 2194-2196, `case MAX_UNCHANGED_STATS_OPTION:` 2183-2188,
  `case '0'..'9':` 2228-2231). So when the core calls `parse()` with
  `ctx.options_cut` (04 §2, api-0.80), the refused value is returned as
  `UsageError::fatal(msg, 1)` — GNU's one line, exit 1, no
  `Try 'tail --help'` line — instead of being carried to `run()`:
  `tail -n x -c` now says `invalid number of lines: ‘x’`, not
  `option requires an argument -- 'c'`. The `--follow` xargmatch refusal
  (2169-2177, with its value list and `Try` line) and the hidden hooks'
  bare spellings (239-242) win the same way. Everything `tail.c` checks
  after its loop is skipped there — the `parse_options` warnings
  (2237-2256), the operand list (2337-2345), `cannot follow '-' by
  name` (2357-2358, now a decision `parse` records in
  `TailArgs.name_required` and `run` prints), "don't read anything"
  (2379-2380) — so `tail -F - -Q` and `tail --retry -Q` answer the
  core's getopt error, as GNU does; the obsolete form is never expanded
  on a cut (its shape guard, 2062-2066, cannot hold while a getopt
  error is among the arguments), so `tail -5 -x` now says
  `option used in invalid context -- 5`. Nothing changes when
  `options_cut` is false. `--max-unchanged-stats` (out of scope,
  §3): its *value* is now checked where the loop checks it — a bad N
  gets GNU's `invalid maximum number of unchanged stats between
  opens` in both modes; a valid N stays refused as an option, except
  on a cut where the core's getopt error answers.
- Goldens: 34 cases recorded from GNU (`tail-order-*` in
  `tests/golden/errors.yaml`, 34 → 68) — for `-n`, `-c`, `-s`, `--pid`,
  `--follow` and `--max-unchanged-stats`, a bad value followed by a
  value-taking option with no value, by `-Q`, by `--bogus` (plus the
  digit cases and the bare hidden hook), the same with the bad value
  *after* the getopt error, and one per post-loop check with a getopt
  error after it showing the getopt error wins.
- Differential: `tests/tools/order-diff.sh` — 204 vectors: every in-loop
  spelling of a refused value (short, `--long value`, `--long=value`)
  x a bad value x the three getopt tails, in front of, behind and
  around an operand; host GNU 9.4, stdout, stderr and exit code
  compared (`order runs=204 differ=0`). Unit tests cover `parse()`
  with the cut on and off for one in-loop and one post-loop check,
  end-to-end through the registry; both halves of the split are
  shown to be load-bearing in PR.md.
- Tests hygiene: unit tests no longer leave `gvnix-tail-*` scratch
  directories in TMPDIR (a `Scratch` with a `Drop`, the shape of
  `struct Scratch` in `applets/rm/src/run.rs`), so the gate's
  `note: tests left N entries in TMPDIR` line does not name tail.
- `NOTES.md`, "In-loop and post-loop checks (api-0.80)": the list with
  `tail.c` line numbers; "Known differences from GNU" item 7 (the
  "getopt-order" class) is closed by this round.

## 0.2.0 — follow mode

- **`-f`, `-F`, `--follow[=name|descriptor]`, and `--pid=PID` now follow** (spec card §2,
  §7.1). The loop is `tail.c`'s: `tail_forever` (1122-1291) and `tail_forever_inotify`
  (1431-1806) as one round-per-wait loop, `recheck` (946-1073) for a name followed by
  name, `check_fspec` (1394-1424) for the data. Waiting is `ctx.watcher()` — inotify on
  Linux, `WatchOn::File` for the file and `WatchOn::Dir` for its parent with `-F` — in
  steps of at most 200 ms, or `ctx.sleep` at the `-s` interval where the reference polls
  (nothing open at the start, a stage input, `---disable-inotify`); between the waits
  `ctx.cancelled()` (exit 130), `io.out().reader_gone()` (`tail -f log | head -1` ends,
  141 on the process's stdout) and, every `-s` seconds, `ctx.pid_alive` (api-0.39) — the
  writer gone means one more read and exit 0.
- Messages are GNU's, word for word, and none of them changes the exit status except
  where GNU's does: `f: file truncated`, `'f' has become inaccessible: <err>`, `'f' has
  appeared;  following new file`, `'f' has been replaced;  following new file`, `'f' has
  become accessible`, `f: cannot follow end of this type of file[; giving up on this
  name]`, `no files remaining` (exit 1 with a kernel watch, as the inotify loop's
  `error (EXIT_FAILURE, …)`; kept as-is where the reference polls), `cannot follow '-' by
  name` (exit 1, before anything is opened), and the fourth warning of `parse_options`,
  `warning: --retry only effective for the initial open`. `-f` on a pipe or FIFO standard
  input is ignored, as `ignore_fifo_and_pipe` (2262-2286) does.
- **Headers and stream position.** A header in the follow loop comes only with bytes that
  follow it (`dump_remainder`, 449-451), only when a *different* file is being written to
  (`tail_forever`'s `last`, `tail_forever_inotify`'s `prev_fspec`, both starting at the
  last file), and the blank-line rule spans the first pass and the loop, as the `static
  first_file` of `write_header` (402-408) does. Where the byte stream restarts — a
  truncation, or a reopened/rotated file — `Output::boundary()` marks it (api-0.38), so a
  record decoder after `tail` drops the record cut short there and re-syncs; text output
  is unaffected.
- `unbounded()` is true whenever following was asked for (§4.4), so `--sql ORDER BY` /
  aggregates are refused at plan time with exit 2 and `--in FMT,at=output` reports a bad
  record and goes on. `-n 0` with `-f` follows (the reference's "don't read anything" test
  is `! n_units && ! forever && ! from_start`).
- The reading is the same code as without `-f` (§7.1 point 6): `run::one` was retargeted
  from `Operand` to the new `run::Spec` (the fields of `struct File_spec` that matter
  here) and the first `-n N` pass is untouched. Reading what is new seeks: a regular file
  whose *name* still stands for the same inode is read through a fresh descriptor
  positioned with `skip_sized`/`unread` (the contract's input latches an end of stream and
  only a seek clears it); a name that has moved away, a pipe, a device or the stage input
  keeps its descriptor. Bounded memory is unchanged — measured with 100 MiB appended to a
  followed file: RSS stays at its starting value (NOTES.md, "Following: memory and the
  100 MiB append").
- Tests: six text cases recorded from the reference container with the `during:` steps of
  06 §4 (`tail-follow-append`, `-two-files`, `-truncate`, `tail-F-rotate`,
  `tail-F-missing-then-appears`, `tail-follow-pid`), seven error cases (the `--retry`
  warnings, `-F` on stdin, `--pid`, `-s`, the `--follow=` value list), two pipeline cases
  for `reader_gone`, four structured cases (a streaming `WHERE`, the `ORDER BY` refusal,
  jsonl records across a bad line, msgpack across a rotation), six unit tests in `run.rs`
  and two in `args.rs` for the option match, and ten upstream follow tests ported under
  their own names (110 of 165 now ported; the rest re-justified per row in
  `UPSTREAM.md`).
- `-s N` is `xstrtod` + `0 <= N` as `parse_options` has it (tail.c:2300-2306): `1e3`, `0`
  and `inf` are accepted (`tail -s inf -f f` follows, measured against GNU 9.4), `nan`,
  `nan(1)`, `-inf` and `in` are refused with `invalid number of seconds: ‘…’`.
- Known limits recorded in `NOTES.md`: a rows/records consumer after a stage that has not
  ended sees nothing until it does (`CONTRACT_REQUEST.md` §4); a FIFO operand whose last
  writer closed is not re-opened (the reference keeps reading the descriptor); the size
  heuristic for a truncate-plus-refill inside one round follows `tail.c`'s own "this is
  only a heuristic" comment; `-f` on a character-device or terminal standard input is not
  followed.

## 0.1.1 — error records carry errno (api-0.32)

- `cannot open … for reading` and `error reading …` now carry the symbolic `errno` and the
  numeric `code` (`ErrRecord::new(…).path(p).io(&e)`, trait `ErrRecordExt`); they had
  `errno = None` and only the numeric code. So
  `tail nope z d --err_Missing="errno = 'ENOENT'" --port Missing=m.txt` takes the missing
  file off stderr and leaves the permission and directory errors there (02 §6, 04 §8).
  Both records go through one helper, so every place a read or an open failed is covered:
  the operand open (`OperandError` → ENOENT, EACCES, ENOTDIR, ELOOP, …) and the read
  failures of both kinds — `Abort::Io` (a pipe-shaped read, `tail.c:678`, the run goes on)
  and `Abort::IoFatal` (`dump_remainder`, `tail.c:445`, the run stops) — which is how a
  directory operand reports EISDIR. A usage-like complaint (`invalid number of bytes: ‘x’`)
  has no I/O error behind it and still has no errno, so an `errno =` rule does not take it.
  Text output, the order of the messages and the exit codes are unchanged. Goldens
  `tail-err-route-enoent`, `tail-err-eisdir-errno`, `tail-err-route-eacces`,
  `tail-err-eisdir-fatal-still-stops`, `tail-err-usage-has-no-errno`.
- `AppletMeta.version` is `env!("CARGO_PKG_VERSION")`: Cargo.toml is the one place the
  version lives (`gvnix tail --version` → 0.1.1).

## 0.1.0 — unreleased

- First implementation (M2). Prints the last part of each FILE operand, or of the stage
  input, matching GNU coreutils 9.4: the last N lines (`-n`, default 10) and the last N
  bytes (`-c`), the from-start forms (`-n +K`, `-c +K`, which skip K−1 lines/bytes),
  `-z` (NUL as the line delimiter), `-q`/`--quiet`/`--silent`, `-v`, `--retry`, `--pid`,
  `-s`/`--sleep-interval`, the hidden test hooks `---presume-input-pipe` and
  `---disable-inotify`, the obsolete `-NUM[bcl][f]`/`+NUM[bcl][f]` first argument, and
  multi-file headers `==> FILE <==` with the blank line between them. `-` is the stage
  input, named `standard input` in headers and in errors. A count of zero
  (`-n 0`, `-c 0`) reads nothing and opens nothing, so `tail -n 0 missing` exits 0.
  An unterminated last line counts as one of the N. `-f`, `-F`, `--follow` and
  `--max-unchanged-stats` are refused: follow mode is M5.
- Counts are GNU's, not Rust's: the prelude's `parse_gnu_count` (`b 512, kB 1000, K 1024,
  MB, M, GB, G, T, P, E, Z, Y, R, Q`, binary prefixes), a leading `-` in a value accepted
  as nothing, a leading `+` selecting the from-start form, leading zeros kept as typed, and
  an above-`uintmax_t` count refused with `Value too large for defined data type` —
  including the obsolete `-999…9b`, whose product overflows and names the whole argument.
- Option values are refused in `tail.c`'s order and in its words —
  `invalid number of bytes: ‘x’`, `option used in invalid context -- 2`,
  `option '--s' is ambiguous; possibilities: '--silent' '--sleep-interval'` — with no
  `Try 'tail --help' for more information.` line where the reference omits one, and
  `--help`/`--version` honoured from the point in the argument order where they appear.
  `--retry` and `--pid` without following warn exactly as GNU does and do not change the
  exit status. See `NOTES.md`, "The option loop".
- Reading is streaming and bounded memory throughout, in the reference's two shapes:
  `file_lines`/`tail_bytes` backwards over a regular file — an operand or the stage input
  alike (`skip_sized`, then `unread` one `BUFSIZ` block at a time, each block scanned in
  place with `memrchr`; two blocks in memory) — and GNU's `pipe_lines`/`pipe_bytes` ring
  over anything else. `-c +K` seeks rather than reading the bytes past. Measured on the
  reviewer's case, one line of 300 MiB with no newline as a FILE operand: 4352-5376 KiB
  and 81 ms against GNU's 2048 KiB and 148 ms; `tail -n 10 F` costs the same as
  `tail -n 10 /dev/null` (0.85 ms in the reference container, hyperfine).
- The ring buffers (`src/upstream/chunks.rs`) and the `Mode` enum
  (`src/upstream/args.rs`) are uutils 0.12's with the I/O replaced by stage chunks and
  `Output`; the obsolete parser (`src/upstream/parse.rs`) follows `tail.c` where the
  pinned upstream does not, in six places, each marked `// gvnix: fix` and recorded in
  `UPSTREAM.md`.
- Tested against the pinned GNU 9.4 container: a 111-vector differential matrix (1776
  cases), 140 hand-written golden cases across four suites (132 run; 8 structured ones wait for M3/M4), 146 generated edge cases,
  600 s of fuzzing on two targets, and 100 of the 165 upstream test names ported (the
  other 65 accounted for in `UPSTREAM.md`). At that first tip G10 failed
  (`tail-1` ×2.99, against a 1.5 limit); it takes three review rounds and two core changes
  to pass — see the two follow-up sections below and `GATES.md` for the run at this tip.

### The first review round (follow-up 1)

- `from_start` is kept as the reference keeps it — a flag set by any count with a `+` and
  never reset (tail.c:2155-2167). `tail -n +2 -c 2K f` now starts at byte 2048,
  `tail -c +1 -n 3 f` is `-n +3`, and the reviewer's fuzzer reports 0 in that class.
- With api-0.19's `unread` on an operand's descriptor, the applet reads every regular file
  the way `file_lines` does and the second-open workaround is deleted (`reopen_*`,
  `count_lines`, `Skip`, `HELD_MAX`). The walk is BUFSIZ-aligned, scans blocks in place,
  allocates nothing per block, and bounds its copies by the bytes left: `tail -n 10 F`
  went from 1.60-1.92 ms to 0.85 ms in the gate's own run, and `tail-c-big` (a new
  benchmark) passes.
- A read failure is fatal exactly where the reference's is: `dump_remainder`
  (tail.c:445-446) ends the run, `pipe_lines`/`pipe_bytes`/`start_lines`/`start_bytes`
  and `file_lines`' probe reads do not. Five rows recorded from the container
  (`tail-err-dir-*`), one unit test.
- `CONTRACT_REQUEST.md` §1 is marked taken, §2 withdrawn, §3 ruled out of M2.
  `NOTES.md` records the rulings, the measured floor, and the one case where the
  reference's answer depends on the file system (a directory operand and `-c N`).
### The second review round (follow-up 2)

- Merged `api-0.20` (tooling, not a contract change): xtask's release build — the one G10
  measures — is static, non-PIE glibc on Linux x86_64, at
  `target/x86_64-unknown-linux-gnu/release/gvnix-dev`. No applet source changed. All three
  benchmarks now pass in the gate's own run: `tail-1` ×1.09, `tail-c-big` ×0.95, `tail-2`
  ×0.89; by 200-run means in the reference container, ×1.13 / ×0.85 / ×0.93-1.0. RSS fell
  from 4352-4608 KiB to 3584 KiB.
- What that confirms about the applet: the reading was already free. At api-0.19 the same
  code spent 843-852 µs where it now spends 584-592, with the user time unchanged
  (327-334 µs) and the system time down from 423-492 µs to 212-226 µs — the dynamic
  loader and its relocations, which is what `NOTES.md` measured and the second review
  round fixed. The before/after numbers are both kept there.
- The directory operand with `-c N` is now recorded as an **approved deliberate deviation**
  (keep the ext4 answer: the run stops), with the `tail.c:1839-1841` citation and the two
  reference rows from the container. No code or golden change: `tail-err-dir-bytes-stops`
  already pinned it.
- `tail-2`'s standalone benchmark form is **accepted** as recorded; the hand measurement of
  the spec card's `cat … | tail …` shape stays in `NOTES.md` (we are faster there: 3.7-3.8
  ms against GNU's 5.8 ms, because the ring drops whole chunks where `pipe_lines` copies per
  line).
- `NOTES.md` Q1-Q3 rewritten as answered; `CONTRACT_REQUEST.md` §1 notes the api-0.20
  follow-up. No threshold, run count, benchmark or recorded expectation was changed.
