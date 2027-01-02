# `sleep` usage

`gvnix sleep` waits for a given time exactly as GNU `sleep` 9.4 does. It prints nothing, so
it has no rows; the gvnix options shared by every command ([../USAGE.md](../USAGE.md)) are
accepted and checked, and matter mostly for `explain`, `--dry-run` and pipelines. Ctrl-C
(SIGINT) stops it at once.

## 1. As GNU `sleep`

```sh
gvnix sleep 0.5                  # half a second (a fraction is fine: .2, 5.)
gvnix sleep 1m                   # suffixes: s (default), m, h, d — lower case only
gvnix sleep 0.25 0.25            # several operands add up: 0.5 s
gvnix sleep 0.1s 0.2             # 0.3 s
gvnix sleep 1e-1                 # decimal exponents
gvnix sleep 0x1p-3               # hexadecimal floats: 0.125 s
gvnix sleep infinity             # forever (also inf); stop it with Ctrl-C (exit 130)
gvnix sleep 2h --version         # --help/--version end option parsing: prints, no wait
```

Every bad operand is reported, and then `sleep` exits 1 **without waiting**:

```sh
$ gvnix sleep 3600 abc 1x   # every bad operand is reported, then exit 1
sleep: invalid time interval ‘abc’
sleep: invalid time interval ‘1x’
Try 'sleep --help' for more information.
$ gvnix sleep 1S   # suffixes are lower case only
sleep: invalid time interval ‘1S’
Try 'sleep --help' for more information.
$ gvnix sleep -1   # a minus is an option error, not a negative time
sleep: invalid option -- '1'
Try 'sleep --help' for more information.
$ gvnix sleep   # no operand at all
sleep: missing operand
Try 'sleep --help' for more information.
```

The wait is accurate to a few milliseconds (`gvnix sleep 1` takes about 1.01 s): it polls
for cancellation every 20 ms. Every GNU option is supported.

## 2. Fields

`gvnix help sleep --schema 1` shows the text schema, `line` and `lineno`, both absent:
`sleep` writes no rows.

| Field | Type | |
|---|---|---|
| `line` | text | never produced |
| `lineno` | u64 | never produced |

## 3. gvnix options on `sleep`

The options are checked before the wait starts, so a mistake fails at once:

```sh
$ gvnix sleep 1 --sql "WHERE nosuch = 1"   # checked before the wait: fails at once
sleep: --sql 'WHERE nosuch = 1': column 7: unknown field 'nosuch' (fields: line, lineno)
$ gvnix sleep 1 --emit bogus   # an unknown format, refused at once
sleep: --emit: unknown format 'bogus' (formats: text, jsonl, jsonl+schema, ljsonl, csv, tsv, msgpack, cbor, bson, fmt:TEMPLATE)
$ gvnix sleep 1 --out_X=TRUE   # a route needs its port binding
sleep: --out_X: no --port X=URI binding (rows are never dropped silently)
```

Valid ones are accepted and have nothing to act on: `gvnix sleep 0.1 --emit jsonl` and
`gvnix sleep 0.1 --sql "WHERE line = 'x'"` wait 0.1 s, print nothing and exit 0;
`gvnix sleep 0.1 --out_X+=TRUE --port X=x.txt` creates an empty `x.txt`.

## 4. In pipelines

Inside `gvnix run` the stages run at the same time, so `sleep` delays only its own stage.
It reads no input: what an earlier stage writes is discarded, and the next stage sees an
empty stream once the wait is over.

```sh
$ gvnix run 'sleep 0.2 | wc -l'          # after 0.2 s
0
$ gvnix run 'seq 3 | sleep 0.1 | wc -l'  # seq's rows are not read
0
gvnix run 'sleep 0.1 | sleep 0.2'        # 0.2 s in all, not 0.3: the stages overlap
```

Ctrl-C on `gvnix run 'sleep 30 | wc -l'` stops the `sleep` stage within a few tens of
milliseconds; the run exits 130.

## 5. Look before running

```sh
$ gvnix explain 'sleep 0.5'   # the plan: one sleep.wait, nothing else
stage 1: sleep 0.5
  runs: in process
  input: bytes
  output: text (gvnix.text {})
  lowering: opaque
actions:
  sleep.wait (Read) 
gvnix sleep 1d --dry-run         # planned and authorized; returns at once
gvnix actions sleep 5            # sleep.wait (Read), no resources
```

## 6. Planned

- Nothing for the GNU options: all are supported.
- An exact, cancellation-woken wait instead of 20 ms polling is an open question for the
  core (NOTES.md), not scheduled.
