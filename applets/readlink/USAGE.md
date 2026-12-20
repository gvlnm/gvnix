# `readlink` usage

`gvnix readlink` prints the value stored in a symbolic link — or, with `-f`, `-e` or `-m`,
the canonical file name — exactly as GNU coreutils 9.4's `readlink` does. The difference from
`gvnix realpath` is the default mode: plain `readlink` performs one `readlink(2)` and prints
what the link holds, **unresolved** (`link.txt` → `file.txt`, `outlink` → `../out`), and says
nothing at all about an operand that is not a link. Canonicalization is the core's own
resolver, so a relative operand is taken against **the stage's** working directory, never the
process's. Each name is one row of the text schema (`line`), so the gvnix options (`--sql`,
`--select`, `--emit`, routing, ports, `explain`), explained once in
[../USAGE.md](../USAGE.md), work on its output; this page shows them on `readlink`.

The examples below run in a directory laid out like this (its absolute path is
`/tmp/lr`, which the `-f`/`-m` answers show):

```sh
$ ls -F
chain.txt@  dl@   docs/    link.txt@  loopy2@  out/   sub/
dangling@   file.txt       loopy1@    outlink@ sh@
# link.txt -> file.txt,  chain.txt -> link.txt,  dl -> docs,  outlink -> ../out,
# dangling -> nothing (missing),  loopy1 <-> loopy2,  sh -> /bin/sh
```

## 1. As GNU `readlink`

One `readlink(2)` per operand, and the stored bytes come out as they are stored — relative,
absolute, dangling, it makes no difference:

```sh
$ gvnix readlink link.txt   # the stored target, unresolved
file.txt
$ gvnix readlink chain.txt   # chain.txt -> link.txt: the answer is link.txt
link.txt
$ gvnix readlink dangling   # the target need not exist
nothing
$ gvnix readlink -v sh   # a link three deep, still one read
/bin/sh
```

An operand that is not a symbolic link prints nothing and fails; the message is off unless
`-v` asks for it (spec card §7.1):

```sh
$ gvnix readlink file.txt   # not a link: no output, exit 1
$ echo $?
1
$ gvnix readlink -v file.txt   # -v: the reason, on stderr
readlink: file.txt: Invalid argument
$ gvnix readlink -v -- -x   # after --, -x is a file name
readlink: -x: No such file or directory
```

Several operands give one line each, in the order given; the exit status is 1 if any of them
failed, and each failure says its own reason under `-v`:

```sh
$ gvnix readlink dl outlink   # one line each, in the order given
docs
../out
$ gvnix readlink -v file.txt dl nope 2>err.txt   # each failure names its own reason
docs
$ echo $?
1
$ cat err.txt
readlink: file.txt: Invalid argument
readlink: nope: No such file or directory
```

The three canonicalizing modes are the same three GNU modes `realpath` has, and they are
three assignments to one variable, so the **last** one in the command line wins:

```sh
$ gvnix readlink -f chain.txt   # -f: every component but the last must exist
/tmp/lr/file.txt
$ gvnix readlink -f dangling   # the last component may be missing
/tmp/lr/nothing
$ gvnix readlink -e dangling   # -e wants the whole path to exist: silence
$ gvnix readlink -v -e dangling   # -v says why -e failed
readlink: dangling: No such file or directory
$ gvnix readlink -m docs/../docs/./a.md   # -m wants nothing at all
/tmp/lr/docs/a.md
$ gvnix readlink -e -m /nope/x   # -m last: resolved, nothing required
/nope/x
$ gvnix readlink -m -e /nope/x   # -e last: strict again, exit 1
$ echo $?
1
```

A cycle has no answer for `-f` but a name for `-m`, and none at all for the default mode,
which never follows anything:

```sh
$ gvnix readlink -v -f loopy1   # a cycle: -f has no answer
readlink: loopy1: Too many levels of symbolic links
$ gvnix readlink -m loopy1   # -m still names it
/tmp/lr/loopy1
```

A trailing `/` asserts that the operand is a directory — pitfall 4:

```sh
$ gvnix readlink -f dl/   # trailing /: a directory
/tmp/lr/docs
$ gvnix readlink -v file.txt/   # a file with a trailing /: not a directory
readlink: file.txt/: Not a directory
```

`-n` (`--no-newline`) drops the terminator after the name, `-z` (`--zero`) ends each name
with NUL instead of a newline. `-n` wins over `-z` for a single operand; with more than one
operand `-n` cannot mean anything, so GNU warns once and terminates the names anyway:

```sh
$ gvnix readlink -n link.txt | od -c   # -n: no terminator at all
0000000   f   i   l   e   .   t   x   t
0000010
$ gvnix readlink -z dl outlink | od -c   # -z: names end in NUL
0000000   d   o   c   s  \0   .   .   /   o   u   t  \0
0000014
$ gvnix readlink -n dl outlink   # -n with several operands: warned once
readlink: ignoring --no-newline with multiple arguments
docs
../out
```

`-q` (`--quiet`) and `-s` (`--silent`) are the same thing and describe the default; `-v`
turns the per-operand messages on. Like the modes, these are assignments read in command-line
order:

```sh
$ gvnix readlink -q -v file.txt   # -v last: the message is on
readlink: file.txt: Invalid argument
$ gvnix readlink -v -q file.txt   # -q last: silence, status still 1
$ echo $?
1
```

