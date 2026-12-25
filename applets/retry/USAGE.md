# `retry` usage: run a command until it works, or every D for ever

`gvnix retry` runs a command again and again: until it succeeds (*wait*, the default: a
start-up wait), or on a fixed schedule for ever (*watch*, `--every D`: a health watcher). It
replaces the shell loops `until curl -fsS URL; do sleep 2; done` and
`while :; do sleep 5; curl -s URL; done` with one process, no shell and no `sleep`.
gvnix's own command; design in docs/02 §14.1, scope in docs/applets/retry.md. The options every command has (`--sql`, `--select`, `--emit`, routing with `--out_<P>`/`--port`)
are in [../USAGE.md](../USAGE.md).

```sh
# start-up wait: until the database answers, doubling the sleep to 15s, at most 2 minutes
gvnix retry --policy exponential --max-sleep 15s --max-time 2m 'curl -fsS http://db:8080/health'   # sleeps double to 15s, gives up after 2m

# watch: a line when the service turns unhealthy (3 failures in a row), one when it recovers
gvnix retry --every 5s 'curl -fsS http://localhost/health'   # a line per state change, not per attempt

# the same, the transitions to an alarm port instead of the terminal
gvnix retry --every 5s --out_Down="state = 'unhealthy'" --port Down=@mqtt/alarms \
      'curl -fsS http://localhost/health'   # unhealthy rows go to the mqtt port, the rest to the terminal

# an external program, with its arguments: no quoting, no shell
gvnix retry --tries 30 --min-sleep 2s -- nc -z db 5432   # a program and args, tried at most 30 times
```

## What you see in `ps` and in the audit log

The shell loop shows up in `ps` as `sleep 5`, with nothing saying what it waits for, and
between two `curl`s the loop itself is a bare `sh` (or `-bash`). `retry` is one process
whose command line is the whole intent:

```
$ ps -eo pid,ppid,args
1593679 1593678 gvnix retry --every 2s --fail-after 2 curl -fsS http://127.0.0.1:9/health
```

Between attempts nothing else runs; during an attempt the command is its child
(`gvnix run 'curl -fsS …'`). With an audit log (`/etc/gvnix/policies`, docs/02 §9.4a) each
attempt's line carries the `retry` process as its `ppid`:

```
{"command":"retry --every 2s --fail-after 2 curl -fsS http://127.0.0.1:9/health","pid":1593679,"ppid":1593678,…}
{"command":"curl -fsS http://127.0.0.1:9/health","pid":1593680,"ppid":1593679,…}
{"command":"curl -fsS http://127.0.0.1:9/health","pid":1594953,"ppid":1593679,…}
```

## Command line

```sh
gvnix retry [OPTION]... 'PIPELINE'            # one operand: a gvnix pipeline
gvnix retry [OPTION]... [--] PROGRAM [ARG]... # a gvnix applet, or an external program
```

Options stop at the command: `retry --tries 3 curl -fsS URL` needs no `--`. One operand is
a gvnix pipeline, read by gvnix's own parser (no shell), and each attempt runs it as
`gvnix run PIPELINE`; it checks and audits its own actions. Two or more are a program and
its arguments: a gvnix applet when the name is one, otherwise an external program found
through `PATH` and checked against the policy as `gvnix.exec` on the file that runs.

| Option | What it does |
|---|---|
| `--tries N` | at most N attempts in all (default: no limit) |
| `--max-time D` | give up after D in all; a running attempt is stopped |
| `--attempt-timeout D` | stop an attempt that runs longer than D; it failed (watch default: the `--every` period) |
| `--policy fixed\|exponential` | the sleep after a failure: always `--min-sleep` (default), or doubling (`--factor`) up to `--max-sleep` |
| `--min-sleep D` | default `1s` |
| `--max-sleep D` | default `30s` |
| `--factor F` | default 2 |
| `--every D` | watch: an attempt every D, start to start; does not stop at a success |
| `--fail-after N` | watch: N failures in a row are `unhealthy` (default 3) |
| `--recover-after N` | watch: N successes in a row are `healthy` again (default 1) |
| `--every-attempt` | watch: a row for every attempt, not only for changes |
| `--start-period D` | watch: failures in the first D do not count; the first success ends the period |
| `--jitter D` | a random delay up to D before the first attempt; in wait mode, also added to each sleep |
| `--retry-on LIST` | wait: only these exit statuses mean "not yet"; any other failure ends the wait. `7`, `7,28`, `64-78` |
| `--stop-on LIST` | wait: these exit statuses end the wait; any other failure is tried again |
| `--capture` | put each attempt's stdout and stderr in its row |
| `--capture-max SIZE` | with `--capture`: keep the last SIZE bytes of each (default `64K`, at most `16M`) |
| `-v`, `--verbose` | a line per attempt on stderr, and the command's own stderr |
| `--plan` | print when each attempt would start; run nothing |

Durations: `500ms`, `1.5s`, `2m`, `1h`, `1d`; a bare number is seconds. The core's `--seed N`
makes `--jitter` repeatable (for tests).

```
$ gvnix retry --plan --policy exponential --tries 6 --max-sleep 8s true   # when each attempt would start, running nothing
attempt 1: at once
attempt 2: after 1s
attempt 3: after 2s
attempt 4: after 4s
attempt 5: after 8s
attempt 6: after 8s
```

## "Not yet" or "failed for good"

Waiting for a build, a deployment or a migration has three outcomes: it worked, it failed, or
it is still running. Only the last one is worth another try. `--retry-on` names the exit
statuses that mean "not yet"; `--stop-on` names those that are final. Use the one that is
shorter to write.

