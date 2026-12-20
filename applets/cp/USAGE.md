# `cp` usage

`gvnix cp` copies files and trees exactly as GNU `cp` 9.4 does: the same options, the
same messages, the same exit codes. It writes nothing at all unless `-v` asks it to
report; with `-v` each action is a **row** with three fields — `src`, `dst`, `op` —
so the report can be filtered, projected, rerouted or written as JSONL. The options
every gvnix command shares (`--sql`, `--select`, `--emit`, `--out_*`/`--port`,
`--explain`) are described in [../USAGE.md](../USAGE.md); here they are shown on
`cp`'s own fields.

Every transcript below was run against the built binary in a fresh directory with
`umask 022`; where the reference is quoted, the same fixture was run in the
reference container (`cargo xtask gnu-run cp -- …`).

## 1. The simple cases

```sh
$ gvnix cp s/a.txt out.txt; echo rc=$?; cat out.txt   # copy a file; rc, then its content
rc=0
hello
$ gvnix cp -v s/a.txt out.txt; echo rc=$?             # -v: report what was copied
's/a.txt' -> 'out.txt'
rc=0
```

Without `-r`, a directory is refused — the card's first pitfall, in the reference's
words:

```sh
$ gvnix cp s/d copy_d; echo rc=$?   # without -r a directory is refused
cp: -r not specified; omitting directory 's/d'
rc=1
```

`-r`/`-R`/`--recursive` copies a tree; `-a` is `-dR --preserve=all`, and keeps
the source's mode and times (the times are set *after* the content is written,
which is why a `-p` copy of an old file stays old):

```sh
$ gvnix cp -r s tree && find tree | sort   # -r: copy the whole tree
tree
tree/a.txt
tree/sub
tree/sub/b.txt
$ gvnix cp -a s/a.txt kept.txt; ls -l kept.txt | sed 's/  */ /g'; stat -c %y kept.txt   # -a: mode and times kept
-rw-r----- 1 alice staff 2 Jan 1 2020 kept.txt
2020-01-01 00:00:00.000000000 +0000
```

`-p`/`--preserve[=ATTRS]` takes `mode`, `ownership`, `timestamps`, `links`, `all`;
`--no-preserve=` undoes one of them, in the order written, and an unknown attribute
lists the valid ones (the reference's message, exit 1):

```sh
$ gvnix cp -p --no-preserve=mode s/a.txt t.txt; ls -l t.txt | sed 's/  */ /g'   # -p keeps mode; --no-preserve undoes it
-rw-r--r-- 1 alice staff 2 Jan 1 2020 t.txt
$ gvnix cp --preserve=bogus s/a.txt t2.txt; echo rc=$?   # a bad attribute: the valid names, rc=1
cp: invalid argument ‘bogus’ for ‘--preserve’
Valid arguments are:
  - ‘mode’
  - ‘timestamps’
  - ‘ownership’
  - ‘links’
  - ‘context’
  - ‘xattr’
  - ‘all’
Try 'cp --help' for more information.
rc=1
```

An unambiguous prefix of an attribute name is accepted, as glibc's `xargmatch` allows
(`--preserve=mo` means `mode`).

`xattr` — asked for on its own, inside `all`, or by `-a` — copies the source's extended
attributes after its data and after its owner, as the reference orders them, and reports a
refused attribute the reference's way (NOTES.md, difference 1). `cp -p` does not ask for
them, and does not copy them: that is the reference's own behaviour, measured here and
pinned by upstream's `test_cp_p_does_not_preserve_xattr_by_default`. Only the `user.*`
names cross: nothing else can be written by an ordinary user on the machines this project
runs on.

Copying a file onto itself is the reference's error, not a silent truncation
(pitfall 2 — and it also covers the same file named two ways, and a hard link):

```sh
$ gvnix cp a.txt a.txt; echo rc=$?   # a file onto itself is refused
cp: 'a.txt' and 'a.txt' are the same file
rc=1
```

A missing source is a soft error: it is reported and the next operand is still
looked at (the exit status becomes 1).

```sh
$ gvnix cp missing.txt out.txt; echo rc=$?   # a missing source is reported, rc=1
cp: cannot stat 'missing.txt': No such file or directory
rc=1
```

## 2. Replacing, refusing, or updating an existing destination

| Flag | What it does | Message, if any |
|---|---|---|
| `-n`, `--no-clobber` | refuses an existing destination; nothing is written and the status stays 0 | `-n` prints the reference's non-portability warning once per `-n` (the pinned build's own words); use `--update=none` for the portable spelling |
| `-u`, `--update` / `--update=older` | replaces only a destination older than the source | nothing when it skips |
| `--update=none`, `--update=all` | never replace / always replace | nothing |
| `--remove-destination` | unlinks the destination first, then writes a new file | `removed 'dst'` with `-v` |
| `-f`, `--force` | if the destination cannot be opened, unlink it and try again | nothing |

