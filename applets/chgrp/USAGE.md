# `chgrp` usage

Source: docs/applets/chgrp.md (spec card) — behaviour is settled there, not here.

`gvnix chgrp` changes the group of files exactly as GNU `chgrp` 9.4 does, and reports every
file it processed as typed fields you can filter, reformat, route and count. The options
every command shares (`--sql`, `--select`, `--emit`, routing, ports, `explain`) are
explained once in [../USAGE.md](../USAGE.md); this page shows them on `chgrp`. Everything
below was run; the output shown is the output it produced. The file names are those of that
test directory, and the ids are those of the user who ran it (`alice`, uid and gid 1000,
also a member of `adm`, gid 4).

## 1. As GNU `chgrp`

```sh
gvnix chgrp 1000 notes.txt                # the group, by number
gvnix chgrp adm notes.txt                 # the group, by name: allowed for a group you belong to
gvnix chgrp 4 notes.txt src               # several files, by number
gvnix chgrp -h 1000 link                  # -h (--no-dereference): the symbolic link itself, not its target
gvnix chgrp 1000 link                     # the default: the target, reported under the link's name
gvnix chgrp -R 1000 src                   # -R: walk; the links inside are changed themselves
gvnix chgrp -RH 1000 link-to-src          # -H: a link *named on the command line* is walked
gvnix chgrp -RL 1000 src                  # -L: walk every link to a directory
gvnix chgrp -RP 1000 src                  # -P: walk none (the default with -R)
gvnix chgrp -c adm notes.txt              # -c: report only a real change
gvnix chgrp -v 1000 notes.txt src         # -v: report every file, changed or not
gvnix chgrp -f 1000 missing               # -f (--quiet, --silent): hide the errors; rc still says it failed
gvnix chgrp --reference=ref notes.txt     # take another file's group
gvnix chgrp -R --preserve-root /          # refuse to walk into / (needs root)
gvnix chgrp -R --no-preserve-root /       # do walk into / (never try this)
gvnix chgrp -- --weird                    # a file whose name starts with a dash
gvnix chgrp -v 1000 -                     # a file named `-`, not standard input
```

Only a member of the target group may give a file to it (and root may give anything), so on
an ordinary account, changing the group to one you are not in fails — and, as GNU does, the
failure is reported per file and the run continues:

```console
$ gvnix chgrp root notes.txt   # root is not your group: refused, per file
chgrp: changing group of 'notes.txt': Operation not permitted
$ echo $?
1
```

With `-v` the report line comes on **stdout** and the diagnostic on stderr, in that order,
as GNU's `printf`/`error` pair does:

```console
$ gvnix chgrp -v root notes.txt   # -v: the failed change is still reported
chgrp: changing group of 'notes.txt': Operation not permitted
failed to change group of 'notes.txt' from adm to root
$ echo $?
1
```

The group is resolved before any file is touched, so a name that is not a name leaves the
files alone:

```console
$ gvnix chgrp nogrpxyz notes.txt   # an unknown group: refused before any file is touched
chgrp: invalid group: ‘nogrpxyz’
$ echo $?
1
```

