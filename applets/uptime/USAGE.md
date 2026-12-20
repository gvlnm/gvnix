# `uptime` usage

`gvnix uptime` is procps-ng 4.0.4's `uptime` — the one Ubuntu ships as `/usr/bin/uptime`. Same
options, same bytes of output, same exit codes. It differs in that the line is also a row of
typed fields you can filter, project, route and reformat. The options every command shares
(`--sql`, `--emit`, `--select`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `uptime`.

The examples below ran over the test fixture (`applets/uptime/tests/fixtures/proc`, one day up
and one user in `tests/fixtures/utmp`, the clock pinned to 2026-01-02T00:00:00Z, `TZ=UTC`): the
output is real, the system is not.

## 1. As procps' `uptime`

```sh
gvnix uptime                   # the line
gvnix uptime -p                # the pretty line
gvnix uptime -s                # when the system came up
gvnix uptime -h                # procps' own usage text; --help prints the same
gvnix uptime -V                # uptime from procps-ng 4.0.4
```

```
$ gvnix uptime   # what the plain line looks like
 00:00:00 up 1 day, 0 min,  1 user,  load average: 0.42, 0.38, 0.30
$ gvnix uptime -p   # -p: the same, in words
up 24 hours, 0 minutes
$ gvnix uptime -s   # -s: the boot timestamp
2026-01-01 00:00:00
```

There are no operands — procps 4.0.4's `uptime` takes none — so any word on the command line is
the usage block and status **1**:

```
$ gvnix uptime foo   # any operand: the usage block, status 1
Usage:
 uptime [options]

Options:
 -p, --pretty   show uptime in pretty format
 -h, --help     display this help and exit
 -s, --since    system up since
 -V, --version  output version information and exit

For more details see uptime(1).
```

(status 1). An option the table does not have gets glibc getopt's message first, then the same
block:

```
$ gvnix uptime -Q   # an unknown option: getopt's message, then the block
uptime: invalid option -- 'Q'

Usage:
 uptime [options]
 …
```

(status 1). `-h`, `-s` and `-V` end the read from inside the scan, as procps' `getopt_long`
loop does, so `-p -s` prints the since line and nothing after a display word is parsed as an
option.

The user count is read from utmp (`/run/utmp`, `USER_PROCESS` entries with a name); in a
container without it, `uptime` prints `0 user` and still succeeds (card §7 pitfall 4).

## 2. Fields

`gvnix help uptime --schema` shows them (`proc.uptime@1`): one row per run, the six fields the
card §4 names, all of them always present.

| Field | Type | |
|---|---|---|
| `time` | Time | the reading's clock (`ctx.clock()`) |
| `up_secs` | F64 | how long the system has been up, as `/proc/uptime` gives it (fractional seconds, review B2b) |
| `users` | U64 | logged-in users (utmp) |
| `load1`, `load5`, `load15` | F64 | the load averages, as `/proc/loadavg` gives them |

```
$ gvnix uptime --emit jsonl   # one row: every field, time in ns
{"time":1767312000000000000,"up_secs":86400.0,"users":1,"load1":0.42,"load5":0.38,"load15":0.3}
```

## 3. Filter, sort, aggregate

One row answers a query, so the shared query options apply to it:

```
$ gvnix uptime --sql "WHERE users > 0"   # WHERE: the row passes, the line prints
 00:00:00 up 1 day, 0 min,  1 user,  load average: 0.42, 0.38, 0.30
$ gvnix uptime --sql "WHERE users > 1"   # a WHERE the row fails: no output, exit 0
$ gvnix uptime --select up_secs --emit csv   # one field as CSV, with a header row
up_secs
86400.0
$ gvnix uptime --sql "SELECT load1 AS one_minute_load"   # SQL: the expression computed
one_minute_load
0.42
```

## 4. Other formats

```
$ gvnix uptime --emit jsonl   # the row again, as one JSON object
{"time":1767312000000000000,"up_secs":86400.0,"users":1,"load1":0.42,"load5":0.38,"load15":0.3}
$ gvnix uptime --emit 'fmt:up for {up_secs} seconds'   # fmt: your own line format
up for 86400.0 seconds
```

## 5. Route in one pass

```sh
gvnix uptime --out_hi="load1 > 1.0" --port hi=fd:3 3>busy.txt   # load is high
gvnix uptime --out_lo="load1 <= 1.0" --port lo=fd:3 3>idle.txt  # load is not
```

## 6. In pipelines

```
$ gvnix run 'uptime | head -n 1'   # the row flows into the next stage
 00:00:00 up 1 day, 0 min,  1 user,  load average: 0.42, 0.38, 0.30
$ gvnix run 'uptime --emit jsonl | wc -l'   # one row per run: the count is 1
1
```

`uptime` reads no input of its own, so it is always the first stage of a pipeline; inside
`gvnix run` its row travels typed and the next stage can query it.

## 7. Look before running

```
$ gvnix actions uptime   # one Read action, no resources
{
  "actions": [
    {
      "class": "Read",
      "name": "uptime.read",
      "resources": []
    }
  ],
  "applet": "uptime"
}
```

One `Read`, no resources (§5): a policy that denies `uptime.read` is the only way to stop it.

## 8. Planned

- Nothing scheduled. The `-c`/`-r` options of later procps versions and the coreutils-style
  `uptime FILE` operand are out of the reference's scope (card §3).