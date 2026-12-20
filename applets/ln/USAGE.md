# `ln` usage

`gvnix ln` makes links between files, exactly as GNU coreutils 9.4's `ln` does: hard links by
default, symbolic links with `-s`, one link per operand or a whole set into a directory. With
`-v` each link it makes is also a **row** (`target`, `link`, `kind`), so the gvnix options —
`--sql`, `--select`, `--emit`, routing, ports, `explain` — which are explained once in
[../USAGE.md](../USAGE.md), have something to work on. Without `-v`, `ln` prints nothing, as
GNU does.

The examples below run in one directory, laid out like this, and each section builds on what
the one before it left behind:

```sh
$ ls -F
docs.txt  file.txt  link.txt@  dirlink@  subdir/  target-dir/
# link.txt -> docs.txt,   dirlink -> subdir,   subdir and target-dir are empty
```

## 1. As GNU `ln`

A hard link is another name for the same file; both names exist afterwards and the link count
goes up by one:

```sh
$ gvnix ln docs.txt hard-docs                # a second name for the same file
$ ls -l docs.txt
-rw-rw-r-- 2 alice staff 0 docs.txt              # two names, one file
```

A symbolic link stores the text you give it, and that text may name something that is not
there:

```sh
$ gvnix ln -s file.txt sym-file              # -s stores text; the target may be missing
$ gvnix ln -s 'a path that is not here' sym-dangling   # a dangling link stores its text happily
$ ls -l sym-dangling
lrwxrwxrwx 1 alice staff 23 sym-dangling -> a path that is not here
```

A hard link made to a symbolic link is that symbolic link itself — the system call does not
follow the last component, and that is what `-P`, the default, means:

```sh
$ gvnix ln link.txt hard-itself                 # hard-itself is a symbolic link too
```

`-v` prints what was made: `'link' -> 'target'` for a symbolic link, `'link' => 'target'` for
a hard one (spec card §7.1):

```sh
$ gvnix ln -v -s file.txt sym-v              # -v: 'link' -> 'target' for a symbolic link
'sym-v' -> 'file.txt'
$ gvnix ln -s file.txt sym-v                 # an existing destination is an error, not overwritten
ln: failed to create symbolic link 'sym-v': File exists
```

A destination that exists is an error, not an overwrite. `-f` removes it — atomically, the way
GNU does: the link is made under a temporary name in the destination's directory and renamed
over the destination, so a failed `-f` never leaves the destination missing.

```sh
$ gvnix ln -sf file.txt link.txt               # link.txt now points at file.txt
$ gvnix ln -f no-such-file link.txt          # -f cannot fix a missing source
ln: failed to access 'no-such-file': No such file or directory
$ ls -l link.txt
lrwxrwxrwx 1 alice staff 8 link.txt -> file.txt   # still there
```

Several targets at once, into a directory — the 3rd and 4th forms of GNU's usage message. The
name made in the directory is the target's *last component*, so a trailing slash on the target
is dropped and a path is reduced to its name:

```sh
$ gvnix ln -v docs.txt file.txt target-dir/  # several targets into a directory at once
'target-dir/docs.txt' => 'docs.txt'
'target-dir/file.txt' => 'file.txt'
$ gvnix ln -t target-dir docs.txt            # -t DIR: the links go into that directory
ln: failed to create hard link 'target-dir/docs.txt': File exists
```

`-t` is answered while the options are still being read, exactly as in GNU: its value has
to name an existing directory, and that check comes before every other complaint — before
the operand rules, before `--help`, and before a later option's own error. A second `-t` is
refused wherever it appears:

```sh
$ gvnix ln -t target-dir -t target-dir docs.txt   # a second -t is refused anywhere
ln: multiple target directories specified
$ gvnix ln -t target-dir -t subdir -Q              # the -t check beats every other complaint
ln: multiple target directories specified
$ gvnix ln -t no-such-dir docs.txt                 # -t must name an existing directory
ln: failed to access 'no-such-dir': No such file or directory
$ gvnix ln -t target-dir -t subdir --help          # even --help comes after the -t check
ln: multiple target directories specified
```

The other checks GNU makes after its option loop stay behind that one: `gvnix ln -r docs.txt
-Q` reports `-Q`, not `--relative without --symbolic`, and `gvnix ln -T a b c -Q` reports
`-Q`, not the extra operand. See [NOTES.md](NOTES.md), "In-loop and post-loop checks".

`-T` says the last operand is a name, never a directory:

```sh
$ gvnix ln -T -s docs.txt target-dir         # -T: the last operand is a name, not a directory
ln: failed to create symbolic link 'target-dir': File exists
```

