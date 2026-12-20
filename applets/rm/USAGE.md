# `rm` usage

`gvnix rm` removes files and directories exactly as GNU `rm` 9.4 does: same options, same
messages, same exit codes. With `-v` it reports each thing it removed as a **row** with two
fields, `path` and `kind`, so the report can be filtered, projected, rerouted or written as
JSONL (the options shared by every command are in [../USAGE.md](../USAGE.md)). Without `-v`
it writes nothing at all.

Every example below was run against the binary.

## 1. As GNU `rm`

A file is removed, silently; a directory is not, without `-r`:

```sh
$ gvnix rm tree/a.txt                  # a file goes quietly, nothing printed
$ gvnix rm solo                        # a directory without -r: GNU's error, rc=1
rm: cannot remove 'solo': Is a directory
$ gvnix rm -r tree; echo rc=$?          # -r takes the whole tree with it
rc=0
```

`-d` removes a directory only if it is empty, and needs no `-r`:

```sh
$ gvnix rm -d empty; gvnix rm nf       # -d: an empty directory goes, nf is missing
$ gvnix rm -d ne; echo rc=$?           # -d refuses a directory that is not empty
rm: cannot remove 'ne': Directory not empty
rc=1
```

`-f` makes a name that is not there a non-event — no message, exit 0 — while a real error
(a directory without `-r`, a directory that cannot be read) is still reported:

```sh
$ gvnix rm -f nope; echo rc=$?         # -f: a missing name is a non-event, rc=0
rc=0
$ gvnix rm solo; echo rc=$?    # the same name without -f, still an error
rm: cannot remove 'solo': Is a directory
rc=1
```

`-v` reports each removal. The entries of a directory are reported before the directory
itself, in the order the file system lists them, so a tree comes up from the bottom:

```sh
$ gvnix rm -rv v                       # the -v report; a tree comes up bottom-first
removed 'v/f'
removed 'v/x/y/g'
removed directory 'v/x/y'
removed directory 'v/x'
removed directory 'v'
```

