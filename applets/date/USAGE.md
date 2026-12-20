# `date` usage

`gvnix date` prints (and can describe) an instant exactly as GNU `date` 9.4 does. In gvnix it is
also a *stage*: what it prints is a row of the schema [`coreutils.date@1`](#2-fields), so
`--emit`, `--sql`, `--select` and routing work on the instant itself, not on the text around it
(the options shared by every command are in [../USAGE.md](../USAGE.md)).

Every output below is reproducible: the clock is pinned with `GVNIX_TEST_NOW=2026-01-01T00:00:00Z`
and `TZ=UTC0`, which is what the test suite does (the reference container is pinned the same way,
with libfaketime). The zone examples in [§1](#1-as-gnu-date) set `TZ` instead; there the suite pins
the zone data too — `TZDIR=vendor/tzdata/2026f`, which the reference container is given as
`/usr/share/zoneinfo`. Your own `date` prints your clock and your zone.

## 1. As GNU `date`

The two files the examples use:

```sh
$ printf '2020-01-01\n2021-06-01\n1999-01-01\n' > dates.txt
$ touch -d 2020-02-01 report.log
```

```sh
gvnix date                                   # the current time, as GNU date prints it
gvnix date -u                                # -u: the same in UTC (`-u` = TZ=UTC0, as GNU does)
gvnix date "+%a %b %e %I:%M %p"              # FORMAT: a strftime layout you choose
gvnix date "+%Y-%m-%dT%H:%M:%S%:z"          # %:z prints the offset as +00:00
gvnix date -u "+%-d %_H %^a %:z %N"          # 1  0 THU +00:00 000000000: GNU's extensions -, _, 0, ^, #, %N, %q, %s, %:z
gvnix date -d "2020-01-01 12:00:00 +0100" -u "+%s"    # -d: parse a date-time with its zone; +%s: epoch seconds
gvnix date -d "@1767225600"                  # -d '@N': an instant from epoch seconds
gvnix date -d "2 days ago" "+%F"             # -d reads relative strings, from the current time
gvnix date -d "2026-01-01 + 3 hours" "+%T"  # -d can add an offset to a date
gvnix date -f dates.txt "+%F"                # -f: one date per line of dates.txt
gvnix date -f - "+%F"                        # -f -: one date per line of the stage input
gvnix date -r report.log "+%F %T"            # -r: the file's mtime: 2020-02-01 00:00:00
gvnix date -I                                # -I: ISO 8601, date only (2026-01-01)
gvnix date -Ihours                           # -Ihours: ISO 8601 to the hour
gvnix date -Iminutes                         # -Iminutes: ISO 8601 to the minute
gvnix date -Iseconds                         # -Iseconds: ISO 8601 to the second
gvnix date -Ins                              # -Ins: ISO 8601 with nanoseconds
gvnix date -R                                # -R: RFC 5322, the email format
gvnix date --rfc-3339=seconds                # --rfc-3339=seconds: RFC 3339 to the second
gvnix date --rfc-3339=date                   # --rfc-3339=date: the date only
gvnix date --rfc-3339=ns                     # --rfc-3339=ns: with nanoseconds
```

`-Ihours`/`-Iminutes` are `-I`'s `FMT` values, and so are the prefixes: `-Imin` means
`-Iminutes`. `--rfc-822` and `--rfc-2822` are `--rfc-email`, and `--utc`/`--universal` are `-u`.

A `TZ` names a real zone. Its offset, its abbreviation and what a local time in it mean come from
the zone files (`$TZDIR`, `/usr/share/zoneinfo` by default) or from the POSIX rules written in the
value itself, read the way glibc reads them; `-u` is still UTC, and a date string may name its own
zone with a `TZ="…"` prefix:

```sh
TZ=America/New_York gvnix date -d @1782907200 '+%F %T %z %Z'  # TZ= names a real zone: EDT, -0400 here
TZ=America/New_York gvnix date -d @1768478400 '+%F %T %z %Z'  # the same zone in winter: EST, -0500
TZ=Asia/Kolkata   gvnix date -d @1768478400 '+%F %T %z %Z'    # any zone in the zone files: IST, +0530
TZ=EST5EDT,M3.2.0,M11.1.0 gvnix date -d @1768478400 '+%F %T %z %Z'  # a POSIX TZ rule: no zone file needed (prints 2026-01-15 07:00:00 -0500 EST)
TZ=America/New_York gvnix date -d '2026-03-08 02:30' '+%s'   # a time in the spring gap does not exist: prints date: invalid date ‘2026-03-08 02:30’  (exit 1)
TZ=America/New_York gvnix date -d '2026-11-01 01:30 EDT' '+%s'   # an ambiguous fall-back time: the name picks a side (1793511000)
gvnix date -d 'TZ="Asia/Kolkata" 2026-01-02 09:00' +%s      # a date string can carry its own TZ= prefix
TZ=Asia/Nowhere gvnix date -d @1768478400 '+%F %T %z %Z'   # an unknown zone: UTC's offset, the name as abbreviation (2026-01-15 12:00:00 +0000 Asia)
```

The gap in the first `TZ=America/New_York` line is real: 02:30 on 8 March 2026 does not exist
there, and neither does the POSIX operand for it (`date 0308023026` says `invalid date`), which is
what GNU's `mktime` check does. Every line above is a recorded golden case (`date-tz-*`,
`date-d-tz-*`, `date-posix-operand-*`) whose expected bytes came from the reference running the
same pinned zone tree.

What an error looks like — the messages and exit codes are GNU's:

```sh
$ gvnix date -d garbage               # a -d string that does not parse: exit 1
date: invalid date ‘garbage’
$ gvnix date -q                       # an option date does not have: GNU's message
$ gvnix date -Ix                      # -Ix: the valid --iso-8601 arguments, listed
$ gvnix date -R "+%Y"                 # -R with a FORMAT: two output formats, an error
$ gvnix date a b                      # a second operand: "extra operand"
$ gvnix date -r nope.txt              # -r on a missing file: the error
$ gvnix date -f nope.txt              # -f on a missing file: the error
$ gvnix date -d "2020-01-01" x        # after -d, a bare argument must begin with '+'
date: the argument ‘x’ lacks a leading '+';
when using an option to specify date(s), any non-option
argument must be a format string beginning with '+'
Try 'date --help' for more information.
```

With `-f`, one bad line does not stop the run: each date that parses is printed, the bad line is
reported where it falls, and the run ends with status 1 — as GNU's `batch_convert` does, and with
the same order of output and diagnostics:

```sh
$ printf '2020-01-01\nbad line\n2021-06-01\n' > dates2.txt
$ gvnix date -u -f dates2.txt "+%s"   # -f: a bad line is reported where it falls; exit 1
1577836800
date: invalid date ‘bad line’
1622505600
```
(exit 1)

Four things GNU does, this applet does not do yet. Each says so plainly, and `applets/date/NOTES.md`
carries the reason and the measurement:

```sh
$ gvnix date -s "2020-01-01"        # set the clock: the core has no clock API
date: option '-s' is not supported by gvnix yet
$ gvnix date --debug                 # out of scope (spec card §3)
date: option '--debug' is not supported by gvnix yet
Try 'date --help' for more information.
$ gvnix date --resolution            # not in the card's in-scope list
date: option '--resolution' is not supported by gvnix yet
Try 'date --help' for more information.
$ gvnix date -d "may 1"              # a `-d` form outside the parser's pilot: month and weekday
date: option '-d may 1' is not supported by gvnix yet   # names, M/D/Y dates, comments, `J`,
Try 'date --help' for more information.                # unknown trailing tokens
```

`--help` is GNU 9.4's own help text, so the options above are listed there exactly as 9.4 lists
them. `--version` names gvnix.

## 2. Fields

`gvnix help date --schema 1` prints:

```
coreutils.date@1
  time             Time       Free      linux,macos,windows,other-unix the instant, in nanoseconds since the epoch
  text             Str        Free      linux,macos,windows,other-unix the formatted output line
```

| Field | Type | |
|---|---|---|
| `time` | Time | the instant, in ns since the epoch; always present. `null` for an instant that cannot be counted in nanoseconds (`-d @99999999999999` → year 3170843) |
| `text` | Str | the line this run's format produces; always present |

Every date printed is one row: `date -f` gives one row per line of the file, `-d`/`-r`/plain
`date` give one row. The text you see in a terminal is that same row's `text`, so the two modes
cannot disagree.

## 3. The gvnix options on `date`

The instant is a field, so a query can compare *it* rather than the text around it:

```sh
$ gvnix date -f dates.txt --sql "SELECT text WHERE time >= '2020-01-01'"   # --sql: WHERE compares the time field itself
Wed Jan  1 00:00:00 UTC 2020
Tue Jun  1 00:00:00 UTC 2021
$ gvnix date -f dates.txt --sql "SELECT count(*)"   # --sql aggregates over the rows too
3
$ gvnix date -u -d "@0" --sql "WHERE text LIKE 'Thu%'"   # text is a field: LIKE on the printed line
Thu Jan  1 00:00:00 UTC 1970
$ gvnix date --select text -f dates.txt      # --select: one column, without writing a query
Wed Jan  1 00:00:00 UTC 2020
Tue Jun  1 00:00:00 UTC 2021
Fri Jan  1 00:00:00 UTC 1999
$ gvnix date --emit jsonl -d "@1767225600"   # --emit jsonl: the row as JSON; time in ns
{"time":1767225600000000000,"text":"Thu Jan  1 00:00:00 UTC 2026"}
$ gvnix date -u -d "@99999999999999" --emit jsonl "+%Y"   # past the ns range: time is null, text survives
{"time":null,"text":"3170843"}
```

A `time` comparison takes an instant written as a string (`'2020-01-01'`,
`'2020-01-01 00:00:00Z'`) — the parser is the same one `-d` uses, so its pilot is the pilot here.
A number next to `time` is a type error, on purpose:

```sh
$ gvnix date --sql "WHERE time > 0" -d "@0"   # a number next to time: a type error, on purpose
date: --sql 'WHERE time > 0': column 7: cannot compare time (time) with 0 (integer)
```

Rows can be routed by the instant instead of dropped:

```sh
$ gvnix date -u -f dates.txt "+%s" --out_Future="time > '2020-06-01'" --port Future=file:future.txt   # --out_Future: rows with time > that instant go to future.txt
1577836800
915148800
$ cat future.txt
1622505600
$ gvnix date -u -f nope.txt --err_Missing="errno = 'ENOENT'" --port Missing=file:missing.jsonl?format=jsonl   # --err_Missing: route the error record to a file port
$ cat missing.jsonl
{"applet":"date","path":"nope.txt","errno":"ENOENT","code":2,"message":"nope.txt: No such file or directory","lineno":null}
```

An error record carries its `errno` and `code`, and routing it to a port takes it away from
stderr — the run still exits 1.

## 4. In pipelines

`date` is a source: it reads nothing of its own, but `-f -` deliberately reads the stage input, so
it can also sit in the middle of a run.

```sh
$ gvnix run "date -f dates.txt --select text | grep 2021"   # date's rows flow into grep
Tue Jun  1 00:00:00 UTC 2021
$ gvnix run "printf '2020-01-01\n2021-06-01\n' | date -f - +%F"   # -f -: one row per line of the stage input
2020-01-01
2021-06-01
$ gvnix run "date -f dates.txt | wc -l"   # date streams: each row passes on as it is made
3
```

`date -f` streams: a line is parsed, printed and passed on before the next is read, so a
10 GB date file costs a constant amount of memory, and if the next stage stops reading, `date`
stops working. Ctrl-C stops it between lines.

## 5. Look before running

```sh
$ gvnix explain "date -f dates.txt"   # explain: what the stage does, before it runs
stage 1: date -f dates.txt
  runs: in process
  input: bytes
  output: rows coreutils.date {time, text}
  lowering: opaque
actions:
  date.read (Read) dates.txt
$ gvnix date --dry-run -r report.log   # --dry-run: plan and authorize, touch nothing
stage 1: date --dry-run -r report.log
  runs: in process
  input: bytes
  output: rows coreutils.date {time, text}
  lowering: opaque
actions:
  date.read (Read) report.log
authorization: allowed
$ gvnix actions date -s "2020-01-01"   # actions: -s is the Admin action date.set_clock
{
  "actions": [
    {
      "class": "Admin",
      "name": "date.set_clock",
      "resources": [
        "clock"
      ]
    }
  ],
  "applet": "date"
}
```

`--dry-run` plans and authorizes without touching anything; `-s`/`--set` is the Admin action
(`date.set_clock`, resource `clock`), `-d`/`-f`/`-r` are `date.read`. With
`GVNIX_TEST_POLICY=deny` the same command is refused before any file is opened:

```sh
$ GVNIX_TEST_POLICY=deny gvnix date -r report.log   # policy deny: refused before the file opens (exit 126)
date: permission denied by policy: date.read on report.log
```

(exit 126, the core's code for a policy refusal.)

## 6. Planned

- `date -s`: the effect, not the parsing. The core has no clock write yet, and the spec card's own
  test hook (`GVNIX_TEST_FAKE_CLOCK`) does not exist either — `CONTRACT_REQUEST.md` §1 asks for
  both. Until then the plan, the action and every usage error are in place and only the effect is
  refused.
- The `-d` forms the parser puts outside its pilot (month and weekday names, `M/D/Y`, comments,
  `J`, unknown trailing tokens): milestone M4, not this card.