A number is a number — `1000.`, `1e3` and values that do not fit are refused rather than
guessed (GNU's `strtoumax` plus a range check), and a leading `:` is not stripped the way
`chown`'s user part is:

```console
$ gvnix chgrp 1000. notes.txt   # a trailing dot: a number is a number, no guessing
chgrp: invalid group: ‘1000.’
```

The empty GROUP asks for no group at all; the file's group is retained and nothing is
read, which is why the line names no old group:

```console
$ gvnix chgrp -v '' notes.txt   # an empty GROUP: nothing asked, nothing read
ownership of 'notes.txt' retained
```

With `-R` the walk changes a directory **after** everything under it, which is what GNU's
`fts` does (`chown-core.c:303-321`) and the opposite order from `gvnix chmod -R`:

```console
$ gvnix chgrp -Rv 1000 src   # the walk changes the directory after what is under it
group of 'src/sub/b.rs' retained as staff
group of 'src/sub' retained as staff
group of 'src/a.rs' retained as staff
group of 'src' retained as staff
```

Everything the walk *finds* is reached through the open descriptor of the directory that
listed it — the listing, each entry's `stat`, the descent, and the `chown` itself
(`DirHandle::entries`, `metadata_at`, `open_dir_at`/`open_dir_at_following`,
`set_owner_at`) — so a directory renamed and replaced by a symbolic link while the walk
runs cannot move the changes out of the tree. Only an **operand**, named on the command
line, is reached by path, because that is the one entry GNU follows a link for
(`FTS_COMFOLLOW`). The name printed stays the path spelled from the operand in both cases.

The traversal flags only matter with `-R`, and `-R` without `-H`/`-L` implies `-h` for what
it walks (`chgrp.c:231-240`): a link inside the tree changes itself and is not descended,
while `-H` walks the link *named on the command line* and `-L` walks every link:

```console
$ gvnix chgrp -Rv 1000 link-to-src   # -R alone: the link itself is changed
group of 'link-to-src' retained as staff
```

`-R --dereference` without `-H` or `-L` contradicts itself, and GNU says so in its own
line, with no `Try` line and status 1:

```console
$ gvnix chgrp -R --dereference 1000 src   # contradicts itself: GNU's own line
chgrp: -R --dereference requires either -H or -L
$ echo $?
1
```

`--reference=RFILE` asks for RFILE's group — always read with the link followed — and
names it:

```console
$ gvnix chgrp -v --reference=notes.txt src/a.rs   # --reference: notes.txt's group
changed group of 'src/a.rs' from staff to adm
```

`--from` is a uutils extension, not GNU's; like GNU, `chgrp` refuses it:

```console
$ gvnix chgrp --from=x 4 notes.txt   # --from is not GNU's: refused
chgrp: unrecognized option '--from=x'
Try 'chgrp --help' for more information.
```

## 2. Fields

`gvnix help chgrp --schema -v 4 notes.txt` shows them. **Nothing is computed without
`-v` or `-c`**: a plain `chgrp` run reports nothing in GNU either, so it emits no rows.

```console
$ gvnix help chgrp --schema -v 4 notes.txt   # --schema: what -v/-c compute
coreutils.chgrp@1
  path             Path       Free      linux,macos,windows,other-unix the operand or the walked path, spelled as the walk named it
  old_group        Str        Lookup    linux,macos,other-unix       the group it had (a name, else the number); null when its attributes were not read
  new_group        Str        Free      linux,macos,other-unix       the group asked for, exactly as GNU's message spells it: the name as written, the decimal for a number; null when nothing was asked
  changed          Bool       Free      linux,macos,windows,other-unix whether the group changed; null when the attempt failed or its result is unknown
```

| Field | Type | |
|---|---|---|
| `path` | path | the file, spelled as its operand or as the walk named it |
| `old_group` | str | the group it had — the name when this system has one, else the number; null when its attributes were not read |
| `new_group` | str | the group asked for, exactly as GNU's message spells it — the name as written, the decimal for a number; null when nothing was asked (`chgrp '' f`) |
| `changed` | bool | whether the group really changed; null when the attempt failed or its result is unknown |

The two strings are the ones GNU builds for its own report (`chown-core.c:120-137`), so
they name a group when the id has one in this system's databases and otherwise give the
number. A group asked for **as a number** is stored as the bare number GNU prints:

```console
$ gvnix chgrp -v 1000 notes.txt --emit jsonl   # a number: new_group is the bare number
{"path":"notes.txt","old_group":"staff","new_group":"1000","changed":false}
$ gvnix chgrp -v adm notes.txt --emit jsonl   # a name: the name as written
{"path":"notes.txt","old_group":"staff","new_group":"adm","changed":false}
```

`old_group` is null exactly when the row's file was never read: an empty GROUP (which asks
for nothing, so GNU never stats the file), a name that is not there, or a directory the
walk could not open. That is also how a failed change is worded — the short form, without
`from`:

```console
$ gvnix chgrp -v 1000 nope --emit jsonl   # a missing name: null old_group
chgrp: cannot access 'nope': No such file or directory
{"path":"nope","old_group":null,"new_group":"1000","changed":null}
```

## 3. Filter, sort, aggregate

```console
$ gvnix chgrp -Rv 1000 src --sql "SELECT count(*) AS n WHERE NOT changed"   # a count too
4
$ gvnix chgrp -Rv 1000 src --sql 'SELECT path, changed ORDER BY path'   # ORDER BY works too
src	false
src/a.rs	false
src	sub	false
src/sub/b.rs	false
```

A `--sql` fragment runs **after** the walk: the files are still chgrpped; what is filtered
is what you are told about. Use `--dry-run` to see a plan without running it (§7).

Asking for a field a plain run does not compute is a plan error, before anything is
changed:

```console
$ gvnix chgrp 1000 notes.txt --select path   # a field plain runs do not compute: plan error
chgrp: --select 'path': column 8: field 'path' is not computed by chgrp with these arguments
```

## 4. Other formats

