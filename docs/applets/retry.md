# `retry` — Applet Spec Card

> Source of truth for scope. Read together with [02-architecture.md §14.1](../02-architecture.md) (the full design), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | 0.1 (owner 2026-12-08: "A, build minimal retry for 0.1") |
| Kind | Effect |
| Input | None |
| Output | Rows (`gvnix.retry@1`), one line per state change as text in watch mode |
| Compatible with (`gnu_ref`) | n/a (gvnix-native) |
| Upstream (`upstream`) | fresh |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Run a command again until it succeeds (*wait*, the default), or on a fixed schedule for ever
(*watch*, `--every D`), with no shell and no `sleep` process:

```bash
# start-up wait: until the service answers, at most 2 minutes
gvnix retry --policy exponential --max-time 2m 'curl -fsS http://db:8080/health'
# watch: a line when it turns unhealthy (3 failures in a row), one when it recovers
gvnix retry --every 5s 'curl -fsS http://localhost/health'
```

The shell loop it replaces, `while :; do sleep 5; curl -s localhost/health; done`, shows up
in `ps` as `sleep 5` with nothing saying what it waits for. `retry` shows as one process
whose command line is the whole intent; between attempts nothing else runs, and during an
attempt the command runs as its child (`gvnix run 'curl …'`). In the audit log each
attempt's line carries the `retry` process as its `ppid` (api-0.134).