```sh
gvnix retry --retry-on 3 --min-sleep 10s --max-time 1h -- ./check-build   # 3 = still running: ask again; any other failure ends the wait
gvnix retry --stop-on 2 --max-time 10m -- ./deploy-status web   # 2 = rolled back: stop; anything else: ask again
gvnix retry --retry-on 3 --capture --emit jsonl -- ./check-build   # a JSON row per attempt: number, start, end, exit status, stdout, stderr
```

Step by step, with check scripts for GitHub builds and Kubernetes:
[guide 21](../../docs/guides/21-wait-for-a-job.md).

The exit status tells the outcomes apart: 0 it worked; the command's own status when it failed
for good; 124 when it was still "not yet" as the tries or the time ran out. An attempt stopped
by a time limit gave no answer, so it is tried again.

`--capture` keeps the end of each stream, where the reason for a failure usually is;
`truncated` says that earlier output was dropped. Output may hold passwords or tokens: think
before sending these rows to a file or a network port. With `-v` the command's stderr is shown
after the attempt, not while it runs. A process the command leaves running in the background
is not waited for: what it writes later is not captured.

## As a health monitor

Watch mode follows the rules of today's health monitors: a check at a fixed interval, a time
limit per check, and thresholds in both directions. Its defaults are those of Kubernetes
probes and Docker's `HEALTHCHECK`: three failures in a row make it unhealthy, one success
makes it healthy again, and a check may take at most the interval (Docker's default; a hung
check would otherwise stop the watching).

| | Kubernetes probe | Docker `HEALTHCHECK` | `retry` |
|---|---|---|---|
| interval | `periodSeconds` (10 s) | `--interval` (30 s) | `--every` |
| time limit per check | `timeoutSeconds` (1 s) | `--timeout` (30 s) | `--attempt-timeout` (the interval) |
| failures before unhealthy | `failureThreshold` (3) | `--retries` (3) | `--fail-after` (3) |
| successes before healthy | `successThreshold` (1) | 1 | `--recover-after` (1) |
| grace at start | `initialDelaySeconds`, startup probe | `--start-period` | `--start-period` |

A Kubernetes probe's defaults, written out: `--every 10s --attempt-timeout 1s`. The
exponential policy is for start-up waits and reconnects, not for watching: backing off while a
service is down delays noticing that it is back.

Many watchers started together (a fleet booting, a rolling update) check at different moments
with `--jitter`: each starts after a random delay up to D, and the fixed interval keeps them
apart.

Publishing the state to an MQTT broker, retained, with a will
([../../docs/02-architecture.md](../../docs/02-architecture.md) §7.1.2): a reader sees the
current state at once, and when the watcher dies without saying goodbye (killed, host down,
network cut), the broker publishes the will instead.

```sh
gvnix retry --every 10s --jitter 5s --start-period 1m \
  --port 'out=mqtt://broker/health/web-1?retain=true&format=jsonl&will=%7B%22state%22%3A%22unknown%22%7D' \
  'curl -fsS http://localhost/health'   # every state change to the broker, retained, with a will
```

Stopped with SIGTERM or Ctrl-C (a pod deleted in a rolling update), the watcher writes a last
row, state `stopped`, and closes the connection politely: the broker does not publish the
will, and the retained state says `stopped`.

## Exit status

| Status | When |
|---|---|
| 0 | wait: an attempt succeeded. Watch stopped by `--tries`/`--max-time`: the state is `healthy` |
| 124 | wait with `--retry-on` or `--stop-on`: out of tries or time |
| the command's | wait with `--retry-on` or `--stop-on`: a final failure |
| 1 | wait without them: out of tries or time. Watch: the state is not `healthy` |
| 125 | retry's own error (a usage error) |
| 126, 127 | the command cannot run (refused, not runnable, not found): retry stops at once |
| 130, 143 | Ctrl-C, SIGTERM: the running attempt is stopped too, and a last row says `stopped` |

## Text and rows

Wait mode is silent (`-v` for progress). Watch mode prints a line per state change, and one
when it stops:

```
2026-12-08T03:41:55Z attempt 3: unhealthy (exit 7)
2026-12-08T03:43:10Z attempt 18: stopped (SIGTERM)
```

The rows (`--emit jsonl`, `--sql`, routes) are `gvnix.retry@1`, one per attempt in wait
mode, one per state change in watch mode (`--every-attempt`: all). A watch that ends (out of
tries or time, or a signal) and a wait stopped by a signal end with one more row: state
`stopped`, `status` null, the reason in `error`.

| Field | Meaning |
|---|---|
| `attempt` | 1, 2, … |
| `started` | wall-clock start (time) |
| `elapsed_ms` | how long the attempt ran |
| `slept_ms` | the wait before it |
| `status` | its exit status (`128 + signal`); null when it was stopped |
| `ok` | status 0 |
| `state` | `starting`, `healthy`, `unhealthy`, `gave_up`, `failed`, `stopped` |
| `changed` | the state changed with this attempt |
| `error` | `timed out after 5s`, `out of time`; on the `stopped` row `out of tries`, `out of time`, `SIGTERM`, `SIGINT` or `cancelled`; null otherwise |
| `ended` | wall-clock end (time) |
| `stdout`, `stderr` | `--capture` only: the end of what it wrote; bytes that are not UTF-8 as `{"$bytes": "<base64>"}` |
| `truncated` | `--capture` only: earlier output was dropped |

Rows are written as they happen (a watcher's line or alarm is not held in a buffer).

## Not yet

`--until SQL` (success as a condition on the command's decoded output, with its fields as
`out.*`), `--until-all`, `--policy decorrelated` (refused as not supported), and running a
gvnix pipeline's attempts inside the `retry` process. The command's stdin is the null device; so are its stdout, and its stderr
without `-v`, unless `--capture`.
