# `realpath` usage

`gvnix realpath` prints the resolved absolute file name of each operand, exactly as GNU
coreutils 9.4's `realpath` does: symbolic links are followed, `.` and `..` are removed, and
the result is absolute — taken relative to **the stage's** working directory, never the
process's (spec card §7.1). Every result is a row of the text schema (`line`), so the gvnix
options (`--sql`, `--select`, `--emit`, routing, ports, `explain`), explained once in
[../USAGE.md](../USAGE.md), work on its output. This page shows them on `realpath`.

The examples below run in a directory laid out like this:

```sh
$ ls -F
dangling@  docs/  file.txt  link.txt@  out/  sub/
# link.txt -> file.txt,   sub/here -> ../out,   dangling -> nothing (missing)
```

## 1. As GNU `realpath`

```sh
$ gvnix realpath link.txt                 # a symlink is followed to its target
/tmp/rpdoc/file.txt
```

One row per operand, in the order given:

```sh
$ gvnix realpath file.txt link.txt        # one row per operand, in order given
/tmp/rpdoc/file.txt
/tmp/rpdoc/file.txt
```

By default every component but the last must exist — the last may be a name that is not
there yet, which is what makes `realpath` usable before `mkdir`:

```sh
$ gvnix realpath nope/x   # a middle component missing: error
realpath: nope/x: No such file or directory
$ gvnix realpath nope   # the last component may be missing: printed anyway
/tmp/rpdoc/nope
```

`-e` (`--canonicalize-existing`) requires the whole path to exist; `-m`
(`--canonicalize-missing`) requires nothing at all and resolves the path lexically:

```sh
$ gvnix realpath -e nope/x/y   # -e: every component must exist
realpath: nope/x/y: No such file or directory
$ gvnix realpath -m a/../b/./c   # -m: nothing must exist, resolved lexically
/tmp/rpdoc/b/c
```

`-s`, `--strip` and `--no-symlinks` mean the same thing: do not expand symbolic links, so
the answer is the path as written (the file system is still asked about a trailing `/`):

```sh
$ gvnix realpath -s link.txt   # -s: the path as written, links not expanded
/tmp/rpdoc/link.txt
$ gvnix realpath --no-symlinks link.txt   # --no-symlinks: the same
/tmp/rpdoc/link.txt
```

`-P` (`--physical`, the default) resolves `..` **after** following links; `-L`
(`--logical`) resolves `..` **before** them. The difference is visible through `sub/here`:

```sh
$ gvnix realpath sub/here/..   # -P: follow first, `..` leaves out/
/tmp/rpdoc
$ gvnix realpath -L sub/here/..   # -L: drop `here` first, so sub/
/tmp/rpdoc/sub
$ gvnix realpath -P sub/here/..   # -P again: the default answer
/tmp/rpdoc
```

`-q` (`--quiet`) suppresses the per-operand messages; the exit status is still 1:

```sh
$ gvnix realpath -q -e nope file.txt   # -q: no message, still exit 1
/tmp/rpdoc/file.txt
$ echo $?
1
```

`-z` (`--zero`) ends each row with NUL instead of a newline, for piping into `xargs -0`:

```sh
$ gvnix realpath -z file.txt link.txt | od -c | head -2   # -z: rows end in NUL
0000000   /   t   m   p   /   r   p   d   o   c   /   f   i   l   e   .
0000020   t   x   t  \0   /   t   m   p   /   r   p   d   o   c   /   f
```

`--relative-to=DIR` prints the result relative to `DIR` (so it can contain `..`, spec card
§7.3); `--relative-base=DIR` prints absolute paths, and only paths under `DIR` relative to
it — which is how you make a set of paths portable within one tree:

```sh
$ gvnix realpath --relative-to=/usr/bin /usr/share/doc   # relative to a directory
../share/doc
$ gvnix realpath --relative-to=docs docs/a.md .   # `.` above the base: `..`
a.md
..
$ gvnix realpath --relative-base=. docs/a.md sub/here   # --relative-base: only inside it

docs/a.md
out
```

A trailing `/` asserts that the operand is a directory:

```sh
$ gvnix realpath link.txt/   # trailing /: the operand must be a directory
realpath: link.txt/: Not a directory
```

Options are read anywhere, as in GNU (its optstring is `"eLmPqsz"`, with no `+`), and `--`
ends them; after `--`, `-x` is a file name:

```sh
$ gvnix realpath -- -x   # after --, -x is a file name
/tmp/rpdoc/-x
```

With no operand, and for every other usage error, GNU's words and exit code 1:

```sh
$ gvnix realpath   # no operand: GNU's words, exit 1
realpath: missing operand
Try 'realpath --help' for more information.
```

Every option of GNU 9.4 is supported; there are none out of scope. `-E`/`--canonicalize`,
which the uutils implementation has, is **not** a GNU 9.4 option and is therefore refused
as `invalid option -- 'E'` — see [NOTES.md](NOTES.md).

## 2. Fields

`gvnix help realpath --schema -m /a/b` shows them. The output schema is gvnix's shared text
schema (spec card §4): one row per operand, one field.

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | the resolved path, without its terminator |
| `lineno` | u64 | not computed by `realpath` (there is no input stream to number, spec card §4.1); a `--select lineno` asks the core to number the rows it is shown |

