# `ps` usage

`gvnix ps` is procps-ng 4.0.4's `ps`: the same three ways of writing options, the same columns
and the same selection, and every process is a row of typed fields you can filter, sort,
route and reformat. The options every command shares (`--sql`, `--emit`, routing, ports,
`explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows them on `ps`.

The examples below ran over the test fixture (`tests/fixtures/proc`, a small `/proc` tree):
their output is real, the processes are not.

## 1. As procps `ps`

```sh
gvnix ps                          # yours, on this terminal: PID TTY TIME CMD
gvnix ps -e                       # every process (-A too)
gvnix ps -ef                      # full format: UID PID PPID C STIME TTY TIME CMD
gvnix ps -eF                      # extra full: + SZ RSS PSR
gvnix ps -el                      # long: F S UID PID PPID C PRI NI ADDR SZ WCHAN TTY TIME CMD
gvnix ps aux                      # BSD: USER PID %CPU %MEM VSZ RSS TTY STAT START TIME COMMAND
gvnix ps ax                       # BSD: PID TTY STAT TIME COMMAND, every process
gvnix ps x                        # BSD: yours, with or without a terminal
gvnix ps -p 1,50                  # by pid (--pid; a bare number is a BSD pid list)
gvnix ps --ppid 1                 # by parent
gvnix ps -u root                  # by effective user (--user)
gvnix ps -U 0                     # by real user (--User)
gvnix ps -C sleep,bash            # by command name
gvnix ps -eo pid,user=OWNER,rss,comm    # your columns, renamed headers (--format, BSD o)
gvnix ps -eo pid,etime,etimes,comm      # how long each has run: [[DD-]HH:]MM:SS and seconds
gvnix ps -eo pid,stime,lstart,start     # when each started, in this run's zone (TZ)
gvnix ps -e --sort -rss,pid       # sort keys, - for descending
gvnix ps -e --no-headers          # no header line
```

```
$ gvnix ps   # your processes on this terminal
    PID TTY          TIME CMD
     50 pts/0    00:00:01 bash
     80 pts/0    00:00:00 sleep
     81 pts/0    00:00:00 sleep
     95 pts/0    00:00:06 averyverylongna
```

```
$ gvnix ps -ef   # every process, in the full format
UID          PID    PPID  C STIME TTY          TIME CMD
root           1       0  0 Jan01 ?        00:00:13 /sbin/init splash
root           2       0  0 Jan01 ?        00:00:00 [kthreadd]
ubuntu        50       1  0 Jan01 pts/0    00:00:01 -bash
ubuntu        80      50  0 Jan01 pts/0    00:00:00 sleep 600
ubuntu        81      50  0 Jan01 pts/0    00:00:00 [sleep] <defunct>
root          90       1  0 Jan01 ?        00:06:30 /usr/lib/worker --threads 4
ubuntu        95      50 12 00:00 pts/0    00:00:06 /opt/averyverylongname/bin/run --with arguments 
1001         120       1  0 Jan01 ?        00:00:00 agent -d
```

```
$ gvnix ps aux   # BSD aux: the classic full listing
USER         PID %CPU %MEM    VSZ   RSS TTY      STAT START   TIME COMMAND
root           1  0.0  0.0  23020 14000 ?        Ss   Jan01   0:13 /sbin/init splash
root           2  0.0  0.0      0     0 ?        S    Jan01   0:00 [kthreadd]
ubuntu        50  0.0  0.0   8789  4800 pts/0    Ss   Jan01   0:01 -bash
ubuntu        80  0.0  0.0   3027  1800 pts/0    SN+  Jan01   0:00 sleep 600
ubuntu        81  0.0  0.0      0     0 pts/0    Z    Jan01   0:00 [sleep] <defunct>
root          90  0.4  1.5 500000 256000 ?       S<Lsl Jan01   6:30 /usr/lib/worker --threads 4
ubuntu        95 12.0  0.2  68359 48000 pts/0    R    00:00   0:06 /opt/averyverylongname/bin/run --
1001         120  0.0  0.0  39062  8000 ?        Ssl  Jan01   0:00 agent -d
```

STAT is the state (R running, S sleeping, D disk, Z zombie, T stopped, I idle) and procps's
flags: `<` high and `N` low priority, `L` locked memory, `s` session leader, `l` threads,
`+` in the terminal's foreground group.

```
$ gvnix ps -eo pid,stat,ni,nlwp,comm --sort -nlwp   # the thread-heavy processes first
    PID STAT  NI NLWP COMMAND
     90 S<Lsl  -    4 worker
    120 Ssl    0    2 agent
      1 Ss     0    1 systemd
      2 S      0    1 kthreadd
     50 Ss     0    1 bash
     80 SN+    5    1 sleep
     81 Z      0    1 sleep
     95 R      0    1 averyverylongna
```

Not supported yet, refused with a message: forest (`f`, `--forest`, `-H`), `-m` (threads
after their process), `-O`, `j`/`-j`, `s`, `v`, `X`, `Z`/`--context`, `-N`/`--deselect`,
`-t`/`t`, `-g`/`-G`, `--cols`/`--width` (`COLUMNS` is read), and `e`: the environment is
never shown.

## 1a. Threads

```sh
gvnix ps -L -p 1          # one row per thread, with LWP
gvnix ps -T -p 1          # one row per thread, with SPID
gvnix ps xH               # BSD: one row per thread
gvnix ps -o pid,lwp,nlwp,comm --sort -nlwp   # the thread count without -L
```

```
$ gvnix ps -p 7 -L          # over tests/fixtures/proct: a process with three threads
    PID     LWP TTY          TIME CMD
      7       7 ?        00:00:00 gvnix
      7       9 ?        00:00:01 u sleep
      7      10 ?        00:00:00 u cat
```

Each thread row carries the thread's own state and CPU time, its group's ids, and with
`-f` (or BSD `H`) the process's command line — threads share the memory, so they share
the argv. `PID` is the process's, `LWP`/`SPID`/`TID` the thread's; `nlwp` names the thread
count without `-L`. With `-L`/`-T`/`H`, a row is a thread of `proc.process@1` whose `pid`
is the thread's id (api-0.114).

## 2. Fields

`gvnix help ps --schema` shows them (`proc.process@1`, shared with `pgrep` and `pkill`); every
one can be used in `--sql`, `--select`, routes and templates, whatever the columns are.

| Field | Type | |
|---|---|---|
| `pid`, `ppid`, `pgid`, `sid`, `tpgid` | U64 / I64 | ids; `tpgid` is the terminal's foreground group |
| `tty` | Str | `pts/0`, null without a terminal |
| `uid`, `user`, `gid`, `group` | U64 / Str | real ids and names |
| `euid`, `euser`, `egid`, `egroup` | U64 / Str | effective (procps's USER and GROUP) |
| `state` | Str | R S D Z T t I |
| `nice`, `priority`, `policy` | I64 / U64 | scheduling |
| `threads`, `psr`, `flags` | U64 | |
| `vsz`, `rss`, `locked` | U64 | bytes |
| `pcpu`, `pmem` | F64 | percent, as procps computes them |
| `start` | Time | when it started |
| `cputime` | Dur | user + system CPU time |
| `comm`, `args` | Str / List | name (15 bytes), command line |
| `exe`, `cwd`, `wchan` | Path / Str | read only when asked for; null when not readable |

```sh
gvnix help ps --schema   # the fields above, with their types, for your own --sql
```

## 3. Filter, sort, aggregate

```
$ gvnix ps -e --sql "SELECT pid, euser, rss WHERE rss > 10M ORDER BY rss DESC LIMIT 5"   # the five biggest by rss
90	root	262144000
95	ubuntu	49152000
1	root	14336000
```

The rows `--sql` keeps print in `ps`'s columns:

```
$ gvnix ps -e --sql "WHERE state = 'Z'"   # the kept rows print in ps's columns
    PID TTY          TIME CMD
     81 pts/0    00:00:00 sleep
```

## 4. Other formats

```
$ gvnix ps -C sleep --emit jsonl --select pid,comm,state   # the rows as JSONL
{"pid":80,"comm":"sleep","state":"S"}
{"pid":81,"comm":"sleep","state":"Z"}
```

## 5. Route in one pass

```
$ gvnix ps -e -o pid,comm "--out_Z=state = 'Z'" --port Z=file:z.txt   # the zombie's row to z.txt
    PID COMMAND
      1 systemd
      2 kthreadd
     50 bash
     80 sleep
     90 worker
     95 averyverylongna
    120 agent
    PID COMMAND
     81 sleep
# z.txt:
    PID COMMAND
     81 sleep
```

## 6. In pipelines

```sh
gvnix run 'ps -e --sql "WHERE rss > 100M" | sort -k2'    # ps's text into GNU sort
gvnix run 'ps -eo pid,comm | head -n 5'   # the first five rows
```

## 7. Look before running

```sh
gvnix explain 'ps -e --sql "WHERE rss > 100M"'     # fields, pushdown, actions
gvnix actions ps -ef                                # ps.read
```

## 8. Snapshots: new processes

`ps` rows are keyed by pid and start time, so a reused pid is a new process. A diff row names
the key; `ps -p PID` shows the process. See the shared guide's §13 (`../USAGE.md`) for where snapshots live (`u:`/`s:`) and the diff rows' fields.

```sh
gvnix ps -e --snapshot procs                                  # every process now
gvnix ps -e --diff procs --sql "WHERE change = 'added'"       # processes started since
gvnix ps -U root --snapshot s:root-procs                      # as root: root's processes, the baseline
gvnix ps -U root --diff s:root-procs --sql "WHERE change = 'added'" --fail-on-change   # exit 1 when root started one
```

## 9. Planned

- The refused procps options above (forest, `-m`, `-O`, `-t`, `-g`/`-G`, …).
- The terminal's own width (`TIOCGWINSZ`); today 80 on a terminal without `COLUMNS`.
- macOS and Windows sources (`sysinfo`), with the fields they cannot give as null.
- `FROM ps()` in the full `gvnix sql` (M6).
