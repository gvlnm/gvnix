# `yes` usage

`gvnix yes` prints one line over and over, exactly as GNU `yes` 9.4 does: its arguments
joined by one space, or `y` when it has none. It is made for pipelines, so it stops the
moment whatever reads its output stops reading. Its output has the text fields (`line`,
`lineno`) that you can filter, reformat and route; the options every command shares
(`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md) — this page shows them on `yes`.

**`yes` never ends on its own**, so every example here bounds it: a `| head -n N` (or
`-c N`) downstream, or a `--sql "LIMIT N"` in the plan. Not one of them stops it with a
timeout or a signal.

## 1. As GNU `yes`

```sh
$ gvnix yes | head -n 3              # no operands: the line is `y`
y
y
y
$ gvnix yes a b | head -n 2          # the STRINGs, joined by one space
a b
a b
$ gvnix yes '' | head -n 2 | cat -A  # an empty operand is still an operand: empty lines
$
$
$ gvnix yes a '' x | head -n 1       # ... and the join still puts its space in
a  x
$ gvnix yes -- -n | head -n 2        # after `--` an option-looking word is data
-n
-n
$ gvnix yes -- | head -n 1           # `--` with nothing after it: no operands at all
y
```

`--help` and `--version` are its only options; anything else that starts with `-` is a bad
option, in the words glibc uses, with exit 1:

```sh
$ gvnix yes -n  # -n is not a yes option: glibc's words, exit 1
yes: invalid option -- 'n'
Try 'yes --help' for more information.
$ gvnix yes --bogus  # a name yes does not have: exit 1
yes: unrecognized option '--bogus'
Try 'yes --help' for more information.
$ gvnix yes --limit 3                # even a name the core itself would accept
yes: unrecognized option '--limit'
Try 'yes --help' for more information.
$ gvnix yes --help  # gvnix's own help text, never GNU's
Repeatedly output a line with all specified STRING(s), or 'y'.

Usage: yes [STRING]...
  or:  yes OPTION

Arguments:
  [STRING]...

Options:
      --help     display this help and exit
      --version  output version information and exit

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Full documentation at: <https://www.gnu.org/software/coreutils/yes>
or available locally via: info '(coreutils) yes invocation'
$ gvnix yes --version  # which gvnix this is
yes (gvnix 0.1.0)
Copyright (C) 2026 gvnix authors.
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.
This is free software: you are free to change and redistribute it.
There is NO WARRANTY, to the extent permitted by law.

Written to match GNU coreutils 9.4, from uutils/coreutils.
```

`--help` and `--version` print gvnix's own text, never GNU's: they say which gvnix this is.

## 2. Fields

`yes` has the text schema (`gvnix help yes --schema`):

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | the repeated line, without its newline |
| `lineno` | u64 | **absent from every row**: `yes` reads no stream, so these lines are the lines of nothing |

```sh
$ gvnix help yes --schema  # the schema: line, and lineno (absent here)
gvnix.text@1
  line             StrOrBytes Free      linux,macos,windows,other-unix one text line without the terminator
  lineno           U64        Free      linux,macos,windows,other-unix 1-based number of the line in the stream the row was read from: a command's output (tail -n 2 gives 1 and 2)  (absent with these arguments)
```

`lineno` is still there to ask about: the core numbers the rows for a query that names it,
and the row stays as it was printed (§7 of the spec card's field activation).

```sh
$ gvnix yes a b --sql "SELECT lineno, line LIMIT 2"  # lineno appears when the query names it
1	a b
2	a b
```

## 3. Filter and reformat

A `--sql` fragment runs on `yes`'s rows, so it is also how you bound a run that has no
downstream reader:

```sh
$ gvnix yes a b --sql "LIMIT 2"  # LIMIT bounds a run with no reader
a b
a b
$ gvnix yes abc --sql "WHERE line LIKE 'a%' LIMIT 2"  # WHERE filters the repeated line
abc
abc
$ gvnix yes a --sql "WHERE lineno <= 3 LIMIT 3"  # lineno bounds it too
a
a
a
$ gvnix yes --emit jsonl --sql "LIMIT 2"  # jsonl: one object per line
{"line":"y"}
{"line":"y"}
$ gvnix yes '' --emit jsonl --sql "LIMIT 2"   # the empty line is a row like any other
{"line":""}
{"line":""}
$ gvnix yes a b --emit csv --sql "LIMIT 2"  # csv, with a header row
line
a b
a b
$ gvnix yes x --select line --emit csv --sql "LIMIT 2"  # --select picks the fields
line
x
x
$ gvnix yes --emit 'fmt:[{line|upper}]' --sql "LIMIT 2"  # fmt: your own layout per line
[Y]
[Y]
```

## 4. Route lines

Every row of a `yes a b` matches the same predicate, so routing sends the whole (bounded)
stream to the port:

```sh
$ gvnix yes a b --sql "LIMIT 3" --out_Y "line = 'a b'" --port Y=file:r.txt   # stdout empty
$ cat r.txt
a b
a b
a b
$ gvnix yes --sql "LIMIT 2" --out_N "line = 'no'" --port N=file:n.txt        # nothing matches
y
y
$ cat n.txt                         # the port is created and stays empty
$ gvnix yes --sql "WHERE line = 'y' LIMIT 2" --out_All TRUE --port All=file:copy.txt   # a copy
$ cat copy.txt
y
y
$ gvnix yes hi --port 'out=file:hi.jsonl?format=jsonl' --sql "LIMIT 2"       # stdout to a file
$ cat hi.jsonl
{"line":"hi"}
{"line":"hi"}
```

## 5. In pipelines

Inside `gvnix run`, `yes` is a source: it reads no stdin, so it drops whatever is in front
of it, exactly as `sh` does.

```sh
$ gvnix run 'yes | head -n 3'  # head ends the run, status 0
y
y
y
$ gvnix run 'cat a.txt | yes | head -n 2'     # a.txt never reaches yes
y
y
$ gvnix run 'yes abc def | cat | head -n 2'  # the words of the line, space-joined
abc def
abc def
$ gvnix run 'yes | head -c 5'                 # a reader that stops mid-line: ends quietly
y
y
y
$ gvnix run 'yes | head -n 100000 | tail -n 1'  # the last of a big bounded batch
y
```

The same pipeline as plain words, with `__p__` where the `|` would be
([../USAGE.md §7](../USAGE.md#7-pipelines)):

```sh
$ gvnix yes a b __p__ head -n 2  # __p__ is a pipe inside plain arguments
a b
a b
```

## 6. Look before running

```sh
$ gvnix yes a --explain  # what this run would do
stage 1: yes a --explain
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  yes.print (Read)
$ gvnix explain 'yes | head -n 3'  # both stages and their actions
stage 1: yes
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
stage 2: head -n 3
  runs: in process
  input: bytes
  output: text (gvnix.text {line, lineno})
  lowering: limit 3
actions:
  yes.print (Read)
  head.read (Read)
$ gvnix actions yes a b  # one Read action, no resources
{
  "actions": [
    {
      "class": "Read",
      "name": "yes.print",
      "resources": []
    }
  ],
  "applet": "yes"
}
```

One action, no resources: `yes` opens nothing. It reads no operand — its arguments are
words of the line, not files.

## 7. How a `yes` run ends

Three ways, and only these:

- **The reader stops.** `yes | head -n 3`: the run ends at the closed reader and the status
  is 0, with no message. In a plain shell the same `yes` is killed by `SIGPIPE` (status
  141) and so is GNU's; inside `gvnix run` there is no signal to catch.
- **A plan fragment bounds it.** `--sql "LIMIT N"`, or a `WHERE` that stops asking. Only
  `WHERE`, `SELECT`, `DISTINCT` and `LIMIT` are allowed on a stream with no end, and the
  bound has to come from one of them: `--sql "ORDER BY line"` and `--sql "GROUP BY line"`
  would need the whole input, so the plan refuses them (exit 2) instead of waiting:

  ```sh
  $ gvnix yes --sql "ORDER BY line"  # refused: needs the whole input
  yes: --sql 'ORDER BY line': ORDER BY needs the whole input, and this command's output never ends (only WHERE, SELECT, DISTINCT and LIMIT work on it)
  ```

  `DISTINCT` is accepted but de-duplicates as it goes, so it never sees the end either:
  `gvnix yes a b --sql "SELECT DISTINCT line LIMIT 5"` runs on. Put the bound in a
  fragment that stops reading (`LIMIT`, `WHERE`) rather than in one that has to see
  everything.
- **Output fails.** `yes > /dev/full` is GNU's `yes: standard output: No space left on
  device` with exit 1.

## 8. `yes` claims no option names

GNU `yes` has no options beyond `--help` and `--version`, so no gvnix option name clashes
with one of its own: `--sql`, `--emit` and the rest are gvnix's whether or not you write
the marker `--gvnix` ([../USAGE.md §10](../USAGE.md#10-when-a-gvnix-option-name-clashes)).
What you *can* want is one of those names as a **word of the line**; that goes after the
end-of-options marker `--`, where everything is data:

```sh
$ gvnix yes -- --emit jsonl | head -n 1   # the words, printed, not parsed
--emit jsonl
$ gvnix yes -- -5 | head -n 1             # the word GNU rejects as an option
-5
$ gvnix yes --gvnix --emit jsonl | head -n 1   # same as without the marker
{"line":"y"}
```

After `--` there are no options at all, gvnix's included: `gvnix yes -- -n --emit jsonl`
prints the words `-n --emit jsonl` and only a downstream `head` ends it. A lone `-` is a
word as it is for GNU, before the marker or after it:

```sh
$ gvnix yes - | head -n 1  # a lone - is a word, as for GNU
-
```

## 9. Planned

Nothing beyond what is above: every GNU `yes` option (`--help`, `--version`) is in scope
and implemented, and the two GNU texts are gvnix's own. The endless stream itself is the
feature — `--sql` fragments that need a whole input stay refused.