A row is one path and a row is not necessarily one line: a name containing a newline makes
one row two lines of text, which is exactly what GNU prints.

```sh
$ gvnix actions realpath -e link.txt docs   # actions: only Reads, never writes
{
  "actions": [
    {
      "class": "Read",
      "name": "realpath.read",
      "resources": [ { "path": "link.txt" }, { "path": "docs" } ]
    }
  ],
  "applet": "realpath"
}
```

`realpath` never writes and never deletes: whatever the flags, its only action is the Read
of the operands, and the paths `--relative-to`/`--relative-base` name are listed with them
because the stage reads them before printing anything.

## 3. Filter, project, aggregate

```sh
$ gvnix realpath -m /var/log/app.log /var/log/x/app.log /etc/hosts --sql "WHERE line LIKE '/var/%'"   # --sql: only /var rows
/var/log/app.log
/var/log/x/app.log
$ gvnix realpath -m /a/b /c/d --select lineno,line --emit csv   # --select and --emit csv
lineno,line
1,/a/b
2,/c/d
$ gvnix realpath -m /var/log/app.log /var/log/x/app.log /etc/hosts \
    --sql "SELECT line AS path, count(*) AS n GROUP BY line ORDER BY n DESC, path"   # GROUP BY works too
/etc/hosts	1
/var/log/app.log	1
/var/log/x/app.log	1
```

`realpath` is a source with nothing to push down (spec card §4.3): the query stage after it
does all filtering, projection and aggregation.

## 4. Other formats

```sh
$ gvnix realpath link.txt file.txt dangling --emit jsonl   # --emit jsonl: one object per row
{"line":"/tmp/rpdoc/file.txt"}
{"line":"/tmp/rpdoc/file.txt"}
{"line":"/tmp/rpdoc/nothing"}
$ gvnix realpath -m /a/b /c/d --select lineno,line --emit 'fmt:{lineno}: {line}'   # fmt: your own line
1: /a/b
2: /c/d
```

`--emit` chooses the terminator, so it wins over `-z`. An error while producing rows is
reported as usual and the run still fails:

```sh
$ gvnix realpath link.txt nope/x --emit jsonl   # a failing operand: rows and error, exit 1
realpath: nope/x: No such file or directory
{"line":"/tmp/rpdoc/file.txt"}
```

## 5. Route in one pass

```sh
# /tmp paths to tmp.txt, everything else to stdout
$ gvnix realpath -m /a/b /tmp/x --out_Tmp="line LIKE '/tmp/%'" --port Tmp=tmp.txt   # --out_ splits rows
/a/b
$ cat tmp.txt   # the /tmp row went to the file
/tmp/x

$ gvnix realpath . .. docs --out_Out="line LIKE '/tmp/rpdoc'" --port 'Out=file:out.jsonl?format=jsonl'   # a file port, JSONL
/tmp
/tmp/rpdoc/docs
$ cat out.jsonl
{"line":"/tmp/rpdoc"}
```

Error records carry their `errno`, so `--err_*` can route them (04 §8). Routing moves the
record; it does not forgive it — the status is still GNU's 1:

```sh
$ gvnix realpath -e nope --err_Missing="errno = 'ENOENT'" --port Missing=file:m.txt   # --err_ routes errors
$ cat m.txt
realpath: nope: No such file or directory
```

The errors `realpath` can produce are the resolver's: `ENOENT` (a component that must exist
does not), `ENOTDIR` (a component is not a directory), `EACCES` (a directory cannot be
searched) and `ELOOP` (a cycle of symbolic links).

## 6. In pipelines

```sh
$ gvnix run 'realpath file.txt link.txt docs | sort | head -2'   # rows feed the next stage
/tmp/rpdoc/docs
/tmp/rpdoc/file.txt
$ gvnix run 'realpath -m a/../b/./c /tmp/x | cat'   # cat sees the rows as text
/tmp/rpdoc/b/c
/tmp/x
```

`realpath` reads no input port (its spec card's Input is none): a `-` operand is a file
named `-`, not standard input.

## 7. Look before running

```sh
$ gvnix realpath -m /a/b --explain   # --explain: what would run, before running
stage 1: realpath -m /a/b --explain
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  realpath.read (Read) /a/b
$ gvnix realpath -m /a/b --dry-run   # --dry-run: planned and authorized, not run
$ gvnix run 'realpath /etc/passwd | cat' --explain   # the plan of a whole pipeline
```

`lowering: opaque` is spec card §4.2: what `realpath` produces depends on the file system,
so no argument maps to a plan operation.

## 8. Planned

- Nothing for the GNU options: all of spec card §2 is supported, and §3 lists none out of
  scope.
- Windows `\\?\` prefixes are deferred (spec card §6); on Windows the applet compiles and
  runs, but the reference behaviour there is not pinned.
- An `errno`-carrying symlink-cycle error in the core's own `AuthFs::canonicalize`
  (see [CONTRACT_REQUEST.md](CONTRACT_REQUEST.md)); until then the applet carries its own
  resolver and `realpath`'s records are complete either way.
