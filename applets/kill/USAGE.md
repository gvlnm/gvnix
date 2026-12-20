# `kill` usage

`gvnix kill` sends a signal to processes by pid, exactly as GNU `kill` from procps-ng 4.0.4
does — the reference `/usr/bin/kill`, not any shell's builtin (the shell's `kill` stays the
shell's). Every send goes through the core's race-free path: the pid is pinned first, so the
process that answers is the one the number named. A run that signals prints nothing on
stdout and exits 0; a target that could not be signalled gets one `kill: (pid): reason`
line on stderr and the exit becomes 1. The shared gvnix options
([../USAGE.md](../USAGE.md)) apply to the report the run produces.

## 1. As GNU `kill`

```sh
sleep 30 & pid=$!                 # a live process to practise on: $! holds its pid
gvnix kill $pid                   # SIGTERM (the default) to that pid; silent, exit 0
gvnix kill -9 $pid                # SIGKILL by number
gvnix kill -KILL $pid             # …or by name, in any spelling: KILL, SIGKILL, kill
gvnix kill -s HUP $pid            # -s SIGNAL / --signal SIGNAL
gvnix kill --signal KILL $pid     # the long form of the same signal
gvnix kill -SIGINT $pid           # the one-word spelling
gvnix kill -RTMIN+3 $pid          # real-time signals, `RTMIN+n`
gvnix kill -0 $pid                # the check: could this pid be signalled? nothing sent
gvnix kill -0 $$                  # any live pid works: your own shell answers, silently
gvnix kill -0 $pid $$             # several pids, signalled in the order given
```

A made-up pid answers `kill: (3812345): No such process` and exit 1 (shown below); only
a pid that exists is signalled, silently.

A live session, from start to reap:

```sh
$ sleep 30 & pid=$!
$ gvnix kill $pid            # silent: the send worked
$ wait $pid; echo $?         # the shell reaps its own child
143                          # 128 + 15: it died of SIGTERM
```

The display options print and leave, and take precedence over everything after them:

```sh
$ gvnix kill -l   # the signal list, procps' own layout
HUP INT QUIT ILL TRAP ABRT BUS FPE KILL USR1 SEGV USR2 PIPE ALRM TERM STKFLT
CHLD CONT STOP TSTP TTIN TTOU URG XCPU XFSZ VTALRM PROF WINCH POLL PWR SYS
$ gvnix kill -l 9                  # a number converts to its name
KILL
$ gvnix kill -l KILL               # …and a name to its number
9
$ gvnix kill -L                    # the table, seven signals a row
 1 HUP      2 INT      3 QUIT     4 ILL      5 TRAP     6 ABRT     7 BUS
 8 FPE      9 KILL    10 USR1    11 SEGV    12 USR2    13 PIPE    14 ALRM
15 TERM    16 STKFLT  17 CHLD    18 CONT    19 STOP    20 TSTP    21 TTIN
22 TTOU    23 URG     24 XCPU    25 XFSZ    26 VTALRM  27 PROF    28 WINCH
29 POLL    30 PWR     31 SYS
$ gvnix kill -V   # the version: gvnix's text, not procps' one line
kill from procps-ng 4.0.4
$ gvnix kill -h                    # procps' usage block, on stdout
```

Errors keep procps' wording and the program name `kill`, and a bad operand never stops the
loop — every pid named is attempted, and the exit is 1 if any of them failed:

```sh
$ gvnix kill -0 3999999   # a pid with no process
kill: (3999999): No such process          # exit 1
$ gvnix kill x   # an operand that is not a pid
kill: failed to parse argument: 'x'       # exit 1
$ gvnix kill -BOGUS 1   # a bad signal letter: B
kill: invalid argument B                  # exit 1, then procps' usage block on stderr
$ gvnix kill                               # nothing to do: usage block on stderr, exit 1
$ gvnix kill --signal bogus 3812345   # a signal word that does not resolve
kill: (3812345): No such process      # a missing pid answers `No such process`
                                      # first — the kernel checks the pid too,
                                      # so the bad signal word is never blamed
```

## 2. What the pilot refuses (out of scope, docs/applets/kill.md §3)

`kill` never signals a process group or every process, so the targets procps hands
straight to `kill(2)` are refused before anything is looked at, and `-q/--queue` has no
`sigqueue` behind it yet:

```sh
$ gvnix kill -0 -- -1   # every process: refused
kill: signalling every process is not supported by gvnix yet
$ gvnix kill -0 -- -9   # a process group: refused
kill: signalling process group 9 is not supported by gvnix yet
$ gvnix kill -0 -- 0   # our own group: refused
kill: signalling our own process group is not supported by gvnix yet
$ gvnix kill -q 5 3812345   # -q: no sigqueue path yet
kill: option '-q' is not supported by gvnix yet
```

