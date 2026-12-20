# `pkill` usage

`gvnix pkill` is procps-ng 4.0.4's `pkill`: the same patterns, the same selection flags, the same
signals it sends and the same status it exits with. It differs in what a signal *is followed by*:
every process it touches comes back as a row of typed fields, so you can filter, count, reformat
and route the results of the kill. The options every command shares (`--sql`, `--emit`,
`--select`, routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this
page shows them on `pkill`.

The examples below ran over the test fixture (`applets/pkill/tests/fixtures/proc`, the same
small `/proc` tree `pgrep` and `ps` use, read through the `GVNIX_TEST_PROC` test hook), with
`GVNIX_TEST_IDS="1000 1000 1000 1000"` so the runs are unprivileged. Their output is real; the
processes are not, and every command here uses `-0`, which sends no signal at all. **Read §7
before pointing this page's commands at your own process table.**

## 1. As procps `pkill`

```sh
gvnix pkill xterm                  # send TERM to every process named `xterm` (regex, 15 bytes)
gvnix pkill -f 'xterm -display'    # match the whole command line instead (--full)
gvnix pkill -x sleep               # the whole name, not a substring of it (--exact)
gvnix pkill -i SLEEP               # ignoring case (--ignore-case)
gvnix pkill -v -x sleep            # everything that is *not* exactly `sleep` (--inverse)
gvnix pkill -U ubuntu apt          # real user, name or number (--uid)
gvnix pkill -u 1000 apt            # effective user (--euid)
gvnix pkill -G staff apt           # real group (--group)
gvnix pkill -P 50 xterm            # children of 50 (--parent); -s 1 session 1; -g 80 group 80
gvnix pkill -t pts/0 xterm         # on that terminal (--terminal)
gvnix pkill -n -HUP xterm          # only the newest (--newest); -o the oldest (--oldest)
gvnix pkill -e xterm               # say what was killed (--echo)
gvnix pkill -c xterm               # print how many, not which (--count)
gvnix pkill -HUP xterm             # the obsolete form: signal first, then the options
gvnix pkill --signal INT xterm     # the same, spelled out; --signal=INT works too
gvnix pkill --signal 9 xterm       # a number, or `KILL`, `SIGKILL`, `kill`, `rtmin+3`
gvnix pkill --help                 # procps' own usage text; -V its version line
```

`pkill` writes nothing on success: silence means the signals went out. `-e` names each victim,
`-c` counts them.

```
$ gvnix pkill -e -0 sleep   # -e names each victim; -0 sends nothing
sleep killed (pid 80)
sleep killed (pid 81)
$ gvnix pkill -c -0 sleep   # -c counts: 2
2
$ gvnix pkill -0 nosuchprocess   # no match: silence
$ gvnix pkill -0 nosuchprocess; echo $?   # the status says so: 1
1
```

The status is procps': **0** if at least one process was signalled, **1** if nothing matched,
**2** for a usage error (bad option, unknown signal, two patterns, no criteria, bad number,
unknown user or group), **3** if the process table could not be read at all. `-c` follows the
same rule, so `pkill -c nosuchprocess` prints `0` and still exits 1.

Signal names are procps' (`HUP`, `SIGKILL`, `kill`, `EXIT`/`NULL` for 0, `RTMIN`, `RTMIN+n`, and
the aliases `CLD`, `IO`, `IOT`), and so is its arithmetic: `--signal` takes any number, even past
the range `kill` accepts (`--signal 94`), which the kernel then refuses at the send. The
obsolete `-95` is a different story: it never names a signal, so it reaches the option parser and
becomes `pkill: invalid option -- '9'`.

Selection flags are pgrep's, because the selection is pgrep's: the same patterns, the same
`-f`/`-x`/`-i`/`-v`, the same id, user, group and terminal lists (comma-separated), the same
newest/oldest choice, and the same rule that pkill never signals its own process.