Options are read anywhere (GNU's optstring `efmnqsvz` has no `+`), `--` ends them, and a long
name may be abbreviated while an ambiguous abbreviation is glibc's own error:

```sh
$ gvnix readlink --can link.txt   # an ambiguous abbreviation: glibc's own error
readlink: option '--can' is ambiguous; possibilities: '--canonicalize' '--canonicalize-existing' '--canonicalize-missing'
Try 'readlink --help' for more information.
```

With no operand, and for every other usage error, GNU's words and exit code 1:

```sh
$ gvnix readlink   # no operand: GNU's words, exit 1
readlink: missing operand
Try 'readlink --help' for more information.
```

Every option of GNU 9.4 is in scope and implemented; spec card §3 lists none out of scope.
`-h` and `-V` are **not** GNU options for this command and are refused like any unknown one.

## 2. Fields

`gvnix help readlink --schema -m /a/b` shows them. The output schema is gvnix's shared text
schema (spec card §4): one row per name, one field.

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | the link's stored target, or the canonical name with `-f`/`-e`/`-m`, without its terminator |
| `lineno` | u64 | absent: the names are not the lines of any input (spec card §4.1); `--select lineno` has the core number the rows it is shown |

A row is one name, and a row is not necessarily one line: a stored target containing a
newline makes one row two lines of text, which is exactly what GNU prints.

```sh
$ gvnix readlink link.txt --select lineno,line   # lineno: the core numbers the rows
1	file.txt
```

```sh
$ gvnix actions readlink -f link.txt docs   # actions: only Reads, no writes
{
  "actions": [
    {
      "class": "Read",
      "name": "readlink.read",
      "resources": [
        { "path": "link.txt" },
        { "path": "docs" }
      ]
    }
  ],
  "applet": "readlink"
}
```

Whatever the flags, `readlink`'s only action is the Read of its operands (spec card §5): it
never creates, never replaces and never removes a file — resolving a path asks the file system
about the components, it does not write to it.

## 3. Filter, project, aggregate

```sh
$ gvnix readlink /bin /lib /lib64 --sql "WHERE line LIKE 'usr/lib%'"   # --sql: only usr/lib rows
usr/lib
usr/lib64
$ gvnix readlink dl outlink --select lineno,line --emit csv   # --select and --emit csv
lineno,line
1,docs
2,../out
$ gvnix readlink /bin /lib /lib64 --sql "SELECT line AS target, count(*) AS n GROUP BY target ORDER BY target"   # GROUP BY works too
usr/bin	1
usr/lib	1
usr/lib64	1
```

`readlink` is a source with nothing to push down (spec card §4.3): the query stage after it
does all filtering, projection and aggregation, and the lowering is `opaque` (§4.2) because
the answers come from the file system.

## 4. Other formats

```sh
$ gvnix readlink dl outlink file.txt --emit jsonl   # --emit jsonl: one object per row
{"line":"docs"}
{"line":"../out"}
$ gvnix readlink dl outlink --select lineno,line --emit 'fmt:{lineno}: {line}'   # fmt: your own line
1: docs
2: ../out
```

`--emit` chooses the terminator, so `-z`'s NUL is a property of the text rows only: with
`--emit jsonl` the rows are newline-terminated JSON either way. A failing operand is reported
as usual and the run still fails, with the names it did get printed first (spec card §7.5):

```sh
$ gvnix readlink -v file.txt dl --emit jsonl   # a failing operand: rows and message, exit 1
readlink: file.txt: Invalid argument
{"line":"docs"}
```

## 5. Route in one pass

```sh
$ gvnix readlink dl outlink --out_Out="line = '../out'" --port 'Out=file:o.txt'   # --out_ splits rows
docs
$ cat o.txt   # the ../out row went to the file
../out
```

Error records carry their `errno`, so `--err_*` can route them (04 §8). Routing moves the
record; it does not forgive it — the status is still GNU's 1:

```sh
$ gvnix readlink -v -e /nope/x --err_Missing="errno = 'ENOENT'" --port Missing=file:m.txt   # --err_ routes errors
$ cat m.txt
readlink: /nope/x: No such file or directory
```

The errors `readlink` can produce are the ones the OS answers with: `EINVAL` (the operand is
not a symbolic link — the default mode's own answer, not a resolver failure), `ENOENT` (no
such name, or a component that the mode requires does not exist), `ENOTDIR` (a component is
not a directory), `EACCES` (a directory cannot be searched) and `ELOOP` (a cycle of symbolic
links). Without `-v` there is no record to route: quiet is the default, and a suppressed
message never becomes a routed row.

## 6. In pipelines

```sh
$ gvnix run 'readlink dl outlink | sort'   # rows feed the next stage; sort puts docs first

docs
../out
$ gvnix run 'readlink -m /a/b /c/d | cat'   # cat sees the rows as text
/a/b
/c/d
```

`readlink` reads no input port (spec card: Input none): a `-` operand is a file named `-`, not
standard input, and `-n` in a pipeline is a real hazard — with no terminator the next stage
glues the names together.

## 7. Look before running

```sh
$ gvnix readlink -f link.txt --explain   # --explain: what would run, before running
stage 1: readlink -f link.txt --explain
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  readlink.read (Read) link.txt
$ gvnix readlink -f link.txt --dry-run   # --dry-run: planned and authorized, not run
stage 1: readlink -f link.txt --dry-run
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  readlink.read (Read) link.txt
authorization: allowed
```

## 8. Planned

- Nothing for the GNU options: all of spec card §2 is supported and §3 lists none out of
  scope.
- Windows: the applet builds and its platform files carry the errno numbers and the byte
  conversions, but symbolic links there need a privilege to exist, so no Windows behaviour is
  pinned (spec card §6, [NOTES.md](NOTES.md)).
- `--relative-to`-style output is `realpath`'s, not this command's: GNU 9.4's `readlink` has
  no such option, and inventing one would break the differential matrix.
