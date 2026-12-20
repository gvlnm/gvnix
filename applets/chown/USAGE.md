# `chown` usage

Source: docs/applets/chown.md (spec card) — behaviour is settled there, not here.

`gvnix chown` changes file owner and group exactly as GNU `chown` 9.4 does, and reports
every file it processed as typed fields you can filter, reformat, route and count. The
options every command shares (`--sql`, `--select`, `--emit`, routing, ports, `explain`)
are explained once in [../USAGE.md](../USAGE.md); this page shows them on `chown`.
Everything below was run; the output shown is the output it produced. The file names are
those of that test directory, and the ids are those of the user who ran it (`alice`, uid
and gid 1000, also a member of `adm`, gid 4).

## 1. As GNU `chown`

```sh
gvnix chown 1000 notes.txt                # the owner, by number
gvnix chown :adm notes.txt                # the group, by name: allowed for a group you belong to
gvnix chown 1000:1000 notes.txt src       # both, by number, for several files
gvnix chown alice: notes.txt               # `OWNER:` also takes that user's login group
gvnix chown :staff notes.txt               # only the group, by name
gvnix chown -h 1000 link                  # -h: the symbolic link itself, not its target
gvnix chown --no-dereference 1000 link    # the same, spelled out
gvnix chown 1000 link                     # the default: the target, reported under the link's name
gvnix chown -R 1000 src                   # -R: walk; the links inside are changed themselves
gvnix chown -RH 1000 link-to-src          # -H: a link *named on the command line* is walked
gvnix chown -RL 1000 src                  # -L: walk every link to a directory
gvnix chown -RP 1000 src                  # -P: walk none (the default with -R)
gvnix chown -c :adm notes.txt             # -c: report only a real change
gvnix chown -v 1000:1000 notes.txt src    # -v: report every file, changed or not
gvnix chown -f 1000 missing               # -f (--quiet, --silent): hide the errors; rc still says it failed
gvnix chown --reference=ref notes.txt     # take another file's owner and group
gvnix chown --from=0 1000 notes.txt       # change it only if it is still root's
gvnix chown -R --preserve-root /          # refuse to walk into / (needs root)
gvnix chown -R --no-preserve-root /       # do walk into / (never try this)
gvnix chown -- --weird                    # a file whose name starts with a dash
gvnix chown -v 1000 -                     # a file named `-`, not standard input
```

Only root may give a file another **owner**; anyone may give it a **group** they belong to
and that the file's owner allows. So on an ordinary account, changing the owner to someone
else fails — and, as GNU does, the failure is reported per file and the run continues:

```console
$ gvnix chown root notes.txt   # only root may change the owner: refused, per file
chown: changing ownership of 'notes.txt': Operation not permitted
$ echo $?
1
```

With `-v` the report line comes on **stdout** and the diagnostic on stderr, in that order,
as GNU's `printf`/`error` pair does:

```console
$ gvnix chown -v root notes.txt   # -v: the failed change is still reported
chown: changing ownership of 'notes.txt': Operation not permitted
failed to change ownership of 'notes.txt' from alice to root
$ echo $?
1
```

The owner spec is resolved before any file is touched, so a name that is not a name leaves
the files alone:

```console
$ gvnix chown nouser notes.txt   # an unknown user: refused before any file is touched
chown: invalid user: ‘nouser’
$ gvnix chown :nogroup-xyz notes.txt   # an unknown group: the same
chown: invalid group: ‘:nogroup-xyz’
$ gvnix chown 1000: notes.txt   # a number has no login group to look up
chown: invalid spec: ‘1000:’
```

`1000:` is an error because the login group of a *number* cannot be looked up: the `:`
form means "and that user's login group", and there is no user to ask (`userspec.c:
160-166`). `OWNER.` behaves like `OWNER:` — with a warning, because GNU prefers `:`:

```console
$ gvnix chown alice. notes.txt   # `.` works like `:`, with a warning
chown: warning: '.' should be ':': ‘alice.’
$ echo $?
0
```

…while `1000.` is refused as an unknown user, which is what GNU reports: the message names
the whole spec as it was first tried, not the second reading of it.

