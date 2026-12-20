# `true` usage

`gvnix true` does nothing and exits 0, exactly as GNU `true` 9.4 does. It reads nothing — not
stdin, not a file, not an option — and it prints nothing except the text of a lone `--help` or
`--version`. It exists so that shell-shaped pipelines (`… || true`, `cmd && true`) cost
almost nothing to start. The options every command shares (`--sql`, `--emit`, routing, ports,
`explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows them on `true`.

**`true` takes every argument literally** — they are all ignored, so none of them is ever an
option error. gvnix options therefore go after the marker `--gvnix`
([../USAGE.md §10](../USAGE.md#10-when-a-gvnix-option-name-clashes)):

```sh
gvnix true --emit jsonl            # prints nothing: `--emit` is one ignored argument
gvnix true --help --gvnix --emit jsonl   # the marker, then the gvnix option
```

## 1. As GNU `true`

```sh
$ gvnix true   # the plain run: silence, status 0
$ echo $?
0
$ gvnix true a --bogus -x          # every argument is ignored
$ echo $?
0
$ gvnix true --help                # --help only as the sole argument
Usage: true [ignored command line arguments]
  or:  true OPTION
Exit with a status code indicating success.

      --help        display this help and exit
      --version     output version information and exit

NOTE: your shell may have its own version of true, which usually supersedes
the version described here.  Please refer to your shell's documentation
for details about the options it supports.

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/true>
or available locally via: info '(coreutils) true invocation'
$ gvnix true --help --bogus        # with a second argument, nothing prints
$ gvnix true --vers                # GNU does not abbreviate: nothing prints
$ gvnix true -h -V                 # -h/-V are not options of GNU true: nothing prints
$ gvnix true --                    # a lone `--` is one of the ignored arguments
```

`--version` prints gvnix's banner (`true (gvnix 0.1.0)`, then the license lines), not GNU's:
see [NOTES.md](NOTES.md), "Deliberate deviations". Every GNU `true` option is in scope and
implemented — that is, those two long options and nothing else.

## 2. Fields

`gvnix help true --schema` shows them. `true` makes rows only out of its own `--help` or
`--version` text: one row per line, and no rows at all on a plain run.

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | one line of that text, without the newline — the only field present with these arguments |
| `lineno` | u64 | 1-based line number; never present by default, computed when a query or a `--select` names it |

## 3. Filter and reformat (after `--gvnix`)

Because a plain run makes no rows, a query needs `--help` (or `--version`) to have something
to work on:

```sh
$ gvnix true --help --gvnix --sql "WHERE line LIKE 'Usage%'"   # a query on the help text
Usage: true [ignored command line arguments]
$ gvnix true --help --gvnix --sql "WHERE line = ''"   # the blank lines of the help text only
                        # the three blank lines of the help text, and nothing else
$ gvnix true --help --gvnix --sql "SELECT lineno, line" --emit csv | head -3   # CSV with the computed lineno
lineno,line
1,Usage: true [ignored command line arguments]
2,  or:  true OPTION
$ gvnix true --help --gvnix --select line --sql "WHERE line LIKE '  or:%'" --emit jsonl   # one help line as JSON
{"line":"  or:  true OPTION"}
$ gvnix true --help --gvnix --emit 'fmt:{line|upper}' | head -1   # a template of your own
USAGE: TRUE [IGNORED COMMAND LINE ARGUMENTS]
```

`gvnix true --gvnix --emit jsonl` (no `--help`) prints nothing: the schema is there, the rows
are not. `gvnix help true --schema` shows `lineno` marked *absent with these arguments*, so a
`--emit` template cannot name it; `--sql "SELECT lineno, …"` can.

## 4. Route lines

```sh
$ gvnix true --help --gvnix --out_Blank="line = ''" --port Blank=blank.txt   # the blank lines aside
Usage: true [ignored command line arguments]
  or:  true OPTION
…
$ cat -A blank.txt
$
$
$
$ gvnix true --help --gvnix --port 'out=file:help.jsonl?format=jsonl'   # the text as a JSONL file
$ head -2 help.jsonl                       # nothing is left on stdout
{"line":"Usage: true [ignored command line arguments]"}
{"line":"  or:  true OPTION"}
```

## 5. In pipelines

`true` never reads its input, so as a middle stage it drops whatever is in front of it, just
as `sh` does:

```sh
$ gvnix run 'true | cat'   # the input goes in and vanishes
$ gvnix run 'echo -e "a\nb\nc" | true | cat'          # the three lines go into `true` and vanish
$ gvnix run 'true --help | head -n 1'   # --help inside a pipeline
Usage: true [ignored command line arguments]
$ gvnix run 'echo hi | true'                          # the "swallow it" stage
$ echo $?
0
```

Inside a pipeline the marker works the same way: `gvnix run 'true --help --gvnix --sql "WHERE
line LIKE '"'"'Usage%'"'"'" | cat'`.

## 6. Look before running

```sh
$ gvnix true --help --gvnix --explain   # the plan: one true.run, no resources
stage 1: true --help --gvnix --explain
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  true.run (Read)
$ gvnix help true --actions   # the action list in short form
  true.run                 Read    do nothing and exit 0 (printing --help or --version text when asked)
$ gvnix actions true a --bogus -x   # the same one action whatever the arguments
{
  "actions": [
    {
      "class": "Read",
      "name": "true.run",
      "resources": []
    }
  ],
  "applet": "true"
}
```

`true.run` is the only action, whatever the arguments are, and it asks for no resources:
`true` opens nothing.

## 7. Limits

- A lone `--gvnix` argument is always the marker, so `gvnix true --gvnix` cannot *ignore* the
  word `--gvnix` the way GNU does. For `true` that is invisible: an ignored argument and a
  marker both produce no output and exit 0. It only matters for what follows the marker.
- `true` itself cannot fail. If the output cannot be written, the core reports it
  (`true: write error: No space left on device`, exit 1) exactly as GNU 9.4 does; the applet
  never returns an error of its own. [NOTES.md](NOTES.md), "Known differences from GNU".
- `gvnix true` is not a substitute for the shell builtin in a fast loop: it is a separate
  process. It is there for `gvnix run` pipelines and for `--dry-run` plans.

## 8. Planned

Nothing beyond what is above: every in-scope option of spec card §2 is implemented, and every
other argument is ignored by design.