Names are bytes. Spaces, quotes and control characters are allowed, and are shown the way
GNU's `quoteaf` shows them (`'…'`, `"…"` when the name holds a `'`, `$'\n'` for a control
byte). Those lines carry no `rm:` prefix, because that is how the reference prints them:

```sh
$ gvnix rm -v 'sp ace' "we'ird" $'nl\nname'   # names are bytes; GNU's quoting shows them
removed 'sp ace'
removed "we'ird"
removed 'nl'$'\n''name'
```

`--` ends the options, so a name that begins with `-` can be removed:

```sh
$ gvnix rm -- -dash                    # -- ends the options: -dash is a name now
```

Usage errors exit 1 with GNU's text, and with GNU's advice when an option-looking word is
also the name of a file (`diagnose_leading_hyphen`, `src/rm.c:101-122` — only the first
such word, and it is looked for among the arguments, not among the failing options):

```sh
$ gvnix rm -x; echo rc=$?              # invalid option; the Try line names file -x
rm: invalid option -- 'x'
Try 'rm ./-x' to remove the file '-x'.
Try 'rm --help' for more information.
$ gvnix rm -q f; echo rc=$?         # nothing like an option here names a file
rm: invalid option -- 'q'
Try 'rm --help' for more information.
$ gvnix rm; echo rc=$?                 # no operand at all: missing operand, rc=1
rm: missing operand
Try 'rm --help' for more information.
```

### Asking first: `-i`, `-I` and `--interactive[=WHEN]`

These work as GNU's do. The question goes to stderr with no newline of its own, and the
answer is one line read from the stage's standard input — the stage's `in` port, so a
pipe or a file can answer it, and a terminal answers it the same way. `yes` means the
line starts with `y` or `Y` (what `yesno()` answers in the C locale, `lib/yesno.c:54-59`);
EOF, an empty line and anything else mean no. A "no" is never an error: the status stays
0 and the name stays where it is (`src/remove.h:92-99`, `src/rm.c:368`).

```sh
$ echo x > f; printf 'y\n' | gvnix rm -i f   # -i asks on the stage's stdin; y removes
rm: remove regular file 'f'?
$ ls; echo rc=0                     # f is gone
$ echo x > f; printf 'n\n' | gvnix rm -i f; echo rc=$?   # answering n keeps it, rc stays 0
rm: remove regular file 'f'? rc=0
$ ls
f
$ gvnix rm -i f < /dev/null          # EOF is "no"
rm: remove regular file 'f'?
```

`-i` asks about every name, links included; without `-i`/`-I` a name is asked about only
when it is not a symbolic link, the user may not write it, and the stage reads a terminal
(`src/remove.c:212-221`) — a stage with a pipe for stdin asks nothing, which is what the
reference does with a pipe too:

```sh
$ echo r > ro; chmod 444 ro; printf 'y\n' | gvnix rm -i ro   # -i asks about a write-protected file
rm: remove write-protected regular file 'ro'?
$ echo r > ro; chmod 444 ro; gvnix rm ro < /dev/null   # not a terminal: no question
```

`-I` (same as `--interactive=once`) asks one question for the whole command line, and only
when there are more than three names or `-r` is set (src/rm.c:351-364):

```sh
$ touch a b c d; printf 'y\n' | gvnix rm -Iv a b c d   # -I asks once: "remove 4 arguments?"
rm: remove 4 arguments? removed 'a'
removed 'b'
removed 'c'
removed 'd'
$ touch a b c; printf 'y\n' | gvnix rm -I a b c       # three names: no question
$ mkdir d; echo 1 > d/x; printf 'n\n' | gvnix rm -rI d; ls d   # with -r it asks whatever the count
rm: remove 1 argument recursively? x                # with -r it asks whatever the count
$ ls d                                              # and a "no" touched nothing
```

With `-i` and `-r` together, the questions come in the order of the walk: one before a
directory is entered (for an empty one that question is already the "remove" one, and it is
asked only once), then one per entry, then one before the directory itself is removed:

```sh
$ rm -rf d; mkdir -p d/e; echo 1 > d/x
$ printf 'y\ny\ny\ny\n' | gvnix rm -ri d   # -ri asks in walk order: enter, entries, the dir
rm: descend into directory 'd'? rm: remove directory 'd/e'? rm: remove regular file 'd/x'? rm: remove directory 'd'?
$ rm -rf d; mkdir d; echo 1 > d/x
$ printf 'y\nn\ny\n' | gvnix rm -ri d; echo rc=$?      # the file stays, so `d` cannot go
rm: descend into directory 'd'? rm: remove regular file 'd/x'? rm: remove directory 'd'? rm: cannot remove 'd': Directory not empty
rc=1
```

A directory the user cannot read is not described as "directory": with `-d` it is
`attempt removal of inaccessible directory '…'? `, and if the removal is accepted and the
`rmdir` fails, the message carries the *listing's* errno (`src/remove.c:281-300,
421-429`):

```sh
$ mkdir nx; touch nx/x; chmod 000 nx; printf 'y\n' | gvnix rm -i -d nx; echo rc=$?   # unreadable dir: the listing's errno
rm: attempt removal of inaccessible directory 'nx'? rm: cannot remove 'nx': Permission denied
rc=1
```

`--interactive` takes the same values GNU's `argmatch` does — `never`, `no`, `none`,
`once`, `always`, `yes`, any unambiguous prefix of those (`n` is not ambiguous, because
`never`, `no` and `none` all mean one thing), and no value at all means `always`. A bad
value is the reference's error, with the list of valid ones and exit 1:

```sh
$ gvnix rm --interactive=never -v f    # --interactive=never removes without asking
removed 'f'                                        # nothing is asked
$ gvnix rm --interactive=nope -v f; echo rc=$?   # a bad value: GNU's list of valid ones
rm: invalid argument ‘nope’ for ‘--interactive’
Valid arguments are:
  - ‘never’, ‘no’, ‘none’
  - ‘once’
  - ‘always’, ‘yes’
Try 'rm --help' for more information.
rc=1
$ gvnix rm --interactive= f; echo rc=$?             # prefixes every value
rm: ambiguous argument ‘’ for ‘--interactive’
…
```

`-f`, `-i`, `-I` and `--interactive` are one state machine: the last of them on the
command line decides (src/rm.c:235-286). `--interactive=never` is the one that does not
restore what `-f` did to missing names:

```sh
$ echo x > f; printf 'y\n' | gvnix rm -f -i f   # -f then -i: the last wins, so it asks
rm: remove regular file 'f'?
$ echo x > f; gvnix rm -i -f f            # -f last: no question, and it is gone
$ gvnix rm -f --interactive=never nope; echo rc=$?   # never with -f: still a non-event
rc=0
$ gvnix rm -i --interactive=never nope; echo rc=$?   # never without -f: an error, rc=1
rm: cannot remove 'nope': No such file or directory
rc=1
```

`/` is protected: it is not removed, and it is not descended into — not as `/`, not as
`//`, and not as any name that resolves to it:

```sh
$ gvnix rm -r /; echo rc=$?           # / is protected: refused with a warning
rm: it is dangerous to operate recursively on '/'
rm: use --no-preserve-root to override this failsafe
rc=1
```

`.` and `..` are skipped with their own message, which keeps the spelling of the operand:

```sh
$ gvnix rm -rv .                      # . is refused with its own message
rm: refusing to remove '.' or '..' directory: skipping '.'
$ gvnix rm -rv 'x/..'          # the same answer, about `x/..`
rm: refusing to remove '.' or '..' directory: skipping 'x/..'
```