Not supported yet, refused with `pkill: option '-X' is not supported by gvnix yet`: `-O/--older`,
`-F/--pidfile`, `-L/--logpidfile`, `--ns`, `--nslist`, `--cgroup`, `-H/--require-handler`,
`-q/--queue`, and `--signal` with two signals (`--signal TERM,STOP`). `--help` is procps 4.0.4's
own text and lists what that page lists. `-w`, `-l` and `-a` are pgrep's options, not pkill's:
`pkill -l x` is `pkill: invalid option -- 'l'`, exactly as procps answers it.

## 2. Fields

`gvnix describe pkill <pattern>` shows them: the schema is `proc.pkill@1`, four fields, and every
row is one process pkill touched.

| Field | Type | |
|---|---|---|
| `pid` | U64 | the process the signal was for |
| `comm` | Str | its name, 15 bytes at most — the name of the process the **pin** reached, which is what pid reuse can change |
| `signal` | Str | procps' name for the number sent: `TERM`, `HUP`, `0`, `RTMIN+3` |
| `result` | Str | `sent`, `gone` (the pid had been reused, so nothing was signalled), `denied` (the policy or the kernel said no) |

What a plain `pkill` row carries is only what pkill could know: the pid, its name, the signal,
and how the send went. `gvnix explain` shows the fields a command line settles on:

```
$ gvnix describe pkill sleep   # the schema of the rows, as JSON

$ gvnix explain 'pkill -0 sleep'   # the fields this line settles on
stage 1: pkill -0 sleep
  runs: in process
  input: bytes
  output: rows proc.pkill {pid, comm, signal, result}
  lowering: opaque
actions:
  pkill.signal (Admin)
```

`lowering: opaque` is deliberate: the query is a selection over the process table and the send is
an effect, so the core cannot rewrite it — see §7.

## 3. Filter, project

The rows are the kills. `--sql` filters and `--select` projects them, and **neither changes
which processes are signalled** — that is pgrep's selection and procps' argv, decided before any
row is printed. This command signals pids 80 and 81 and prints nothing:

```
$ gvnix pkill -0 sleep --sql "WHERE pid > 90"   # the rows filtered out; the sends unchanged
$ echo $?
0
```

Projecting the same rows shows what the signal was:

```
$ gvnix pkill -0 sleep --select pid,signal,result   # what the signal was, tab-separated
80	0	sent
81	0	sent
```

A count of a kind, which `-c` cannot give you:

```
$ gvnix pkill -0 "" --sql "WHERE signal = 'TERM' GROUP BY comm SELECT comm, count(*) AS n"   # one count per name (parse error today: SELECT goes first)
```

A filter you use again is a file: `--sql @killed` reads `.gvnix/filters/killed.sql` (then
`$GVNIX_HOME`, then `/etc/gvnix`).

## 4. Other formats

```
$ gvnix pkill -0 sleep --emit jsonl   # the rows as JSONL, one per process
{"pid":80,"comm":"sleep","signal":"0","result":"sent"}
{"pid":81,"comm":"sleep","signal":"0","result":"sent"}
$ gvnix pkill -0 "" --emit csv --select pid,comm,result   # CSV, header and all
pid,comm,result
1,systemd,sent
2,kthreadd,sent
80,sleep,sent
```

(`--emit tsv`, `json`, `msgpack` are the same rows in another shape; a `fmt:` template takes the
widths and filters the shared page describes.)

Pid reuse is the reason `result` exists. When the pid in the snapshot has been recycled, the pin
holds a *different* process: if that one no longer matches the criteria, pkill sends nothing and
the row says `gone`; if it still matches, the signal goes to the process the pin reached, and
`comm` is that process's name.

```
$ gvnix pkill -e -c "wor|age" --emit jsonl   # pid reuse: the recycled pid says gone
{"pid":90,"comm":"worker","signal":"TERM","result":"sent"}
{"pid":120,"comm":"wget","signal":"TERM","result":"gone"}
```

pid 120 was `agent` in the snapshot and `wget` behind the pin, so `wget` was left alone — and
notice that `-e` and `-c` print nothing: with `--emit` the text options are silent and the rows
say everything they would have said.

