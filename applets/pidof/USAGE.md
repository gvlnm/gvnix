# `pidof` usage

`gvnix pidof` is sysvinit-utils 3.08's `pidof` — the same file Ubuntu ships twice, as
`/usr/bin/pidof` and as `/sbin/killall5`. Same options, same order, same bytes of output, same
exit codes. It differs in what a match *is*: every pid it prints is also a row of typed fields you
can filter, project, route and reformat. The options every command shares (`--sql`, `--emit`,
`--select`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `pidof`.

The examples below ran over the test fixture (`applets/pidof/tests/fixtures/proc`, a small `/proc`
tree read through the `GVNIX_TEST_PROC` test hook, run as uid 1000): their output is real, the
processes are not. It holds `systemd` (1), `kthreadd` (2), `-bash` (50), `sleep 600` (80), a
zombie `sleep` (81), `worker` (90), `agent` (120), `/bin/sh /tmp/backup.sh` (140), a process whose
executable was deleted (`/tmp/gone`, 141), a stopped `sleep` (142), and a `worker` that rewrote
its own name to `my worker pool` (143).

## 1. As sysvinit's `pidof`

```sh
gvnix pidof sleep                # the newest first: 142 80
gvnix pidof -s sleep             # one pid per program name (single)
gvnix pidof -d , sleep           # your separator instead of the space (delimiter)
gvnix pidof -o 142,99 sleep      # leave those pids out (omit; -o %PPID leaves out the parent)
gvnix pidof -q sleep             # quiet: nothing printed, the status still says whether it matched
gvnix pidof -x backup.sh         # shells running a script of that name (scripts)
gvnix pidof -z sleep             # zombies and I/O-waiting processes too (zombies)
gvnix pidof -n sleep             # accepted; changes nothing (netfs — see NOTES.md)
gvnix pidof -- -bash             # a name that starts with a dash
gvnix pidof -h                   # sysvinit's own usage text; --help prints the same
```

```
$ gvnix pidof sleep              # 142 and 80, the newest first
142 80
$ gvnix pidof -s sleep           # -s: one pid per program, the newest
142
$ gvnix pidof -d , sleep         # -d ,: a comma between the pids
142,80
$ gvnix pidof -o 142,99 sleep    # -o 142,99: those pids left out
80
$ gvnix pidof -o %PPID sleep     # -o %PPID: not this shell's children
142 80
$ gvnix pidof -s sleep worker    # one pid each: sleep's 142, worker's 143
142 143
$ gvnix pidof sleep worker       # every match: sleeps, then workers
142 80 143 90
$ gvnix pidof -z sleep           # -z: the zombie 81 too
142 81 80
$ gvnix pidof -q sleep           # -q: silent, the status still 0
```

The name is what the process was started with. `exec -a` and `setproctitle` change it, and a path
operand is matched against the executable instead, so a program renamed under its own name is still
found:

```
$ gvnix pidof "my worker pool"   # the name it rewrote to, still matches
143
$ gvnix pidof worker             # the name it was started with
90
$ gvnix pidof /usr/bin/sleep     # a path operand matches the executable
142 80
$ gvnix pidof /tmp/gone          # a deleted executable is still found
141
$ gvnix pidof kthreadd           # a kernel thread, by name
2
$ gvnix pidof /sbin/kthreadd     # a path finds it too, unreadable exe and all
2
```

141's executable is gone from the disk; it is found by the path `/proc/141/exe` still names, and
`/sbin/kthreadd` by the same rule, since no process's executable can be read for a kernel thread.
`gvnix pidof -x` is the flag for scripts: a script runs as its interpreter, so without it the
script's name matches nothing and its interpreter's name matches everything.

```
$ gvnix pidof backup.sh          # nothing: a script runs as its interpreter
$ gvnix pidof /tmp/backup.sh     # a path alone is not a script match either
$ gvnix pidof -x /tmp/backup.sh  # -x compares script names: 140
140
```

(`pidof backup.sh` and `pidof /tmp/backup.sh` print nothing and exit 1: 140's command line is
`/bin/sh /tmp/backup.sh` and the name the kernel kept is `backup.sh`, which `-x` is what lets
`pidof` compare.)

Status is sysvinit's: **0** if at least one pid was found for some operand (with `-q`, found,
whether or not it was printed), **1** if none was, and **1** silently for a command line with no
operand or an option its optstring `qhco:d:sxzn` does not contain.

```
$ gvnix pidof nosuchprogram      # no match: nothing printed, status 1
$ gvnix pidof -q nosuchprogram         # nothing printed, still 1
$ gvnix pidof -Q                        # 1, nothing on stdout, nothing on stderr
$ gvnix pidof --version sleep           # killall5 has no long options: 1, silently
$ gvnix pidof                           # no operand: 1, silently
```

Off a terminal, `nsyslog` sends its message to the log rather than to stderr, so an illegal `-o`
value is silent here too while the search goes on without it:

```
$ gvnix pidof -o 0 sleep           # -o 0 is illegal: silent here, search goes on
142 80
$ gvnix pidof -o abc sleep         # -o abc too: skipped, 142 80 still found
142 80
```

(On a terminal both say `pidof: illegal omit pid value (0)!` first. The one long option gvnix takes
is `--help`, which prints sysvinit's usage and exits 0 where killall5 would call it an invalid
option; NOTES.md, and `gvnix help pidof` for the shared options.)

Two options are listed and refused, because they are out of this pilot's scope: `-c` (only pids
sharing the runner's root directory) and `-m` (`killall`'s option, from the other half of the same
binary).

```
$ gvnix pidof -c sleep             # -c: listed, refused in this pilot
pidof: option '-c' is not supported by gvnix yet
Try 'pidof --help' for more information.
$ gvnix pidof -m sleep             # -m: killall's option, refused the same way
pidof: option '-m' is not supported by gvnix yet
Try 'pidof --help' for more information.
```

(both status 1)

## 2. Fields

`gvnix help pidof --schema` shows them (`proc.pidof@1`): one row per matched process, in the order
`pidof` printed them.

| Field | Type | |
|---|---|---|
| `pid` | U64 | the process id — what `pidof` prints |
| `comm` | Str | the name the kernel kept, at most 15 bytes (`/proc/<pid>/stat`'s) |
| `program` | Str | which operand of the command line matched, as it was given |

```
$ gvnix help pidof --schema        # the three fields, every one Free
# proc.pidof@1
#   pid              U64        Free      linux,macos,windows,other-unix process id
#   comm             Str        Free      linux,macos,windows,other-unix command name (at most 15 bytes, the kernel's)
#   program          Str        Free      linux,macos,windows,other-unix the PROGRAM operand the process matched, as the command line gave it
```

All three are `Free`: they come from the process table `pidof` has already read, so asking for one
costs nothing extra. A path operand makes the reader take the executable link as well, which is
what makes the match and never appears as a field.

`comm` is the kernel's name, so it survives a `setproctitle`; `program` is which operand of the
command line made the match, so a process found under two names is two rows:

```
$ gvnix pidof worker "my worker pool" --emit jsonl   # two names: three rows
{"pid":143,"comm":"worker","program":"worker"}
{"pid":90,"comm":"worker","program":"worker"}
{"pid":143,"comm":"worker","program":"my worker pool"}
```

(143's command line is `my worker pool --id=3`, its `Name:` in `/proc/143/status` is `worker`, and
its executable is `/usr/local/bin/worker` — which is why `pidof worker` finds it, `pidof "my worker
pool"` finds it, and `pidof /usr/bin/worker` does not.)

```
$ gvnix pidof sleep --emit jsonl   # each pid is a typed row
{"pid":142,"comm":"sleep","program":"sleep"}
{"pid":80,"comm":"sleep","program":"sleep"}
```

## 3. Filter, sort, aggregate

The rows a command line finds are a table, so the shared query options apply to them. What
`--sql` keeps is still printed as `pidof` prints it:

```
$ gvnix pidof sleep worker --sql "WHERE pid > 100"   # --sql: pidof's own text prints what stays
142 143
$ gvnix pidof sleep worker --sql "WHERE comm = 'sleep'"   # a field pidof never prints
142 80
$ gvnix pidof sleep --sql "SELECT pid, program ORDER BY pid"   # project and order the rows
80	sleep
142	sleep
```

`--select` names the columns instead, tab-separated:

```
$ gvnix pidof sleep worker --select pid,comm   # --select: the columns, tab-separated
142	sleep
80	sleep
143	worker
90	worker
```

An aggregate answers over the matches, which `pidof` has no flag for:

```
$ gvnix pidof sleep worker --sql "SELECT program, count(*) AS n GROUP BY program ORDER BY n DESC"   # a count per program
sleep	2
worker	2
```

A filter you use again is a file: `--sql @worker` reads `.gvnix/filters/worker.sql` (then
`$GVNIX_HOME`, then `/etc/gvnix`). A field the schema lacks is an error that names the fields it has:

```
$ gvnix pidof sleep --sql "WHERE bogus = 1"   # an unknown field: it names the ones there are
pidof: --sql 'WHERE bogus = 1': column 7: unknown field 'bogus' (fields: pid, comm, program)
```

(status 1)

## 4. Other formats

```
$ gvnix pidof sleep --emit jsonl   # the rows as JSONL
{"pid":142,"comm":"sleep","program":"sleep"}
{"pid":80,"comm":"sleep","program":"sleep"}
$ gvnix pidof sleep --emit csv --select pid,comm,program   # CSV, header and all
pid,comm,program
142,sleep,sleep
80,sleep,sleep
$ gvnix pidof sleep --emit 'fmt:{pid:>4} {program}'   # fmt: your own template
 142 sleep
  80 sleep
```

(`--emit tsv`, `json`, `msgpack` are the same rows in another shape; a `fmt:` template takes the
widths and filters the shared page describes.)

`-q` belongs to `pidof`'s *text*: it suppresses the pids being displayed, not the rows themselves,
so a quiet run still feeds a `--port` or a downstream stage.

```
$ gvnix pidof -q sleep --emit jsonl   # -q silences the text, not the rows
{"pid":142,"comm":"sleep","program":"sleep"}
{"pid":80,"comm":"sleep","program":"sleep"}
```

(`-d` is the same kind of flag: it separates the pids `pidof` writes, and leaves the records alone.
`--emit fmt:` with a separator is what a query wants.)

## 5. Route in one pass

One scan of the process table, two destinations:

```
$ gvnix pidof sleep worker --out_w="program = 'worker'" --port w=file:w.txt   # workers to w.txt, the rest stdout
142 80
# w.txt:
143 90
```

A descriptor instead of a file, and the condition may name any field — including the `comm` no
`pidof` run ever prints:

```sh
gvnix pidof sleep worker --out_w="program = 'worker'" --port w=fd:3 3>w.txt   # a descriptor instead of a file name
gvnix pidof sleep --out_new="pid > 100" --port new=fd:3 3>recent.txt   # recent pids to their own port
```

What the ports take in is the whole `pidof` result, so the operands still decide which processes
were looked at: an empty operand (`pidof ''`) is one operand, the empty name, and matches nothing.
`gvnix ps` publishes the same kind of rows and is the tool for "every process".

## 6. In pipelines

```
$ gvnix run 'pidof sleep | head -n 1'   # rows travel typed into the next stage
142 80
$ gvnix run 'pidof sleep worker --emit jsonl | wc -l'   # four rows, one per match
4
$ gvnix run 'pidof sleep | grep 142'   # the text side, grep-able
142 80
```

`pidof` reads no input of its own: its rows come from the process table, so it is always the first
stage of a pipeline. Inside `gvnix run` its rows travel typed, not as bytes: the next stage sees
`proc.pidof@1` and can name any of its three fields in its own `--sql` (the shared page shows that
side of it).

## 7. Look before running

```
$ gvnix actions pidof sleep   # the one action of the run: pidof.read
{
  "actions": [
    {
      "class": "Read",
      "name": "pidof.read",
      "resources": []
    }
  ],
  "applet": "pidof"
}
```

One `Read`, no resources: `pidof` reads the process table, not paths — which is why a policy that
denies `pidof.read` (exit 126, `pidof: permission denied by policy: pidof.read`) is the only way to
stop it. `gvnix explain` prints the same run as a plan, and shows that nothing is pushed down into
the scan:

```
$ gvnix explain 'pidof sleep'   # the plan, without running anything
stage 1: pidof sleep
  runs: in process
  input: bytes
  output: rows proc.pidof {pid, comm, program}
  lowering: opaque
actions:
  pidof.read (Read)
```

## 8. Waiting and watching with `retry`

`retry` runs a check until it passes or gives up; a `pidof` status is exactly that check, and
its rows (or `retry`'s own `gvnix.retry@1` rows) say what happened on each attempt:

```sh
gvnix retry --tries 10 --min-sleep 500ms -- pidof -q sshd   # wait until sshd is running
gvnix retry --every 30s --emit jsonl -- pidof nginx   # every 30s: a row, changed when it flips
```

Each `retry` row is one attempt: `attempt`, `status`, `ok`, `state` (`healthy`/`unhealthy`),
`changed` (only when the state flipped), with `--sql`, `--select`, `--emit` and ports over
them. `applets/retry/USAGE.md` shows the options in full.

## 9. Planned

- `-c`, the one listed option whose behaviour is missing (root-directory matching: `chroot()` and
  a `/proc/<pid>/root` stat, which needs a process-table field gvnix does not publish yet). `-m`
  belongs to `killall`, and will be refused until that applet exists.
- The `%PPID` of the *fixture*, through a `GVNIX_TEST_PPIDs` hook of the kind `GVNIX_TEST_IDS`
  already is, so an omit-by-parent golden is deterministic at any pid (NOTES.md, open question 3).
- `-s` as a query rather than a flag — one row per `program`, the first of its group — which needs
  a per-operand limit the planner can push into the scan. `-s` works today as `pidof` means it.
- A `--sql`-visible `state` field, so `pidof -z` and `WHERE state = 'Z'` are one idea rather than
  two. `proc.pidof@1` deliberately has no `state` column: `pidof`'s answer never prints one, and
  `TaskState` has no Linux `I` for the `-z` half.
- macOS and Windows process sources: `ctx.processes()` is `Unsupported` off Linux and Android
  today, and the card asks for `pidof: <the message>` with status 1.
