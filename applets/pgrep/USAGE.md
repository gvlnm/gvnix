# `pgrep` usage

`gvnix pgrep` is procps-ng 4.0.4's `pgrep`: the same patterns, the same selection flags, the same
output and exit codes. It differs in what a match *is*: every process it lists is a row of typed
fields you can filter, sort, route and reformat. The options every command shares (`--sql`,
`--emit`, `--select`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `pgrep`.

The examples below ran over the test fixture (`applets/pgrep/tests/fixtures/proc`, a small
`/proc` tree, read through the `GVNIX_TEST_PROC` test hook): their output is real, the processes
are not. Its `self` link is pid 50, which is why 50 is never listed: pgrep excludes itself.

## 1. As procps `pgrep`

```sh
gvnix pgrep bash                  # the pattern is a regex over the name (15 bytes at most)
gvnix pgrep -f averyverylongname  # over the whole command line instead (--full)
gvnix pgrep -x sleep              # the whole name, not a prefix of it (--exact)
gvnix pgrep -i SLEEP              # ignoring case (--ignore-case)
gvnix pgrep -v -x sleep           # everything that is not exactly `sleep` (--inverse)
gvnix pgrep -l sleep              # pid and name (--list-name)
gvnix pgrep -a sleep              # pid and command line (--list-full)
gvnix pgrep -c sleep              # how many, instead of which (--count)
gvnix pgrep -d, sleep             # your separator instead of the newline (--delimiter)
gvnix pgrep -n ''                 # only the newest (--newest); -o the oldest (--oldest)
gvnix pgrep -P 50                 # children of 50 (--parent)
gvnix pgrep -s 50                 # in session 50 (--session); -s 0 is pgrep's own
gvnix pgrep -g 80                 # in process group 80 (--pgroup); -g 0 is pgrep's own
gvnix pgrep -t pts/0              # on that terminal (--terminal); `?` means none
gvnix pgrep -u ubuntu             # effective user (--euid), name or number; -U 1000 real user (--uid)
gvnix pgrep -G root               # real group, name or number (--group)
gvnix pgrep -u ubuntu -l          # selection flags combine, and take comma-separated lists
gvnix pgrep --help                # procps' own usage text; -V its version line
```

```
$ gvnix pgrep sleep   # the sleeps, by pid
80
81
$ gvnix pgrep -l sleep   # pid and name
80 sleep
81 sleep
$ gvnix pgrep -c sleep   # how many: 2
2
$ gvnix pgrep -d, sleep   # a comma between the pids
80,81
$ gvnix pgrep -a -x sleep   # -x -a: full lines; the zombie shows <defunct>
80 sleep 600
81 [sleep] <defunct>
$ gvnix pgrep -a -f kthreadd   # -f matches the cmdline: [kthreadd]
2 [kthreadd]
$ gvnix pgrep -P 50   # children of pid 50
80
81
95
$ gvnix pgrep -t ?   # the processes with no terminal
1
2
90
120
```

A name is 15 bytes: a longer pattern cannot match one, and says so, and `pgrep -f` is what does
match it.

```
$ gvnix pgrep averyverylongname   # a >15-byte name: procps warns, no match
pgrep: pattern that searches for process name longer than 15 characters will result in zero matches
Try `pgrep -f' option to match against the complete command line.
$ gvnix pgrep -f averyverylongname   # -f matches the whole cmdline: 95
95
```

pgrep never lists itself: the line its own process would make is left out, whatever the pattern.
The status is procps': 0 if there was a match, 1 if there was not (`-c` prints `0` and still
exits 1), 2 for a bad option, a bad pattern, an unknown user or group, or two patterns. A pattern
with nothing after it — `pgrep ''` — matches every process; with no pattern at all, some selection
flag is required.

```
$ gvnix pgrep -c nosuchpattern   # no match: 0 printed, status 1
0
$ gvnix pgrep '['   # a bad regex: procps' message, status 2
pgrep: regex error: Unmatched [, [^, [:, [., or [=
$ gvnix pgrep -u nosuchuser x   # an unknown user: procps' message, status 2
pgrep: invalid user name: nosuchuser
$ gvnix pgrep   # no selection flag: the usage error
pgrep: no matching criteria specified
Try `pgrep --help' for more information.
```

Not supported yet, refused with a message: `-w` (threads), `-F`/`-L` (pid files), `-r` (run
states), `-A` (ancestors), `-O` (older than N seconds), `--cgroup`, `--ns`/`--nslist`,
`-H` (signal handlers), `-q` (queue). `--help` is procps 4.0.4's own text and lists what that
page lists; `-H` is one 4.0.4 takes without naming it there and `-q` is pkill's — both are
accepted here and answered the same way.

```
$ gvnix pgrep -w sleep   # -w: not supported yet, with procps' usage
pgrep: option '-w' is not supported by gvnix yet

Usage:
 pgrep [options] <pattern>
…
For more details see pgrep(1).
```

(the whole procps usage text, as for any usage error; status 2)

## 2. Fields

`gvnix help pgrep --schema` shows them (`proc.process@1`, the same schema as `ps` and, later,
`pkill`); every one can be used in `--sql`, `--select`, routes and templates, whatever the
pattern is.

| Field | Type | |
|---|---|---|
| `pid`, `ppid`, `pgid`, `sid`, `tpgid` | U64 / I64 | ids; `tpgid` is the terminal's foreground group |
| `tty` | Str | `pts/0`, null without a terminal |
| `uid`, `user`, `gid`, `group` | U64 / Str | real ids and names |
| `euid`, `euser`, `egid`, `egroup` | U64 / Str | effective (procps' USER and GROUP) |
| `state` | Str | R S D Z T t I |
| `nice`, `priority`, `policy` | I64 / U64 | scheduling |
| `threads`, `psr`, `flags` | U64 | |
| `vsz`, `rss`, `locked` | U64 | bytes |
| `pcpu`, `pmem` | F64 | percent, as procps computes them |
| `start` | Time | when it started (`-n`/`-o` order by this) |
| `cputime` | Dur | user + system CPU time |
| `comm`, `args` | Str / List | name (15 bytes), command line |
| `exe`, `cwd`, `wchan` | Path / Str | read only when asked for; null when not readable |

What a plain `pgrep` row carries is only what it prints: the pid, plus the name for `-l`, plus
the name, state and command line for `-a` (procps' `[name]` and `[name] <defunct>` are made of
those). A query asks for more, and gets it — `gvnix explain` shows the fields your command line
settles on:

```
$ gvnix help pgrep --schema   # every field a pgrep row can carry

$ gvnix explain 'pgrep -l sleep'   # the fields this line settles on
stage 1: pgrep -l sleep
  runs: in process
  input: bytes
  output: rows proc.process {pid, comm}
  lowering: opaque
actions:
  pgrep.read (Read) 
```

## 3. Filter, sort, aggregate

```
$ gvnix pgrep '' --sql "SELECT pid, comm, rss WHERE rss > 10M ORDER BY rss DESC LIMIT 4"   # the four biggest by rss
90	worker	262144000
95	averyverylongna	49152000
1	systemd	14336000
```

The rows `--sql` keeps print the way `pgrep` prints them:

```
$ gvnix pgrep '' --sql "WHERE state = 'Z'"   # kept rows print the way pgrep's text does
81
$ gvnix pgrep '' --sql "WHERE state = 'Z' OR state = 'R'" --select pid,state,comm   # the columns, tab-separated
81	Z	sleep
95	R	averyverylongna
```

`--select` names the columns instead, tab-separated:

```
$ gvnix pgrep -x sleep --select pid,comm,args   # the args column, tab-separated
80	sleep	sleep,600
81	sleep	
```

An aggregate answers over the matches, which is what `-c` cannot do:

```
$ gvnix pgrep '' --sql "SELECT euser, count(*) AS n GROUP BY euser ORDER BY n DESC"   # one count per effective user
root	3
ubuntu	3
1001	1
```

A filter you use again is a file: `--sql @zombie` reads `.gvnix/filters/zombie.sql` (then
`$GVNIX_HOME`, then `/etc/gvnix`).

```
# .gvnix/filters/zombie.sql holds: WHERE state = 'Z'
$ gvnix pgrep '' --sql @zombie   # a saved filter: .gvnix/filters/zombie.sql
81
```

## 4. Other formats

```
$ gvnix pgrep sleep --emit jsonl --select pid,comm,state   # the rows as JSONL
{"pid":80,"comm":"sleep","state":"S"}
{"pid":81,"comm":"sleep","state":"Z"}
$ gvnix pgrep '' --emit csv --select pid,comm,state   # CSV, header and all
pid,comm,state
1,systemd,S
2,kthreadd,S
80,sleep,S
81,sleep,Z
90,worker,S
95,averyverylongna,R
120,agent,S
$ gvnix pgrep '' --emit 'fmt:{pid:>6} {state} {comm}' --sql "WHERE state <> 'S'"   # a template: widths, and a WHERE
    81 Z sleep
    95 R averyverylongna
$ gvnix pgrep '' --emit 'fmt:{comm}  {rss|human}' --sql "WHERE rss > 0 ORDER BY rss DESC LIMIT 3"   # human-readable sizes
worker  250M
averyverylongna  47M
systemd  14M
```

(`--emit tsv`, `json`, `msgpack` are the same rows in another shape; a `fmt:` template takes the
widths and filters the shared page describes.)

The brackets and ` <defunct>` are how procps writes an empty command line in text; in JSON the
field is what the process has:

```
$ gvnix pgrep -a -f kthreadd --emit jsonl   # no cmdline: args is [], not "[kthreadd]"
{"pid":2,"state":"S","comm":"kthreadd","args":[]}
```

`-c` counts, which is a thing pgrep's *text* does: with `--emit` or `--select` you get the
matches themselves and count them downstream.

```
$ gvnix pgrep -c sleep --emit jsonl --select pid   # with --emit, -c's matches are the rows
{"pid":80}
{"pid":81}
```

## 5. Route in one pass

```
$ gvnix pgrep '' --out_Z="state = 'Z'" --port Z=file:z.txt   # the zombies to z.txt, the rest to stdout
1
2
80
90
95
120
# z.txt:
81
```

A descriptor instead of a file, and the condition may name any field, not only what pgrep
prints:

```sh
gvnix pgrep '' --out_Z="state = 'Z'" --port Z=fd:3 3>z.txt   # the same rows to a descriptor instead
gvnix pgrep '' --out_High='pcpu > 5' --port High=fd:3 3>busy.txt   # %CPU, as procps computes it
```

## 6. In pipelines

```
$ gvnix run 'pgrep -P 50 | head -n 1'   # 80: the first child
80
$ gvnix run 'pgrep -l "" | grep worker'   # '' matches every process
90 worker
$ gvnix run 'pgrep "" --emit jsonl | wc -l'   # seven rows, one per process
7
```

pgrep reads no input of its own: its rows come from the process table, so it is always the first
stage of a pipeline. Inside `gvnix run` its rows travel typed, not as bytes: the next stage sees
`proc.process@1` and can name any of pgrep's fields in its own `--sql` (the shared page shows
that side of it).

## 7. Look before running

```
$ gvnix actions pgrep sleep   # one pgrep.read, no resources
{
  "actions": [
    {
      "class": "Read",
      "name": "pgrep.read",
      "resources": []
    }
  ],
  "applet": "pgrep"
}
```

`gvnix explain 'pgrep -l sleep'` (above) prints the same run as a plan: the stage, the fields it
settles on, the query it applies. One read action, no resources: pgrep reads the process table,
not paths.

## 8. Waiting with `retry`

`retry` runs a check until it passes or gives up; a `pgrep` status is exactly that check (0 a
match, 1 none), so it waits for a process to appear:

```sh
gvnix retry --tries 10 --min-sleep 500ms -- pgrep -x worker   # wait until worker is running
gvnix retry --plan -- pgrep ''   # --plan: when each attempt would start, runs nothing
```

Each `retry` row is one attempt: `attempt`, `status`, `ok`, `state` (`healthy`/`unhealthy`),
`changed`, with `--sql`, `--select`, `--emit` and ports over them; `applets/retry/USAGE.md`
shows the options in full.

## 9. Planned

- The refused procps options above (`-F`/`-L`, `-r`, `-O`, `--cgroup`, `--ns`, `-w`, `-A`, `-H`,
  `-q`).
- `pkill` and `pidwait` on this matcher: the same selection, then a signal (the matcher is
  already shared through `src/matcher.rs`).
- macOS and Windows process sources, with the fields they cannot give as null.
- `FROM pgrep()` in the full `gvnix sql` (M6).