```sh
$ gvnix cp -v -n src.txt dst.txt; echo rc=$?; cat dst.txt   # -n: keep the existing dst
cp: warning: behavior of -n is non-portable and may change in future; use --update=none instead
rc=0
old
$ gvnix cp -v -u src.txt dst.txt; echo rc=$?; cat dst.txt   # -u: dst is an hour older: replaced
'src.txt' -> 'dst.txt'
rc=0
new
$ gvnix cp -v --update=none src.txt dst.txt; echo rc=$?; cat dst.txt   # --update=none: never replace
rc=0
old
$ gvnix cp -v --remove-destination src.txt dst.txt; echo rc=$?; cat dst.txt   # unlink dst first, then write
removed 'dst.txt'
'src.txt' -> 'dst.txt'
rc=0
new
$ gvnix cp -f src.txt ro.txt; echo rc=$?; cat ro.txt        # -f: ro.txt was mode 000: replaced
rc=0
new
```

## 3. Links instead of copies, and what a source link means

| Flag | Meaning |
|---|---|
| `-l`, `--link` | a second name for the same file (a hard link) |
| `-s`, `--symbolic-link` | a link *to the name that was given* |
| `-P`, `-d` | never follow a source link (`-d` = `--no-dereference --preserve=links`) |
| `-L` | always follow it |
| `-H` | follow only the names given on the command line |

Last one wins, as in the reference (`cp -P -L` follows, `cp -L -P` does not).
A recursive copy that is not linking defaults to never following, anything else
to always (cp.c:1211-1218).

```sh
$ gvnix cp -l src.txt link.txt; ls -l link.txt | sed 's/  */ /g'   # -l: a hard link, a second name
-rw-r--r-- 2 alice staff 5 Nov 24 15:31 link.txt
$ gvnix cp -s src.txt slink.txt; ls -l slink.txt | sed 's/  */ /g'   # -s: a symbolic link to the name
lrwxrwxrwx 1 alice staff 7 Nov 24 15:31 slink.txt -> src.txt
$ gvnix cp -P link.txt copied.txt; ls -l copied.txt | sed 's/  */ /g'; readlink copied.txt   # -P: copy the link itself
lrwxrwxrwx 1 alice staff 8 Nov 24 15:31 copied.txt -> real.txt
real.txt
$ gvnix cp -L link.txt followed.txt; cat followed.txt   # -L: follow it, copy what it names
target
```

With `-s`, a destination that is a directory and a source given by an absolute
path behave as the reference's `cp.c:1777-1795` does; a source link named twice
is never a copy into itself.

## 4. Where the copy goes

| Form | Destination |
|---|---|
| `cp SRC DST` | `DST` (with `-T` it is always a name, never a directory) |
| `cp SRC… DIR` | `DIR/<basename of SRC…>`; with several sources the target **must** be a directory (pitfall 3): `cp: target 'x': Not a directory` |
| `-t DIR SRC…` | the target directory as an option |
| `-T SRC DST` | exactly one pair, no directory lookup |
| `--parents SRC… DIR` | `DIR/<whole source path>`, making the directories on the way and announcing them |

```sh
$ gvnix cp -v -t d a1.txt a2.txt; ls d   # -t d: the target directory as an option
'a1.txt' -> 'd/a1.txt'
'a2.txt' -> 'd/a2.txt'
a1.txt
a2.txt
$ gvnix cp -v -T a.txt d; echo rc=$?           # -T: d is a directory: refused
cp: cannot overwrite directory 'd' with non-directory
rc=1
$ gvnix cp -v --parents deep/sub/file.txt out; find out -type f   # --parents: the whole path, remade
deep -> out/deep
deep/sub -> out/deep/sub
'deep/sub/file.txt' -> 'out/deep/sub/file.txt'
out/deep/sub/file.txt
```

The two lines the directory names produce are **not quoted**, exactly as cp.c:2991
prints them; a plain pair always is.

## 5. Errors this build refuses by design

The card puts these out of scope, so `parse()` refuses them while `--help` still
lists them (`UsageError::unsupported`): `-i`/`--interactive`, `-b`/`--backup`,
`-S`, `--sparse`, `--reflink`, `--attributes-only`, `-x`, `-Z`, `--context`,
`--copy-contents`, `--strip-trailing-slashes`, and `--debug` (which the card lists
nowhere). An option the reference itself does not know gets the reference's message.

```sh
$ gvnix cp -i a.txt b.txt; echo rc=$?   # -i: refused by this build (section 8)
cp: option '-i' is not supported by gvnix yet
Try 'cp --help' for more information.
rc=1
$ gvnix cp -Q a b; echo rc=$?   # an unknown option: the reference's message
cp: invalid option -- 'Q'
Try 'cp --help' for more information.
rc=1
```

An option **value** the reference checks inside its option loop is reported before
an unknown option that follows it, as GNU's `getopt` loop does (api-0.80):

```sh
$ gvnix cp --update=bogus -Q; echo rc=$?   # a bad value is caught before -Q
cp: invalid argument ‘bogus’ for ‘--update’
Valid arguments are:
  - ‘all’
  - ‘none’
  - ‘older’
Try 'cp --help' for more information.
rc=1
```

## 6. The fields, and what makes them present

