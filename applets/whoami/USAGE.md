# `whoami` usage

Source: docs/applets/whoami.md (spec card) — the behaviour is settled there, not here.

`gvnix whoami` prints the name of the effective user exactly as GNU `whoami` 9.4 does, and
reports it as a row you can filter, reformat and route. The options every command shares
(`--sql`, `--select`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `whoami`. Everything below was run
against the host's real user database (user `alice`, uid 1000); the output shown is the
output it produced.

## 1. As GNU `whoami`

```sh
gvnix whoami            # the current effective user's name, one line
gvnix whoami --help     # this applet's options
gvnix whoami --version  # gvnix's version of the applet
gvnix whoami x          # refused: an operand, as GNU refuses one
```

One line, one newline, GNU's bytes — the name the user database holds for the **effective**
user id (`getpwuid (geteuid ())`, `src/whoami.c`):

```console
$ gvnix whoami   # the name the user database holds for the euid
alice
```

The refusals are GNU's messages and GNU's status. An operand is GNU's `extra operand`
complaint through `usage (EXIT_FAILURE)` — status 1, and the `Try` line:

```console
$ gvnix whoami x y   # extra operand: GNU's message, status 1
whoami: extra operand ‘x’
Try 'whoami --help' for more information.
$ echo $?
1
```

GNU names the **first** extra operand, quotes it in the locale's style, and `-`, `--` and
empty operands are the same complaint:

```console
$ gvnix whoami -   # - is an extra operand too
whoami: extra operand ‘-’
$ gvnix whoami -- ""   # so is an empty one after --
whoami: extra operand ''
```

The options are `--help` and `--version` and nothing else — GNU's optstring has no `h` or
`V`, so the short forms are `invalid option` errors, long forms only (the text of
`--help`/`--version` is gvnix's, not GNU's, as in every applet):

```console
$ gvnix whoami -h   # -h: invalid option; --help and --version only
whoami: invalid option -- 'h'
Try 'whoami --help' for more information.
$ echo $?
1
```

An euid the user database does not have is GNU's message on stderr and status 1, nothing
on stdout — the same GNU prints in a container whose uid has no entry:

```console
$ export GVNIX_TEST_IDS="4321 4321 4321 4321"   # the stage's test fakes for the ids
$ gvnix whoami   # an euid with no passwd entry
whoami: cannot find name for user ID 4321
$ echo $?
1
```

`whoami` reads no input, so a plain `whoami` in a pipeline ignores what comes in — like the
shell's:

```console
$ gvnix run 'cat a.txt | whoami'   # the input is ignored; the row is its own
alice
```

## 2. Fields

One row: the effective user's name (spec card §4). The name is the whole line —
`--emit jsonl` answers the record as JSON:

```console
$ gvnix whoami --emit jsonl   # the row as JSON
{"line":"alice"}
```

`lineno` is absent because a `Source` applet writes one line it never counts (§4.2), and the
schema's `lineno` field is still listed (04 §1: the format must answer a request for it) —
which is what `gvnix help whoami --schema` prints:

```console
$ gvnix help whoami --schema   # line, and lineno listed but never present
# gvnix.text@1
#   line             StrOrBytes Free      linux,macos,windows,other-unix one text line without the terminator
#   lineno           U64        Free      linux,macos,windows,other-unix 1-based number of the line in the stream the row was read from: a command's output (tail -n 2 gives 1 and 2)  (absent with these arguments)
```

## 3. Filter, sort, aggregate

There is one row, and its only field is `line`, so SQL has little to say here:

```console
$ gvnix whoami --sql "WHERE line = 'alice'"   # filter the one row
alice
$ gvnix whoami --sql "SELECT count(*) AS n"   # an aggregate over the one row
1
$ gvnix whoami --select line   # project the only field
alice
```

A field this schema does not have is answered before anything runs:

```console
$ gvnix whoami --sql "WHERE user = 'alice'"   # an unknown field: refused before anything runs
whoami: --sql "WHERE user = 'alice'": column 7: unknown field 'user' (fields: line, lineno)
$ echo $?
1
```

## 4. Other formats

```console
$ gvnix whoami --emit csv   # CSV, header and all
line
alice
$ gvnix whoami --emit 'fmt:{line}'   # a template of your own
alice
```

`--emit` takes `text` (the default, GNU's own output), `jsonl`, `ljsonl`, `csv`, `tsv`,
`msgpack`, `cbor`, `bson`, or `fmt:` with a template of field names.

## 5. Route in one pass

```console
$ gvnix whoami --out_Self="line LIKE 'g%'" --port 'Self=fd:3' 3>self.txt   # the row to fd 3, nothing printed
$ cat self.txt
alice
```

The row matched the route and went to descriptor 3; nothing else was printed, and the status
is still 0 — routing a record does not cancel it.

## 6. In pipelines

`whoami` reads no port: as a middle stage it drops its input and emits its own row — the
same as a shell pipeline with GNU `whoami` (the `pipeline` suite pins the shape and the
bytes; unlike `id`, whose live cases compare names-free numeric forms, `whoami`'s only
output is a name, so its cases pin the bytes with the test fakes — see that suite's note):

```console
$ gvnix run 'seq 1 3000000 | whoami | head -n 1'   # its own row, whatever the input
alice
```

With `--pipefail` the pipeline's status is `whoami`'s when it fails (an unknown euid).

## 7. Look before running

```console
$ gvnix explain 'whoami'   # the plan: one Read, no resource
stage 1: whoami
  runs: in process
  input: bytes
  output: rows gvnix.text {line}
  lowering: opaque
actions:
  whoami.read (Read)
authorization: allowed
```

The one action is `whoami.read` (`Read`), whose resource is `None`: asking about this
process asks nothing of any other subject, so there is no resource for a policy to weigh
(04 §3). There is no filter pushdown to ask for (card §4.3): reading one user id *is* the work. A
policy that refuses the class stops the run before any identity is read, with nothing on
stdout and status 126:

```console
$ GVNIX_TEST_POLICY=deny gvnix whoami   # a denied read: nothing, exit 126
whoami: permission denied by policy: whoami.read
$ echo $?
126
```

## 8. Planned, and not here

* An operand naming a user is not offered — GNU `whoami` takes none, and the card's §3 lists
  nothing out of scope. `id -un` is the command that answers other users (applet `id`).
* POSIX's `-` operand convention does not apply: `-` after `--` is an operand like any
  other, and GNU refuses it.
* `--help`/`--version` are long-only, because GNU's optstring has no `h` or `V`:
  `whoami -h` is `invalid option -- 'h'` in the reference (measured, spec card §7).