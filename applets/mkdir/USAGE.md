# `mkdir` usage

`gvnix mkdir` makes directories exactly as GNU `mkdir` 9.4 does: same options, same
messages, same exit codes. With `-v` it reports each directory it made as a **row** with
one field, `path`, so the report can be filtered, projected, rerouted or written as JSONL
(the options shared by every command are in [../USAGE.md](../USAGE.md)). Without `-v` it
writes nothing at all.

Every example below was run against the binary; the session runs with `umask 022`, which
decides the mode of a directory made without `-m`.

## 1. As GNU `mkdir`

```sh
$ gvnix mkdir -pv a/b/c                    # -p -v: every component made, in order
mkdir: created directory 'a'
mkdir: created directory 'a/b'
mkdir: created directory 'a/b/c'
$ ls -ld a a/b a/b/c | cut -c1-10
drwxr-xr-x
drwxr-xr-x
drwxr-xr-x
```

`-p` makes the missing components and does not complain about the ones that exist; the
parents keep the default mode (`a=rwx - umask`, with the owner's write and execute bits
forced on), and only the last component takes `-m`:

```sh
$ gvnix mkdir -m 700 x; ls -ld x | cut -c1-10   # -m sets the mode: 700
drwx------
$ gvnix mkdir -m 'u=rwx,go=' perm; ls -ld perm | cut -c1-10   # symbolic modes, as chmod takes them
drwx------
$ gvnix mkdir -p -m 700 M/N/O; ls -ld M M/N M/N/O | cut -c1-10   # -p: only the last gets -m
drwxr-xr-x
drwxr-xr-x
drwx------
```

The mode is the one `chmod` takes: octal (`700`, `2755`, `0`) or symbolic
(`u=rwx,go=`, `a+r`, `+t`). A bad one stops the run before any directory is made, and
there is no "Try 'mkdir --help'" line after it (as GNU):

```sh
$ gvnix mkdir -m bogus d; echo rc=$?       # a bad mode stops the run at once
mkdir: invalid mode ‘bogus’
rc=1
```

Existing names are errors — except with `-p`, where an existing *directory* is simply
accepted, silently:

```sh
$ gvnix mkdir a; echo rc=$?                # an existing name is an error
mkdir: cannot create directory ‘a’: File exists
rc=1
$ gvnix mkdir -p a; echo rc=$?             # -p accepts an existing directory
rc=0
$ touch f
$ gvnix mkdir -p f/g; echo rc=$?          # a file in the ancestor path is still an error
mkdir: cannot create directory ‘f’: Not a directory
rc=1
```

Names are bytes: spaces, quotes and control characters are allowed and are quoted the way
GNU quotes them (`'…'`, `"…"` when the name holds a `'`, `$'\n'` for control bytes):

```sh
$ gvnix mkdir -v "sp ace" "we'ird"         # names are bytes, quoted as GNU quotes them
mkdir: created directory 'sp ace'
mkdir: created directory "we'ird"
```

Options may follow operands (GNU's option string has no leading `+`), long options may be
abbreviated as long as the prefix is unambiguous, and `--` ends the options:

```sh
$ gvnix mkdir o1 -v                        # options may follow operands
mkdir: created directory 'o1'
$ gvnix mkdir --paren --verb q1/q2         # an unambiguous abbreviation is accepted
mkdir: created directory 'q1'
mkdir: created directory 'q1/q2'
$ gvnix mkdir -- -p                   # a directory called `-p`
```

Usage errors exit 1 with GNU's text:

```sh
$ gvnix mkdir                              # missing operand: GNU's text, exit 1
mkdir: missing operand
Try 'mkdir --help' for more information.
$ gvnix mkdir -x                           # an invalid option: GNU's text
mkdir: invalid option -- 'x'
Try 'mkdir --help' for more information.
```

`-Z` and `--context` (SELinux/SMACK labels) are listed in `--help` but not implemented:
they are refused rather than half-done.

| Option | Meaning |
|---|---|
| `-p`, `--parents` | no error if the directory exists; make the missing components, whose modes are not affected by `-m` |
| `-m`, `--mode=MODE` | the mode of the directory made, as `chmod` takes it (symbolic or octal), instead of `a=rwx - umask` |
| `-v`, `--verbose` | report every directory made (one row each) |
| `-Z`, `--context[=CTX]` | refused: "option '-Z' is not supported by gvnix yet" |
| `--help`, `--version` | gvnix's own help and version text |

## 2. Fields

`gvnix help mkdir --schema -v` shows what `-v` computes; without `-v` nothing is computed:

```text
$ gvnix help mkdir --schema -v
coreutils.mkdir@1
  path             Path       Free      linux,macos,windows,other-unix created directory
```

| Field | Type | Cost | When |
|---|---|---|---|
| `path` | `Path` | Free | with `-v`: one row per directory made, in the order it was made, spelled as the operand spelled it |

A row's `path` is the path as the command line named it (`a`, then `a/b`, then `a/b/c`
for `-p a/b/c`; `a//b` stays `a//b`), which is what GNU's `-v` line prints.