(A bare `-1` or `-9` before a `--` is procps' *signal*, not a target: `kill -9 3812345` is
SIGKILL. The refusals above are what the negative operands *after* `--` get. `kill` also
never signals its own process: the pid of the running `gvnix kill` answers
`refusing to signal its own process` with result `denied`.)

Each refusal is followed by procps' usage block, exit 1.

## 3. Fields

Every operand produces one row, in the order given — `gvnix help kill --schema 1`:

```
$ gvnix help kill --schema 1   # the four fields, one row per operand
proc.kill@1
  pid              U64        Free      linux                        the target (docs/applets/kill.md §4)
  comm             Str        Free      linux                        its name; `kill` names no field it did not read, so this one stays unlisted  (absent with these arguments)
  signal           Str        Free      linux                        signal name, `0` for the check
  result           Str        Free      linux                        `sent`, `gone` (no such process), `denied` (policy or EPERM), `failed` (the signal number is not one)
```

`result` is the report of the attempt: `sent` (the signal landed; a `kill -0` that
succeeded counts as sent), `gone` (no such process — the exit code is 1 and the stderr
line was printed), `denied` (the kernel's `EPERM`, a policy refusal, or the own-pid
refusal), `failed` (the resolved signal number is not one the kernel takes, e.g.
`--signal bogus`). In text mode none of this is printed — procps' stdout is silent —
the rows are what the gvnix options see:

```sh
$ gvnix kill -0 3999999 --emit jsonl   # the report as JSONL: the result says gone
kill: (3999999): No such process
{"pid":3999999,"signal":"0","result":"gone"}
$ gvnix kill -0 3999998 3999999 --select pid,result   # two columns, tab-separated
kill: (3999998): No such process
kill: (3999999): No such process
3999998	gone
3999999	gone
```

## 4. gvnix options on `kill`

The signal is away before any filter runs: `--sql`, `--select` and the routes shape the
**report**, never who was signalled. A mistake in an option fails at once, before anything
is sent:

```sh
$ gvnix kill -0 3999998 3999999 --sql "WHERE signal = '0'" --emit jsonl   # the filter shapes the report only
kill: (3999998): No such process
kill: (3999999): No such process
{"pid":3999998,"signal":"0","result":"gone"}
{"pid":3999999,"signal":"0","result":"gone"}
$ gvnix kill -0 3999999 --sql "WHERE nosuch = 1"   # an unknown field: refused before any send
kill: --sql 'WHERE nosuch = 1': column 7: unknown field 'nosuch' (fields: pid, comm, signal, result)
$ gvnix kill -0 3999999 --out_R+='pid = 3999999' --port 'R=file:/tmp/r2.jsonl?format=jsonl'   # the rows to a file instead of stdout
kill: (3999999): No such process
$ cat /tmp/r2.jsonl
{"pid":3999999,"signal":"0","result":"gone"}
```

`gvnix explain` shows the plan without running it — one Admin action per the pid list,
checked at run time against each pinned process:

```sh
$ gvnix explain 'kill -0 3999999 | wc -l'   # the plan: kill.signal (Admin), wc.read
stage 1: kill -0 3999999
  runs: in process
  input: bytes
  output: rows proc.kill {pid, signal, result}
  lowering: opaque
…
actions:
  kill.signal (Admin)
  wc.read (Read)
```

## 5. In pipelines

Inside `gvnix run` a `kill` stage reads no input: an earlier stage's output is discarded,
and the next stage sees the rows (or, in text mode, nothing at all) once the signalling is
done.

```sh
$ gvnix run 'kill -0 3999999 | wc -c'      # the rows have no text form: 0 bytes
kill: (3999999): No such process
0
$ gvnix run 'seq 3 | kill -0 3999999 | wc -c'   # the input is still discarded
kill: (3999999): No such process
0
$ gvnix run 'kill -0 3999999 | head -1'    # a downstream that stops early changes nothing:
kill: (3999999): No such process          # the signals were already away
```

## 6. Waiting with `retry`

`kill -0` is a check — could this pid be signalled? — so `retry` waits on one: it stops at the
first success and its rows say what each attempt found:

```sh
gvnix retry --tries 10 --min-sleep 500ms -- kill -0 3812345   # wait until pid 3812345 exists
gvnix retry --plan -- kill -0 3812345   # --plan: the attempt times, nothing is sent
```

Each `retry` row is one attempt: `attempt`, `status`, `ok`, `state` (`healthy`/`unhealthy`),
`changed`, with `--sql`, `--select`, `--emit` and ports over them; `applets/retry/USAGE.md`
shows the options in full.

## 7. Planned

- `-q/--queue` when the core grows a `sigqueue` path (`CONTRACT_REQUEST.md` §2's typed
  send is the first step).
- Process-group targets through a core `signal_group` (docs/applets/kill.md §3 stays
  closed until then; `CONTRACT_REQUEST.md` §4).
- Real-time signals to live pids await the core's pidfd send (`NOTES.md`, known
  difference 3).
