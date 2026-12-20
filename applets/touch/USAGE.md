# `touch` usage

Source: docs/applets/touch.md (spec card) — behaviour is settled there, not here.

`gvnix touch` changes file timestamps exactly as GNU `touch` 9.4 does — same options, same
messages, same exit codes. Unlike most commands it prints nothing: the times it sets are
the only result, so the options every command shares (`--sql`, `--select`, `--emit`,
routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this page
shows what they mean when there is nothing to filter. Everything below was run; the
output shown is the output it produced.

## 1. As GNU `touch`

```sh
gvnix touch notes.txt                     # a name that is not there is created empty
gvnix touch f1 f2                         # several operands; a failing one is diagnosed,
                                         # and the run continues with the next
gvnix touch -a notes.txt                  # the access time only
gvnix touch -m notes.txt                  # the modification time only
gvnix touch --time=use notes.txt          # the word form: access/atime/use is -a,
                                         # modify/mtime is -m
gvnix touch -d '2020-01-01 12:00:00' f    # a date (a pilot subset — below)
gvnix touch -d '2 hours ago' f            # a relative date, read against the current time
gvnix touch -d @0 f                       # epoch seconds
gvnix touch -t 202001011200 f             # a stamp, [[CC]YY]MMDDhhmm[.ss]
gvnix touch -t 197001010000.60 f          # .60 is the leap second: the 59th second plus one
gvnix touch -r ref f                      # take another file's times
gvnix touch -h link                       # the symbolic link itself, not its target
gvnix touch -  > c                        # the file open as standard output
gvnix touch -f f                          # (ignored)
```

The current time is read once per run (the run's clock, so a test pins it), and `TZ`
decides the zone of a date that has none:

```console
$ gvnix touch -d '2 hours ago' rel && stat -c '%y' rel   # relative: two hours before now
2026-11-26 08:46:27.000000000 +0000
```

A date that carries a zone but no time is midnight in that zone — `-d a` (military zone
A, UTC+1) read at 10:48 UTC sets the previous day's 23:00 UTC, as the reference does:

```console
$ gvnix touch -d a f && stat -c '%y' f   # zone A (UTC+1), no time: midnight there
2026-11-25 23:00:00.000000000 +0000
```

The zone is the one the stage was given — `TZ`, with `TZDIR` for its files, and
`/etc/localtime` when `TZ` names nothing — the same order the C library reads, so the
zone's own rules say what a written clock means. Here, the same stamp read in two zones:

```console
$ TZ=America/New_York gvnix touch -t 202607011200 summer   # the stamp keeps the zone it was read in
$ TZ=America/New_York gvnix touch -t 202601151200 winter   # winter: the same stamp, -0500
$ TZ=America/New_York stat -c '%n %y' summer winter
summer 2026-07-01 12:00:00.000000000 -0400
winter 2026-01-15 12:00:00.000000000 -0500
```

A zone written inside the date is read in preference to the run's; a name with no zone
file behind it is read as UTC, as the C library's fallback does:

```console
$ gvnix touch -d 'TZ="Asia/Kolkata" 2026-01-02 09:00' k && TZ=Asia/Kolkata stat -c '%y' k   # a zone in the date wins over TZ
2026-01-02 09:00:00.000000000 +0530
```

A clock the zone's rules do not have is not a date. On 2026-03-08 the New York clocks go
from 02:00 to 03:00, so 02:30 that day never happens, and the reference refuses it the way
it refuses any other bad date — its `posixtime` asks `mktime`, gets no such local time,
and compares the fields back (`lib/posixtm.c:159-208`):

```console
$ TZ=America/New_York gvnix touch -t 202603080230 gap   # 02:30 that day never happened: refused
touch: invalid date format ‘202603080230’
$ TZ=America/New_York gvnix touch -d '2026-03-08 02:30' gap   # the same refusal
```

The other half of a rule change, a clock that happens twice, is taken at its first
reading, which is what `mktime` with `tm_isdst = -1` does: `-t 202611010130` in New York
is the daylight one, and `-d '2026-11-01 01:30 EST'` names the other.

The `-d` value is a pilot subset of GNU's date grammar (docs/04): the ISO and `@`
forms, relative words, and the military-zone letters. A form outside the subset is
refused before anything is done, with a refusal that says the flag is not supported
yet (spec card §3):

```console
$ gvnix touch -d 'January 1' f   # outside the pilot's -d subset: refused
touch: option '-d January 1' is not supported by gvnix yet
Try 'touch --help' for more information.
```

A value inside the subset that is not a date is the reference's message:

```console
$ gvnix touch -d 2005-43-21 f   # inside the subset, not a date: the reference's message
touch: invalid date format ‘2005-43-21’
```

The stamp's two-digit-year rule is the reference's: 69–99 read as 19xx, 00–68 as 20xx
(spec card §7 pitfall 2):

```console
$ gvnix touch -t 6901011200 old && gvnix touch -t 0501011200 new   # 69 is 1969, 05 is 2005
$ stat -c '%n %y' old new
old 1969-01-01 12:00:00.000000000 +0000
new 2005-01-01 12:00:00.000000000 +0000
```

Dates are carried as seconds and nanoseconds, not narrowed to a range the applet imposes:
year 9999, year 0, and `@` of the limits of the system's own second counter all parse,
as they do in the reference. What reaches the disk is the file system's answer, not a
range either: ext4 keeps an inode's seconds in 32 bits, so it stores anything earlier as
1901-12-13 20:45:52 UTC and anything later as 2446-05-10 22:38:55 UTC — which is exactly
what the reference leaves on the same file system, and the same reference on a file system
without that limit stores the date itself.

```console
$ gvnix touch -d 3000-01-01 far && stat -c '%y' far      # on ext4
2446-05-10 22:38:55.000000000 +0000
```

What the *parser* refuses is a different thing, and is said before any file is touched, in
the reference's words: `@` of a count that does not fit its second counter, an item whose
arithmetic overflows, a stamp with a five-digit year, a day the calendar does not have
(`-t 202602301200`, February 30th):

```console
$ gvnix touch -d '@99999999999999999999' f   # @ of a count that overflows: refused
touch: invalid date format ‘@99999999999999999999’
```

`-h` touches the link itself; its target is not created, and the target's times are
not set:

```console
$ ln -s tgt link; gvnix touch -d '2021-05-05 05:05:05' -h link   # -h: the link, the target untouched
$ stat -c '%y' link; test -e tgt && echo target exists || echo no target
2021-05-05 05:05:05.000000000 +0000
no target
```

With `-c`, a name that is not there is silence and exit 0 (spec card §7 pitfall 3);
without it the run says what failed, names the operand exactly as typed, and continues
with the next:

```console
$ gvnix touch -c missing; echo $?   # -c: a missing name is silence, exit 0
0
$ gvnix touch f1 no/such/f2 f3   # the failing operand is named; the run goes on
touch: cannot touch 'no/such/f2': No such file or directory
$ echo $?
1
```

## 2. Fields

None. `touch` computes no field: a plain run is the reference's side effect, and it
prints nothing (spec card §4.1: always, no output). The shared options still apply to
its (empty) output — `--emit jsonl` writes zero bytes, `--sql` runs over zero rows.
Asking for a field that is not in the schema is a plan error, before any file is
touched:

```console
$ gvnix touch f --select bogus   # an unknown field: plan error, nothing touched
touch: --select 'bogus': column 8: unknown field 'bogus' (fields: line, lineno)
$ echo $?
1
```

`--select line` is not an error — `line` is the shared text field — it just projects
zero rows:

```console
$ gvnix touch f --select line --emit jsonl   # --select line: zero rows, exit 0
$ echo $?
0
```

## 3. Actions

`touch` writes every operand and reads a `-r` reference; the plan's `actions:` block
(or `gvnix actions touch …`) shows exactly that:

```console
$ gvnix actions touch f   # one Write action, on the operand
{
  "actions": [
    {
      "class": "Write",
      "name": "touch.write",
      "resources": [
        {
          "path": "f"
        }
      ]
    }
  ],
  "applet": "touch"
}
```

`-c` adds the `no_create` attribute (a missing operand will not be created), and
`-r ref` adds the read of the reference:

```console
$ gvnix actions touch -c f   # -c: the no_create attribute
{
  "actions": [
    {
      "attrs": {
        "no_create": true
      },
      "class": "Write",
      "name": "touch.write",
      "resources": [
        {
          "path": "f"
        }
      ]
    }
  ],
  "applet": "touch"
}
$ gvnix actions touch -r ref f   # -r: the reference is read too
{
  "actions": [
    {
      "class": "Write",
      "name": "touch.write",
      "resources": [
        {
          "path": "f"
        }
      ]
    },
    {
      "class": "Read",
      "name": "touch.read",
      "resources": [
        {
          "path": "ref"
        }
      ]
    }
  ],
  "applet": "touch"
}
```

Under a policy that refuses the write, nothing is created and the exit code is the
auth-denied one (docs/04 §4):

```console
$ GVNIX_TEST_POLICY=deny gvnix touch f   # a denied write: nothing made, exit 126
touch: permission denied by policy: touch.write on /tmp/t/f
$ echo $?
126
```

## 4. In pipelines

`touch` reads no input (the spec card's Input is none): in a pipeline it is a silent
stage that does its work on the file its argument names; the pipeline's status is the
last stage's.

```console
$ gvnix run 'touch f | cat'   # a silent stage; the pipeline is 0
$ echo $?
0
```

A failing `touch` in a pipeline prints its diagnostic; the pipeline's status is the
last stage's, unless pipefail is on (`GVNIX_PIPEFAIL=1`, as in the shell):

```console
$ gvnix run 'touch no/such/f | cat'; echo $?  # cat wins
0
$ GVNIX_PIPEFAIL=1 gvnix run 'touch no/such/f | cat'   # with pipefail: the failure is the status
touch: cannot touch 'no/such/f': No such file or directory
$ echo $?
1
```

## 5. Plan without running

`--explain` shows the plan and does no file work; `--gvnix --dry-run` plans, authorizes,
and stops:

```console
$ gvnix touch f --explain   # the plan; no file work happens
stage 1: touch /tmp/t/f --explain
  runs: in process
  input: bytes
  output: text (gvnix.text {})
  lowering: opaque
actions:
  touch.write (Write) /tmp/t/f
$ gvnix touch f --gvnix --dry-run   # dry-run: plans, authorizes, stops
stage 1: touch /tmp/t/f --gvnix --dry-run
  runs: in process
  input: bytes
  output: text (gvnix.text {})
  lowering: opaque
actions:
  touch.write (Write) /tmp/t/f
authorization: allowed
$ ls -a
.  ..
```

`lowering: opaque` is spec card §4.2: the times are settled at run time, so no argument
maps to a plan operation.

## 6. Planned

- Windows: the applet builds for it (04 §6 keeps the platform paths in
  `src/platform/`), and the shared options keep working on its (empty) output. Two
  behaviours cannot exist there: `-` — there is no path for standard output, so it is
  refused (`touch - (stdout) is not supported on this platform`) — and `-h` changing a
  symlink's times, which the kernel does not allow; the core's `set_times` reports
  that as `Unsupported` off Unix.