`-n` says a symbolic link is never a directory either. Without it, a symbolic link *is*
treated as the destination directory, and the name is made inside the directory it points at:

```sh
$ gvnix ln -n -s docs.txt dirlink            # -n: a symlink is never the destination directory
ln: failed to create symbolic link 'dirlink': File exists
$ gvnix ln -s docs.txt dirlink                 # made subdir/docs.txt
$ ls -l subdir
lrwxrwxrwx 1 alice staff 8 docs.txt -> docs.txt
$ gvnix ln -sfn docs.txt dirlink               # `-n` + `-f`: replace the link itself
```

`-r` makes the stored text relative to the directory the *link* sits in, which is what makes a
tree of links movable:

```sh
$ gvnix ln -sr docs.txt subdir/rel           # -r: target stored relative to the link's directory
$ ls -l subdir/rel
lrwxrwxrwx 1 alice staff 11 subdir/rel -> ../docs.txt
```

One case is answered as written rather than made relative: a source whose text re-embeds its
own name (`self` a link to `self/self`). GNU's walk of such a name never ends — measured,
it was still running after two minutes with 3.26 GB resident — so `ln` asks the kernel first
and keeps what the kernel cannot reach, which is what GNU's own walk does with unreachable
text ([NOTES.md](NOTES.md), "Deliberate deviations").

`-L` follows a symbolic-link source and links the file it points at; `-P` (the default) links
the link itself. The last of the two wins, and `-s` ignores both:

```sh
$ gvnix ln -L link.txt hard-follow             # a hard link to file.txt
$ gvnix ln -L -P link.txt h                    # `-P` last: a hard link to the symbolic link
```

Options may appear after operands, as in GNU, and `--` ends them — after `--`, a name that
starts with `-` is a file name:

```sh
$ gvnix ln -- -weird-name                    # -- ends the options: -weird-name is a name
ln: failed to access '-weird-name': No such file or directory
```

A directory cannot be hard-linked (spec card §7.3):

```sh
$ gvnix ln subdir/ x                         # a directory cannot be hard-linked
ln: subdir/: hard link not allowed for directory
```

Errors are GNU's words, with GNU's exit status 1:

```sh
$ gvnix ln                                    # no operands: GNU's message, exit 1
ln: missing file operand
Try 'ln --help' for more information.
$ gvnix ln -r docs.txt x                     # -r needs -s: GNU's complaint
ln: cannot do --relative without --symbolic
$ gvnix ln -T docs.txt file.txt extra1 extra2   # with -T there is no directory form: extra operand
ln: extra operand 'extra1'
```

The flags of GNU that this pilot does not implement — `-i/--interactive`, `-b`,
`--backup[=CONTROL]`, `-S/--suffix`, `-d/-F/--directory` — stay in `--help` and are refused
by name; see [NOTES.md](NOTES.md):

```sh
$ gvnix ln -i docs.txt x                     # flags not implemented yet: refused by name
ln: option '-i' is not supported by gvnix yet
Try 'ln --help' for more information.
```

## 2. Fields

Without `-v` no field is present, so `ln` writes nothing at all. With `-v` all three are
(`gvnix help ln --schema -sv a b` shows them; spec card §4.1):

| Field | Type | |
|---|---|---|
| `target` | path | the text stored in the link — for `-r`, the relative text that was made |
| `link` | path | the name the link was made under, quoted as GNU quotes it, the operand's trailing slashes included |
| `kind` | text | `hard` or `symbolic` |

A row is one link, and a row is not necessarily one line: a name containing a newline makes
one row two lines of text, which is exactly what GNU prints.

```sh
$ gvnix actions ln -sf docs.txt subdir/sym   # -f adds ln.replace; both names it may write
{
  "actions": [
    {
      "class": "Write",
      "name": "ln.create",
      "resources": [ { "path": "subdir/sym" }, { "path": "subdir/sym/docs.txt" } ]
    },
    {
      "class": "Delete",
      "name": "ln.replace",
      "resources": [ { "path": "subdir/sym" }, { "path": "subdir/sym/docs.txt" } ]
    }
  ],
  "applet": "ln"
}
```

`ln.create` (class `Write`) is always planned, and `-f` adds `ln.replace` (class `Delete`) for
the destination that will be removed (spec card §5). For two operands, `actions()` lists
**both** names the run may write — `subdir/sym`, and `subdir/sym/docs.txt` — because whether
the second operand is a directory is a fact about the file system, and actions are computed
before any file system is consulted. The run makes one of them. `-T`, `-t DIR` and a single
operand are unambiguous and list one name.

## 3. Filter, project, aggregate

`-v` is what gives a query something to look at. Filtering leaves the text alone; it decides
which rows are shown:

