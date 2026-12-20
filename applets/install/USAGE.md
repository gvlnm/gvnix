# `install` usage

`gvnix install` copies files and makes directories exactly as GNU `install` 9.4 does:
same options, same messages, same exit codes. With `-v` (or `--debug`) it reports every
file and directory it dealt with as a **row** with three fields, `source`, `dest` and
`action`, so the report can be filtered, projected, rerouted or written as JSONL (the
options shared by every command are in [../USAGE.md](../USAGE.md)); without `-v` it
writes nothing at all.

Every example below was run against the binary; the sessions run with `umask 022`, which
does not decide the mode of an installed file (see below) but does decide the mode of a
directory made without `-m` only on the `-d` path's ancestors.

## 1. As GNU `install`

The first thing that surprises people: the source's mode is never inherited, and the
umask is not applied either — a new destination is `0755` (GNU's `root_perm`):

```sh
$ printf 'A\n' > a; chmod 600 a
$ gvnix install a b; ls -l b | cut -c1-10   # no -m: the new file is 0755, not the source's
-rwxr-xr-x
$ gvnix install -m 640 a c; ls -l c | cut -c1-10   # -m 640: owner rw, group r, others none
-rw-r-----
$ gvnix install -m 'u=rw,go=r' a d; ls -l d | cut -c1-10   # -m takes chmod's symbolic form too
-rw-r--r--
```

`-m` takes the mode `chmod` takes: octal (`640`, `4755`, `0`) or symbolic (`u=rw,go=r`,
`a+r`, `+t`). A bad one stops the run before anything is copied, and there is no
"Try 'install --help'" line after it (as GNU):

```sh
$ gvnix install -m 999 a e; echo rc=$?   # a bad mode stops the run before any copy
install: invalid mode ‘999’
rc=1
```

Directories: `-d` makes each operand as a directory (both `0755`), `-D` makes the
leading directories of the destination, `-t` names the target directory:

```sh
$ gvnix install -d dir1 dir2; ls -ld dir1 dir2 | cut -c1-10   # -d: each operand made a directory

drwxr-xr-x
drwxr-xr-x
$ gvnix install -D a deep/dir/f; ls -ld deep/dir | cut -c1-10   # -D: makes the leading dirs too

drwxr-xr-x
$ gvnix install -d dir; gvnix install -t dir a g; ls -l dir | cut -c1-10   # -t: destination is a directory; a and g are both sources
total 8
-rwxr-xr-x
-rwxr-xr-x
```

`-d` on an existing directory resets it to the effective mode; on an existing file it
refuses with GNU's locale-quoted text:

```sh
$ printf 'x\n' > exfile
$ gvnix install -d exfile; echo rc=$?   # -d on an existing file refuses, rc=1
install: cannot create directory ‘exfile’: File exists
rc=1
```

Backups: `-b` (or `--backup=METHOD`) renames an existing destination out of the way
before the copy. The method is `simple` (`f~`), `numbered` (`f.~1~`, `f.~2~`, …),
`existing` (numbered when `f.~1~` is already there, simple otherwise), `never`/`off`/
`none` (nothing) or `t`; `-S`/`--suffix` replaces the `~`:

```sh
$ printf 'OLD\n' > f
$ gvnix install -v -b a f   # -b: old destination kept as f~
'a' -> 'f' (backup: 'f~')
$ cat f~
OLD
$ printf 'OLD\n' > f
$ gvnix install -v --backup=numbered a f   # numbered: f.~1~, f.~2~, ...
'a' -> 'f' (backup: 'f.~1~')
$ gvnix install -v --backup=numbered a f   # again: f.~2~, the old one kept
'a' -> 'f' (backup: 'f.~2~')
$ ls f.~1~ f.~2~
f.~1~  f.~2~
$ printf 'OLD\n' > h
$ gvnix install -v -S .bak --backup a h; ls h.bak   # -S replaces the ~ suffix
'a' -> 'h' (backup: 'h.bak')
h.bak
```

`-S` alone selects no method (no backup is made), and `--backup` needs its `=`; a method
name it does not know is refused with GNU's block of text. `$SIMPLE_BACKUP_SUFFIX`
supplies the suffix when `--suffix` is absent.

`-C` skips a destination that is already identical (contents, mode, owner); `-p` keeps
the source's timestamps; `-u` and `-x` are **not** GNU `install` options and are refused
with GNU's getopt text:

```sh
$ printf 'A\n' > i; chmod 755 i
$ gvnix install -C a i; echo rc=$?      # identical: nothing written, time untouched
rc=0
$ gvnix install -p a j; ls -l --full-time j | cut -c1-10   # -p: keeps the source's times
-rwxr-xr-x
$ gvnix install -u a k; echo rc=$?   # -u is not a GNU install option: refused
install: invalid option -- 'u'
Try 'install --help' for more information.
rc=1
```

`-v` reports what it did. Over an existing destination the old file is removed first —
the line says so (GNU unlinks before opening, `src/install.c`):

```sh
$ printf 'A\n' > l
$ gvnix install -v a l   # over an existing file: removed line, then the copy
removed 'l'
'a' -> 'l'
$ gvnix install -v a fresh; echo rc=$?   # a new destination: just the copy pair
'a' -> 'fresh'
rc=0
```

`-T` treats the destination as an ordinary file (never a directory); `-t` and `-T`
together, `-C` with `-p` or `-s`, and `-d` with `-t` are refused:

```sh
$ gvnix install -T -t x a m; echo rc=$?   # -T with -t: refused
install: cannot combine --target-directory (-t) and --no-target-directory (-T)
rc=1
$ gvnix install -C -p a n; echo rc=$?   # -C with -p: mutually exclusive
install: options --compare (-C) and --preserve-timestamps are mutually exclusive
Try 'install --help' for more information.
rc=1
```

`-s` runs the strip program (binutils' `strip`, or `--strip-program=PROG`) on the
installed file; if the program cannot be run or exits nonzero, the installed file is
removed and the run fails:

```sh
$ cp /bin/true elf
$ gvnix install -s elf o; echo rc=$?    # strip accepts an ELF file: installs, stripped
rc=0
$ gvnix install -s a p2; echo rc=$?     # strip refuses a text file: the copy is removed
strip: a: file format not recognized
install: strip process terminated abnormally
rc=1
```

`-o`/`-g` take a name or a numeric id. From an unprivileged run, changing the owner
fails after the copy, with the destination left at the create mode:

```sh
$ gvnix install -o root a p; echo rc=$?   # changing owner needs privilege: fails here
install: cannot change ownership of 'p': Operation not permitted
rc=1
```

Usage errors exit 1 with GNU's text:

```sh
$ gvnix install; echo rc=$?   # no operand: GNU's usage text, exit 1
install: missing file operand
Try 'install --help' for more information.
rc=1
$ gvnix install a; echo rc=$?   # no destination: GNU names the operand
install: missing destination file operand after 'a'
Try 'install --help' for more information.
rc=1
$ gvnix install a nodir/x; echo rc=$?   # missing target directory: the path is named
install: cannot create regular file 'nodir/x': No such file or directory
rc=1
```

`-Z`, `--context` and `--preserve-context` (SELinux) are refused rather than half-done:

```sh
$ gvnix install -Z a q; echo rc=$?   # -Z (SELinux): refused, not half-done
install: SELinux is not supported
rc=1
```

`-h` is not a GNU `install` option either (only `--help` is):

```sh
$ gvnix install -h; echo rc=$?   # -h is not an option; only --help
install: invalid option -- 'h'
Try 'install --help' for more information.
rc=1
```

| Option | Meaning |
|---|---|
| `-b`, `--backup[=CONTROL]`, `-S, --suffix` | as `cp`'s backups |
| `-c` | ignored |
| `-C, --compare` | skip when source and destination are equal |
| `-d, --directory` | make each operand as a directory |
| `-D` | create the leading directories of the destination |
| `-g, --group` | group of the installed files, as a name or id |
| `-m, --mode` | mode of the installed files, as `chmod` takes it |
| `-o, --owner` | owner of the installed files, as a name or id |
| `-p, --preserve-timestamps` | keep the source's times |
| `-s, --strip`, `--strip-program` | run the strip program on the installed files |
| `-t, --target-directory`, `-T, --no-target-directory` | destination is a directory / an ordinary file |
| `-v, --verbose` | report every file and directory dealt with (one row each) |
| `--debug` | as GNU's `cp --debug`: the report plus the offload line |
| `-Z`, `--context`, `--preserve-context` | refused: "SELinux is not supported" |
| `--help`, `--version` | GNU's texts |

## 2. Fields

`gvnix help install --schema ARGS...` shows what `-v` computes; without `-v` nothing is
computed:

```text
$ gvnix help install --schema -v a b
coreutils.install@1
  source           Str        Free      linux,macos,windows,other-unix source
  dest             Str        Free      linux,macos,windows,other-unix destination
  action           Str        Free      linux,macos,windows,other-unix copy / mkdir / backup / removed
```

| Field | Type | When |
|---|---|---|
| `source` | `Str` | with `-v`/`--debug`: the source operand, spelled as the command line spelled it |
| `dest` | `Str` | with `-v`/`--debug`: the destination file or directory it landed at |
| `action` | `Str` | `copy` (a file was installed), `mkdir` (a directory was made), `backup` (an existing destination was renamed out of the way), `removed` (an existing destination was unlinked before the copy) |

Rows come in the order the work happened: for one source over an existing destination
with `-b`, the `backup` row precedes the `copy` row; over an existing destination
without `-b`, the `removed` row precedes it.

## 3. gvnix options on those fields

`--emit jsonl` turns the `-v` report into rows:

```sh
$ gvnix install -v a b --emit jsonl   # --emit jsonl: the -v report as JSONL rows
{"source":"a","dest":"b","action":"copy"}
```

`--sql` filters them; the copy happens either way, because the effect happens in the
stage and the query runs after it:

```sh
$ gvnix install -v a c --sql "SELECT action, dest" --emit jsonl   # --sql filters the rows
{"action":"removed","dest":"c"}
{"action":"copy","dest":"c"}
```

Without `-v` there is no field to read, so a query that names one is refused before
anything runs:

```sh
$ gvnix install a c2 --sql "WHERE action = 'copy'"   # field not computed: refused before running
install: --sql "WHERE action = 'copy'": column 7: field 'action' is not computed by install with these arguments
```

Routing splits the report between ports, and an error can be sent to a port of its own
by its errno instead of being printed (the record carries `errno` and `code`):

```sh
$ gvnix install -v a b4 --out_Big="action = 'copy'" --port 'Big=file:big.txt'   # --out_ routes rows
'a' -> 'b4'
$ cat big.txt
'a' -> 'b4'
$ gvnix install nosrc dst --err_Missing="errno = 'ENOENT'" --port 'Missing=file:miss.txt'; echo rc=$?   # --err_ routes errors
rc=1
$ cat miss.txt
install: cannot stat 'nosrc': No such file or directory
```

## 4. In pipelines

`install` reads no input: in `gvnix run` it drops whatever the stage before it wrote and,
with `-v`, feeds its own report to the next stage.

```sh
$ gvnix run 'install -v a p1 | cat'   # in a pipeline: -v rows feed the next stage
'a' -> 'p1'
$ gvnix run 'install -v a p2 | head -n 1'   # head takes one row and stops the stage
'a' -> 'p2'
```

A failing `install` in the middle of a pipeline gives its own status with
`GVNIX_PIPEFAIL=1` (see [../USAGE.md](../USAGE.md#7-pipelines)).

## 5. Look before running

```sh
$ gvnix explain 'install -v -m 640 a b'   # explain: what the stage does, before running
stage 1: install -v -m 640 a b
  runs: in process
  input: bytes
  output: rows coreutils.install {source, dest, action}
  lowering: opaque
actions:
  install.read (Read) a
  install.write (Write) b
$ gvnix actions install -p -m 700 a b   # actions: the run's read and write, as JSON
{
  "actions": [
    {
      "class": "Read",
      "name": "install.read",
      "resources": [ { "path": "a" } ]
    },
    {
      "attrs": { "mode": "700" },
      "class": "Write",
      "name": "install.write",
      "resources": [ { "path": "b" } ]
    }
  ],
  "applet": "install"
}
```

Every operand is a resource of the run's actions, with the `mode`, owner and group
attributes of the run, so a policy decides before anything touches the disk:

```sh
$ GVNIX_TEST_POLICY=deny gvnix install -p a b3; echo rc=$?   # denied by policy: exit 126
install: permission denied by policy: install.read on a
rc=126          # denied at the policy check; nothing was installed
```

## 6. Planned

- `-Z` / `--context` / `--preserve-context` (SELinux): refused today; they need a
  security-label API the core does not have. See NOTES.md.
- Modes and ownership on Windows: the platform has no POSIX mode bits; `-m`, `-o` and
  `-g` are accepted by the parser and have no effect there. See NOTES.md.
- No plan pushdown: the `install.read` resources are checked before the run, but the
  copy itself is one stage, so a policy that denies mid-run cannot be pre-computed per
  source. See NOTES.md.