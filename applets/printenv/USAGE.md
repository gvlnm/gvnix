# `printenv` usage

`gvnix printenv` prints environment variables exactly as GNU `printenv` 9.4 does, and gives them
as rows with two fields, `name` and `value`. The options every command shares (`--sql`,
`--select`, `--emit`, routing, ports, `--explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `printenv`.

The examples show one session's values — the environment of the run, not yours. To reproduce
them, run with that environment:

```sh
env -i LC_ALL=C.UTF-8 TZ=UTC PATH=/usr/bin:/bin HOME=/home/ada SHELL=/bin/bash EDITOR=vi NOVAL= …
```

## 1. As GNU `printenv`

```sh
$ gvnix printenv HOME                       # one name: its value, and nothing else
/home/ada
$ gvnix printenv HOME SHELL                 # several names: in the order you gave them
/home/ada
/bin/bash
$ gvnix printenv NOPE                       # a name that is not set: no output at all,
$ echo $?                                  # and exit 1 — no message on stderr
1
$ gvnix printenv HOME NOPE SHELL            # what it found is still printed
/home/ada
/bin/bash
$ gvnix printenv NOVAL                      # set to nothing: the empty line, exit 0

$ gvnix printenv                            # no name: every variable, NAME=value
EDITOR=vi
HOME=/home/ada
LC_ALL=C.UTF-8
NOVAL=
PATH=/usr/bin:/bin
SHELL=/bin/bash
TZ=UTC
$ gvnix printenv -0                          # -0: the same entries, each ended with NUL
$ gvnix printenv HOME HOME                  # a name twice is a value twice (§7 pitfall 3)
/home/ada
/home/ada
$ gvnix printenv 'HOME=/home/ada'           # an operand with `=` in it is looked up as a name,
$ echo $?                                  # and no name with an `=` in it is ever set: 1
1
$ gvnix printenv HOME --null                # after a name began, `--null` is a name too
/home/ada
$ gvnix printenv -- --null                  # after `--`, everything is a name — including
$ echo $?                                  # this one, which is not set: 1, and no output
1
$ gvnix printenv --bogus                    # a bad *option* is the other exit
printenv: unrecognized option '--bogus'
Try 'printenv --help' for more information.
```

Two exits, and they mean different things: **1** is "a name you gave me is not in the
environment" (silent, after everything it did find was printed); **2** is "that is not an
option". Names are case-sensitive: `FOO` and `foo` are two variables.

`-0`/`--null` is the only flag. Long options may be abbreviated the way glibc abbreviates them
(`--n` is `--null`, `--he` is `--help`); there is no `-h` and no `-V`, as in GNU 9.4.

## 2. Fields

`gvnix help printenv --schema` shows them. Both are in every row of every invocation — no
argument activates one and no argument leaves one out, whether you named variables or not:

| Field | Type | |
|---|---|---|
| `name` | text or bytes | the variable's name, as the environment holds it |
| `value` | text or bytes | its value, as the environment holds it (bytes stay bytes) |

Both are `Free`: the entries are already in the stage's memory, so a query may read either one
without asking for more work (*pushdown*, [../USAGE.md](../USAGE.md) §1). A name or a value
that is not valid UTF-8 is carried as bytes, printed as the bytes they are.

The rows are in the order the run prints them: the order of your operands when you named
variables, and the session environment's own order when you did not — which in gvnix is name
order (GNU prints `environ` as it was laid down; see `NOTES.md`).

## 3. Select, test and reformat

```sh
$ gvnix printenv --emit jsonl HOME EDITOR      # one row per variable, both fields
{"name":"HOME","value":"/home/ada"}
{"name":"EDITOR","value":"vi"}
$ gvnix printenv --emit tsv --select name,value HOME EDITOR  # tab-separated, with a header
name	value
HOME	/home/ada
EDITOR	vi
$ gvnix printenv --select name                  # only the names, in name order
EDITOR
HOME
LC_ALL
NOVAL
PATH
SHELL
TZ
$ gvnix printenv --sql "WHERE name LIKE 'S%'"   # a WHERE on `name`: the rows that pass, as
SHELL=/bin/bash                                # printenv's own text
$ gvnix printenv --sql "WHERE value = ''"       # a WHERE on `value` finds the empty one
NOVAL=
$ gvnix printenv --sql "WHERE name = 'HOME' OR name = 'TZ'" --emit jsonl   # OR: either name
{"name":"HOME","value":"/home/ada"}
{"name":"TZ","value":"UTC"}
$ gvnix printenv --emit 'fmt:{name} -> {value}' HOME   # a template names what it prints
HOME -> /home/ada
$ gvnix printenv NOPE --emit jsonl              # an unset name is no row, and still exit 1
$ echo $?
1
```

A `WHERE` filters the rows; it does not change what is looked up. `printenv HOME NOPE --sql
"WHERE name = 'HOME'"` still exits 1, because `NOPE` was not found, even though the row that
would have failed the predicate is not printed.

## 4. Route

Send the variables that have a value to a file and keep the empty ones on stdout:

```sh
$ gvnix printenv --out_Var="value <> ''" --port 'Var=file:vars.jsonl?format=jsonl'   # the non-empty values to vars.jsonl, the empty stay on stdout
NOVAL=
$ head -n 2 vars.jsonl
{"name":"EDITOR","value":"vi"}
{"name":"HOME","value":"/home/ada"}
```

An unrouted row is not dropped: it goes to stdout, which is why `NOVAL=` is still printed.

## 5. In pipelines

`printenv` reads no input: a stage in the middle of a chain ignores whatever is fed to it and
prints the environment.

```sh
$ gvnix run 'printenv | wc -l'   # the count of the entries
7
$ gvnix run 'printenv | sort -r | head -n 2'   # the entries in reverse order
TZ=UTC
SHELL=/bin/bash
$ gvnix run 'printenv HOME | tr a-z A-Z'   # one value through a command
/HOME/ADA
$ gvnix run 'printenv | cut -f value'          # cut reads printenv's field by name
vi
/home/ada
C.UTF-8

/usr/bin:/bin
/bin/bash
UTC
```

## 6. Look before running

```sh
$ gvnix printenv HOME --explain   # the plan: one Read, no resources
stage 1: printenv HOME --explain
  runs: in process
  input: bytes
  output: rows coreutils.printenv {name, value}
  lowering: opaque
actions:
  printenv.read (Read)
$ gvnix actions printenv                       # one action, no resources, no attributes
{
  "actions": [
    {
      "class": "Read",
      "name": "printenv.read",
      "resources": []
    }
  ],
  "applet": "printenv"
}
```

Reading the environment is the whole of what `printenv` does, so the action list does not
change with the arguments: `printenv`, `printenv HOME` and `printenv -0` ask for the same
`printenv.read`. A policy that denies it prints nothing and exits 126.

## 7. Planned

- macOS, FreeBSD and Windows test runs (future track F7). On Windows a name is looked up
  case-insensitively, as the platform's own environment works (`src/platform/windows.rs`).