A report line always names the parts the request touches. `:adm` changes the group and
leaves the owner, and because the group was named, the line uses GNU's owner-including
wording with an empty owner part; `:4`, the same group as a number, uses GNU's
group-only wording:

```console
$ gvnix chown -c :adm notes.txt   # -c: only real changes are reported (was alice:staff)
changed ownership of 'notes.txt' from alice:staff to :adm
$ gvnix chown -v :4 notes.txt   # a group by number: group-only wording

group of 'notes.txt' retained as adm
$ gvnix chown -v :adm notes.txt   # now alice:adm, so the line names both parts
ownership of 'notes.txt' retained as alice:adm
```

With `-R` the walk changes a directory **after** everything under it, which is what GNU's
`fts` does (`chown-core.c:303-321`) and the opposite order from `gvnix chmod -R`:

```console
$ gvnix chown -Rv 1000 src   # the walk changes the directory after what is under it
ownership of 'src/a.rs' retained as alice
ownership of 'src' retained as alice
```

Everything the walk *finds* is reached through the open descriptor of the directory that
listed it — the listing, each entry's `stat`, the descent, and the `chown` itself
(`DirHandle::entries`, `metadata_at`, `open_dir_at`/`open_dir_at_following`,
`set_owner_at`, api-0.53/0.56) — so a directory renamed and replaced by a symbolic link
while the walk runs cannot move the changes out of the tree. Only an **operand**, named on
the command line, is reached by path, because that is the one entry GNU follows a link for
(`FTS_COMFOLLOW`). The name printed stays the path spelled from the operand in both cases,
as `fts_path` prints it.

The traversal flags only matter with `-R`. A link named on the command line is walked with
`-H`; a link inside the tree is not, and the link itself is what changes — because `-R`
without `-H`/`-L` also implies `-h` (`chown.c:231-240`):

```console
$ gvnix chown -Rv 1000 link-to-src   # -R alone: the link itself is changed
ownership of 'link-to-src' retained as alice
$ gvnix chown -RvH 1000 link-to-src   # -H: the named link is walked
ownership of 'link-to-src/a.rs' retained as alice
ownership of 'link-to-src' retained as alice
```

`-R --dereference` without `-H` or `-L` contradicts itself, and GNU says so in its own
line, with no `Try` line and status 1:

```console
$ gvnix chown -R --dereference 1000 src   # contradicts itself: GNU's own line
chown: -R --dereference requires either -H or -L
$ echo $?
1
```

`--from` compares against the file as it is found — a link's target when the link is being
dereferenced. A file that does not match is left alone, and `-v` says it retained what it
has without any diagnostic:

```console
$ gvnix chown -v --from=0 1000 notes.txt   # not root's: left alone, exit 0
ownership of 'notes.txt' retained as alice
```

`--reference=RFILE` asks for both parts, by the ids of that file, and names them:

```console
$ gvnix chown -v --reference=ref notes.txt   # --reference: both parts from that file
ownership of 'notes.txt' retained as alice:staff
```

## 2. Fields

`gvnix help chown --schema -v root notes.txt` shows them. **Nothing is computed without
`-v` or `-c`**: a plain `chown` run reports nothing in GNU either, so it emits no rows.

```console
$ gvnix help chown --schema -v root notes.txt   # --schema: what -v/-c compute
coreutils.chown@1
  path             Path       Free      linux,macos,windows,other-unix the file, spelled as its operand or the walk named it
  old_owner        Str        Lookup    linux,macos,other-unix       the owner it had, part by part as the request touches them; null when its attributes were not read
  new_owner        Str        Free      linux,macos,other-unix       the owner asked for, exactly as GNU's message spells it: USER[:GROUP], or a bare number when only a group was asked for by number; null when nothing was asked
  changed          Bool       Free      linux,macos,windows,other-unix whether the ownership changed; null when the attempt failed or its result is unknown
```