```console
$ gvnix chgrp -v 1000 notes.txt --emit tsv --select path,old_group,new_group   # --emit tsv
path	old_group	new_group
notes.txt	staff	1000
$ gvnix chgrp -v root notes.txt --emit 'fmt:{path}  {new_group}'   # fmt: your own line
chgrp: changing group of 'notes.txt': Operation not permitted
notes.txt  root
```

An id that this system has no name for appears as its number in every format, because the
name is looked up for the report and the number is what remains. To get GNU's own text,
leave `--emit` alone: `-v` and `-c` print the reference's lines (§1).

## 5. Route in one pass

```console
$ gvnix chgrp -v root notes.txt --out_Refused='changed IS NULL' --port 'Refused=file:refused.txt'   # --out_ splits rows
chgrp: changing group of 'notes.txt': Operation not permitted
$ cat refused.txt   # the refused row went to the file
failed to change group of 'notes.txt' from adm to root
$ gvnix chgrp 1000 nope --err_Missing='errno = "ENOENT"' --port 'Missing=file:missing.jsonl?format=jsonl'   # --err_ routes errors
$ cat missing.jsonl
{"applet":"chgrp","path":"nope","errno":"ENOENT","code":2,"message":"cannot access 'nope': No such file or directory","lineno":null}
```

The row and the error are two different things: the first is what `-v` says about a file
whose `chgrp` was refused, the second is the failed `chgrp` or `stat` itself as an error
record, with `applet`, `path`, `errno`, `code` and `message`. Routing an error record to a
port takes it away from standard error. `changed IS NULL` is the predicate for "a change
was asked for and did not happen" — `changed = NULL` is never true, as in SQL.

## 6. In pipelines

`chgrp` reads no input port and writes only what `-v`/`-c` report, so in a pipeline it
drops what comes in and passes its report on — the same as a shell pipeline with GNU
`chgrp`:

```console
$ gvnix run 'chgrp -Rv 1000 src | wc -l'   # the report counts as rows
4
$ gvnix chgrp -Rv 1000 src --emit jsonl | gvnix from jsonl --sql 'WHERE NOT changed' --select path   # rows into another stage
{"path":"src/sub/b.rs"}
{"path":"src/sub"}
{"path":"src/a.rs"}
{"path":"src"}
```

## 7. Look before running

```console
$ gvnix actions chgrp -R 4 src   # actions: one Admin per operand, gid an attribute
{
  "actions": [
    {
      "attrs": { "gid": 4, "recursive": true },
      "class": "Admin",
      "name": "chgrp.set_group",
      "resources": [ { "path": "src" } ]
    }
  ],
  "applet": "chgrp"
}
$ gvnix chgrp -Rv 4 src --dry-run --stats   # --dry-run: the plan, not the change
stage 1: chgrp -Rv 4 src --dry-run --stats
  runs: in process
  input: bytes
  output: rows coreutils.chgrp {path, old_group, new_group, changed}
  lowering: opaque
actions:
  chgrp.set_group (Admin) src
authorization: allowed
estimate: reads 0 file(s), 0 bytes (directories and standard input not counted)
$ gvnix help chgrp --actions   # help: what the actions mean
  chgrp.set_group          Admin   set the group of each FILE operand, and of everything under it with -R; the gid and the recursion are the action's attributes
  chgrp.read_reference     Read    with --reference=RFILE, stat RFILE to take its group
```

One action per operation, because `chgrp` is an Effect applet: `Admin` on every operand
(spec card §5). `Admin`, not `Write`: changing who a file belongs to is a change to its
ownership, not to its contents. With `-R` the action carries `recursive: true`, and the
walk also asks the policy before entering a directory it found by itself — that is what
keeps a fuzzed `chgrp -R 1000 /` inside its own directory. `--reference` adds a second,
`Read` action on RFILE.

The `gid` attribute is recorded when the *arguments* give it, which means a number spelled
in the spec (`4`, `1000`). A group **name** carries no gid attribute: `actions()` is pure
and `PlanCtx` reaches no group database, and the same is true of `--reference=RFILE`, whose
gid comes from a `stat`. The request itself is still in the audit trail as the operand
list, and the ids actually used are the `new_group` of every `-v` row.

## 8. Planned

- Nothing for the GNU options: all of spec card §2 is supported and §3 lists nothing out of
  scope — including `--dereference`, which the card's `-h, --no-dereference` row implies
  and GNU's `long_options` table has.
- `--from` stays out: it is a uutils extension GNU's `chgrp` does not have, and refusing
  it is GNU's own behaviour (golden case `chgrp-from`).
- `--help` and `--version` print gvnix's text, as in every applet (NOTES.md).