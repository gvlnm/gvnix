# `tty` usage

Source: docs/applets/tty.md (spec card) — the behaviour is settled there, not here.

`gvnix tty` prints the name of the terminal its standard input is connected to exactly as
GNU `tty` 9.4 does, and reports it as a row you can filter, reformat and route. The
options every command shares (`--sql`, `--select`, `--emit`, routing, ports, `explain`)
are explained once in [../USAGE.md](../USAGE.md); this page shows them on `tty`. The
terminal a `tty` stage finds is the *stage's* stdin: in a gvnix pipeline a stage behind a
pipe or a `<` redirect is not on a terminal even when the process's stdin is one (spec
card §7 pitfall 5). Everything below was run on the host; where the shown output depends
on a terminal (which the shell here may or may not have), the test hook
`GVNIX_TEST_TTY=NAME` (api-0.122) stands in for one, so the examples replay exactly.

## 1. As GNU `tty`

```sh
gvnix tty            # the terminal's name, one line, or `not a tty`
gvnix tty --help     # this applet's options
gvnix tty --version  # gvnix's version of the applet
gvnix tty x          # refused: an operand, as GNU refuses one
```

One line, one newline, GNU's bytes — the name `ttyname (STDIN_FILENO)` holds:

```console
$ GVNIX_TEST_TTY=/dev/pts/0 gvnix tty   # the hook stands in for a terminal
/dev/pts/0
```

Not on a terminal — in a pipeline, from a `<` file, or with nothing behind it — is GNU's
`not a tty` on **stdout** (not an error message) and status 1:

```console
$ echo | gvnix run 'tty'   # nothing behind it: not a tty, status 1
not a tty
$ echo $?
1
```

`-s`, `--silent` and `--quiet` print nothing and keep the same statuses — a terminal
check for scripts:

```console
$ GVNIX_TEST_TTY=/dev/pts/0 gvnix tty -s; echo $?   # -s: silent, 0 on a terminal
0
$ gvnix tty -s < /dev/null; echo $?   # from a file: 1
1
```

The refusals are GNU's messages and GNU's status — and `tty`'s are **2**, GNU's
`TTY_FAILURE`, not the 1 most coreutils use (spec card §7 pitfall 4):

```console
$ gvnix tty x   # extra operand: GNU's message, and status 2
tty: extra operand ‘x’
Try 'tty --help' for more information.
$ echo $?
2
$ gvnix tty -x   # invalid option, status 2 too
tty: invalid option -- 'x'
Try 'tty --help' for more information.
$ echo $?
2
```

