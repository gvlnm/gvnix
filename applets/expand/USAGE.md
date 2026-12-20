# `expand` usage

`gvnix expand` turns tabs into spaces exactly as GNU `expand` 9.4 does. Its output is text rows
(`line`, `lineno`) you can filter, reformat and route; the options every command shares
(`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md) and shown on `nl` there. This page is `expand`'s half.

The examples run on this file (`cat -A` shows the result, so `$` is the newline and a run of
spaces is visible):

```text
Name:	value
Long name:	value2
	lead	tail
```

## 1. As GNU `expand`

```sh
gvnix expand cols.txt              # default: a tab every 8 columns
# Name:   value$
# Long name:      value2$
#         lead    tail$
gvnix expand -t 4 cols.txt         # -t N: a tab every N columns
# Name:   value$
# Long name:  value2$
#     lead    tail$
gvnix expand -t 12 cols.txt        # any width, as long as it fits the machine
# Name:       value$
# Long name:  value2$
#             lead        tail$
gvnix expand --tabs=4 cols.txt     # --tabs=LIST is the same option, both spellings
gvnix expand -3 cols.txt           # -N is the obsolete spelling of -t N (note: -3, not -t 3)
# Name: value$
# Long name:  value2$
#    lead  tail$
gvnix expand -i cols.txt           # -i: only the tabs before the first non-blank of a line
# Name:^Ivalue$                 ← both tabs after text: copied, not expanded
# Long name:^Ivalue2$
#         lead^Itail$           ← the two leading tabs went, the third stayed
gvnix expand - < cols.txt          # `-` is standard input, and so is the absence of operands
printf 'a\tb\n' | gvnix expand -t 4   # standard input takes -t like a file
# a   b$
```

Tab stops are **columns**, and columns count **bytes** — one byte, one column, whatever the
encoding of the line. `\b` moves the column back one (never below 0) without printing anything,
and `\r` is an ordinary character. A stop is refused only when it does not fit the machine
(`-t 99999999999999999999` is `tab stop is too large`); anything smaller is honoured to the
letter, so `-t 4294967296` really does indent to column 4294967296.

A `-t` list is more than one distance (`docs/applets/expand.md` §2, GNU's own grammar):

```sh
gvnix expand -t 4,20 cols.txt      # stops at columns 4 and 20; a tab past the last stop is one space
# Name:               value$
gvnix expand -t 8,16,/4 cols.txt   # stops at 8 and 16; `/4` = every 4 columns after the last stop
gvnix expand -t 8,+4 cols.txt      # `+4` = the stops after the last one are 4 apart *from that stop*
# Long name:  value2$             ← reached 12, not 16
gvnix expand -t "2 5" cols.txt     # blanks separate items as well as commas
gvnix expand -t 4 -t 8 cols.txt    # repeated -t appends: the stops are 4 and 8 (not 8 alone)
```

`-t 4 -t 8` is fine and `-t 8 -t 4` is `expand: tab sizes must be ascending`; a tab column is
32 bits wide, so `-t 4294967296` is `expand: tab stop is too large ‘4294967296’`.

**One run, not one file.** The column, the tab stop the list is up to and `-i`'s "seen a
non-blank yet" all carry across operands, because GNU's `expand()` starts a new file inside its
line loop. An operand whose last line has no newline therefore continues into the next one:

```sh
gvnix expand -t 4 tail-no-newline.txt cols.txt   # one run, not one file: across operands too
# end of  fileName:   value$      ← one output line, from two files
# Long name:  value2$
#     lead    tail$
```

The bytes of the input are otherwise untouched: expand only ever replaces a tab with spaces (and
deletes the backspaces that move it left).

## 2. Fields

`expand` has the text fields and nothing of its own:

```sh
gvnix help expand --schema   # line and lineno, nothing of expand's own
```

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | one output line, **tabs expanded** |
| `lineno` | u64 | 1-based output line number; `expand` writes one line per input line, so it is also the input line's number |

One exception, in the applet's favour and shared with `rev` and `fold`: a last line with no
newline is written as bytes rather than as a row, so a rows consumer numbers it from 1 again
(`--emit jsonl` on a three-line file whose tail is unterminated gives `1, 2, 1`). NOTES.md,
"Open questions for review" 3.

## 3. Filter and aggregate

```sh
gvnix expand cols.txt --sql "WHERE lineno > 2"          # the predicate sees the expanded line
gvnix expand -t 4 cols.txt --sql "WHERE length(line) > 12"   # SQL sees the spaces, not tabs
gvnix expand cols.txt --sql "SELECT count(*) AS n, max(length(line)) AS widest"   # lines and the widest
# 3	22
gvnix expand cols.txt --select lineno                   # just the numbers, one per line
# 1
# 2
# 3
gvnix expand -i cols.txt --sql "WHERE line LIKE '%	t%'"   # -i leaves tabs in: SQL can see them
```

Because `line` is the *expanded* line, `length(line)` is the column the text ends in — the
natural way to ask "what does this file look like once the tabs are gone?".

## 4. Other formats

```sh
gvnix expand cols.txt --emit jsonl   # each expanded line as one JSON object
# {"line":"Name:   value","lineno":1}
# {"line":"Long name:      value2","lineno":2}
# {"line":"        lead    tail","lineno":3}
gvnix expand cols.txt --emit csv          # header `line,lineno`, then one row per line
gvnix expand cols.txt --emit 'fmt:{lineno}:{line}'   # a template of your own
# 1:Name:   value
# 2:Long name:      value2
# 3:        lead    tail
```

Reading *structured* input works too: an upstream stage's rows reach `expand` as their text, so
`gvnix run 'cat app.jsonl --sql "SELECT line" | expand -t 4'` expands the text of each record.

## 5. Route in one pass

```sh
gvnix expand cols.txt --out_Long="length(line) > 15" --port Long=file:wide.txt   # the long lines to wide.txt, the rest to stdout
# a copy of everything, in another format, without a second read
gvnix expand cols.txt --out_All+=TRUE --port 'All=file:expanded.jsonl?format=jsonl'   # a JSONL copy, no second read
# a name that does not exist is reported per operand and the run goes on, exit 1; the error
# rows carry the `gvnix.err` fields, which is what `--err_…` predicates see
gvnix expand cols.txt nope --err_Missing="errno = 'ENOENT'" --port Missing=missing.txt   # the missing file's error, to missing.txt
# missing.txt:  expand: nope: No such file or directory
```

## 6. In pipelines

```sh
gvnix run 'cat cols.txt | expand -t 4 | head -n 2'   # expand mid-pipeline
# Name:   value
# Long name:  value2
gvnix run 'cat cols.txt | expand -t 4 | tr -s " "' # squeeze the alignment back to one space
# Name: value
# Long name: value2
gvnix run 'ls applets | expand -t 24 | cut -c1-40' # line the names up in columns
gvnix run 'cat applets/expand/src/schema.rs | nl -ba -w3 | expand -t 12'  # align a gutter whose
# width is not a multiple of 8: nl pads to 3, the tab then chases the column out to 12
```

`expand`'s output is a text stream, so anything downstream sees the same bytes whether the
pipeline runs on rows or on text; a last line with no newline stays without one across the
whole chain (`expand-pipeline-rows-newline`, `expand-pipeline-text-newline`).

## 7. Look before running

```sh
gvnix explain 'cat cols.txt | expand -t 4'   # the plan: cat reads, expand converts, in process
# stage 1: cat cols.txt
#   runs: in process
#   input: bytes
#   output: text (gvnix.text {line, lineno})
#   lowering: none
# stage 2: expand -t 4
#   runs: in process
#   input: bytes
#   output: rows gvnix.text {line, lineno}
#   lowering: opaque
# actions:
#   cat.read (Read) cols.txt
#   expand.read (Read)
gvnix expand cols.txt --sql "WHERE lineno > 2" --explain   # the plan with the filter attached
gvnix expand --dry-run cols.txt        # what would be read, nothing run
```

`expand.read` (class `Read`, one path per operand; standard input when there is no operand) is
the whole action manifest — `expand` opens nothing else and writes only its `out` port.

## 8. Errors

```sh
gvnix expand nope            # expand: nope: No such file or directory            exit 1, next operand
gvnix expand -t 0 -          # expand: tab size cannot be 0                      exit 1, nothing read
gvnix expand -t x -          # expand: tab size contains invalid character(s): ‘x’
gvnix expand -t 8 -t 4 -     # expand: tab sizes must be ascending
gvnix expand -t 5/6/7 -      # expand: '/' specifier not at start of number: ‘/6/7’  (twice)
gvnix expand -U -            # expand: invalid option -- 'U'  (+ the Try line: not GNU's option)
gvnix expand a.txt > /dev/full  # expand: write error: No space left on device   exit 1
```

The tab-list and operand messages are the reference's, without a `Try 'expand --help'` line,
because GNU prints them and exits; the option errors are glibc's and do carry it. Which one
comes first is GNU's option loop's order, so `expand -t x -Q` reports `‘x’` and `expand -t 0 -Q`
reports `invalid option -- 'Q'` (NOTES.md, "In-loop and post-loop checks").

## 9. Planned

Nothing specific to `expand` is scheduled; every in-scope option of the card is in. Two things
are deliberately not: `-U`/`--no-utf8` (uutils' extension, not GNU's — card §3) and any notion
of *display width* for tab stops (columns are bytes, as in the reference).
