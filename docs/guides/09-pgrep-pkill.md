# 09. `pgrep` and `pkill`: find and signal processes, with a dry run first

> gvnix 0.1.0 · [all guides](README.md) · real runs, in Alpine 3.22 with gvnix added

`pkill` is `rm` for processes: one regex too broad and the wrong thing stops. `gvnix pgrep` and
`gvnix pkill` are procps' tools (same options, same exit codes), and add a dry run that shows
exactly which processes would get the signal, a record of what was sent, SQL for the cases a
regex cannot express, and a policy that can take `pkill` away.

Running in the examples: `sleep 600`, `sleep 601`, `yes`, and a shell loop that starts `sleep 1`.

## 1. The everyday way: procps, unchanged

```
$ gvnix pgrep sleep
7
8
12
32

$ gvnix pgrep -a sleep
7 sleep 600
8 sleep 601
12 sleep 1
32 sleep 602

$ gvnix pgrep -c sleep
4

$ gvnix pgrep -f 'sleep 60[01]'
7
8
```

The pattern matches the process name (at most 15 bytes, as the kernel stores it); `-f` matches
the whole command line, `-x` the exact name. `-u`, `-P` (parent), `-t`, `-n`/`-o` (newest,
oldest) as in procps.

## 2. A dry run: signal 0

Signal 0 is delivered to nobody; it only checks that the process exists and you may signal it.
With `-e`, `pkill` names each match, so this is the list of what a real `pkill sleep` would hit:

```
$ gvnix pkill -0 -e sleep
sleep killed (pid 7)
sleep killed (pid 8)
sleep killed (pid 12)
sleep killed (pid 32)
```

("killed" is procps' word for every signal, 0 included.) The same as rows, with what happened to each:

```
$ gvnix pkill -0 sleep --emit jsonl
{"pid":7,"comm":"sleep","signal":"0","result":"sent"}
{"pid":8,"comm":"sleep","signal":"0","result":"sent"}
{"pid":12,"comm":"sleep","signal":"0","result":"sent"}
{"pid":32,"comm":"sleep","signal":"0","result":"sent"}
```

Then the real one, narrowed with `-f`:

```
$ gvnix pkill -e -f 'sleep 601'; gvnix pgrep -a sleep
sleep killed (pid 8)
7 sleep 600
12 sleep 1
32 sleep 602

$ gvnix pkill -e nosuchprocess; echo "exit $?"
exit 1
```

Exit 1 when nothing matched, as procps: a script can tell "nothing to stop" from "stopped".

## 3. Beyond a regex: SQL over the matches

`--sql` runs over the rows of the processes the pattern selected (`''` selects all). Only the
direct children of pid 1, with their arguments:

```
$ gvnix pgrep -x sleep --sql "WHERE ppid = 1" --select pid,ppid,args
7	1	sleep,600
8	1	sleep,601
32	1	sleep,602
```

(`args` is a list; as text it is joined with commas.) Memory over a limit:

```
$ gvnix pgrep '' --sql "SELECT pid, comm, rss WHERE rss > 1M ORDER BY rss DESC LIMIT 3"
1	sh	1224704
```

For `pkill`, `--sql` and `--select` shape the **report** (which rows you see), not the selection:
the processes signalled are the ones the pattern and options chose. To signal by a SQL condition,
pick the pids with `pgrep --sql` and pass them to `kill`:

```sh
gvnix pgrep '' --sql "WHERE comm = 'worker' AND rss > 2G" --select pid    # look first
gvnix kill -TERM $(gvnix pgrep '' --sql "WHERE comm = 'worker' AND rss > 2G" --select pid)
```

## 4. Wait for a process: `retry`

Start-up scripts often loop on `pgrep`. `retry` does the loop, with a limit:

```
$ gvnix retry --tries 20 --min-sleep 100ms -- pgrep -x sleep > /dev/null; echo "exit $?"
exit 0
```

`gvnix retry --tries 30 --min-sleep 1s -- pgrep -x postgres` waits up to about 30 seconds for
the database to appear, and exits 1 if it never does. More: [guide 18](18-health-checks-on-alpine.md).

## 5. Take `pkill` away: a policy

Sending a signal is one action, `pkill.signal`, of the class `admin`:

```
$ gvnix actions pkill sleep
{
  "actions": [
    {
      "class": "Admin",
      "name": "pkill.signal",
      "resources": []
    }
  ],
  "applet": "pkill"
}

$ GVNIX_RESTRICT_POLICY='{"version":1,"deny":[{"applets":["pkill","kill"]}]}' gvnix pkill sleep; echo "exit $?"
pkill: permission denied by policy GVNIX_RESTRICT_POLICY: pkill.signal
exit 126
```

As a system policy (`/etc/gvnix/policies/*.policy.json`, root's), `{"class": "admin",
"except_uid": [0]}` refuses every admin action, signals included, to everyone but root.
[Guide 16](16-policies.md) has the details and the audit log that records each attempt.

## 6. Cheat sheet

| You want | Command |
|---|---|
| procps, unchanged | `gvnix pgrep -a nginx`, `gvnix pkill -HUP nginx` |
| who would be hit | `gvnix pkill -0 -e PATTERN` |
| a record of what was sent | `gvnix pkill -e PATTERN --emit jsonl >> signals.jsonl` |
| select by memory, parent, user, … | `gvnix pgrep '' --sql "WHERE …" --select pid` |
| wait for a process | `gvnix retry --tries 30 --min-sleep 1s -- pgrep -x NAME` |
| forbid signals | a policy rule `{"applets": ["pkill", "kill"]}` |
| more | `gvnix pgrep --examples`, `gvnix pkill --examples` |

## What it does not do (yet)

- `pkill --sql` filters the report, not the processes signalled (above).
- `pgrep -w` (threads) is not supported yet.
- In the gvnix-only image every process is named `gvnix`: use `-f` ([guide 08](08-ps.md) §6).
- Full list: [LIMITATIONS.md](../LIMITATIONS.md).