0.1 is the minimal subset of 02 §14.1 (owner 2026-12-08). Success is the command's exit
status 0. 0.2.0 (F34 step 1) makes watch
mode a health monitor as Kubernetes probes and Docker's `HEALTHCHECK` are: their default
thresholds and a time limit per check, `--start-period`, `--jitter`, and a last row `stopped`
when a signal or the end of `--tries`/`--max-time` stops it. Later: `--until`/`--until-all`
(a condition on the command's decoded rows, and the `out.*` fields), `--policy decorrelated`,
and running an attempt's gvnix pipeline in-process.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none (gvnix-native, fresh). Design: 02 §14.1. Prior art read for behaviour only
  (no code): Docker `HEALTHCHECK`, Kubernetes probes, systemd `RestartSteps`, `curl --retry`.
- **Tests:** none to port.

## 2. Flags — in scope

| Flag / operand | Meaning / notes |
|---|---|
| `PIPELINE` | exactly one operand: a gvnix pipeline, read by gvnix's own parser (no shell); each attempt runs it as a child `gvnix run PIPELINE`, which checks and audits its own actions |
| `PROGRAM [ARG]...` | two or more operands (after `--` when an argument starts with `-`): a gvnix applet when `PROGRAM` names one (no `/`), run as a child `gvnix PROGRAM ARG…`; otherwise an external program found through `PATH`, checked as `gvnix.exec` on the file that runs (api-0.133) |
| `--tries N` | total attempts, N ≥ 1 (not "retries"). Default: no limit |
| `--max-time D` | a budget for the whole: no attempt starts after it, and a running attempt is stopped when it runs out. Default: none |
| `--attempt-timeout D` | stop an attempt that runs longer than D (SIGINT, then kill after 1 s); it counts as failed, `error` says so. Default: none in wait mode; the `--every` period in watch mode (0.2.0: a hung check must not stop the watching) |
| `--policy fixed\|exponential` | the sleep after a failed attempt (wait mode). `fixed` (default): `--min-sleep`. `exponential`: `--min-sleep`, then × `--factor` each time, capped at `--max-sleep` |
| `--min-sleep D` | default `1s` |
| `--max-sleep D` | the cap, default `30s`; must be ≥ `--min-sleep` |
| `--factor F` | default 2; a number ≥ 1 |
| `--every D` | watch mode: an attempt every D, start to start (an attempt longer than D is followed at once by the next; attempts never overlap). Does not stop at a success; stops only at `--tries`, `--max-time` or a signal. Not with `--policy`, `--min-sleep`, `--max-sleep`, `--factor` |
| `--fail-after N` | watch: N failures in a row make the state `unhealthy`. Default 3 (0.2.0, as Kubernetes' `failureThreshold` and Docker's `--retries`; 0.1.0 had 1) |
| `--recover-after N` | watch: N successes in a row make an `unhealthy` state `healthy` again. Default 1 |
| `--every-attempt` | watch: a row for every attempt, not only for state changes |
| `--start-period D` | watch (0.2.0): failures of attempts that start in the first D do not count towards `--fail-after`; the first success ends the period (Docker's rule). Default 0 |
| `--jitter D` | (0.2.0) a random delay in [0, D] before the first attempt; in wait mode also added to each sleep. Watch mode keeps its period exact: the random start keeps watchers apart. From `ctx.rng()`, so the core's `--seed` repeats it. Default none |
| `--retry-on LIST` | wait (0.3.0): only these exit statuses mean "not yet"; any other failure is final. `LIST`: statuses 1-255 and ranges, `7,28` or `64-78`. Not with `--stop-on` or `--every` |
| `--stop-on LIST` | wait (0.3.0): these exit statuses are final; any other failure is tried again. The same `LIST` and exclusions |
| `--capture` | (0.3.0) each attempt's stdout and stderr in its row (§4). Off by default: output may hold secrets. `-v` then shows the stderr after the attempt |
| `--capture-max SIZE` | with `--capture`: the last SIZE bytes of each stream, 1 to `16M` (GNU size suffixes), default `64K` |
| `-v, --verbose` | one line per attempt on stderr (`retry: attempt 3/8 failed (exit 7), next in 4s`), and the command's own stderr is shown (otherwise it goes to the null device) |
| `--plan` | print when each attempt would start and run nothing: wait mode `attempt 2: after 1s` …, for `--tries` attempts (10 when there is no `--tries`; at most 100, then `and so on, to attempt N`), stopping where `--max-time` would; watch mode `attempt 2: at 5s`. With `--jitter 2s`: `attempt 1: after up to 2s (--jitter)`, and ` + up to 2s` after the others |
| `--help`, `--version` | gvnix's text |

A duration `D` is a decimal number with an optional unit: `ms`, `s` (the default), `m`, `h`,
`d` (`500ms`, `1.5s`, `2m`). Zero is allowed for the sleeps; `--every` and
`--attempt-timeout` must be more than zero. No negative, `inf` or `nan`.

The command's stdin is the null device, and so is its stdout without `--capture`.

## 3. Flags — out of scope (0.1)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")`
for them: `--until SQL`, `--until-all`, `--policy decorrelated` (`--jitter` and
`--start-period` are in scope from 0.2.0). `--seed` is the core's option (02 §5.2, 04 §8), not
`retry`'s: it seeds `--jitter`.

## 4. Schema

`gvnix.retry@1`, one row per attempt (wait mode), or per state change (watch mode, all
attempts with `--every-attempt`):

| Field | Type | Meaning |
|---|---|---|
| `attempt` | I64 | 1, 2, … |
| `started` | Time | wall-clock start of the attempt |
| `elapsed_ms` | I64 | how long the attempt ran |
| `slept_ms` | I64 | how long `retry` waited before it (0 for the first) |
| `status` | I64 | the command's exit status as a shell reports it (`128 + signal`); null when it timed out, and on the `stopped` row |
| `ok` | Bool | the attempt succeeded (status 0) |
| `state` | Str | after this attempt: `starting`, `healthy`, `unhealthy`, `gave_up`, `failed` (0.3.0), `stopped` |
| `changed` | Bool | `state` differs from the state before this attempt |
| `error` | Str | why the attempt failed when it was not its status (`timed out after 5s`, `out of time`); on the `stopped` row why `retry` stopped (`out of tries`, `out of time`, `SIGTERM`, `SIGINT`, `cancelled`); null otherwise |
| `ended` | Time | (0.3.0) wall-clock end of the attempt |
| `stdout`, `stderr` | StrOrBytes | (0.3.0) present only with `--capture`: the end of each stream, at most `--capture-max` bytes; null on the `stopped` row |
| `truncated` | Bool | (0.3.0) present only with `--capture`: earlier output of either stream was dropped |

States. *Wait*: `starting` until an attempt succeeds (`healthy`, the end); the last failed
attempt when tries or time run out is `gave_up`. *Watch* (as Docker's health states): from
`starting`, the first success is `healthy` and `--fail-after` failures in a row are
`unhealthy`; `healthy` → `unhealthy` after `--fail-after` failures in a row; `unhealthy` →
`healthy` after `--recover-after` successes in a row.

`stopped` (0.2.0): one more row when a watch ends without giving up (`--tries`, `--max-time`)
and when a caught SIGTERM or SIGINT ends either mode. Its `attempt` is the last attempt's
number, `status` null, `ok` false, the reason in `error`. Retained on an MQTT port, it replaces
the last "healthy" for new readers.

Text (04 §9): wait mode prints nothing (a start-up wait is silent; `-v` for progress).
Watch mode prints each row it emits as one line:
`2026-12-08T10:00:05Z attempt 7: unhealthy (exit 7)` (UTC, `error` instead of the exit when
there is one).

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | all |

### 4.2 Plan lowering

Opaque.

### 4.3 Pushdown support

None.

## 5. Actions

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `retry.wait` | Read | None |
| `PROGRAM [ARG]...` where `PROGRAM` is not a gvnix applet | `retry.exec` | Exec | Path(`PROGRAM` as written) |

At run time each start of an external program is also checked as `gvnix.exec` on the file
that runs (api-0.133); a gvnix child checks its own actions.

## 6. Platform notes

Unix: the time limit and cancellation send SIGINT first, so a gvnix child stops its own
children. Elsewhere the child is terminated.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls

1. **Exit status.** Wait: 0 at the first success; 1 when tries or time run out. Watch: when
   `--tries`/`--max-time` end it, 0 if the state is `healthy`, else 1. Usage error: 125.
   A command that cannot run stops `retry` at once, with its status: 126 (found but not
   runnable, or refused by policy) or 127 (not found), from the first attempt (retrying
   cannot help). Ctrl-C/SIGTERM: during an attempt the attempt is stopped, during a sleep
   the sleep ends; then (0.2.0, `RunCtx::catch_stop_signals`, api-0.135) the `stopped` row,
   and `retry` exits 130/143 itself. 0.1.0 was ended by the signal instead, so its ports were
   never closed: an MQTT broker then publishes the will.
2. `--tries 1` runs once and never sleeps.
3. `--max-time`: the sleep before an attempt that would start after the budget is not
   taken; `retry` ends at once (`gave_up`, `error` "out of time" on the last row).
4. `--every` counts from attempt start to attempt start, not from the end of one attempt.
5. One operand is a pipeline even when it is one word (`retry true` runs `gvnix run true`).
6. `GVNIX_TEST_MAX_SLEEP` caps every sleep in tests (core), so goldens do not wait.
7. No GNU reference: expected outputs are written by hand from this card and checked by
   running them (skip_gnu).
8. **"Not yet" and "failed for good"** (0.3.0, `--retry-on`/`--stop-on`). A final failure
   ends the wait at once: `retry` exits with the command's status, state `failed`. Out of
   tries or time is then 124 (as `timeout`), not 1, so a script tells the three outcomes
   apart. An attempt stopped by a time limit has no status and is never final. 126 and 127
   stop at once whatever the lists say (pitfall 1).

## 8. Required golden cases

| Case id | What it covers | Suite |
|---|---|---|
| `retry-first-try` | `retry true`: exit 0, silent | text (skip_gnu) |
| `retry-gives-up` | `retry --tries 3 --min-sleep 0 false`: exit 1, silent | text (skip_gnu) |
| `retry-rows` | `--tries 3 … false \| to jsonl`, minus times: three rows, last `gave_up` | structured (skip_gnu) |
| `retry-plan-exponential` | `--plan --policy exponential --tries 6 --max-sleep 8s` | text (skip_gnu) |
| `retry-plan-max-time` | `--plan --min-sleep 10s --max-time 25s` | text (skip_gnu) |
| `retry-argv-applet` | `retry --tries 2 -- test -e /` | text (skip_gnu) |
| `retry-on-not-yet-then-success` | pitfall 8 | text (skip_gnu) |
| `retry-on-stops-at-a-final-failure` | pitfall 8 | text (skip_gnu) |
| `retry-on-gives-up-with-124` | pitfall 8 | text (skip_gnu) |
| `retry-stop-on` | pitfall 8 | text (skip_gnu) |
| `retry-on-attempt-timeout-is-not-final` | pitfall 8 | text (skip_gnu) |
| `retry-final-failure-row` | state `failed` | structured (skip_gnu) |
| `retry-capture` | `--capture`: both streams, number, start and end of each attempt | structured (skip_gnu) |
| `retry-capture-pipeline` | a gvnix pipeline | structured (skip_gnu) |
| `retry-capture-max` | the end is kept, `truncated` | structured (skip_gnu) |
| `retry-capture-not-utf8` | `$bytes` | structured (skip_gnu) |
| `retry-capture-timeout` | output before the time ran out | structured (skip_gnu) |
| `retry-capture-off` | no such fields without `--capture` | structured (skip_gnu) |
| `retry-not-found` | `retry -- no-such-program-xyz a`: 127 at once | errors (skip_gnu) |
| `retry-bad-duration` | `--every 0`, `--min-sleep -1`, `--max-sleep 1s --min-sleep 2s`: 125 | errors (skip_gnu) |
| `retry-unsupported` | `--until "x = 1"`: unsupported | errors (skip_gnu) |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `retry-err-usage`, `retry-auth-denied`, plus one `retry-actions-<n>` case per row of §5
- structured (G6): `retry-jsonl`, `retry-describe`, `retry-sql-1`, `retry-sql-2`, `retry-select`, `retry-route`, `retry-unknown-field`, `retry-structured-input`
- pipeline (G7): `retry-middle-stage`, `retry-early-close`, `retry-bounded-mem`, `retry-pipefail`, `retry-cancel`, `retry-panic-isolation`
- edge (G9): generated by `xtask`

## 9. GNU differential matrix (G5)

n/a (gvnix-native). Spec tests instead: the state machine and the schedule are pure
functions with unit tests (every transition, every policy, the caps, the budget).

## 10. Benchmarks (G10)

gvnix-native: no GNU baseline; absolute numbers, `wall_recorded_only`.

- `gvnix retry --tries 20 --min-sleep 0 false` (20 child starts: the cost of an attempt).

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports.

## 12. Gate checklist

| Gate | Applies | Status |
|---|---|---|
| G0 Spec ready | required | [ ] |
| G1 Build (Linux + check Win/macOS) | required | [ ] |
| G2 Lint & conventions | required | [ ] |
| G3 Unit tests + ≥85% coverage | required | [ ] |
| G4 Golden text | required (skip_gnu) | [ ] |
| G5 GNU & uutils compatibility | n/a (gvnix-native): spec tests instead | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required (recorded only) | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | self-review + owner spot check | [ ] |
