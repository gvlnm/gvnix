# `rmdir` usage

`gvnix rmdir` removes empty directories exactly as GNU `rmdir` 9.4 does: same options, same
messages, same exit codes. With `-v` it reports each directory it removed as a **row** with
one field, `path`, so the report can be filtered, projected, rerouted or written as JSONL
(the options shared by every command are in [../USAGE.md](../USAGE.md)). Without `-v` it
writes nothing at all.

`rmdir` only removes a directory that is empty, and never follows a symlink — with or
without `-p`. Every example below was run against the binary.

## 1. As GNU `rmdir`

```sh
$ gvnix rmdir -pv a/b/c                    # -pv: the operand, then each empty ancestor
rmdir: removing directory, 'a/b/c'
rmdir: removing directory, 'a/b'
rmdir: removing directory, 'a'
```

`-p` removes each operand and then its ancestors, stopping at the first directory that is
not empty — that one is left, and so are its own ancestors:

```sh
$ mkdir -p a/b/c; touch a/b/f
$ gvnix rmdir -pv a/b/c                    # stops at the first directory that is not empty
rmdir: removing directory, 'a/b/c'
rmdir: removing directory, 'a/b'
rmdir: failed to remove directory 'a/b': Directory not empty
rc=1                       # `a` is never tried, and is still there
```

A non-empty directory is an error, and so is anything that is not a directory:

```sh
$ gvnix rmdir ne; echo rc=$?               # a non-empty directory is an error
rmdir: failed to remove 'ne': Directory not empty
rc=1
$ gvnix rmdir f; echo rc=$?          # f is a regular file
rmdir: failed to remove 'f': Not a directory
rc=1
$ gvnix rmdir nope; echo rc=$?             # a missing directory: GNU's message
rmdir: failed to remove 'nope': No such file or directory
rc=1
```

`--ignore-fail-on-non-empty` keeps quiet about directories that are not empty and leaves
them (and, with `-p`, their ancestors) in place:

```sh
$ gvnix rmdir --ignore-fail-on-non-empty -v ne; echo rc=$?   # quiet about a non-empty directory
rmdir: removing directory, 'ne'
rc=0                       # ne is still there, and nothing is reported as an error
```

A trailing separator is accepted, and a symlink is never followed: `rmdir lnk` says `Not a
directory`, but `rmdir lnk/` says `Symbolic link not followed` and leaves the target alone:

```sh
$ gvnix rmdir ts/; echo rc=$?        # an empty directory with a trailing slash
rc=0
$ ln -s tgt lnk
$ gvnix rmdir lnk; echo rc=$?              # a symlink is not a directory
rmdir: failed to remove 'lnk': Not a directory
rc=1
$ gvnix rmdir lnk/; echo rc=$?             # `lnk/` names the link: never followed
rmdir: failed to remove 'lnk/': Symbolic link not followed
rc=1
```

Names are bytes: spaces, quotes and control characters are allowed and are quoted the way
GNU quotes them (`'…'`, `"…"` when the name holds a `'`):

```sh
$ gvnix rmdir -v "sp ace" "we'ird"         # names are bytes, quoted as GNU quotes them
rmdir: removing directory, 'sp ace'
rmdir: removing directory, "we'ird"
```

Options may follow operands, long options may be abbreviated as long as the prefix is
unambiguous, and `--` ends the options:

```sh
$ gvnix rmdir o1 -v                        # options may follow the operands
rmdir: removing directory, 'o1'
$ gvnix rmdir --paren --verb q1/q2         # an unambiguous abbreviation is accepted
rmdir: removing directory, 'q1/q2'
rmdir: removing directory, 'q1'
$ gvnix rmdir -- -p                   # a directory called `-p`
```

Usage errors exit 1 with GNU's text:

```sh
$ gvnix rmdir                             # missing operand: GNU's text, exit 1
rmdir: missing operand
Try 'rmdir --help' for more information.
$ gvnix rmdir -x                          # an invalid option: GNU's text
rmdir: invalid option -- 'x'
Try 'rmdir --help' for more information.
$ gvnix rmdir --v                         # an ambiguous abbreviation: GNU's error
rmdir: option '--v' is ambiguous; possibilities: '--verbose' '--version'
Try 'rmdir --help' for more information.
```

| Option | Meaning |
|---|---|
| `-p`, `--parents` | remove each operand's ancestors too, stopping at the first that is not empty |
| `-v`, `--verbose` | report every directory removed (one row each) |
| `--ignore-fail-on-non-empty` | do not complain about directories that are not empty; leave them and their `-p` ancestors in place |
| `--help`, `--version` | gvnix's own help and version text |