## 3. gvnix options on those fields

`--emit jsonl` turns the `-v` report into rows:

```sh
$ gvnix mkdir -pv j1/j2 --emit jsonl       # the -v report as JSONL rows
{"path":"j1"}
{"path":"j1/j2"}
```

`--sql` filters them; the directories are made either way, because the effect happens in
the stage and the query runs after it:

```sh
$ gvnix mkdir -pv k1/k2 --sql "WHERE path = 'k1/k2'" --emit jsonl   # WHERE picks rows; creation happens anyway
{"path":"k1/k2"}
$ gvnix mkdir -pv a/b/c --sql "SELECT path, length(path) AS n ORDER BY n DESC LIMIT 2" --emit jsonl   # SELECT with a computed column
{"path":"a/b/c","n":5}
{"path":"a/b"}
```

Without `-v` there is no field to read, so a query that names `path` is refused before
anything runs:

```sh
$ gvnix mkdir -p a/b --sql "WHERE path = 'a'"   # without -v no field: refused before running
mkdir: --sql "WHERE path = 'a'": column 7: field 'path' is not computed by mkdir with these arguments
```

Routing splits the report between ports, and an error can be sent to a port of its own by
its errno instead of being printed (the record carries `errno` and `code`):

```sh
$ gvnix mkdir -pv n1/n2 --out_Big="path = 'n1/n2'" --port 'Big=file:big.txt'   # rows routed by path; the rest prints
mkdir: created directory 'n1'
$ cat big.txt
mkdir: created directory 'n1/n2'
$ gvnix mkdir nope/x --err_Missing="errno = 'ENOENT'" --port 'Missing=file:miss.txt'; echo rc=$?   # the error routed by its errno
rc=1
$ cat miss.txt
mkdir: cannot create directory ‘nope/x’: No such file or directory
```

## 4. In pipelines

`mkdir` reads no input: in `gvnix run` it drops whatever the stage before it wrote and,
with `-v`, feeds its own report to the next stage.

```sh
$ gvnix run 'cat list.txt | mkdir -v m1 | cat'   # mkdir drops its input; -v feeds the next stage
mkdir: created directory 'm1'
$ gvnix run 'mkdir -pv z1/z2/z3 | head -n 1'   # head leaves: the rest is never announced
mkdir: created directory 'z1'
```

The second is the point of `Flow::Stop`: the report stops being written as soon as the
next stage has gone. A failing `mkdir` in the middle of a pipeline gives its own status
with `GVNIX_PIPEFAIL=1` (see [../USAGE.md](../USAGE.md#7-pipelines)).

## 5. Look before running

```sh
$ gvnix explain 'mkdir -pv a/b'            # the plan: one Write resource
stage 1: mkdir -pv a/b
  runs: in process
  input: bytes
  output: rows coreutils.mkdir {path}
  lowering: opaque
actions:
  mkdir.create (Write) a/b
$ gvnix actions mkdir -p -m 700 a b        # mode and parents are attributes of the run
{
  "actions": [
    {
      "attrs": { "mode": "700", "parents": true },
      "class": "Write",
      "name": "mkdir.create",
      "resources": [ { "path": "a" }, { "path": "b" } ]
    }
  ],
  "applet": "mkdir"
}
```

Every operand is a `Write` resource of `mkdir.create`, with the `parents` and `mode`
attributes of the run, so a policy decides before anything touches the disk:

```sh
$ GVNIX_TEST_POLICY=deny gvnix mkdir -p a/b/c; echo rc=$?   # denied: nothing made, status 126
mkdir: permission denied by policy: mkdir.create on a/b/c
rc=126          # denied at the policy check; no directory was made
```

## 6. Planned

- `-Z` / `--context` (SELinux/SMACK): refused today; they need a security-label API the
  core does not have.
- `-m` on Windows: the platform has no POSIX mode bits; see NOTES.md.
- `mkdir -p` of a path longer than `PATH_MAX` (about 4090 characters from the working
  directory): GNU `chdir`s into each ancestor, so it always creates one component at a
  time; we hand the whole path to `mkdir(2)` and get `File name too long` part-way. Needs
  a directory-handle API in the core — see `CONTRACT_REQUEST.md` and NOTES.md.