## 5. Route in one pass

```
$ gvnix pkill -0 "" --out_Z="result = 'gone'" --port Z=file:skipped.txt   # the gone rows to the port
```

Everything goes to stdout except rows whose condition matches, which go to the port. A
descriptor instead of a file (`--port Z=fd:3 3>skipped.txt`), and the condition may name any of
the four fields — including the ones pkill's own text never prints.

## 6. In pipelines

pkill reads no input of its own: its rows come from the process table, so it is always the first
stage. Inside `gvnix run` the rows travel typed, not as bytes, so the next stage sees
`proc.pkill@1`.

```
$ gvnix run 'pkill -0 "" --emit jsonl | wc -l'   # seven rows, one per process
7
$ gvnix run 'pkill -e -0 "" | tail -n 2'   # the last two victims, by name
averyverylongna killed (pid 95)
wget killed (pid 120)
$ gvnix run 'pkill -0 "" --select pid,result | grep sent'   # the rows, grep-able as text
1	sent
2	sent
```

A stage that closes its input early (`head`, `grep -q`) is what makes this worth typing: pkill
stops writing rows, not sending signals — the targets are chosen before the first row leaves the
stage.

## 7. Authority: read this before you run it

`gvnix actions pkill <pattern>` says what a command is about to do, and `gvnix plan` checks it
against a policy — both run the command line *without sending anything*:

```
$ gvnix actions pkill xterm   # one Admin action, no resources
{
  "actions": [
    { "class": "Admin", "name": "pkill.signal", "resources": [] }
  ],
  "applet": "pkill"
}
```

One action, `Admin`, with no resources: the targets are the process table, not paths. Because the
plan cannot see the future victims, a policy that allows `pkill.signal` allows *every* match.

In `--policy` runs the core asks the policy at the moment of each send, and a denial is a row,
not a crash:

```
$ gvnix --policy sample.restricted pkill -0 "" --emit jsonl --select pid,result   # --policy is no flag; policies come from files (fails today)
...
{"pid":1,"result":"denied"}     # a root process, in a run restricted to uid 1000
```

A denial does not change the status on its own; a *sent* signal does. The core also keeps pkill
from signing itself: the row for its own pid is dropped before the send even when the criteria
name it, which is what procps' `pid != self` does.

`gvnix pkill` never runs `/bin/pkill`, `/bin/sh` or any other external program. Signals go through
the core (`RunCtx::signal` on a pinned process), which is the only thing in the process capable
of `kill(2)`.

## 8. Waiting with `retry`

`pkill -0` is a check — would this pattern match, and could it be signalled? — so `retry`
waits on one, say for a service to be up before the first signal to it:

```sh
gvnix retry --tries 10 --min-sleep 500ms -- pkill -0 nginx   # wait until nginx exists
gvnix retry --plan -- pkill -0 nginx   # --plan: the attempt times, nothing is sent
```

Each `retry` row is one attempt: `attempt`, `status`, `ok`, `state` (`healthy`/`unhealthy`),
`changed`, with `--sql`, `--select`, `--emit` and ports over them; `applets/retry/USAGE.md`
shows the options in full.

## 9. Planned

- The refused procps options: `-O/--older`, `-F`/`-L`, `--ns`/`--nslist`, `--cgroup`,
  `-H/--require-handler` (needs `exe`/`maps`, which pgrep's `need_fields` can already ask for),
  `-q/--queue` (POSIX message queues, a core API that does not exist yet), and procps 4.0.5's
  multi-signal `--signal TERM,STOP`.
- `--ns`, `--cgroup` and `--require-handler` share their blockers with `pgrep` and `pidwait`;
  the matcher is the one implementation for all three.
- `pidwait`, which is the same selection and the same pinning with a wait instead of a send.
- macOS and Windows: the matcher already has its `all_gids` hook there; the signal tables have
  no real-time block off Linux, and `signal_name`/`signal_number` are the core's per-platform
  tables.
- `FROM pkill()` in the full `gvnix sql` (M6).