GNU names the **first** extra operand, quotes it in the locale's style, and `-`, `--` and
empty operands are the same complaint. The options are `-s, --silent, --quiet`,
`--help` and `--version` and nothing else — GNU's optstring has no `h` or `V`, so the
short forms are `invalid option` errors (the text of `--help`/`--version` is gvnix's, not
GNU's, as in every applet):

```console
$ gvnix tty -h   # -h: invalid option; --help and --version only
tty: invalid option -- 'h'
Try 'tty --help' for more information.
```

## 2. Fields

One row: the terminal's name (spec card §4). The name is the whole line —
`--emit jsonl` answers the record as JSON:

```console
$ GVNIX_TEST_TTY=/dev/pts/0 gvnix tty --emit jsonl   # the row as JSON
{"line":"/dev/pts/0"}
$ gvnix tty --emit jsonl < /dev/null   # not-a-tty is the row, on stdout
{"line":"not a tty"}
```

`lineno` is absent because a `Source` applet writes one line it never counts (§4.2), and the
schema's `lineno` field is still listed (04 §1: the format must answer a request for it) —
which is what `gvnix help tty --schema` prints:

```console
$ gvnix help tty --schema   # line, and lineno listed but never present
# gvnix.text@1
#   line             StrOrBytes Free      linux,macos,windows,other-unix one text line without the terminator
#   lineno           U64        Free      linux,macos,windows,other-unix 1-based number of the line in the stream the row was read from: a command's output (tail -n 2 gives 1 and 2)  (absent with these arguments)
```

## 3. Filter, sort, aggregate

There is one row, and its only field is `line`, so SQL has little to say here:

```console
$ GVNIX_TEST_TTY=/dev/pts/0 gvnix tty --sql "WHERE line = '/dev/pts/0'"   # filter the one row
/dev/pts/0
$ GVNIX_TEST_TTY=/dev/pts/0 gvnix tty --sql "SELECT count(*) AS n"   # an aggregate over the one row
1
$ GVNIX_TEST_TTY=/dev/pts/0 gvnix tty --select line   # project the only field
/dev/pts/0
```

A field this schema does not have is answered before anything runs:

```console
$ gvnix tty --sql 'WHERE terminal = 1'   # an unknown field: refused before anything runs
tty: --sql 'WHERE terminal = 1': column 7: unknown field 'terminal' (fields: line, lineno)
$ echo $?
1
```

## 4. Other formats

```console
$ GVNIX_TEST_TTY=/dev/pts/0 gvnix tty --emit csv   # CSV, header and all
line
/dev/pts/0
$ GVNIX_TEST_TTY=/dev/pts/0 gvnix tty --emit 'fmt:{line}'   # a template of your own
/dev/pts/0
```

`--emit` takes `text` (the default, GNU's own output), `jsonl`, `ljsonl`, `csv`,
`tsv`, `msgpack`, `cbor`, `bson`, or `fmt:` with a template of field names.

## 5. Route in one pass

```console
$ GVNIX_TEST_TTY=/dev/pts/0 gvnix tty --out_Self="line LIKE '/dev/%'" --port 'Self=fd:3' 3>self.txt   # the row to fd 3, nothing printed
$ cat self.txt
/dev/pts/0
```

The row matched the route and went to descriptor 3; nothing else was printed, and the
status is still 0 — routing a record does not cancel it.

## 6. In pipelines

`tty` reads no port: as a middle stage it drops its input and emits its own row. The
stage's own stdin decides whether it names a terminal, so in a pipeline it always
answers `not a tty` (pitfall 5) — the same GNU does behind a pipe:

```console
$ gvnix run 'echo | tty'   # behind a pipe: always not a tty
not a tty
$ gvnix run 'seq 1 3000000 | tty | head -n 1'   # its own row, whatever the input
not a tty
```

With `--pipefail` the pipeline's status is `tty`'s when it fails (the not-a-terminal 1).

## 7. Look before running

```console
$ gvnix explain tty   # the plan: one Read, no resource
stage 1: tty
  runs: in process
  input: bytes
  output: rows gvnix.text {line}
  lowering: opaque
actions:
  tty.read (Read)
```

The one action is `tty.read` (`Read`), whose resource is `None`: asking whether this
stage's stdin is a terminal asks nothing of any other subject, so there is no resource
for a policy to weigh (04 §3). There is no filter pushdown to ask for (card §4.3): the
look-up *is* the work. A policy that refuses the class stops the run before anything is
read, with nothing on stdout and status 126:

```console
$ GVNIX_TEST_POLICY=deny gvnix tty   # a denied read: nothing, exit 126
tty: permission denied by policy: tty.read
$ echo $?
126
```

## 8. Waiting with `retry`

`retry` waits on `tty`'s status, so a script that needs a terminal can wait for one:

```sh
gvnix retry --tries 10 --min-sleep 500ms -- tty -s   # wait until the stage has a terminal
gvnix retry --every 30s --emit jsonl -- tty   # a row per check, changed when it flips
```

Each row is one attempt (`gvnix.retry@1`: `attempt`, `status`, `ok`, `state`, `changed`);
`applets/retry/USAGE.md` shows the options in full.

## 9. Planned, and not here

* An operand naming a terminal file is not offered — GNU `tty` takes none, and the
  card's §3 lists nothing out of scope. `tty < /dev/pts/0` redirects the *stage's*
  stdin, which is how you ask about a named terminal without a terminal behind the
  process; the api-0.122 hook `GVNIX_TEST_TTY` is the test-side spelling of the same.
* `--help`/`--version` are long-only, because GNU's optstring has no `h` or `V`:
  `tty -h` is `invalid option -- 'h'` in the reference (measured, spec card §7).
* The `tty` command's own SIGPIPE behaviour is the core's: a broken-pipe write ends the
  stage with 141, GNU's die-shape, and any other failed write is `tty: write error: …`
  with status 3 (measured in the reference image; `tty > /dev/full`).