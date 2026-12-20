# `chmod` usage

Source: docs/applets/chmod.md (spec card) — behaviour is settled there, not here.

`gvnix chmod` changes file modes exactly as GNU `chmod` 9.4 does, and reports each file it
touched as typed fields you can filter, reformat, route and count. The options every command
shares (`--sql`, `--select`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `chmod`. Everything below was run; the
output shown is the output it produced.

## 1. As GNU `chmod`

```sh
gvnix chmod 644 notes.txt                  # octal mode
gvnix chmod 0755 notes.txt                 # leading zero is allowed
gvnix chmod u+x,g-w notes.txt              # symbolic, several clauses
gvnix chmod a+rX notes.txt src             # X: execute only for a directory, or if it already has one
gvnix chmod -0700 notes.txt                # GNU's other form: an operator and an octal mask
gvnix chmod +0004 notes.txt                # …add the bits of a mask, whatever the umask is
gvnix chmod +x notes.txt                   # no ugoa: the clause is filtered through the umask
gvnix chmod -w notes.txt                   # an option-shaped mode: take the write bits away
gvnix chmod -u+x,-w notes.txt              # a mode with a comma in one word — that is one mode
gvnix chmod -R go-rwx src                  # -R: walk, without following symbolic links
gvnix chmod -c 644 notes.txt               # -c: report only a real change
gvnix chmod -v 755 notes.txt src/b.txt     # -v: report every file, changed or not
gvnix chmod -f 755 nofile                  # -f (--quiet, --silent): hide the errors; rc still says it failed
gvnix chmod --reference=ref notes.txt      # copy another file's bits
gvnix chmod -R --preserve-root /           # refuse to walk into / (needs root)
gvnix chmod -R --no-preserve-root /        # do walk into / (never try this)
gvnix chmod -- --weird                     # a file whose name starts with a dash
gvnix chmod -v 600 -                       # a file named `-`, not standard input
gvnix chmod -Z 755 notes.txt               # refused: not a GNU chmod option
```

The mode is applied to each file's **own current mode**, so `g-w` removes group write
wherever it is and changes nothing else. A clause with no `ugoa` part (`+x`, `-w`) is applied
through the run's umask, and when the umask keeps a bit the clause asked to remove, GNU says
so — this one is `umask 022` with a `0777` file:

```console
$ gvnix chmod -v -w file   # -w through umask 022: GNU warns, exit 1
mode of 'file' changed from 0777 (rwxrwxrwx) to 0577 (r-xrwxrwx)
chmod: file: new permissions are r-xrwxrwx, not r-xr-xr-x
$ echo $?
1
```

With `-R`, a symbolic link named on the command line is followed, and a symbolic link found
*inside* the tree is left alone:

```console
$ gvnix chmod -Rv a+rX src   # -R walks; links inside are left alone
mode of 'src' retained as 0775 (rwxrwxr-x)
mode of 'src/a.rs' changed from 0600 (rw-------) to 0644 (rw-r--r--)
mode of 'src/b.txt' retained as 0444 (r--r--r--)
```

The special bits are printed the way `ls` prints them, `s`/`t` when the execute bit of the
same triplet is set and `S`/`T` when it is not — `chmod u+s` on a `0444` file is
`4444 (r-Sr--r--)`. An octal mode does not clear a directory's inherited setgid bit; that is
GNU's rule, not a omission.

The refused options are refused with GNU's own message (`chmod -Z` and `chmod -H` are not in
GNU's optstring):

```console
$ gvnix chmod -H 755 notes.txt   # not in GNU's optstring: refused
chmod: invalid option -- 'H'
Try 'chmod --help' for more information.
```

## 2. Fields

`gvnix help chmod --schema -v 755 notes.txt` shows them. **Nothing is computed without
`-v` or `-c`**: a plain `chmod` run reports nothing in GNU either, so it emits no rows.

| Field | Type | |
|---|---|---|
| `path` | path | the file, spelled as its operand or as the walk named it |
| `old_mode` | mode | its permission bits before; null when it was not chmodded |
| `new_mode` | mode | the permission bits asked for; null when it was not chmodded |
| `changed` | bool | whether the bits really changed; null when the attempt failed or is unknown |

A mode is a `Mode`, not a string: `0644` is `420` and `1777` is `1023` in every structured
format (04 §5). The `TextFormatter` is what prints GNU's `0644 (rw-r--r--)`.

`changed` is the result of the reference's own check, which re-reads the file when the
requested mode has unusual bits — the system may have cleared them — so `changed: false` can
come with a successful `chmod` (that is the `-c` rule: report only a change that happened).

```console
$ gvnix chmod -Rv 755 src --select path,changed   # --select projects the fields
src       true
src/a.rs  true
src/b.txt true
```

## 3. Filter, sort, aggregate

```console
$ gvnix chmod -Rv 755 src --sql "WHERE changed"   # which files really changed
mode of 'src' changed from 0775 (rwxrwxr-x) to 0755 (rwxr-xr-x)
mode of 'src/a.rs' changed from 0600 (rw-------) to 0755 (rwxr-xr-x)
mode of 'src/b.txt' changed from 0444 (r--r--r--) to 0755 (rwxr-xr-x)
$ gvnix chmod -Rv 755 src --sql "SELECT path WHERE NOT changed ORDER BY path"   # nothing left: no rows
$ gvnix chmod -Rv 755 src --sql "SELECT count(*) AS n WHERE changed"   # a count too
3
$ gvnix chmod -v 755 notes.txt --select 'path AS file,changed'   # AS renames a field
notes.txt     true
```

A `--sql` fragment runs **after** the walk: the files are still chmodded; what is filtered is
what you are told about. `WHERE` on `changed` is therefore "which files really changed", not
"which files will be touched". Use `--dry-run` to see a plan without running it (§7).

Asking for a field a plain run does not compute is a plan error, before anything is changed:

```console
$ gvnix chmod 755 notes.txt --select path   # a field plain runs do not compute: plan error
chmod: --select 'path': column 8: field 'path' is not computed by chmod with these arguments
```

## 4. Other formats

```console
$ gvnix chmod -Rv a+rX src --emit jsonl   # modes as integers
{"path":"src","old_mode":509,"new_mode":493,"changed":true}
{"path":"src/a.rs","old_mode":384,"new_mode":420,"changed":true}
{"path":"src/b.txt","old_mode":292,"new_mode":292,"changed":false}
$ gvnix chmod -Rv 755 src --emit tsv --select path,old_mode,new_mode   # --emit tsv
path        old_mode  new_mode
src         509       493
src/a.rs    384       493
src/b.txt   292       493
$ gvnix chmod -Rv 755 src --emit 'fmt:{path}  {changed}'   # fmt: your own line
src         true
src/a.rs    true
src/b.txt   true
```

The modes in those examples are `0775`/`0755`, `0600`/`0755` and `0444`/`0444` written as
integers. To get GNU's own text, leave `--emit` alone: `-v` and `-c` print the reference's
lines (§1).

## 5. Route in one pass

```console
$ gvnix chmod -Rv 000 src --out_Up='changed' --port 'Up=file:up.txt' \
    --err_Per='errno = "EACCES"' --port 'Per=fd:3' 3>per.txt   # --out_ rows, --err_ errors
'src' could not be accessed
$ cat up.txt
mode of 'src' changed from 0775 (rwxrwxr-x) to 0000 (---------)
$ cat per.txt
chmod: cannot read directory 'src': Permission denied
```

The first line on stdout is what `-v` says about the directory it could not read into: the
`chmod` of `src` itself succeeded, so the row went to the `Up` port; the walk's failure is an
error record with `errno = EACCES`, and it went to descriptor 3. Error records carry
`applet`, `path`, `errno`, `code` and `message` (04 §8).

## 6. In pipelines

`chmod` reads no input port and writes only what `-v`/`-c` report, so in a pipeline it drops
what comes in and passes its report on — the same as a shell pipeline with GNU `chmod`:

```console
$ gvnix run 'chmod -Rv 755 src | wc -l'   # the report counts as rows
3
$ gvnix chmod -Rv a+rX src --emit jsonl | gvnix from jsonl --sql 'WHERE changed' --select path   # rows into another stage
{"path":"src/a.rs"}
```

## 7. Look before running

```console
$ gvnix actions chmod -R u+s src   # actions: Write, Admin, and the / check
{
  "actions": [
    { "attrs": {"recursive": true}, "class": "Write", "name": "chmod.set_mode",
      "resources": [{"path": "src"}] },
    { "class": "Admin", "name": "chmod.set_special",
      "resources": [{"path": "src"}] },
    { "class": "Admin", "name": "chmod.recursive_root",
      "resources": [{"path": "/"}] }
  ],
  "applet": "chmod"
}
$ gvnix chmod -R u+s src --dry-run --stats   # --dry-run: the plan, not the change
stage 1: chmod -R u+s src --dry-run --stats
  runs: in process
  input: bytes
  output: text (coreutils.chmod {})
  lowering: opaque
actions:
  chmod.set_mode (Write) src
  chmod.set_special (Admin) src
  chmod.recursive_root (Admin) /
authorization: allowed
estimate: reads 0 file(s), 0 bytes (directories and standard input not counted)
$ gvnix help chmod --actions   # help: what the actions mean
  chmod.set_mode           Write   set the mode bits of each FILE operand, and of everything under it with -R
  chmod.set_special        Admin   the mode adds setuid, setgid or the sticky bit, which the system may refuse or silently clear
  chmod.recursive_root     Admin   --no-preserve-root with -R: the walk may reach the root of the file system
```

Three actions, because `chmod` is an Effect applet (04 §12): one `Write` per operand (with the
`recursive` attribute when `-R` was asked for), one `Admin` when the mode can *add* setuid,
setgid or the sticky bit, and one `Admin` for `/` whenever `-R` may reach it — which it may
unless `--preserve-root` was given, since `--no-preserve-root` is the default. A plan that
could touch `/` is visible as one before anything runs.

The second of those is decided **from the specification, not from the files**: `actions()` runs
before anything is statted (04 §2 says it is pure), so at plan time nothing about the targets
has been stated. `chmod u+s f` asks for `Admin` even when `f` already has the setuid bit and
nothing will change — an over-ask. That is the safe direction: a plan that asked only when a
file's own bits happened to change would have to decide after the fact, which is what a plan
exists to avoid, and the extra grant asks for a permission this invocation is entitled to want.
The question asked is the widest any file can reach — the mode applied to a mode with no bits
set, because gnulib drops a directory's unmentioned setuid/setgid bits and a umask only
shrinks a result (`actions.rs`, `adds_special_bits`) — so a specification that asks nothing
here adds no special bit to any file.

## 8. Planned

- Nothing for the GNU options or mode forms: all of spec card §2 is supported, §3 lists nothing
  out of scope, and both halves of GNU's `--help` grammar work. The `[-+=][0-7]+` form (an
  operator and an octal mask: `chmod -0700 f`, `chmod =777 d`) was the one the core did not
  parse; since api-0.55 it does, checked against `/usr/bin/chmod`, so the `--help` line that
  documents it promises nothing we do not do.
- Nothing outstanding from the review round. The three items this section listed — that mode
  form, `chmod -Rv 000 d` (a directory the run blinds), and a way to fix a test run's umask —
  were the core's and xtask's to give, and all three are given (api-0.55; the reference's
  umask `022` for both sides of a golden or gnu-diff case, `xtask/src/exec.rs:119`; a
  `writable: true` corpus, docs/06-testing.md §9). [CONTRACT_REQUEST.md](CONTRACT_REQUEST.md)
  records which release answered what, and `NOTES.md` ("Known differences from GNU") what is
  left: `--help`/`--version` text, as in every applet.
