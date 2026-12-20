# `logname` usage

Source: docs/applets/logname.md (spec card) — the behaviour is settled there, not here.

`gvnix logname` prints the user's *login* name exactly as GNU `logname` 9.4 does, and
reports it as a row you can filter, reformat and route. The options every command shares
(`--sql`, `--select`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `logname`. Everything below was run
against the host's real audit login uid (uid 1000, user `alice`); the output shown is the
output it produced.

## 1. As GNU `logname`

```sh
gvnix logname            # the login user's name, one line
gvnix logname --help     # this applet's options
gvnix logname --version  # gvnix's version of the applet
gvnix logname x          # refused: an operand, as GNU refuses one
```

One line, one newline, GNU's bytes — the name the user database holds for the **login**
user id (`/proc/self/loginuid`, the audit login uid glibc's `getlogin` reads, spec card
§6):

```console
$ gvnix logname   # the name the user database holds for the login uid
alice
```

The refusals are GNU's messages and GNU's status. An operand is GNU's `extra operand`
complaint through `usage (EXIT_FAILURE)` — status 1, and the `Try` line:

```console
$ gvnix logname x y   # extra operand: GNU's message, status 1
logname: extra operand ‘x’
Try 'logname --help' for more information.
$ echo $?
1
```

GNU names the **first** extra operand, quotes it in the locale's style, and `-`, `--` and
empty operands are the same complaint:

```console
$ gvnix logname -   # - is an extra operand too
logname: extra operand ‘-’
$ gvnix logname -- ""   # so is an empty one after --
logname: extra operand ''
```

The options are `--help` and `--version` and nothing else — GNU's option table has no `h`
or `V`, so the short forms are `invalid option` errors, long forms only (the text of
`--help`/`--version` is gvnix's, not GNU's, as in every applet):

```console
$ gvnix logname -h   # -h: invalid option; --help and --version only
logname: invalid option -- 'h'
Try 'logname --help' for more information.
$ echo $?
1
```

No login name — the login uid unset (a process not started by a login) or one the user
database has no entry for — is GNU's message on stderr and status 1, nothing on stdout.
The stage's test fakes reach the login uid, so the container's own state (where it is
unset) is not what these examples show:

```console
$ export GVNIX_TEST_LOGINUID="4321"        # a uid with no passwd entry
$ gvnix logname   # no passwd entry: no login name
logname: no login name
$ echo $?
1
$ export GVNIX_TEST_LOGINUID="unset"       # the login uid is unset
$ gvnix logname   # unset uid: the same message
logname: no login name
$ echo $?
1
```

`logname` reads no input, so a plain `logname` in a pipeline ignores what comes in —
like the shell's:

```console
$ gvnix run 'cat a.txt | logname'   # the input is ignored; the row is its own
alice
```

## 2. Fields

One row: the login user's name (spec card §4). The name is the whole line —
`--emit jsonl` answers the record as JSON:

```console
$ gvnix logname --emit jsonl   # the row as JSON
{"line":"alice"}
```

`lineno` is absent because a `Source` applet writes one line it never counts (§4.2), and
the schema's `lineno` field is still listed (04 §1: the format must answer a request for
it) — which is what `gvnix help logname --schema` prints:

```console
$ gvnix help logname --schema   # line, and lineno listed but never present
# gvnix.text@1
#   line             StrOrBytes Free      linux,macos,windows,other-unix one text line without the terminator
#   lineno           U64        Free      linux,macos,windows,other-unix 1-based number of the line in the stream the row was read from: a command's output (tail -n 2 gives 1 and 2)  (absent with these arguments)
```

## 3. Filter, sort, aggregate

There is one row, and its only field is `line`, so SQL has little to say here:

```console
$ gvnix logname --sql "WHERE line = 'alice'"   # filter the one row
alice
$ gvnix logname --sql "SELECT count(*) AS n"   # an aggregate over the one row
1
$ gvnix logname --select line   # project the only field
alice
```

A field this schema does not have is answered before anything runs:

```console
$ gvnix logname --sql "WHERE user = 'alice'"   # an unknown field: refused before anything runs
logname: --sql "WHERE user = 'alice'": column 7: unknown field 'user' (fields: line, lineno)
$ echo $?
1
```

## 4. Other formats

```console
$ gvnix logname --emit csv   # CSV, header and all
line
alice
$ gvnix logname --emit 'fmt:{line}'   # a template of your own
alice
```

`--emit` takes `text` (the default, GNU's own output), `jsonl`, `ljsonl`, `csv`, `tsv`,
`msgpack`, `cbor`, `bson`, or `fmt:` with a template of field names.

## 5. Route in one pass

```console
$ gvnix logname --out_Self="line LIKE 'g%'" --port 'Self=fd:3' 3>self.txt   # the row to fd 3, nothing printed
$ cat self.txt
alice
```

The row matched the route and went to descriptor 3; nothing else was printed, and the
status is still 0 — routing a record does not cancel it.

## 6. In pipelines

`logname` reads no port: as a middle stage it drops its input and emits its own row — the
same as a shell pipeline with GNU `logname` (the `pipeline` suite pins the shape and the
bytes; `logname`'s only output is a name, so its cases pin the bytes with the test fakes —
see that suite's note):

```console
$ gvnix run 'seq 1 3000000 | logname | head -n 1'   # its own row, whatever the input
alice
```

With `--pipefail` the pipeline's status is `logname`'s when it fails (no login name):

```console
$ gvnix run --pipefail 'logname | cat - nope | cat'   # pipefail: the failing stage is the status
alice
cat: nope: No such file or directory
$ echo $?
1
```

## 7. Look before running

```console
$ gvnix explain 'logname'   # the plan: one Read, no resource
stage 1: logname
  runs: in process
  input: bytes
  output: rows gvnix.text {line}
  lowering: opaque
actions:
  logname.read (Read) 
```

The one action is `logname.read` (`Read`), whose resource is `None`: asking about this
process's own login asks nothing of any other subject, so there is no resource for a
policy to weigh (04 §3). There is no filter pushdown to ask for (card §4.3): reading one
audit uid *is* the work. A policy that refuses the class stops the run before any
identity is read, with nothing on stdout and status 126:

```console
$ GVNIX_TEST_POLICY=deny gvnix logname   # a denied read: nothing, exit 126
logname: permission denied by policy: logname.read
$ echo $?
126
```

## 8. Planned, and not here

* An operand naming a user is not offered — GNU `logname` takes none, and the card's §3
  lists nothing out of scope. `whoami` names the *effective* user; neither answers other
  users (applet `id -un` does, for the effective one).
* POSIX's `-` operand convention does not apply: `-` after `--` is an operand like any
  other, and GNU refuses it.
* `--help`/`--version` are long-only, because GNU's option table has no `h` or `V`:
  `logname -h` is `invalid option -- 'h'` in the reference (measured, spec card §7).