An operand that only *looks* like it names `/` is not protected — the check is on what the
name reaches, and this one does not exist:

```sh
$ gvnix rm -rv 'd/../v'        # `d` is not there
rm: cannot remove 'd/../v': No such file or directory
```

| Option | Meaning |
|---|---|
| `-f`, `--force` | ignore a name that is not there (no message, exit 0); with a missing file, `rm -f` has no operand is not an error either |
| `-r`, `-R`, `--recursive` | remove the contents of each directory operand as well |
| `-d`, `--dir` | remove a directory operand only if it is empty; a file operand is removed as without it |
| `-v`, `--verbose` | report every removal (one row each) |
| `--preserve-root[=all]` | keep `/` (the default). `=all` also refuses any operand whose parent is on a different device than the operand |
| `--no-preserve-root` | `/` is an ordinary directory operand; it also announces the `rm.delete_root` (Admin) action (see §5) |
| `--one-file-system` | during `-r`, skip a directory on a different device than where the walk started, and say so |
| `-i` | ask before every removal, links included |
| `-I` | ask once for the whole command line (more than three names, or `-r`) |
| `--interactive[=never\|no\|none\|once\|always\|yes]` | the two above in their long form; no value means `always` |
| `--help`, `--version` | gvnix's own help and version text |

The options may follow operands, long options may be abbreviated as long as the prefix is
unambiguous, and a cluster like `-rf` is GNU's `getopt_long` cluster:

```sh
$ gvnix rm d1 -rf d2          # -r and -f, from two places on the command line
$ gvnix rm --rec d3; echo rc=$?   # --recursive
rc=0
$ gvnix rm --v d4; echo rc=$?     # an ambiguous abbreviation
rm: option '--v' is ambiguous; possibilities: '--verbose' '--version'
Try 'rm --help' for more information.
rc=1
```

## 2. Fields

`gvnix help rm --schema -rv d` shows what `-v` computes; without `-v` nothing is computed:

```text
$ gvnix help rm --schema -rv d
coreutils.rm@1
  path             Path       Free      linux,macos,windows,other-unix the operand or directory entry removed, spelled as the walk reached it
  kind             Str        Free      linux,macos,windows,other-unix file / dir
```

| Field | Type | Cost | When |
|---|---|---|---|
| `path` | `Path` | Free | with `-v`: one row per removal — a file operand, then the entries of a directory operand, then the directory itself. Trailing slashes are trimmed as GNU's `fts` trims them (`a//b` is reported as `a/b`); an operand that resolves to `/` is reported as `/` |
| `kind` | `Str` | Free | with `-v`: `dir` for a directory, `file` for anything else — a plain file, a symbolic link (which is unlinked, never followed), a FIFO, a socket |

A row exists only for something that was actually removed: a failed operand produces an
`gvnix.err@1` record, not a row.

## 3. gvnix options on those fields

`--emit jsonl` turns the `-v` report into rows:

```sh
$ gvnix rm -rv j --emit jsonl         # the -v report as JSONL: path and kind
{"path":"j/f","kind":"file"}
{"path":"j/x/g","kind":"file"}
{"path":"j/x","kind":"dir"}
{"path":"j","kind":"dir"}
```

`--sql` filters or projects them. The removals happen in the stage, before the query runs,
so a query that keeps nothing still removes everything:

```sh
$ gvnix rm -rv k --sql "WHERE kind = 'dir'" --emit jsonl   # SQL keeps only the dir rows
{"path":"k/x","kind":"dir"}
{"path":"k","kind":"dir"}
$ gvnix rm -rv m --sql "SELECT kind, length(path) AS n ORDER BY n LIMIT 2" --emit jsonl   # a SELECT with a computed column
{"kind":"dir","n":1}
{"kind":"file","n":3}
```

Without `-v` there are no fields to read, so a query that names one is refused before
anything runs:

```sh
$ gvnix rm -r q --sql "WHERE path = 'q'"; echo rc=$?   # without -v no field exists: refused
rm: --sql "WHERE path = 'q'": column 7: field 'path' is not computed by rm with these arguments
rc=1
```

`--select` writes the values of one field, without the text around them:

```sh
$ gvnix rm -rv s --select kind        # --select prints just the kind values
file
file
dir
dir
```

Routing splits the report between ports — here the directories go to a file and the rest
is printed as text:

```sh
$ gvnix rm -rv t --out_Dirs="kind = 'dir'" --port 'Dirs=file:dirs.jsonl'   # dirs to a file, rest prints
removed 't/f'
removed 't/x/g'
$ cat dirs.jsonl
removed directory 't/x'
removed directory 't'
```

An error can be routed by its errno instead of being printed. The `gvnix.err@1` record
carries `path`, `errno` and `code`, so `--err_…` can select on them; the exit code is
unchanged:

```sh
$ gvnix rm nope --err_Missing="errno = 'ENOENT'" --port 'Missing=file:miss.txt'; echo rc=$?   # failure routed by errno
rc=1
$ cat miss.txt
rm: cannot remove 'nope': No such file or directory
```

## 4. In pipelines

`rm` reads its input for one thing only: the answers to the questions of `-i`, `-I` and
`--interactive` (see §1). Everything the stage before it wrote is otherwise dropped, and
with `-v` the stage feeds its own report to the next stage.

```sh
$ gvnix run 'cat a.txt | rm -v pf | cat'   # rm drops its input, passes its report on
removed 'pf'
$ gvnix run 'rm -rv mid | grep dir | cat'   # grep sees only the directory rows
removed directory 'mid/x'
removed directory 'mid'
```

When the next stage goes away, this stage stops writing and the walk stops with it
(`Flow::Stop`). With a tree big enough for the pipe to fill before the work is done, that
leaves most of the tree standing — how much depends on when the write fails, so the counts
below are this machine's, not a fixed number:

```sh
$ find big | wc -l
50001
$ gvnix run 'rm -rv big | head -n 1'   # head leaves early: most of the tree stands
removed 'big/f21700'
$ find big | wc -l
43690
```

GNU keeps unlinking until its own stdout write kills it with SIGPIPE; that difference is
NOTES.md deviation 5. The review's answer (round 1) is to keep the contract's rule: GNU
stops too, one write later.

A failing `rm` in the middle of a pipeline gives its own status with `GVNIX_PIPEFAIL=1`
(see [../USAGE.md](../USAGE.md#7-pipelines)):

```sh
$ gvnix run 'rm nope | cat'; echo rc=$?   # a failing stage: its message, but rc=0
rm: cannot remove 'nope': No such file or directory
rc=0
$ GVNIX_PIPEFAIL=1 gvnix run 'rm nope | cat'; echo rc=$?   # GVNIX_PIPEFAIL=1: pipeline takes rc=1
rm: cannot remove 'nope': No such file or directory
rc=1
```

## 5. Look before running

`gvnix explain` shows what a run would do, including the rows it would produce and the
actions it would ask for:

```sh
$ gvnix explain 'rm -rv d'            # the plan: one stage, its rows, the action
stage 1: rm -rv d
  runs: in process
  input: bytes
  output: rows coreutils.rm {path, kind}
  lowering: opaque
actions:
  rm.delete (Delete) d
```

`gvnix actions` prints the action manifest for a command line: one `rm.delete` (Delete)
carrying every operand as a `Path` resource and the `recursive`/`force` attributes of the
run:

```sh
$ gvnix actions rm -r d '-' 'b c'     # the manifest: every operand a Delete resource
{
  "actions": [
    {
      "attrs": {
        "force": false,
        "recursive": true
      },
      "class": "Delete",
      "name": "rm.delete",
      "resources": [
        {
          "path": "d"
        },
        {
          "path": "-"
        },
        {
          "path": "b c"
        }
      ]
    }
  ],
  "applet": "rm"
}
```

With `--no-preserve-root` the manifest says what that option means, as a second action on
`/` of the Admin class (`gvnix help rm --actions` lists both):

```text
$ gvnix help rm --actions
  rm.delete                Delete  unlink each FILE operand, and with -r the entries under each directory operand as the walk reaches them; attrs recursive, force
  rm.delete_root           Admin   --no-preserve-root: '/' itself is no longer protected, so a recursive removal may reach the root of the file system
```

A policy sees every path before it is touched, including the ones a recursive walk reaches,
so a denial stops the stage with the policy's exit code (126) and nothing is removed:

```sh
$ GVNIX_TEST_POLICY=deny gvnix rm -rv pol; echo rc=$?   # a denied policy stops it: rc=126
rm: permission denied by policy: rm.delete on pol
rc=126
```

## 6. Planned

Nothing of spec card §2 is left out. What is deliberately *not* offered, and why:

- `---presume-input-tty`: GNU's hidden test hook (`src/rm.c:70-74`), not a documented
  option, and the card (§3) asks us to refuse it. The behaviour it unlocks — asking about
  a write-protected file — is reached from a real terminal (`ParseCtx::stdin_tty`) and is
  pinned that way. NOTES.md, deviation 3.
- `-g/--progress`: upstream's option, not the reference's (card §2).
- The `Try 'rm ./-x' …` advice line names a file found with a plain `lstat` relative to
  the stage's directory, not through the policy: at that point there is no stage. See
  `CONTRACT_REQUEST.md` §3.
- Two cases where the write-protected question cannot be answered exactly as GNU does, for
  want of an `access` that reports the errno and works through an open directory:
  `CONTRACT_REQUEST.md` §4 and NOTES.md deviation 4.
