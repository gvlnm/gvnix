# `mv` usage

`gvnix mv` moves and renames files exactly as GNU `mv` 9.4 does: same options, same
messages, same exit codes. With `-v` it reports each move as a **row** with three
fields — `src`, `dst`, `op` — so the report can be filtered, projected, rerouted or
written as JSONL (the options shared by every command are in
[../USAGE.md](../USAGE.md)). Without `-v` it writes nothing at all.

Everything below was run against the built binary in an empty directory; where the
reference is quoted, it was run in the same container in the next directory over
(`cargo xtask gnu-run mv -- …`).

## 1. As GNU `mv`

```sh
$ gvnix mv -v a d                          # a file into a directory: the name is kept
renamed 'a' -> 'd/a'
$ gvnix mv b c                    # without -v, nothing is written
$ echo rc=$?
rc=0
```

A file named onto a directory goes **into** it; the destination is the last operand's
name under that directory (as GNU, `mv.c:540-545`):

```sh
$ gvnix mv -v f d                          # onto a directory: the file goes into it
renamed 'f' -> 'd/f'
```

A directory is renamed, not copied, and the rename does not care what is inside it:

```sh
$ gvnix mv -v x y                          # a directory is renamed, not copied
renamed 'x' -> 'y'
```

Moving a directory into itself is refused — the first of the card's three pitfalls:

```sh
$ gvnix mv x x/y; echo rc=$?               # a directory into itself is refused
mv: cannot move 'x' to a subdirectory of itself, 'x/y'
rc=1
```

A missing source, a missing operand and a wrong target are GNU's messages, with exit 1:

```sh
$ gvnix mv -v nodir d; echo rc=$?          # a missing source: GNU's words, exit 1
mv: cannot stat 'nodir': No such file or directory
rc=1
$ gvnix mv; echo rc=$?                     # no operands: GNU's message
mv: missing file operand
Try 'mv --help' for more information.
rc=1
$ gvnix mv a b c; echo rc=$?      # more than two operands: the last must be a directory
mv: target 'c': Not a directory
rc=1
```

`-n` refuses to replace an existing destination, and *says so as an error* (exit 1);
`-u` replaces only a destination that is older, and says nothing when it skips:

```sh
$ gvnix mv -n -v new d/a; echo rc=$?       # -n refuses, says so, and exits 1
mv: not replacing 'd/a'
rc=1
$ touch -d 2020-01-01 d/a; touch -d 2021-01-01 old
$ gvnix mv -u -v old d/a; echo rc=$?       # -u replaces only a newer source
renamed 'old' -> 'd/a'
rc=0
```

`--update` takes the same parameters as GNU (`all`, `none`, `older`; `older` is the
default of `-u`), and an unambiguous abbreviation is accepted (`--update=non`):

```sh
$ gvnix mv --update=none -v new d; echo rc=$?     # silent, and the status is 0
rc=0
$ gvnix mv --update=non -v new d; echo rc=$?      # the same, by abbreviation
rc=0
```

`-t DIR` puts every source in `DIR` without naming it last; `-T` is the opposite —
`DEST` is a name, never a directory to enter:

```sh
$ gvnix mv -v -t d s1 s2                   # -t DIR: every source goes into DIR
renamed 's1' -> 'd/s1'
renamed 's2' -> 'd/s2'
$ gvnix mv -T -v f2 d; echo rc=$?          # -T: DEST is a name, never a directory
mv: cannot overwrite directory 'd' with non-directory
rc=1
```

`-f` removes an existing destination instead of asking, and is the only case that needs
a second effect (the `mv.overwrite` action of §5 in the spec card). Which of `-f`,
`-n` and `--update=all`/`none` applies is decided by the **last** one on the command
line, as GNU's option switch does (`mv.c:349-392` sets `x.interactive` for `-f`, `-n`
and each `--update=` value):

```sh
$ gvnix mv -n -f -v a b            # -f last: the destination is replaced
renamed 'a' -> 'b'
$ gvnix mv -f -n -v a2 b2          # -n last: it is not
mv: not replacing 'b2'
```

