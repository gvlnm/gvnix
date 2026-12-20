# `pathchk` usage

`gvnix pathchk` checks file names exactly as GNU `pathchk` 9.4 does: same options, same
messages, same exit codes. It prints nothing for a name it accepts — every operand is
checked, and a bad one is reported on stderr and the run goes on. Without `-p` (and
without `--portability`) each name is looked up through the core (`lstat`, a `Read`
action), so a policy decides before the file system is asked; with `-p` nothing touches
the file system at all (the options shared by every command are in
[../USAGE.md](../USAGE.md)).

Every example below was run against the binary.

## 1. As GNU `pathchk`

A name that exists, and a name that does not, are both silent — `pathchk` reports only
what the checks refuse, never what it merely looked up:

```sh
$ mkdir -p a/b && touch a/b/c
$ gvnix pathchk a/b/c; echo rc=$?   # a name that exists: accepted, silent, rc 0
rc=0
$ gvnix pathchk nowhere; echo rc=$?   # a name that does not exist: also accepted, rc 0
rc=0
```

`-p` checks a name against the POSIX character set and the POSIX length limits without
touching the file system (card §2). The portable set is `A-Za-z0-9._-`; everything else
in any component is the first non-portable character, quoted `‘‘`, with the whole name
quoted `''` (GNU's quoting, spec card §7):

```sh
$ gvnix pathchk -p a/b/c; echo rc=$?   # -p: the portable set, no file system touched
rc=0
$ gvnix pathchk -p 'aé'; echo rc=$?     # -p: the first non-portable character, quoted
pathchk: non-portable character ‘é’ in file name 'aé'
rc=1
$ gvnix pathchk -p 'a b/c'; echo rc=$?   # a space is non-portable too
pathchk: non-portable character ‘ ’ in file name 'a b/c'
rc=1
```

`-P` checks for empty names and a leading `-` in any component — again the whole name is
quoted, and the first bad component decides:

```sh
$ gvnix pathchk -P -- -x; echo rc=$?   # -P: a component starting with - is refused
pathchk: leading '-' in a component of file name '-x'
rc=1
$ gvnix pathchk -P 'a/-b'; echo rc=$?   # the first bad component decides the message
pathchk: leading '-' in a component of file name 'a/-b'
rc=1
$ gvnix pathchk -- -weird; echo rc=$?      # a `-` name is fine without -P
rc=0
```

The empty name is refused in the portability modes before anything else, and by the file
system without them (card §7 pitfalls 1 and 3):

```sh
$ gvnix pathchk -p ''; echo rc=$?   # the empty name: refused in the portability modes
pathchk: empty file name
rc=1
$ gvnix pathchk ''; echo rc=$?      # without -p the file system refuses it instead
pathchk: '': No such file or directory
rc=1
```

The `-p` limits are 255 for the whole name and 14 for a component; without `-p` the same
kind of check runs against the file system's own limits, and only for a name that does
not exist (card §7 pitfall 3):

```sh
$ gvnix pathchk -p aaaaaaaaaaaaaaa; echo rc=$?   # -p: a component over 14 characters
pathchk: limit 14 exceeded by length 15 of file name component ‘aaaaaaaaaaaaaaa’
rc=1
$ gvnix pathchk -p "$(printf 'a%.0s' $(seq 256))" 2>&1 | head -c 60; echo   # -p: the whole name over 255 characters
pathchk: limit 255 exceeded by length 256 of file name 'aaaa
$ gvnix pathchk /etc/passwd/x; echo rc=$?   # a name under a file: the lookup fails
pathchk: /etc/passwd/x: Not a directory
rc=1
```

Every operand is checked even after a bad one, and the status is 1 if any was refused:

```sh
$ gvnix pathchk -p good 'a b'; echo rc=$?   # every operand checked even after a bad one
pathchk: non-portable character ‘ ’ in file name 'a b'
rc=1
```

Option processing stops at the first operand (GNU's option string has a leading `+`), so
a `--version` after a name is a name — and with `-P` that name starts with `-`:

```sh
$ gvnix pathchk --portability x --version; echo rc=$?   # options stop at the first operand: this is a name
pathchk: leading '-' in a component of file name '--version'
rc=1
$ gvnix pathchk x --version; echo rc=$?     # without -P: a name that does not exist
rc=0
```

No operand at all is a usage error, and there are no `-h`/`-V` (GNU has none):

```sh
$ gvnix pathchk; echo rc=$?   # no operand at all: a usage error
pathchk: missing operand
Try 'pathchk --help' for more information.
rc=1
$ gvnix pathchk -h; echo rc=$?   # no -h or -V in GNU's pathchk
pathchk: invalid option -- 'h'
Try 'pathchk --help' for more information.
rc=1
```

`--help` prints GNU's text verbatim; `--version` names gvnix (NOTES.md):

```sh
$ gvnix pathchk --version   # gvnix's version line (GNU has no -V)
pathchk (gvnix 0.1.0)
Copyright (C) 2026 gvnix authors.
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.
This is free software: you are free to change and redistribute it.
There is NO WARRANTY, to the extent permitted by law.

Written to match GNU coreutils 9.4, from uutils/coreutils.
```

## 2. Fields

The schema is the standard text schema `gvnix.text@1` (card §4). A run produces **no
rows** — `pathchk` prints nothing on success, and a refusal is an error record, not a
row — so there is nothing to filter, project or reroute; the mask is `line` present,
`lineno` never, whatever the arguments (card §4.1). The errors carry `path`, and `errno`
and `code` where the file system produced one (04 §8).

## 3. In pipelines

`pathchk` reads no input: in `gvnix run` it drops whatever the stage before it wrote, and
feeds nothing to the stage after it.

```sh
$ gvnix run 'cat list.txt | pathchk a | cat'     # a is checked; nothing comes out
```

A failing `pathchk` in the middle of a pipeline gives its own status with
`GVNIX_PIPEFAIL=1` (see [../USAGE.md](../USAGE.md#7-pipelines)).

## 4. Look before running

```sh
$ gvnix explain 'pathchk a b'   # without -p: a Read action per operand
stage 1: pathchk a b
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  pathchk.inspect (Read) a, b
$ gvnix explain 'pathchk -p a b'   # with -p: no action at all
stage 1: pathchk -p a b
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  (none)
```

Without `-p` every operand is a `Read` resource of `pathchk.inspect`, so a policy decides
before the file system is asked; with `-p` (or `--portability`) there is no action at all
(card §5):

```sh
$ gvnix actions pathchk a b   # the operands as Read resources of pathchk.inspect
{
  "actions": [
    {
      "class": "Read",
      "name": "pathchk.inspect",
      "resources": [
        {
          "path": "a"
        },
        {
          "path": "b"
        }
      ]
    }
  ],
  "applet": "pathchk"
}
$ gvnix actions pathchk -p a b   # with -p: nothing to authorize
{
  "actions": [],
  "applet": "pathchk"
}
$ GVNIX_TEST_POLICY=deny gvnix pathchk a; echo rc=$?   # the policy refuses before the lookup
pathchk: permission denied by policy: pathchk.inspect on a
rc=126          # denied at the policy check; no lookup was made
```

A query naming a field this schema does not have is refused before anything runs:

```sh
$ gvnix pathchk a --sql "WHERE nope = 'x'"; echo rc=$?   # an unknown field: refused before anything runs
pathchk: --sql "WHERE nope = 'x'": column 7: unknown field 'nope' (fields: line, lineno)
rc=1
```

## 5. Planned

Nothing: every in-scope flag of the card (`NAME…`, `-p`, `-P`, `--portability`,
`--help`, `--version`) is implemented. The platform limits of card §6 (Linux 4096,
macOS/BSD 1024, Windows 260) are in `src/platform/`; on a platform with no `statfs` the
component check is skipped rather than guessed at (NOTES.md).