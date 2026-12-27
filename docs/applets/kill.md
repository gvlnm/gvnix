# `kill` — Applet Spec Card

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.5 |
| Kind | Effect |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | procps-ng 4.0.4 |
| Upstream (`upstream`) | fresh |
| Platforms | Linux and Android, macOS, Windows (elsewhere `Unsupported` at run time) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Send a signal to processes by pid, and list signal names (01 M5.5 stretch). The reference
is procps-ng 4.0.4's `/usr/bin/kill` (Ubuntu 24.04's; the shell's builtin `kill` stays the
shell's). Every signal goes through the core's race-free path: `ctx.open_process(pid)` pins
the process, then `ctx.signal(&h, sig)` asks the policy (`Admin` on that pid) and sends
through the pin, as pkill does (docs/applets/pkill.md §1, `cargo xtask proc-race`).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none: uutils/procps has no `kill` (vendor/uutils-procps/src/uu: pgrep, pidof,
  pkill, ps). Fresh code; `UPSTREAM.md` says so. The behaviour is procps 4.0.4's
  `src/kill.c` (download the procps-v4.0.4 tarball into scratch and read it) and its
  signal helpers (`library/signals.c`: names, `-l`, `-L`), measured in the reference image.
- **Tests:** none to port.

## 2. Flags — in scope

| Flag / operand | Meaning / notes |
|---|---|
| `PID…` | positive pids; each is pinned and signalled (default TERM) |
| `-SIGNAL`, `-s SIGNAL`, `--signal SIGNAL` | a name (`KILL`, `SIGKILL`, `kill`) or a number; `-0` checks only |
| `-l [SIGNAL]`, `--list[=SIGNAL]` | list the names (procps's two-line layout), or convert one name/number |
| `-L`, `--table` | the table (`%2d %-8s`, 7 a row, measured) |
| `-q VALUE`, `--queue VALUE` | `sigqueue` with a value: refused (§3) unless the core grows it |
| `-h`, `--help` / `-V`, `--version` | procps's usage / `kill from procps-ng 4.0.4` |

## 3. Flags — out of scope (pilot)

Refused with `UsageError::unsupported`: `-q/--queue` (no sigqueue in the core), **`-1`
(every process) and negative pids (process groups)**: a pilot `kill` never signals a group
or every process (safety; NOTES.md says so).

## 4. Schema

Rows `{pid, signal, result}` as pkill's (`result`: `sent`, `gone`, `denied`); `-l`/`-L`
print text only (schema `Schema::text`, bytes).

### 4.1 Field activation (`present` mask)

All three, always.

### 4.2 Plan lowering

None.

### 4.3 Pushdown support

None.

## 5. Actions

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| a pid operand | `kill.signal` | Admin | none at plan time; each pid is checked at run time (`ctx.authorize_pid`, inside `ctx.signal`) |
| `-l`, `-L`, `-h`, `-V` | `kill.read` | Read | none |

## 6. Platform notes

`ctx.open_process`, `ctx.signal`, `gvnix_sys::signal_number`/`signal_name`/`signals`
(api-0.82), on Linux, Android, macOS and Windows; elsewhere `kill: <the message>`, exit 1. On Windows (api-0.159)
every signal but 0 ends the process at once, and a process Windows cannot run without is refused. The five `src/platform/`
files are mandatory (04 §6).

## 7. Pitfalls (procps behaviours to match; measured in the reference image)

1. Messages begin with the program name **as invoked** (`/usr/bin/kill: (99999): No such
   process`): procps prints `program_invocation_name`. gvnix is invoked as `kill` or
   `gvnix kill`: print what argv[0] says (measure what the goldens see).
2. A missing pid: that line, exit 1, the other pids still signalled.
3. `-BOGUS 1`: `kill: invalid argument B` (the first letter it rejected), the usage, exit 1.
4. No pid: the usage on stderr, exit 1.
5. `-l` prints the names on two lines (`HUP INT … STKFLT` / `CHLD … SYS`); `-l 9` prints
   `KILL`; `-L` the table.
6. `kill` never signals itself or its own pipeline's process.

## 8. Required golden cases

Goldens run over a process fixture (`GVNIX_TEST_PROC`): the signals land in `<dir>/signals`
(check it with `record_files`), as in pkill's goldens.

| Case id | What it covers | Suite |
|---|---|---|
| `kill-term` | default TERM to one pid | text |
| `kill-num` | `-9` | text |
| `kill-name` | `-s HUP`, `--signal KILL`, `-SIGINT` | text |
| `kill-check` | `-0` | text |
| `kill-missing` | a pid that does not exist: exit 1, the others signalled | text |
| `kill-list` | `-l` | text |
| `kill-list-one` | `-l 9`, `-l KILL` | text |
| `kill-table` | `-L` | text |
| `kill-group` | `-1` and a negative pid: refused | errors |
| `kill-bad-signal` | `-BOGUS 1` | errors |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `kill-err-usage`, `kill-auth-denied`, plus one `kill-actions-<n>` case per row of §5
- structured (G6): `kill-jsonl`, `kill-describe`, `kill-sql-1`, `kill-sql-2`, `kill-select`, `kill-route`, `kill-unknown-field`
- pipeline (G7): `kill-middle-stage`, `kill-early-close`, `kill-bounded-mem`, `kill-pipefail`, `kill-cancel`, `kill-panic-isolation`

## 9. GNU differential matrix (G5)

`cargo xtask procdiff kill` with `applets/kill/tests/procdiff.yaml`: the harness's processes
are shared by every case, so only `-0`, `-l`, `-L`, `-V`, missing pids and bad arguments
there; a real signal is covered by the goldens and by one live test that spawns its own
child and kills only it. `differ=0` is required.

## 10. Benchmarks (G10)

- `kill -0 1`: ≤ 1.5× procps.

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
| G5 GNU compatibility (procdiff; no upstream tests) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