Asked **with no option at all**: before replacing a destination this user cannot write,
`mv` asks when its standard input is a terminal — `abandon_move`'s
`I_UNSPECIFIED && x.stdin_tty && ! writable_destination` (copy.c:2070-2074, card §2's
last row). The question goes to stderr with no newline and the mode is spelled out twice
(GNU's `%04lo` and its `strmode`, copy.c:1994-2004); one line is read from stdin, and
yes is a first character of `y` or `Y` (`yesno()`, `lib/yesno.c:31-63`). Answered no —
by `n`, by an empty line, by EOF — the move is abandoned and the status is 1:

```sh
$ gvnix mv n ro            # `ro` is mode 0444, and this is a terminal: mv asks
mv: replace 'ro', overriding mode 0444 (r--r--r--)? n
$ echo rc=$?
rc=1
$ cat ro; ls n            # asked about, declined: nothing moved
old
n
```

Answered yes the move goes on as if nothing had been asked; `-f` never asks (upstream's
own pair of tests for this, `test_mv_prompt_unwriteable_file_when_using_tty` and
`test_mv_force_no_prompt_unwriteable_file`, are ported — see UPSTREAM.md); and when stdin
is **not** a terminal nothing is asked either, which is what a script or a pipeline does:

```sh
$ gvnix mv n ro                          # answered yes: the move goes on
mv: replace 'ro', overriding mode 0444 (r--r--r--)? y
$ echo rc=$?
rc=0
$ gvnix mv -f n2 ro        # -f: no question, the destination is replaced
$ gvnix mv n3 ro < list.txt              # stdin not a terminal: silent replacement
$ echo rc=$?
rc=0                            # not a terminal: silent, and `ro` is replaced
```

`-i`/`--interactive` stays out of scope (the next row of the table below is the refusal);
this question is not `-i`, it is what `mv` does on its own, and it is in scope.

Across devices a move is a copy of the contents — with the mode, the times and the
owner kept where they can be — and only then the source is removed. Nothing about the
output changes, except the words:

```sh
$ gvnix mv -v big /dev/shm/mvw/          # across devices: copy, then remove the source
copied 'big' -> '/dev/shm/mvw/big'
removed 'big'
```

A directory moved across devices is created, its contents are copied, and then the
source is removed — every copy is announced before any removal, because that is the
order the reference works in:

```text
$ mkdir -p s/sub; echo one > s/f; echo two > s/sub/g
$ gvnix mv -v s /dev/shm/mvw/            # a tree across devices: every copy first
created directory '/dev/shm/mvw/s'
created directory '/dev/shm/mvw/s/sub'
copied 's/sub/g' -> '/dev/shm/mvw/s/sub/g'
copied 's/f' -> '/dev/shm/mvw/s/f'
removed 's/f'
removed 's/sub/g'
removed directory 's/sub'
removed directory 's'
```

(The copies come before every removal; *which* copy comes first inside a directory is
the file system's order, as it is for GNU — see NOTES.md.)

Names are bytes, and they are quoted the way GNU quotes them (`'…'`, or `"…"` when the
name contains a `'`); `--` ends the options, and a trailing slash on a *source* is
kept in the message but never in the destination name:

```sh
$ gvnix mv -v "sp ace" "we'ird"          # names are bytes, quoted as GNU quotes them
renamed 'sp ace' -> "we'ird"
$ gvnix mv -v -- -dash renamed-dash      # -- ends the options: -dash is a name
renamed '-dash' -> 'renamed-dash'
$ gvnix mv -v a/ e                       # the trailing slash stays in the message only
renamed 'a/' -> 'e/a'
```

That trailing slash matters when the name stands for a symlink: `a/` reaches *through*
the link, so the link itself cannot be moved — which is exactly what
`--strip-trailing-slashes` is for:

```sh
$ ls -l s
lrwxrwxrwx 1 alice staff 2 … s -> dd
$ gvnix mv -v s/ d; echo rc=$?           # `s/` reaches through the link: Not a directory
mv: cannot move 's/' to 'd/s': Not a directory
rc=1
$ gvnix mv --strip-trailing-slashes -v s/ d   # the flag moves the link itself
renamed 's' -> 'd/s'
```

Options may follow operands, long options may be abbreviated where the prefix is
unambiguous, and the order GNU's own table has decides the error for an ambiguous one:

```sh
$ gvnix mv a2 b2 --verb                  # options may follow the operands
renamed 'a2' -> 'b2'
$ gvnix mv --s a b; echo rc=$?           # an ambiguous abbreviation: GNU's error
mv: option '--s' is ambiguous; possibilities: '--strip-trailing-slashes' '--suffix'
Try 'mv --help' for more information.
rc=1
```

| Option | Meaning |
|---|---|
| `-f`, `--force` | never prompt; remove an existing destination when the rename cannot replace it |
| `-n`, `--no-clobber` | do not replace an existing destination; report `not replacing '…'` and exit 1 |
| `-u`, `--update[=all\|none\|older]` | replace only when the source is newer (`older`, the default of `-u`), always (`all`), or never (`none`, silently and with status 0) |
| `-t DIR`, `--target-directory=DIR` | move every source into `DIR` |
| `-T`, `--no-target-directory` | treat `DEST` as a normal file, never as a directory to enter |
| `-v`, `--verbose` | report every move (one row each), and every step of a copy |
| `--strip-trailing-slashes` | remove any trailing slashes from each **source** before using it |
| `-i`, `--interactive` | refused: "option '-i' is not supported by gvnix yet". What is *not* refused is the question `mv` asks with **no** option before replacing a destination the user cannot write, on a terminal — see §1 above for its example; `-i` would ask it for every existing destination. |
| `-b`, `--backup[=CONTROL]`, `-S`, `--suffix` | refused: no backups are made |
| `-Z`, `--context` | refused: no security label is set |
| `--debug`, `--no-copy` | refused: not implemented (not in the card's scope) |
| `--exchange` | refused: it is uutils' option, not GNU's |
| `--help`, `--version` | gvnix's own help and version text |

Usage errors exit 1 with GNU's text (`mv.c:281` calls `usage (EXIT_FAILURE)`), not the
2 that `ls` and `sort` use.

## 2. Fields

`gvnix help mv --schema -v a b` shows what `-v` computes; without `-v` nothing is
computed:

```text
$ gvnix help mv --schema -v a b          # the three fields -v computes
coreutils.mv@1
  src              Path       Free      linux,macos,windows,other-unix the source path, as the operand spelled it
  dst              Path       Free      linux,macos,windows,other-unix the destination path
  op               Str        Free      linux,macos,windows,other-unix rename / copy+remove
```

| Field | Type | Cost | When |
|---|---|---|---|
| `src` | `Path` | Free | with `-v`: the source, spelled as the operand spelled it (a trailing slash stays, and `--strip-trailing-slashes` removes it before this is taken) |
| `dst` | `Path` | Free | with `-v`: the destination the move wrote to — for a target directory, `DIR/<last component>` |
| `op` | `Str` | Free | with `-v`: `rename` for a rename, `copy+remove` for a copy across devices |

One row per move, in the order the moves happen, which is the order of the operands.
The steps *inside* a cross-device copy — `created directory`, `removed`, the second
`removed` of a tree — are not rows: the schema has no field for them, so those lines
are written as GNU writes them, on both output paths (`src/text.rs`, NOTES.md).
`copied 'src' -> 'dst'` **is** a row, with `op = copy+remove`.

Nothing is computed without `-v`, because nothing is written.

## 3. gvnix options on those fields

`--emit jsonl` turns the `-v` report into rows — the same information, in another
shape:

```sh
$ gvnix mv -v a b --emit jsonl           # the same report as JSONL rows
{"src":"a","dst":"b","op":"rename"}
```

`--sql` filters or projects them. The moves happen either way: the effect belongs to
the stage, the query runs on what it wrote.

```sh
$ gvnix mv -v f1 f2 d --sql "WHERE op = 'rename'" --emit jsonl   # WHERE picks rows; the moves happen anyway
{"src":"f1","dst":"d/f1","op":"rename"}
{"src":"f2","dst":"d/f2","op":"rename"}
$ gvnix mv -v g d --sql "SELECT dst, op ORDER BY dst" --emit jsonl   # SELECT projects the fields
{"dst":"d/g","op":"rename"}
```

A query speaks the fields that do exist — `src`, `dst`, `op` — and a field outside them
is refused before anything runs, the refusal naming the fields:

```sh
$ gvnix mv -v g2 d --sql "WHERE src = 'g2'" --emit jsonl   # mv rows carry src, dst, op: src picks the row
{"src":"g2","dst":"d/g2","op":"rename"}
$ gvnix mv g2 d --sql "WHERE path = 'g2'"; echo rc=$?   # 'path' is not one of them: refused before running
mv: --sql "WHERE path = 'g2'": column 7: unknown field 'path' (fields: src, dst, op)
rc=1
```

Routing splits the report between ports; an error can be sent to a port of its own by
its errno rather than printed, because every error record carries `errno` and `code`:

```sh
$ gvnix mv -v r1 r2 d --out_Moved="op = 'rename'" --port 'Moved=file:moved.txt'   # rows routed to a file port
$ cat moved.txt
renamed 'r1' -> 'd/r1'
renamed 'r2' -> 'd/r2'
$ gvnix mv nope z --err_Missing="errno = 'ENOENT'" --port 'Missing=file:miss.txt'; echo rc=$?   # the error routed by its errno
rc=1
$ cat miss.txt
mv: cannot stat 'nope': No such file or directory
```

## 4. In pipelines

`mv` reads no input: in `gvnix run` it drops whatever the stage before it wrote and,
with `-v`, feeds its own report to the next stage.

```sh
$ gvnix run 'mv -v p1 p2 | cat'          # with -v the report feeds the next stage
renamed 'p1' -> 'p2'
$ gvnix run 'mv -v qa qb qc dq | head -n 1'   # head leaves: mv stops taking operands
renamed 'qa' -> 'dq/qa'
```

The second line is the point of `Flow::Stop`: the report stops being written as soon
as the next stage has gone, and `mv` stops taking further operands — the moves already
made stay made, and no work is done for a reader that has left (G7,
`tests/golden/pipeline.yaml:mv-early-close`). A failing `mv` in the middle of a pipeline gives its own status
with `GVNIX_PIPEFAIL=1` (see [../USAGE.md](../USAGE.md#7-pipelines)).

The copy path reads in 64 KiB chunks, so a move across devices never holds the file:
a 1 GiB stage in front of `mv` costs less than 64 MiB of RSS (G7,
`tests/golden/pipeline.yaml:mv-bounded-mem`).

## 5. Look before running

```sh
$ gvnix explain 'mv -v sst tta'          # the plan: Write tta, Delete sst
stage 1: mv -v sst tta
  runs: in process
  input: bytes
  output: rows coreutils.mv {src, dst, op}
  lowering: opaque
actions:
  mv.move (Write) tta
  mv.remove_source (Delete) sst
```

Every argument names a source and a destination, so a policy can decide before the
disk is touched. `-t DIR` names the directory, and `-f` adds the third action — the
destination is deleted as well as written:

```sh
$ gvnix actions mv -f -t d a b           # -f adds mv.overwrite; -t names the directory
{
  "actions": [
    { "class": "Write",  "name": "mv.move",          "resources": [ { "path": "d" } ] },
    { "class": "Delete", "name": "mv.remove_source", "resources": [ { "path": "a" }, { "path": "b" } ] },
    { "class": "Delete", "name": "mv.overwrite",     "resources": [ { "path": "d" } ] }
  ],
  "applet": "mv"
}
```

Refused by a policy, nothing moves and the status is 126:

```sh
$ GVNIX_TEST_POLICY=deny gvnix mv -v pol dd; echo rc=$?   # denied: nothing moves, status 126
mv: permission denied by policy: mv.move on dd
rc=126
```

## 6. Planned

- `-i` / `--interactive` itself: refused today (card §3), and with it the question `mv`
  would ask before *every* existing destination. The question it asks with no option at
  all — an unwritable destination on a terminal — is implemented (§1, `mv.c:152`'s
  `stdin_tty` and copy.c:2070-2074).
- `-b` / `--backup` / `-S` / `--suffix`: refused today; they need gnulib's
  `backupfile.c` and a version-control policy (`VERSION_CONTROL`, `--backup=numbered`).
- `-Z` / `--context`, and the security labels of a copy: no label API in the contract.
- Carrying **extended attributes** across the copy, and re-creating a **FIFO or
  device** at the destination: both need calls `AuthFs` does not have
  (`CONTRACT_REQUEST.md` §2 and §1). Everything else about a cross-device copy —
  contents, mode, times, owner, hard links, the order of the announcements — already
  matches the reference.
- `--debug`, `--no-copy`, `--progress`, `--exchange`: not GNU 9.4 behaviour, or not in
  this card. `--exchange` is listed in `--help` and refused so that a uutils user
  finds out in one line.
