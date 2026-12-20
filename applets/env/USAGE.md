# `env` usage

`gvnix env` prints the environment, or runs a command in a modified one, exactly as GNU
`env` 9.4 does — and the environment it prints is a stream of typed rows you can filter,
sort, count and route. The options every command shares (`--sql`, `--select`, `--emit`,
routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows
them on `env`. Every example below was run; the output shown is the output it produced.

## 1. As GNU `env`

```sh
gvnix env                          # the environment this stage was given
gvnix env -i                       # an empty one
gvnix env -                        # the same: a mere - implies -i, as GNU's usage line says
gvnix env A=1 B=2                  # the environment with A and B set
gvnix env -i A=1 B=2               # only A and B
gvnix env -i -u A A=1 B=2          # -u removes a variable; options are read before the operands,
                                  #   so -u runs first and A=1 still prints
gvnix env -i -0 A=1 B=2            # NUL between the entries instead of newline
gvnix env -i A=1 printenv A        # → 1      (printenv is an external command here)
gvnix env -i cat                   # a command reads the stage's input
gvnix env -i sh -c 'echo hi; exit 3'   # → hi, and the exit status is the command's: 3
gvnix env -C /tmp pwd              # → /tmp   (-C changes the directory before the command runs)
gvnix env -C d ls                  #   …and for a gvnix applet too: this lists d
gvnix env -u A=B true              # env: cannot unset ‘A=B’: Invalid argument (125); with -i,
                                  #   the unsets are not attempted at all, as GNU 9.4's are not
gvnix env -S 'echo a b'            # → a b    (-S splits one argument into several)
gvnix env -S 'A=1 printenv A'      # → 1      (-S words are arguments again: options too)
gvnix env -i -S '-i true'          # the -S word -i is taken as the option, true as the command
```

The order of the printed entries is the order `env.c`'s `putenv` leaves them in: a name that
already exists is replaced where it stands, a new name goes to the end.
```sh
gvnix env -i A=1 A=2          # → A=2, once
gvnix env -i A=1 Z=2 B=3      # → A=1, Z=2, B=3 — the order given, not a sorted order
```

`-S` splits the way `env.c` does, which is not quite the way a shell does: `\_` is a space,
`\` followed by a space is an error, `#` at the start of a word ends the whole string, and
`${VAR}` is expanded from the environment the stage was given (never `$VAR`, never
`${VAR:-default}`). An unset `${VAR}` adds nothing, not even an empty argument.

Exit statuses are GNU's: `125` when `env` itself fails (including every argument error and a
write that fails, `env > /dev/full`), `126` when a command was found but could not be run,
`127` when it was not found — with
GNU's extra line when the name holds a space, because that is what a `#!` line with its
arguments as one string looks like:

```sh
$ gvnix env -i nosuchxyz   # not found: GNU's message, status 127
env: ‘nosuchxyz’: No such file or directory
$ gvnix env -i 'no such'   # a name with a space: the shebang-shaped hint too
env: ‘no such’: No such file or directory
env: use -[v]S to pass options in shebang lines
```

Not supported yet, refused with a message: `-v`/`--debug`, `--block-signal`,
`--default-signal`, `--ignore-signal`, `--list-signal-handling`. GNU 9.4 has no `-a`,
`--argv0`, `-f` or `--file` at all, so those are `invalid option` as they are for GNU.

A `COMMAND` whose name is a gvnix applet runs that applet whatever `PATH` says, as a shell runs
its builtins — `env PATH= echo hi` prints `hi` where GNU answers 127. A name with a `/` in it
is always the file (`docs/applets/env.md` §2, NOTES.md).

## 2. Fields

`gvnix help env --schema` shows them; with no `COMMAND` the stage produces `line`, the
`NAME=VALUE` of one entry, and nothing else.

| Field | Type | |
|---|---|---|
| `line` | text or bytes | one `NAME=VALUE` entry, without its terminator |
| `lineno` | u64 | not present: the entries of an environment are not the lines of any input |