```sh
$ mkdir out
$ gvnix ln -sv docs.txt file.txt -t out --sql "WHERE kind = 'symbolic' AND link LIKE 'out/%'"   # SQL picks rows; the text is untouched
'out/docs.txt' -> 'docs.txt'
'out/file.txt' -> 'file.txt'
$ gvnix ln -sv sym-file -t out --select link --emit csv   # project one field, as CSV
link
out/sym-file
$ gvnix ln -sv sym-dangling -t out --sql "SELECT link, kind"   # a SELECT of two fields, TSV
out/sym-dangling	symbolic
```

`ln` is a source with nothing to push down (spec card §4.3): the query stage after it does all
filtering, projection and aggregation, and `lowering: opaque` (§4.2) says why — what `ln`
produces depends on the file system, so no argument maps to a plan operation.

## 4. Other formats

```sh
$ gvnix ln -sv hard-docs -t out --emit jsonl   # the row as JSON: target, link, kind
{"target":"hard-docs","link":"out/hard-docs","kind":"symbolic"}
$ gvnix ln -sv hard-follow -t out --emit 'fmt:{kind} {link}'   # fmt: a template of the fields
symbolic out/hard-follow
$ gvnix ln -s docs.txt out/docs.txt --emit jsonl   # the failure still fails, in any format
ln: failed to create symbolic link 'out/docs.txt': File exists
```

The text boundary is what renders the `-v` line (`'link' -> 'target'`), so the default output
is GNU's; `--emit` asks for the row itself instead. An error is reported as usual, and the run
still fails, whatever the format.

## 5. Route in one pass

Rows carry `kind`, so they can be split as they are produced:

```sh
$ gvnix ln -sv link.txt -t out --out_Sym="kind = 'symbolic'" --port 'Sym=file:s.jsonl?format=jsonl'   # symbolic rows to a jsonl file
$ cat s.jsonl
{"target":"link.txt","link":"out/link.txt","kind":"symbolic"}
```

Error records carry the `errno` of the system call that failed (04 §8), which is how the
failures are told apart — `EEXIST`, `ENOENT`, `ENOTDIR`, `EACCES`, `EMLINK`, `EDQUOT`,
`ENOSPC`, `EROFS`:

```sh
$ gvnix ln -s docs.txt out/docs.txt --err_Exists="errno = 'EEXIST'" --port 'Exists=file:ex.txt'   # failures routed by errno
$ cat ex.txt
ln: failed to create symbolic link 'out/docs.txt': File exists
```

Routing moves the record; it does not forgive it — the status is still GNU's 1. One
diagnostic is not a record: the `-r` "generating relative path: File name too long" note,
which GNU prints while leaving the status at 0 (see [NOTES.md](NOTES.md)).

## 6. In pipelines

```sh
$ gvnix run 'ln -sv docs.txt new-doc | grep new-doc'   # the -v row flows to the next stage
'new-doc' -> 'docs.txt'
```

`ln` reads no input port (spec card: Input is none), so it is always a first stage: a `-`
operand is a file named `-`, not standard input.

## 7. Look before running

```sh
$ gvnix ln -sv docs.txt link-b --explain     # the plan: the rows and the Write actions
stage 1: ln -sv docs.txt link-b --explain
  runs: in process
  input: bytes
  output: rows coreutils.ln {target, link, kind}
  lowering: opaque
actions:
  ln.create (Write) link-b, link-b/docs.txt
$ gvnix ln -sf docs.txt link-c --dry-run     # dry-run plans without touching the fs
stage 1: ln -sf docs.txt link-c --dry-run
  runs: in process
  input: bytes
  output: rows coreutils.ln {}
  lowering: opaque
actions:
  ln.create (Write) link-c, link-c/docs.txt
  ln.replace (Delete) link-c, link-c/docs.txt
authorization: allowed
```

`--dry-run` plans and authorizes without touching the file system. Without `-v` the schema line
shows no fields, which is `ln`'s honest answer: it would print nothing.

## 8. Planned

- The spec card §3 flags, in the order they are asked for: `-b/--backup` (with
  `--suffix`, `--backup=CONTROL`), then `-i/--interactive`, then `-d/-F` for hard-linking
  directories, which needs a platform that allows it. Nothing above stands in the way: `-i` and
  `-b` both belong in `do_link`'s existing `force` path, and the backup machinery is the same
  one `-f`'s temporary name already uses.
- Windows: the applet compiles and runs there (G1), and `src/platform/windows.rs` asks the file
  system whether the target of a symbolic link is a directory, as Windows requires (spec card
  §6). No GNU is pinned on that platform, so its behaviour is not part of the test suites yet.
