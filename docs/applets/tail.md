# `tail` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M2 (follow mode in M5) |
| Kind | Transform |
| Input | Either |
| Output | Bytes / text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/tail` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/tail`) |
| Platforms | ALL (follow: Linux inotify, polling elsewhere) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Output the last part of files.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/tail/`. Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O of the rest, and start `command()` from its `uu_app()`.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_tail.rs`. Port **every** test for in-scope flags (same function names) into `tests/uutils.rs`; list every other test under "Excluded upstream tests" in `UPSTREAM.md` with a reason.
- Run `cargo xtask upstream tail --tests` first. Record the approach per function (verbatim / adapted / fresh + reason) in `UPSTREAM.md`.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-n, --lines=[+]NUM` | last NUM lines; `+NUM` = starting with line NUM |
| `-c, --bytes=[+]NUM` | last NUM bytes; `+NUM` = from byte NUM |
| `-q, --quiet, --silent` | no headers |
| `-v, --verbose` | always headers |
| `-z, --zero-terminated` | NUL delimiter |
| `-f, --follow[=name\|descriptor]` | follow appended data (M5, §7.1) |
| `-F` | --follow=name --retry |
| `-s, --sleep-interval=N` | poll interval (and the `--pid` check interval), default 1.0 |
| `--pid=PID` | stop after PID dies (`ctx.pid_alive`, api-0.39) |
| `--retry` | keep trying to open |
| `---disable-inotify` | undocumented GNU option: poll instead of watching |
| `-NUM / +NUM (obsolete)` | obsolete forms |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them.

- `--max-unchanged-stats`

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line, lineno |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

### 4.4 Endless output (M5)

`fn unbounded(a) -> bool` (api-0.38) is `true` whenever follow mode is on (`-f`, `-F`,
`--follow`), even where GNU would end early (stdin a pipe, every file gone): the plan must
not depend on run-time facts. The core then refuses `--sql` `ORDER BY`/`GROUP BY`/aggregates
with exit 2, and a decoder after `tail` (`--in FMT,at=output`) keeps going over bad records
(02 §13.2).

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `tail.read` | Read | Path(each operand) |
| --pid | `tail.read` | Read | attr watch_pid |

## 6. Platform notes

Follow mode needs no platform code: `ctx.watcher()` (api-0.38) is inotify on Linux and answers `Unsupported` elsewhere, where `tail` polls with `ctx.sleep(-s)` (as GNU without inotify, and always with `---disable-inotify`).

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. For a seekable regular file, read backwards from the end (don't scan the whole file).
2. For a pipe or stdin, keep a ring buffer of the last N lines/bytes.
3. `+NUM` counts from 1: `tail -n +1` prints everything.
4. Headers as in head.
5. Follow mode must use `ctx.watcher()`/`ctx.sleep()` and stop on `ctx.cancelled()`. Golden follow tests change files with `during:` steps and end by `--pid`, by the reader going away, or by `timeout_ms` with `expect.timed_out: true` (06 §4).

### 7.1 Follow mode (M5)

Match GNU 9.4 `tail.c` (`tail_forever`, `tail_forever_inotify`, `recheck`) message for message; read it, and check every behaviour with `gnu-run` and `during:` cases.

1. **Waiting.** Flush the output (`io.out().flush()`) before every wait. Wait in steps of at most 200 ms (`FileWatcher::wait`, or `ctx.sleep` when polling); after each step check `ctx.cancelled()` (exit 130), `io.out().reader_gone()` (api-0.38: `tail -f log | head -1` must end even if `log` stays quiet; on the process's stdout this ends with 141 as GNU's `die_pipe`), and, every `-s` seconds, `--pid` (`ctx.pid_alive`; once the process is gone, read what is left and exit 0).
2. **Appends** are written as they arrive, with headers when more than one file is followed (`==> f <==` when the file changes, as GNU).
3. **Truncation**: `tail: f: file truncated`, then follow from the new end. **Rotation** with `-F`/`--follow=name`: `tail: 'f' has become inaccessible: …`, `tail: 'f' has appeared;  following new file`, `tail: 'f' has been replaced;  following new file` (GNU's exact texts, two spaces included; check them). With `--follow=descriptor` (`-f`) a renamed file keeps being followed.
4. **Stream restarts** (api-0.38): before writing the first bytes of a reopened (rotated) file, and after a truncation, call `io.out().boundary()`, so a record decoder after `tail` drops a record cut short there and re-syncs. Text output is unaffected.
5. **Usage**: `--retry` without follow is GNU's warning and is ignored; `-F` on stdin is `cannot follow '-' by name`; `-f` on a pipe stdin is ignored as GNU does (check: GNU's `ignore_fifo_and_pipe`); `--pid` that is not a number is `invalid PID`; a bad `-s` is `invalid number of seconds`. A missing file with `-f` and no `--retry`: `cannot open … for reading`, then `no files remaining` when none is left (exit 1).
6. **Memory**: following does not grow memory; the start (`-n N`) is the same code as without `-f`.
7. **Records** (`--in FMT,at=output`, 02 §13.2): with a line format (`jsonl`), `-n N` counts lines = records. A binary format has no lines: document in USAGE.md that `tail -F f.msgpack --in msgpack,at=output` must start at a record boundary (`-c +1` from the start, or `-n 0`/`-c 0` from now); nothing in `tail` changes for it.
8. **Golden cases of the follow round**: in §8 (merged with 0.2.0). The structured follow cases end on `signal:` because, before api-0.41, rows after a following stage only appeared when it ended (CONTRACT_REQUEST §4, answered by api-0.41); re-record them as `timed_out: true` cases with the same steps.

When in doubt: `cargo xtask gnu-run tail -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `tail-basic-stdin` | reads stdin | text |
| `tail-n3` | `-n 3` | text |
| `tail-n-plus2` | `-n +2` | text |
| `tail-c4` | `-c 4` | text |
| `tail-c-plus3` | `-c +3` | text |
| `tail-pipe-input` | stdin, not seekable | text |
| `tail-multi-headers` | two files | text |
| `tail-z` | `-z` | text |
| `tail-no-trailing-nl` | last line without newline | text |
| `tail-big-seekable` | `-n 1` on a 64 MiB file is fast | text |
| `tail-follow-append` | `-f f`, two `during:` appends, `timed_out` | text |
| `tail-follow-two-files` | `-f a b`, appends to each: headers on switch | text |
| `tail-follow-truncate` | `-f f`, truncate + new data: "file truncated" | text |
| `tail-F-rotate` | `-F f`: rename f→f.1, new f appears | text |
| `tail-F-missing-then-appears` | `-F f` with no `f` at start, then created | text |
| `tail-follow-pid` | `-f --pid=PID f` ends when PID is gone (a pid that does not exist: exits at once after the first read) | text |
| `tail-follow-early-close` | `gvnix run 'tail -f f \| head -n 1'` ends without a timeout | pipeline |
| `tail-follow-sql` | `-f f --sql "WHERE line LIKE 'E%'"` with appends, `timed_out` (skip_gnu) | structured |
| `tail-follow-order-by-refused` | `-f f --sql "ORDER BY line"` → exit 2, nothing read (skip_gnu) | structured |
| `tail-F-jsonl-records` | `-F f --in jsonl,at=output` with a bad line appended: error record, later records still rows (skip_gnu) | structured |
| `tail-F-msgpack-rotate` | `-F f -c +1 --in msgpack,at=output`, rotation mid-record: the cut record is an error record, the new file's records decode (skip_gnu) | structured |
| `tail-retry-warning` | `--retry f` without follow | errors |
| `tail-F-stdin` | `-F` on stdin | errors |
| `tail-bad-pid` | `--pid=abc -f f` | errors |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `tail-err-missing-file`, `tail-err-permission`, `tail-err-usage`, `tail-auth-denied`, plus one `tail-actions-<n>` case per row of §5
- structured (G6): `tail-jsonl`, `tail-describe`, `tail-sql-1`, `tail-sql-2`, `tail-select`, `tail-route`, `tail-unknown-field`, `tail-structured-input`
- pipeline (G7): `tail-middle-stage`, `tail-early-close`, `tail-bounded-mem`, `tail-pipefail`, `tail-cancel`, `tail-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff tail` runs these against the standard corpus:

- -n N for N in 0,1,3,100
- -n +1,+2
- -c N, -c +N
- -q/-v
- -z

Also run the ported upstream tests (`cargo xtask uutils-tests tail`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `tail -n 10 {corpus:numbers-1e6}`
- `cat {corpus:numbers-1e6} | tail -n 100000`

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports.

## 12. Gate checklist

Copy this into the PR. Every box must be checked (or marked n/a/waived exactly as stated here).

| Gate | Applies | Status |
|---|---|---|
| G0 Spec ready | required | [ ] |
| G1 Build (Linux + check Win/macOS) | required | [ ] |
| G2 Lint & conventions | required | [ ] |
| G3 Unit tests + ≥85% coverage | required | [ ] |
| G4 Golden text | required | [ ] |
| G5 GNU & uutils compatibility (all upstream tests ported or excluded) | required | [ ] |
| G6 Structured / SQL / routing | SKIP allowed until M3 (SQL) / M4 (routing) | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