With a `COMMAND` the stage has no rows of its own — it hands through whatever the command
writes — so `gvnix describe env -i true` reports `output: Bytes`.

```sh
$ gvnix env -i A=1 B=2 --emit jsonl   # each entry as one JSON record
{"line":"A=1"}
{"line":"B=2"}
```

## 3. Filter, sort, count

`line` is a field like any other, so `env | grep '^A='` and `env | sort` become queries.

```sh
$ gvnix env -i A=1 AB=2 B=3 --sql "WHERE line LIKE 'A%'"   # filter the entries by name
A=1
AB=2

$ gvnix env -i C=3 A=1 B=2 --sql "ORDER BY line LIMIT 2"   # ORDER BY: the entries sorted
A=1
B=2

$ gvnix env -i A=1 AB=2 B=3 --sql "SELECT COUNT(*) AS n WHERE line LIKE 'A%'"   # aggregate: how many match
2

$ gvnix env -i A=1 B=2 --select 'line AS entry' --emit jsonl   # rename the field inside the records
{"entry":"A=1"}
{"entry":"B=2"}
```

The text stays GNU's (`NAME=VALUE`, one per line) unless you ask for another format;
`--sql "WHERE …"` keeps it. `-0` is a text separator, so the rows are the same with and
without it.

## 4. Route in one pass

```sh
$ gvnix env -i A=1 B=2 --out_X="line = 'A=1'" --port X=file:env.txt   # the matching entry to env.txt, the rest to stdout
B=2                                     # stdout: everything the route did not take
$ cat env.txt
A=1

$ gvnix env -i nosuchxyz --err_E="errno = 'ENOENT'" --port E=file:err.txt   # the failure as a record
$ cat err.txt
env: ‘nosuchxyz’: No such file or directory
```

An error record carries the `errno` of what failed, so a route can pick on it. The exit
status is still `127`.

## 5. In a pipeline

`env` reads no input of its own, so it drops what comes to it, exactly as `/usr/bin/env`
does in a shell pipeline. A `COMMAND` is the exception: it gets the stage's input and its
output goes downstream.

```sh
$ gvnix run 'seq 1 3 | env -i cat'   # the command reads what the stage takes in
1
2
3

$ gvnix run 'env -i A=1 AB=2 B=3 | grep -c A | cat'   # the entries downstream through grep
2
```

A `COMMAND` whose name is a gvnix applet (`cat`, `echo`, `seq`, `grep`, …) runs inside the
stage rather than as a new process, so nothing is forked and the pipeline's edges are
unchanged. A name no applet has — `printenv`, `sh`, a path — is run as an external process.

## 6. `env` and gvnix option names

A `COMMAND`'s arguments are read by the core first: `gvnix env ls --sql "WHERE …"` applies
that query to `env`, where GNU would pass `--sql` to `ls`. Say what you mean either way —
put the query on the stage that should get it, or keep the argument inside one token, which
the core leaves alone:

```sh
$ gvnix env -S 'echo a --sql b'   # -S keeps the words: --sql goes to the command, not the core
a --sql b
$ gvnix run 'env -i seq 1 3 | grep -c .'    # or filter in the stage after it
3
```

The shared page explains the marker form (`--gvnix`) and the names the core owns:
[../USAGE.md](../USAGE.md#10-when-a-gvnix-option-name-clashes).

## 7. Planned

* `-v`/`--debug` (the step-by-step trace), and the four signal options, once the core can
  carry a signal mask into a child (`docs/applets/env.md` §3).
* `-f`/`--file` and `-a`/`--argv0`: not GNU 9.4's; they would be a documented gvnix extension
  and need a line in the spec card first.
* A message that holds a non-UTF-8 byte — `env -S '\\<byte>'` prints GNU's byte, this prints
  U+FFFD (`CONTRACT_REQUEST.md` 4, the one request api-0.62 left open).
* Plan delegation for a nested applet: `env -i ls --emit jsonl` answers with ls's text as
  `env`'s rows, because the stage was planned as `env`'s text (NOTES.md, "`env -i ls --emit
  jsonl` gives ls's *text* as this stage's rows").