Schema `coreutils.cp@1`, in the card's order (append-only):

| # | Field | Type | Doc |
|---|---|---|---|
| 1 | `src` | Path | source |
| 2 | `dst` | Path | destination |
| 3 | `op` | Str | copy / link / symlink / mkdir / skip |

| When | Fields present |
|---|---|
| `-v` | `src`, `dst`, `op` |
| without `-v` | none: nothing is computed and nothing is emitted |

`op` is one of `copy` (data written), `link` (`-l`), `symlink` (`-s`), `mkdir`
(a directory made, including the ones `--parents` makes), `remove` (a destination
unlinked by `--remove-destination`/`-f`), `skip` (refused by `-n`/`--update=none`
or `-u`, or already represented by an earlier row). Plan lowering is `opaque`
and no pushdown is claimed: the copy is a side effect, not a query.

```sh
$ gvnix describe cp -v a.txt b.txt | head -12   # describe: -v makes rows, plan is opaque
{
  "applet": "cp",
  "lowering": "Opaque",
  "output": "Rows",
  "present": [
    "src",
    "dst",
    "op"
```

```sh
$ gvnix describe cp a.txt b.txt | sed -n '4,5p'   # without -v: no rows at all
  "output": "Bytes",
  "present": [],
$ gvnix help cp --actions   # the actions this command needs
#   cp.read                  Read    read each SOURCE: its metadata, and its contents unless -l/-s links it
#   cp.write                 Write   write the destination: a new file, or an existing one being replaced
#   cp.overwrite             Delete  -f / --remove-destination: remove the destination before opening it
#   cp.preserve_owner        Admin   -p / -a / --preserve=ownership: chown the destination to the source's owner
```

## 7. The same report as data

```sh
$ gvnix cp -v a.txt b.txt --emit jsonl   # the -v report as JSONL
{"src":"a.txt","dst":"b.txt","op":"copy"}
$ gvnix cp -rv s dst --emit jsonl   # every copy in a tree, as rows
{"src":"s","dst":"dst","op":"mkdir"}
{"src":"s/one.txt","dst":"dst/one.txt","op":"copy"}
{"src":"s/sub","dst":"dst/sub","op":"mkdir"}
{"src":"s/sub/two.txt","dst":"dst/sub/two.txt","op":"copy"}
```

`--sql` runs after this stage, over those fields — a query naming them without
`-v` is a plan-time error, because without `-v` the stage makes none present:

```sh
$ gvnix cp -rv s dst2 --emit jsonl --sql "WHERE op = 'mkdir'"   # --sql keeps only the mkdir rows
{"src":"s","dst":"dst2","op":"mkdir"}
{"src":"s/sub","dst":"dst2/sub","op":"mkdir"}
$ gvnix cp -v a.txt b.txt --select dst --emit jsonl   # --select keeps one field
{"dst":"b.txt"}
$ gvnix cp -v a.txt q.txt --select "dst AS to"      # the projection writes its own text
q.txt
```

Routing puts the matching rows in a named port and the rest on stdout; error
records carry `errno`/`code`, so a copy that failed can be routed too:

```sh
$ gvnix cp -rv s dst2 --out_Dirs="op = 'mkdir'" --port Dirs=file:dirs.jsonl --emit jsonl   # mkdir rows land in dirs.jsonl
{"src":"s/sub/two.txt","dst":"dst2/sub/two.txt","op":"copy"}
{"src":"s/one.txt","dst":"dst2/one.txt","op":"copy"}
$ cat dirs.jsonl
{"src":"s","dst":"dst2","op":"mkdir"}
{"src":"s/sub","dst":"dst2/sub","op":"mkdir"}
$ gvnix cp -v a.txt b2.txt --explain | head -6   # --explain: the plan, nothing is run
stage 1: cp -v a.txt b2.txt --explain
  runs: in process
  input: bytes
  output: rows coreutils.cp {src, dst, op}
  lowering: opaque
actions:
```

`gvnix run 'cp -v s d | …'` works the same way: the rows are this stage's output,
and the copy itself has already happened when the next stage sees the first row.

## 8. What `cp` does *not* do here, and what is planned

| Behaviour | Status |
|---|---|
| `-i`/`--interactive`, `-b`/`--backup`, `-S`, `--sparse`, `--reflink`, `--attributes-only`, `-x`, `-Z`, `--context`, `--copy-contents`, `--strip-trailing-slashes` | refused (card §3); planned as their own scope in a later round |
| attributes outside the `user.*` namespace — `security.*` (file capabilities), `trusted.*`, and POSIX ACLs | the `user.*` half of `--preserve=xattr`, `--preserve=all` and `-a` is done; these names cannot be written or measured on any machine this project runs on, so the reference's handling of them is not reproduced (NOTES.md difference 1, its open question 1) |
| `--debug` | refused: not in the card's §2 at all |
| `--parents` with a source ending in `/..` | the reference creates the literal `..` component and reports `File exists`; this build stops at the parent (NOTES.md) |
| `POSIXLY_CORRECT` | not read (not in the card) |
