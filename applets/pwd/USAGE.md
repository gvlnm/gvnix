# `pwd` usage

`gvnix pwd` prints the name of the current working directory exactly as GNU `pwd` 9.4
does: one line, no input, and nothing of its own to choose — the only question is
*which* name, the one the shell put in `$PWD` or the one the file system holds. The
options every command shares (`--sql`, `--emit`, routing, ports, `explain`) are
explained once in [../USAGE.md](../USAGE.md); this page shows them on `pwd`.

## 1. As GNU `pwd`

```sh
gvnix pwd                        # the physical name (GNU's default without POSIXLY_CORRECT)
gvnix pwd -P                     # the physical name: symlinks resolved out
gvnix pwd -L                     # $PWD, if it is absolute and names this very directory
gvnix pwd --physical             # long forms, and their glibc abbreviations
gvnix pwd --log                  #      --logi, --logical
gvnix pwd -LP                    # a cluster: the last letter wins, so this is -L
gvnix pwd -PL                    #      …and this is -P
gvnix pwd -L -P                  # the later option wins; so does -P -L (the reverse)
gvnix pwd x                      # an operand is ignored, with a warning on stderr
gvnix pwd x y -- -L              # one warning for all the operands; -L is behind --
gvnix pwd --                     # `--` alone is not an operand: no warning
POSIXLY_CORRECT=1 gvnix pwd      # now the no-option form is -L
POSIXLY_CORRECT=1 gvnix pwd -P   # an explicit -P still wins over the environment
gvnix pwd --help                 # GNU 9.4's help text
gvnix pwd --version              # gvnix's version line (04 §15)
```

The two names are the whole story of the tool:

- **physical** (`-P`, the default) is what `getcwd(3)` answers: every symlink resolved.
- **logical** (`-L`) is `$PWD` — but only when it is absolute, names the same directory
  as `getcwd`, and contains no `.` or `..` component. Otherwise `pwd` silently falls
  back to the physical name; there is no message for the refusal.

Option words are read anywhere in the line, as glibc permutes them: in `gvnix pwd x -L`
the `-L` still selects the logical mode and `x` still warns. Set `POSIXLY_CORRECT` and
the option loop stops at the first operand instead, so `gvnix pwd x -L` there treats
`-L` as a second operand. A word that is neither — `x -q`, `x --bogus`,
`x --logical=y` — is the usage error glibc gives for it, exit 1.

Usage errors are GNU's, with exit 1:

```sh
$ gvnix pwd -q   # an invalid option: glibc's error, exit 1
pwd: invalid option -- 'q'
Try 'pwd --help' for more information.
```

Every GNU option is supported. The one case where `gvnix pwd` and GNU 9.4 differ is a
working directory whose directory entry is gone (a deleted cwd): see `NOTES.md`.

## 2. Fields

`gvnix help pwd --schema` shows them. `pwd` generates its one line itself and reads no
input, so only `line` is ever present.

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | the directory name, without the terminator |
| `lineno` | u64 | 1-based number of the line in the input stream — absent here, there is no input |

## 3. Filter, project, aggregate

```sh
$ gvnix pwd -L --sql "WHERE line LIKE '/var/%'"     # the name is tested, and printed as `pwd` prints it
$ gvnix pwd --sql "WHERE regexp_expr(line, '/^\/home/')"   # the pattern is /re/, so a `/` in it escapes
$ gvnix pwd --select line                          # one column, tab-separated
$ gvnix pwd --sql "SELECT count(*) AS n"           # 1
```

A `WHERE` keeps `pwd`'s own text; a projection or aggregate prints tab-separated
columns. A mistake is reported before anything runs:

```sh
$ gvnix pwd --sql "WHERE lin = 1"   # unknown field: refused before anything runs
pwd: --sql 'WHERE lin = 1': column 7: unknown field 'lin' (fields: line, lineno)
```

## 4. Other formats

```sh
$ gvnix pwd --emit jsonl   # the name as a JSON line
{"line":"/home/alice/work/gvnix"}
$ gvnix pwd --emit csv   # the name as CSV, with a header
# line
# /home/alice/work/gvnix
$ gvnix pwd --emit 'fmt:{line:>40}|'   # a template: right-aligned to 40 columns
#                      /home/alice/work/gvnix|
```

`pwd` has no `-z`, so the terminator is always the newline; `--emit` replaces the text,
not the mode.

## 5. Route in one pass

```sh
# the name to a file, and nothing on stdout
$ gvnix pwd --out_dir="line = '/home/alice'" --port 'dir=file:home.txt'   # the name to home.txt, nothing on stdout
$ cat home.txt
/home/alice

# keep stdout as well, and append a copy on every run
$ gvnix pwd --out_dir+=TRUE --port 'dir=file:dirs.txt?append=true'   # keep stdout, and append a copy each run
```

A route that never matches leaves the row on stdout, which is what makes
`--out_dir=…` a filter and not a redirect.

## 6. In pipelines

```sh
$ gvnix run 'pwd | wc -l'   # in a gvnix pipeline: one line
1
$ gvnix run 'pwd | sed "s|/|:|g"'   # pipe the name into another stage
:home:alice:work:gvnix
gvnix run 'pwd -L > here.txt'   # the name to a file
```

`pwd` writes one line and exits 0, so an early-closing reader (`pwd | head -n 0`) is
the only interesting pipeline shape: nothing is written and the last stage's status is
the pipeline's.

## 7. Look before running

```sh
gvnix explain 'pwd | wc -l'      # stage 1 `runs: in process`, action `pwd.read (Read) .`
gvnix pwd --dry-run              # planned and authorized, not run
gvnix actions pwd                # one action: pwd.read, class Read, resource `.`
```

`pwd` reads the working directory only to compare `$PWD` with it (a `stat` of `.` and of
`$PWD`); it never opens a file, and the single action says so.

## 8. Planned

- Nothing for the GNU options: all are supported.
- The deleted-cwd case belongs to the core, not to this applet (`NOTES.md`, "Known
  differences from GNU" 1); if the core starts reporting it, `pwd` will follow.
- Windows and macOS keep their own `physical_cwd`/`logical_checks_pwd` in
  `src/platform/` (`04 §6`); they are compiled and lint-clean but not yet claimed by
  the spec card, which tests Linux only.
