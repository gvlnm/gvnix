# `mktemp` usage

`gvnix mktemp` makes one temporary file or directory from a TEMPLATE and prints its name,
exactly as GNU coreutils 9.4's `mktemp` does: the name is random and not in use, the file
is created `O_CREAT | O_EXCL` with mode 0600 and the directory with mode 0700 (both minus
the run's umask), and a name that is already taken is tried again. The created path is one
row of the text schema (`line`), so the gvnix options (`--sql`, `--select`, `--emit`,
routing, ports, `explain`), explained once in [../USAGE.md](../USAGE.md), work on its
output. This page shows them on `mktemp`.

**The name is random and stays random**: it comes from the operating system's CSPRNG, which
no option or environment variable replaces — `--seed`/`GVNIX_SEED` pin the core's other
generator, not this one (docs/04 §4, api-0.49). So every output below is a real run whose
name you will not reproduce. Two things to know when re-running an example: each one runs in
a fresh directory containing `out/`, `sub/` and `t/` (because a name that is already taken is
a reason to pick another one), and where an example has to say something about the name it
does so with a pattern or a fixed function of it — `length(line)`,
`line LIKE './srv%'` — not with the name itself.

## 1. As GNU `mktemp`

Without a TEMPLATE the template is `tmp.XXXXXXXXXX` and the directory is `$TMPDIR`, else
`/tmp`:

```sh
$ TMPDIR=t gvnix mktemp                       # no template: tmp.XXXXXXXXXX under $TMPDIR
t/tmp.QdcEsxbcdG
$ gvnix mktemp -p .                            # the directory, spelled as given
./tmp.NsEVOguGvh
```

A TEMPLATE names the path itself, so it is used relative to the current directory and
`$TMPDIR` is ignored:

```sh
$ gvnix mktemp 'cacheXXXX'                    # a TEMPLATE names the path, relative to cwd
cacheHQRp
$ gvnix mktemp -p out 'sessXXXXXX'             # -p: the TEMPLATE is relative to that directory
out/sess5J3Khm
$ gvnix mktemp 'sub//fXXX'                     # the text of the TEMPLATE is kept, separators included
sub//fiqh
```

`TEMPLATE` must contain at least three consecutive `X`s at the end of its last component,
and only those `X`s are replaced — the rest of the name is literal text:

```sh
$ gvnix mktemp 'XXX_XXX'                       # the first block stays literal
XXX_Uhp
$ gvnix mktemp 'foo.XX'                        # only two X's
mktemp: too few X's in template ‘foo.XX’
```

`-d` makes a directory (mode 0700 minus the umask), `-u` prints a name that is not in use
and creates nothing, and `--suffix` appends fixed text after the random part:

```sh
$ gvnix mktemp -d -p .                       # -d makes a directory, mode 0700 minus umask
./tmp.qTHRa51xjS
$ d=$(ls -d ./tmp.*); stat -c '%A %n' "$d"
drwx------ ./tmp.qTHRa51xjS
$ n=$(gvnix mktemp -u -p . aXXXXXX); echo "$n"; ls -d "$n"   # -u prints a free name, creates nothing
./aGDGEJs
ls: cannot access './aGDGEJs': No such file or directory
$ gvnix mktemp --suffix=.log 'jobXXX'         # --suffix: fixed text after the random part
jobbG5.log
$ gvnix mktemp --suffix=XX 'aXXX'              # the X's of the suffix are not randomised
aK9VXX
```

`-t` is the deprecated form in which the TEMPLATE must be a single file-name component,
created in `$TMPDIR` — and, unlike `-p`, with `-t` it is `$TMPDIR` that wins over `-p`:

```sh
$ gvnix mktemp -t 'note.XXXX'                 # -t: one component, made in $TMPDIR (/tmp)
/tmp/note.G6EV
$ gvnix mktemp -t -p sub 'note.XXXX'           # no $TMPDIR: -p's directory is used
sub/note.UzEp
$ TMPDIR=/tmp gvnix mktemp -t -p sub 'note.XXXX'   # with -t, $TMPDIR wins over -p
/tmp/note.FMf6
```

`-q` silences the diagnostics about *creating*, not the ones about the arguments:

```sh
$ gvnix mktemp -p nodir                       # a missing -p directory: GNU's message, exit 1
mktemp: failed to create file via template ‘nodir/tmp.XXXXXXXXXX’: No such file or directory
$ gvnix mktemp -q -p nodir; echo "exit=$?"    # -q silences create diagnostics, exit still 1
exit=1
$ gvnix mktemp -q 'foo.XX'                    # -q does not silence argument diagnostics
mktemp: too few X's in template ‘foo.XX’
```

The directory and the TEMPLATE are joined the way gnulib's `file_name_concat` joins them
(the X positions are then found from the end of the result, `lib/tempname.c:228-237`):

```sh
$ gvnix mktemp -p ./sub// 'fXXX'               # trailing separators collapse, one is added
./sub/fsoO
```

Usage errors are glibc's, with GNU's exit code **1** — mktemp's `usage()` exits
`EXIT_FAILURE` (`src/mktemp.c:61-62`, `:101`), so `USAGE_EXIT = 1` here:

```sh
$ gvnix mktemp a b                            # two templates: GNU's "too many templates"
mktemp: too many templates
Try 'mktemp --help' for more information.
$ gvnix mktemp -p                             # -p needs an argument
mktemp: option requires an argument -- 'p'
Try 'mktemp --help' for more information.
$ gvnix mktemp --d                            # ambiguous: --directory or --dry-run
mktemp: option '--d' is ambiguous; possibilities: '--directory' '--dry-run'
Try 'mktemp --help' for more information.
```

The template diagnostics are `die()`s: the message, exit 1, and no `Try …` line, as GNU's
`error (EXIT_FAILURE, 0, …)` calls are:

```sh
$ gvnix mktemp --suffix=.txt 'cacheXXXX.txt'  # with --suffix, the template must end in X
mktemp: with --suffix, template ‘cacheXXXX.txt’ must end in X
$ gvnix mktemp 'aXXX/b'                       # the X's must end the last component
mktemp: invalid suffix ‘/b’, contains directory separator
$ gvnix mktemp -t 'a/bXXX'                    # with -t, no separator in the template
mktemp: invalid template, ‘a/bXXX’, contains directory separator
$ gvnix mktemp -p . '/XXX'                    # with --tmpdir, an absolute template is refused
mktemp: invalid template, ‘/XXX’; with --tmpdir, it may not be absolute
```

A suffix that ends in a separator is not a suffix containing one (`last_component("b/")` is
`"b/"`), so that one reaches the file system and the answer is the kernel's, named with the
TEMPLATE exactly as typed. The same is true of a TEMPLATE that is not valid UTF-8: it is an
ordinary name, byte for byte.

If the name cannot be printed, the file just made is removed, as GNU does, so nothing is
left behind:

```sh
$ gvnix mktemp 'keep-none-XXXX' > /dev/full   # name unprintable: the file is removed again
mktemp: write error: No space left on device
$ echo $?
1
$ ls keep-none-*
ls: cannot access 'keep-none-*': No such file or directory
```

All of GNU 9.4's options are supported; none is out of scope. `-V` is GNU's undocumented
version alias and there is no `-h` (its optstring is `"dp:qtuV"`):

```sh
$ gvnix mktemp -h                             # -h is not in GNU's optstring
mktemp: invalid option -- 'h'
Try 'mktemp --help' for more information.
```

`--dry-run` is GNU's `-u` long name; it is one of the core's reserved options and is
*claimed* for this applet (docs/04 §8) — see §7.

## 2. Fields

`gvnix help mktemp --schema` shows them. The output schema is gvnix's shared text schema
(spec card §4): one row, one field.

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | the path that was created — with `-u`, the path that would have been — without its terminator |
| `lineno` | u64 | not computed by `mktemp` (there is no input stream to number, spec card §4.1); `--select lineno` asks the core to number the rows it is shown |

```sh
$ gvnix help mktemp --schema                  # the shared text schema: line, lineno
gvnix.text@1
  line             StrOrBytes Free      linux,macos,windows,other-unix one text line without the terminator
  lineno           U64        Free      linux,macos,windows,other-unix 1-based number of the line in the stream the row was read from: a command's output (tail -n 2 gives 1 and 2)  (absent with these arguments)
```

The one action is a write on the **directory** the name is created in: the
`-p`/`--tmpdir`/`$TMPDIR` value as typed, or the TEMPLATE's own parent (spec card §5):

```sh
$ gvnix actions mktemp -p . fooXXX            # the manifest: one Write on the directory
{
  "actions": [
    {
      "class": "Write",
      "name": "mktemp.create",
      "resources": [
        {
          "path": "."
        }
      ]
    }
  ],
  "applet": "mktemp"
}
```

Spec card §5 maps that row to *every* argument vector, so `-u` declares it too: with a
policy that refuses writes, the run is refused before anything happens (§7).

## 3. Filter, project, aggregate

```sh
$ gvnix mktemp -p . 'srvXXX' --sql "WHERE line LIKE './srv%'"   # match the random name by pattern
./srvjQz
$ gvnix mktemp -p . 'srvXXX' --sql "SELECT count(*) AS n"       # an aggregate over the one row
1
$ gvnix mktemp -p . 'srvXXX' --select 'line AS name' --emit jsonl   # project, rename, as JSON
{"name":"./srvSXZ"}
```

`mktemp` is a source with nothing to push down (spec card §4.3): the query stage after it
does all filtering, projection and aggregation. A `WHERE` that rejects the row does not
undo the creation — the file was made before the query saw it.

## 4. Other formats

```sh
$ gvnix mktemp -p . 'srvXXX' --emit csv       # CSV: the header, then the name
line
./srvyex
$ gvnix mktemp -p . --emit jsonl              # the default template, as JSON
{"line":"./tmp.KxBTC2DGta"}
$ gvnix mktemp -p . 'fXXX' --emit 'fmt:{line}'   # fmt: the field's text and nothing else
./fgjH
```

An error is reported as usual, and the run still fails:

```sh
$ gvnix mktemp -p nodir --emit jsonl; echo "exit=$?"   # the failure still fails the run
mktemp: failed to create file via template ‘nodir/tmp.XXXXXXXXXX’: No such file or directory
exit=1
```

## 5. Route in one pass

```sh
# the name goes to srv.txt instead of stdout
$ gvnix mktemp -p . 'srvXXX' --out_Srv="line LIKE './srv%'" --port Srv=srv.txt   # the name to srv.txt, not stdout
$ cat srv.txt
./srvmSK
```

Error records carry their `errno`, so `--err_*` can route them (docs/04 §8). Routing moves
the record; it does not forgive it — the status is still GNU's 1:

```sh
$ gvnix mktemp -p nodir --err_Missing="errno = 'ENOENT'" --port Missing=m.txt; echo "exit=$?"   # errors routed by errno
exit=1
$ cat m.txt
mktemp: failed to create file via template ‘nodir/tmp.XXXXXXXXXX’: No such file or directory
```

A diagnostic with no I/O error behind it (a bad TEMPLATE, a bad option) has no `errno`, so
an `errno =` rule leaves it on stderr.

The errors `mktemp` can produce are: `ENOENT` (the directory is not there), `EACCES` (it
cannot be written — or, with `-u`, cannot be searched), `EISDIR`/`ENOTDIR` (a component is
the wrong kind of thing), `EEXIST` after `TMP_MAX` candidate names all exist, and
`ENOSPC`/`EPIPE` from printing the name.

## 6. In pipelines

```sh
$ gvnix run 'mktemp -p . logXXX | cat'        # its one row flows to the next stage
./logstT
$ gvnix run 'mktemp -u -p . nmXXX | cat --sql "WHERE length(line) > 3"'   # filterable downstream
./nmtRC
```

`mktemp` reads no input port (its spec card's Input is none), so a `-` argument is a
TEMPLATE named `-` and any bytes in front of it in a pipeline are not read.

## 7. Look before running

```sh
$ gvnix mktemp -p sub --explain               # the plan: one Write action on sub
stage 1: mktemp -p sub --explain
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  mktemp.create (Write) sub
$ gvnix mktemp -p sub --gvnix --dry-run       # the core's dry-run: plan only, no file
stage 1: mktemp -p sub --gvnix --dry-run
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  mktemp.create (Write) sub
authorization: allowed
$ ls -a sub
.  ..
```

`lowering: opaque` is spec card §4.2: the name is made up at run time, so no argument maps
to a plan operation.

`--dry-run` means two different things and the `--gvnix` marker is what separates them
(docs/04 §8, `AppletImpl::CLAIMED_OPTIONS = &["dry-run"]`): before the marker it is GNU's
`-u` — print a name, create nothing — after it, the core's plan-and-authorize-only mode:

```sh
$ gvnix mktemp -p . -u --emit jsonl     # GNU's -u: a row with the name
{"line":"./tmp.zKuKLvvKvU"}
$ gvnix mktemp -p . fXXX --gvnix --dry-run; ls   # the core's: no row, no file
stage 1: mktemp -p . fXXX --gvnix --dry-run
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  mktemp.create (Write) .
authorization: allowed
out
sub
t
```

Under a policy that refuses the action nothing is created, and the exit code is the
auth-denied one (docs/04 §4):

```sh
$ GVNIX_TEST_POLICY=deny gvnix mktemp -p sub fXXX   # a denied policy: nothing made, exit 126
mktemp: permission denied by policy: mktemp.create on sub
$ echo $?
126
```

## 8. Planned

- Nothing for the GNU options: all of spec card §2 is supported, and §3 lists none out of
  scope.
- No `--random-source=FILE`: GNU has none for `mktemp`, and no gvnix setting makes a name
  reproducible either — the X's come from the OS CSPRNG (`ctx.secure_u64()`, api-0.49),
  which `--seed`/`GVNIX_SEED` do not replace. A temporary name is a secret, not a value to
  compare; `NOTES.md` ("Random names") says why.
- Windows: the applet builds and runs there (04 §6 keeps the path encoding in
  `src/platform/`), but the reference behaviour of `mktemp` on Windows is not pinned by
  this project's container. `-t`'s ordering is the POSIX rule GNU uses; instead of `/tmp`
  it is the user's own folder for temporary files (`%TMP%`, `%TEMP%`).
- `close(fd)` after creating the file: the reference reports a failing `close` as a create
  failure (`src/mktemp.c:317`); `AuthFs::open_write`'s handle is closed on drop with no
  way to see the error.
