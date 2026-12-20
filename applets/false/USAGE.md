# `false` usage

`gvnix false` does nothing and exits 1, exactly as GNU `false` 9.4 does. It reads nothing — not
stdin, not a file, not an option — and it prints nothing except the text of a lone `--help` or
`--version`, which it prints *and still exits 1*. It exists to be the failing branch of a
shell condition (`… && false`, `gvnix run 'a | false'`) and to make "this stage must not
succeed" cost almost nothing to start. The options every command shares (`--sql`, `--emit`,
routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows
them on `false`.

**`false` takes every argument literally** — they are all ignored, so none of them is ever an
option error. gvnix options therefore go after the marker `--gvnix`
([../USAGE.md §10](../USAGE.md#10-when-a-gvnix-option-name-clashes)):

```sh
gvnix false --emit jsonl            # prints nothing, exit 1: `--emit` is one ignored argument
gvnix false --help --gvnix --emit jsonl   # the marker, then the gvnix option
```

## 1. As GNU `false`

```sh
$ gvnix false   # the plain run: silence, status 1
$ echo $?
1
$ gvnix false a --bogus -x         # every argument is ignored
$ echo $?
1
$ gvnix false --help               # --help only as the sole argument — and it still exits 1
Usage: false [ignored command line arguments]
  or:  false OPTION
Exit with a status code indicating failure.

      --help        display this help and exit
      --version     output version information and exit

NOTE: your shell may have its own version of false, which usually supersedes
the version described here.  Please refer to your shell's documentation
for details about the options it supports.

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/false>
or available locally via: info '(coreutils) false invocation'
$ gvnix false --help; echo $?   # even --help exits 1
1
$ gvnix false --help --bogus       # with a second argument, nothing prints
$ gvnix false --vers               # GNU does not abbreviate: nothing prints
$ gvnix false -h -V                # -h/-V are not options of GNU false: nothing prints
$ gvnix false --                   # a lone `--` is one of the ignored arguments
```

`--version` prints gvnix's banner (`false (gvnix 0.1.0)`, then the license lines), not GNU's:
see [NOTES.md](NOTES.md), "Deliberate deviations". Every GNU `false` option is in scope and
implemented — that is, those two long options and nothing else.

## 2. Fields

`gvnix help false --schema` shows them. `false` makes rows only out of its own `--help` or
`--version` text: one row per line, and no rows at all on a plain run.

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | one line of that text, without the newline — the only field present with these arguments |
| `lineno` | u64 | 1-based line number; never present by default, computed when a query or a `--select` names it |

## 3. Filter and reformat (after `--gvnix`)

Because a plain run makes no rows, a query needs `--help` (or `--version`) to have something
to work on. The status stays 1 whatever the query does with the rows:

```sh
$ gvnix false --help --gvnix --sql "WHERE line LIKE 'Usage%'"   # a query on the help text
Usage: false [ignored command line arguments]
$ gvnix false --help --gvnix --sql "WHERE line = ''"   # the blank lines of the help text only
                        # the three blank lines of the help text, and nothing else
$ gvnix false --help --gvnix --sql "SELECT lineno, line" --emit csv | head -3   # CSV with the computed lineno
lineno,line
1,Usage: false [ignored command line arguments]
2,  or:  false OPTION
$ gvnix false --help --gvnix --select line --sql "WHERE line LIKE '  or:%'" --emit jsonl   # one help line as JSON
{"line":"  or:  false OPTION"}
$ gvnix false --help --gvnix --emit 'fmt:{line|upper}' | head -1   # a template of your own
USAGE: FALSE [IGNORED COMMAND LINE ARGUMENTS]
```

`gvnix false --gvnix --emit jsonl` (no `--help`) prints nothing and exits 1: the schema is
there, the rows are not. `gvnix help false --schema` shows `lineno` marked *absent with these
arguments*, so a `--emit` template cannot name it; `--sql "SELECT lineno, …"` can.

## 4. Route lines

```sh
$ gvnix false --help --gvnix --out_Blank="line = ''" --port Blank=blank.txt   # the blank lines aside
Usage: false [ignored command line arguments]
  or:  false OPTION
…
$ cat -A blank.txt
$
$
$
$ gvnix false --help --gvnix --port 'out=file:help.jsonl?format=jsonl'   # the text as a JSONL file
$ head -2 help.jsonl                       # nothing is left on stdout
{"line":"Usage: false [ignored command line arguments]"}
{"line":"  or:  false OPTION"}
```

## 5. In pipelines

`false` never reads its input, so as a middle stage it drops whatever is in front of it, just
as `sh` does. A pipeline's status is the *last* stage's, so `false` in the middle is not what
makes the pipeline fail:

```sh
$ gvnix run 'false | cat'                     # `false` failed; the pipeline reports `cat`
$ echo $?
0
$ gvnix run 'echo hi | false'                 # `false` last: its 1 is the pipeline's
$ echo $?
1
$ gvnix run 'echo -e "a\nb\nc" | false | cat' # the three lines go into `false` and vanish
$ gvnix run 'false --help | head -n 1'   # --help inside a pipeline
Usage: false [ignored command line arguments]
$ GVNIX_PIPEFAIL=1 gvnix run 'false | cat'     # ask for the worst stage instead
$ echo $?
1
```

Inside a pipeline the marker works the same way: `gvnix run 'false --help --gvnix --sql "WHERE
line LIKE '"'"'Usage%'"'"'" | cat'`.

## 6. Look before running

```sh
$ gvnix false --help --gvnix --explain   # the plan: one false.run, no resources
stage 1: false --help --gvnix --explain
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  false.run (Read)
$ gvnix help false --actions   # the action list in short form
  false.run                Read    do nothing and exit 1 (printing --help or --version text when asked)
$ gvnix actions false a --bogus -x   # the same one action whatever the arguments
{
  "actions": [
    {
      "class": "Read",
      "name": "false.run",
      "resources": []
    }
  ],
  "applet": "false"
}
```

`false.run` is the only action, whatever the arguments are, and it asks for no resources:
`false` opens nothing. Note `--explain` prints the plan without running the stage, so it exits
0 — the 1 comes from a run, not from a plan.

## 7. Limits

- A lone `--gvnix` argument is always the marker, so `gvnix false --gvnix` cannot *ignore* the
  word `--gvnix` the way GNU does. For `false` that is invisible: an ignored argument and a
  marker both produce no output and exit 1. It only matters for what follows the marker.
- `false` always exits 1. What it cannot do is exit anything else: not on a bad argument, not
  on a failed write, not on a query. If the output cannot be written, the core reports it
  (`false: write error: No space left on device`, exit 1) exactly as GNU 9.4 does; the status
  happens to be the same either way, which is why that path is invisible here and worth one
  sentence in [NOTES.md](NOTES.md), "Known differences from GNU". The statuses that are not 1
  are the core's: 126 (policy denied), 130 (cancelled), 70 (a panicked stage).
- A pipeline in which `false` is not the last stage usually reports someone else's status
  (section 5). Use `GVNIX_PIPEFAIL=1` to see `false`'s.

## 8. Planned

Nothing beyond what is above: every in-scope option of spec card §2 is implemented, and every
other argument is ignored by design.