## 2. Fields

With `-v`, `rmdir` computes one field, `path` (`coreutils.rmdir@1`); `gvnix help rmdir
--schema -v` shows it. Without `-v` nothing is computed, so a query that names `path` is
refused before anything runs.

| Field | Type | Cost | When |
|---|---|---|---|
| `path` | `Path` | Free | with `-v`: one row per directory removed, the operand first, then each `-p` parent, spelled as the operand spelled it |

## 3. gvnix options on those fields

`--emit jsonl` turns the `-v` report into rows:

```sh
$ gvnix rmdir -pv a/b/c --emit jsonl      # the -v report as JSONL rows
{"path":"a/b/c"}
{"path":"a/b"}
{"path":"a"}
```

`--sql` filters them; the directories are removed either way, because the effect happens in
the stage and the query runs after it (rmdir declares no pushdown, card §4.3):

```sh
$ gvnix rmdir -pv a/b/c --sql "WHERE path = 'a/b'" --emit jsonl   # WHERE picks rows; removal happens anyway
{"path":"a/b"}
$ gvnix rmdir -pv a/b/c --sql "SELECT path, length(path) AS n ORDER BY n DESC LIMIT 2" --emit jsonl   # SELECT with a computed column
{"path":"a/b/c","n":5}
{"path":"a/b","n":3}
```

Without `-v` there is no field to read, so a query that names `path` is refused before
anything runs:

```sh
$ gvnix rmdir -p a/b --sql "WHERE path = 'a'"   # without -v no field is computed: refused
rmdir: --sql "WHERE path = 'a'": column 7: field 'path' is not computed by rmdir with these arguments
```

Routing splits the report between ports, and an error can be sent to a port of its own by
its errno instead of being printed (the record carries `errno` and `code`):

```sh
$ gvnix rmdir -pv n1/n2 --out_Big="path = 'n1/n2'" --port 'Big=file:big.txt'   # rows routed by path; the rest prints
rmdir: removing directory, 'n1'
$ cat big.txt
rmdir: removing directory, 'n1/n2'
$ gvnix rmdir nope/x --err_Missing="errno = 'ENOENT'" --port 'Missing=file:miss.txt'; echo rc=$?   # the error routed by its errno
rc=1
$ cat miss.txt
rmdir: failed to remove 'nope/x': No such file or directory
```

## 4. In pipelines

`rmdir` reads no input: in `gvnix run` it drops whatever the stage before it wrote and,
with `-v`, feeds its own report to the next stage.

```sh
$ gvnix run 'rmdir -v e1 | cat'            # with -v the report feeds the next stage
rmdir: removing directory, 'e1'
$ gvnix run 'rmdir -pv z1/z2/z3 | head -n 1'   # head leaves: the walk stops announcing
rmdir: removing directory, 'z1/z2/z3'
```

The second is the point of `Flow::Stop`: the report stops being written as soon as the next
stage has gone, so the rest of the walk is never announced. A failing `rmdir` in the middle
of a pipeline gives its own status with `GVNIX_PIPEFAIL=1` (see
[../USAGE.md](../USAGE.md#7-pipelines)).

## 5. Look before running

```sh
$ gvnix explain 'rmdir -pv a/b'            # the plan: Delete for operand and parents
stage 1: rmdir -pv a/b
  runs: in process
  input: bytes
  output: rows coreutils.rmdir {path}
  lowering: opaque
actions:
  rmdir.delete (Delete) a/b, a
$ gvnix actions rmdir -p a/b/c             # every parent is a Delete resource
{
  "actions": [
    {
      "attrs": { "parents": true },
      "class": "Delete",
      "name": "rmdir.delete",
      "resources": [ { "path": "a/b/c" }, { "path": "a/b" }, { "path": "a" } ]
    }
  ],
  "applet": "rmdir"
}
```

Every operand — and with `-p`, every parent — is a `Delete` resource of `rmdir.delete`,
with the `parents` attribute of the run, so a policy decides before anything touches the
disk:

```sh
$ GVNIX_TEST_POLICY=deny gvnix rmdir -p a/b/c; echo rc=$?   # denied: nothing removed, status 126
rmdir: permission denied by policy: rmdir.delete on a/b/c, a/b, a
rc=126          # denied at the policy check; no directory was removed
```

## 6. Planned

Nothing is refused: every in-scope option (`-p`, `-v`, `--ignore-fail-on-non-empty`) is
implemented. The card's benchmark — rmdir of 1000 empty directories — is measured by hand
in `benches/bench.yaml` (the harness mounts corpora read-only, so a row cannot create its
own 1000 directories); the in-harness row is an operand-scan tripwire.