| Field | Type | |
|---|---|---|
| `path` | path | the file, spelled as its operand or as the walk named it |
| `old_owner` | str | the owner it had — `USER`, `GROUP`, or `USER:GROUP`, whichever parts the request touches; null when its attributes were not read |
| `new_owner` | str | the owner asked for, in the same shape — a group asked for by number is the bare number GNU prints for it; null when nothing was asked (`chown : f`) |
| `changed` | bool | whether the ownership really changed; null when the attempt failed or its result is unknown |

The two strings are the ones GNU builds for its own report (`chown-core.c:120-137`), so
they name a user or group when the id has one in this system's databases and otherwise
give the number — `new_owner` byte for byte, `old_owner` with only the parts the request
touches (`chown-core.c:171-173`). Nothing is added to them. In particular a group asked
for **as a number, with no owner part**, is stored as the bare number GNU prints, which is
the same string as an owner asked for by number:

```console
$ gvnix chown -v :1000 notes.txt --emit jsonl   # group only: new_owner is the bare number
{"path":"notes.txt","old_owner":"alice","new_owner":"1000","changed":false}
$ gvnix chown -v 1000 notes.txt   # the owner only, the same number
ownership of 'notes.txt' retained as alice
```

The first prints `group of …`, the second `ownership of …`, and both rows carry
`"new_owner":"1000"`. Which line is printed follows the **request**, exactly
as it does in GNU, where `describe_change` tests `user ?` and `group ?`
(`chown-core.c:176-196`) — two values that are the same for every file of one run — and
not the file: `text::parts_of_request` reads it from the arguments the formatter was built
for (04 §9). A row that said `4:` instead would promise a distinction GNU's own text does
not draw, and the schema is append-only after the merge.

`old_owner` is null exactly when the row's file was never read: a name that is not there,
or a directory the walk could not open. That is also how a failed change is worded — the
short form, without `from`:

```console
$ gvnix chown -v 1000 nope notes.txt --emit jsonl   # a missing name: null old_owner
chown: cannot access 'nope': No such file or directory
{"path":"nope","old_owner":null,"new_owner":"1000","changed":null}
{"path":"notes.txt","old_owner":"alice","new_owner":"1000","changed":false}
```

```console
$ gvnix chown -Rv 1000 src --select path,changed   # --select projects the fields
src/a.rs	false
src	false
```

## 3. Filter, sort, aggregate

```console
$ gvnix chown -Rv :adm src --sql "WHERE changed" --emit jsonl   # which files really changed
{"path":"src/a.rs","old_owner":"alice:staff","new_owner":":adm","changed":true}
{"path":"src","old_owner":"alice:staff","new_owner":":adm","changed":true}
$ gvnix chown -Rv :adm src --sql "SELECT count(*) AS n WHERE NOT changed"   # a count too
2
$ gvnix chown -Rv 1000 src --sql "SELECT path, new_owner ORDER BY path"   # ORDER BY works too
src    	1000
src/a.rs	1000
$ gvnix chown -v root notes.txt --select 'path AS file,changed'   # AS renames a field
notes.txt	false
```

A `--sql` fragment runs **after** the walk: the files are still chowned; what is filtered
is what you are told about. `WHERE changed` is therefore "which files really changed", not
"which files were touched". Use `--dry-run` to see a plan without running it (§7).

Asking for a field a plain run does not compute is a plan error, before anything is
changed:

```console
$ gvnix chown 1000 notes.txt --select path   # a field plain runs do not compute: plan error
chown: --select 'path': column 8: field 'path' is not computed by chown with these arguments
```

## 4. Other formats

```console
$ gvnix chown -Rv 1000 src --emit tsv --select path,old_owner,new_owner   # --emit tsv
path	old_owner	new_owner
src/a.rs	alice	1000
src	alice	1000
$ gvnix chown -Rv root src --emit 'fmt:{path}  {new_owner}'   # fmt: your own line
chown: changing ownership of 'src/a.rs': Operation not permitted
chown: changing ownership of 'src': Operation not permitted
src/a.rs  root
src  root
```

An id that this system has no name for appears as its number in every format, because the
name is looked up for the report and the number is what remains. To get GNU's own text,
leave `--emit` alone: `-v` and `-c` print the reference's lines (§1).

## 5. Route in one pass

```console
$ gvnix chown -v root notes.txt --out_Refused='changed IS NULL' --port 'Refused=file:refused.jsonl'   # --out_ splits rows
chown: changing ownership of 'notes.txt': Operation not permitted
$ cat refused.jsonl   # the refused row went to the file
failed to change ownership of 'notes.txt' from alice to root
$ gvnix chown 1000 nope --err_Missing='errno = "ENOENT"' --port 'Missing=file:missing.jsonl?format=jsonl'   # --err_ routes errors
$ cat missing.jsonl
{"applet":"chown","path":"nope","errno":"ENOENT","code":2,"message":"cannot access 'nope': No such file or directory","lineno":null}
```

The row and the error are two different things: the first is what `-v` says about a file
whose `chown` was refused, the second is the failed `chown` or `stat` itself as an error
record, with `applet`, `path`, `errno`, `code` and `message` (04 §8). Routing an error
record to a port takes it away from standard error. `changed IS NULL` is the predicate for
"a change was asked for and did not happen" — `changed = NULL` is never true, as in SQL.

## 6. In pipelines

`chown` reads no input port and writes only what `-v`/`-c` report, so in a pipeline it
drops what comes in and passes its report on — the same as a shell pipeline with GNU
`chown`:

```console
$ gvnix run 'chown -Rv 1000 src | wc -l'   # the report counts as rows
2
$ gvnix chown -Rv 1000 src --emit jsonl | gvnix from jsonl --sql 'WHERE NOT changed' --select path   # rows into another stage
{"path":"src/a.rs"}
{"path":"src"}
```

## 7. Look before running

```console
$ gvnix actions chown -R root src   # actions: one Admin per operand
{
  "actions": [
    {
      "attrs": { "recursive": true },
      "class": "Admin",
      "name": "chown.set_owner",
      "resources": [ { "path": "src" } ]
    }
  ],
  "applet": "chown"
}
$ gvnix chown -Rv 1000 src --dry-run --stats   # --dry-run: the plan, not the change
stage 1: chown -Rv 1000 src --dry-run --stats
  runs: in process
  input: bytes
  output: rows coreutils.chown {path, old_owner, new_owner, changed}
  lowering: opaque
actions:
  chown.set_owner (Admin) src
authorization: allowed
estimate: reads 0 file(s), 0 bytes (directories and standard input not counted)
$ gvnix help chown --actions   # help: what the action means
  chown.set_owner          Admin   set the owner and/or group of each FILE operand, and of everything under it with -R; the ids and the recursion are the action's attributes
```

One action, because `chown` is an Effect applet: `Admin` on every operand (spec card §5).
`Admin`, not `Write`: changing who owns a file is a change to the file's ownership, not to
its contents — the same class `chmod` asks for when it touches the special bits. With `-R`
the action carries `recursive: true`, and the walk also asks the policy before entering a
directory it found by itself (`ctx.authorize_path`, 04 §4) — that is what keeps a fuzzed
`chown -R 1000 /` inside its own directory.

The `uid`/`gid` attributes are recorded when the *arguments* give them, which means a
number spelled in the spec (`1000`, `:50`, `1000:50`). A user or group **name** carries no
id attribute: `actions()` is pure and `PlanCtx` reaches no user database (04 §2), and the
same is true of `--reference=RFILE`, whose ids come from a `stat`. The request itself is
still in the audit trail as the operand list, and the ids actually used are the
`new_owner` of every `-v` row.

## 8. Planned

- Nothing for the GNU options: all of spec card §2 is supported and §3 lists nothing out of
  scope — including `--dereference`, which the card's `-h, --no-dereference` row implies
  and GNU's `long_options` table has.
- [CONTRACT_REQUEST.md](CONTRACT_REQUEST.md) asked for one thing the core did not have:
  `DirHandle::set_owner_at` (and `open_dir_at_following` for a `-L`/`-H` descent). **api-0.56
  answered both**, and the `-R` walk uses them: every entry it found is reached through the
  descriptor of its directory, and only an operand is reached by path (NOTES.md, "How the
  walk reaches an entry"). Nothing outside the card's §2 is planned.
- `--help` and `--version` print gvnix's text, as in every applet (NOTES.md).
