# `unexpand` usage

`gvnix unexpand` turns blanks into tabs exactly as GNU `unexpand` 9.4 does. Its output is text rows
(`line`, `lineno`) you can filter, reformat and route; the options every command shares
(`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md) and shown on `nl` there. This page is `unexpand`'s half.

The examples run on this file (`cat -A` shows the result, so `$` is the newline, `^I` is a tab
and a run of blanks stays visible as spaces):

```text
Name:^Ivalue$                         ← no blanks anywhere on this line: copied through
Long name:^Ivalue2$
^Ilead^Itail$                        ← same: tabs are not blanks to unexpand
```

## 1. As GNU `unexpand`

```sh
gvnix unexpand cols.txt                # default: the line's leading blanks only, a stop every 8
# Name:^Ivalue$                        ← "Name:" is followed by no blanks: nothing to convert
# Long name:^Ivalue2$
# ^Ilead^Itail$                        ← no blanks on this line at all: copied through
gvnix unexpand -a cols.txt             # -a: every blank run that reaches a stop, not just leading ones
gvnix unexpand --first-only cols.txt   # --first-only: the default, explicitly (overrides -a)
gvnix unexpand -t 4 cols.txt           # -t N: a stop every N columns (and it turns on -a)
# Name:^Ivalue$
# Long name:^Ivalue2$
# ^Ilead^Itail$
gvnix unexpand --tabs=4 cols.txt       # --tabs=LIST is the same option, both spellings
gvnix unexpand -3 cols.txt             # -N is the obsolete spelling of -t N (note: -3, not -t 3)
# Name:^Ivalue$                        ← but -3 does NOT turn on -a (measured; NOTES.md)
gvnix unexpand - < cols.txt            # `-` is standard input, and so is the absence of operands
printf '        a   b\n' | gvnix unexpand   # stdin; the leading run reaches a stop
# ^Ia   b$                           ← the leading run reaches a stop; the mid-line run stays
printf '        a   b\n' | gvnix unexpand -a   # -a also takes the mid-line run to a stop
# ^Ia^Ib$
printf '  \ta\n' | gvnix unexpand   # a blank run before a tab collapses into one tab
# ^Ia$                               ← a blank run before a tab collapses into one tab
```

Tab stops are **columns**, and columns count **bytes** — one byte, one column, whatever the
encoding of the line. `\b` moves the column back one (never below 0) without printing anything,
`\r` is an ordinary character (not a blank), and anything that is not a blank passes through.

A `-t` list is more than one distance (GNU's own grammar, `docs/applets/unexpand.md` §2):

```sh
gvnix unexpand -t 4,20 cols.txt        # stops at columns 4 and 20; a run past the last stop stays
gvnix unexpand -t 8,16,/4 cols.txt     # stops at 8 and 16; `/4` = every 4 columns after the last stop
gvnix unexpand -t 8,+4 cols.txt        # `+4` = the stops after the last one are 4 apart *from that stop*
gvnix unexpand -t "2 5" cols.txt       # blanks separate items as well as commas
gvnix unexpand -t 4 -t 8 cols.txt      # repeated -t appends: the stops are 4 and 8 (not 8 alone)
gvnix unexpand -t 4,8 cols.txt         # and `-4,8` is the obsolete spelling of the same list
```

`-t 4 -t 8` is fine and `-t 8 -t 4` is `unexpand: tab sizes must be ascending`; a tab stop is a
`uintmax_t`, so only a digit run past 2^64-1 is refused (`tab stop is too large ‘…’`).

**One run, not one file.** The column, the tab-stop index and the pending blanks carry across
operands, because GNU's `unexpand ()` starts a new file inside its line loop. An operand whose
last line has no newline therefore continues into the next one.

The bytes of the input are otherwise untouched: unexpand only ever replaces blanks with tabs — a
leading blank run (or, with `-a`, every run) becomes tabs where it reaches a stop and stays
blanks elsewhere; nothing else is added, deleted or reordered.

## 2. Fields

`unexpand` has the text fields and nothing of its own:

```sh
gvnix help unexpand --schema   # line and lineno, nothing of unexpand's own
```

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | one output line, **blanks converted** |
| `lineno` | u64 | 1-based output line number; `unexpand` writes one line per input line, so it is also the input line's number |

One exception, shared with `expand`, `rev` and `fold`: a last line with no newline is written
as bytes rather than as a row, so a rows consumer numbers it from 1 again (`--emit jsonl` on a
three-line file whose tail is unterminated gives `1, 2, 1`). NOTES.md, "Open questions for
review" 2.

## 3. Filter and aggregate

```sh
gvnix unexpand cols.txt --sql "WHERE lineno > 2"          # the predicate sees the converted line
gvnix unexpand -a cols.txt --sql "WHERE line LIKE '%	t%'"  # a tab in the output: a converted run
gvnix unexpand cols.txt --sql "SELECT count(*) AS n"   # aggregate: how many lines
# 3
gvnix unexpand cols.txt --select lineno                   # just the numbers, one per line
# 1
# 2
# 3
```

Because `line` is the *converted* line, `length(line)` is the column the text ends in once the
blanks became tabs — the natural way to ask "is this file tab-indented?".

## 4. Other formats

```sh
gvnix unexpand cols.txt --emit jsonl   # each converted line as one JSON object
# {"line":"Name:\tvalue","lineno":1}
# {"line":"Long name:\tvalue2","lineno":2}
# {"line":"\tlead\ttail","lineno":3}
gvnix unexpand cols.txt --emit csv          # header `line,lineno`, then one row per line
gvnix unexpand cols.txt --emit 'fmt:{lineno}:{line}'   # a template of your own
# 1:Name:	value
# …
```

## 5. Route in one pass

```sh
gvnix unexpand -a ind.txt --out_Two=lineno > 2 --port Two=file:indented.txt   # even lines to a file, the rest to stdout
# sends the even-numbered converted lines to a file, the rest to stdout
gvnix unexpand ind.txt --out_Err --port Err=file:errors.txt   # a copy of everything, in another format
# a name that does not exist is reported per operand and the run goes on, exit 1
# missing.txt:  unexpand: nope: No such file or directory
```

## 6. In pipelines

```sh
gvnix unexpand ind.txt | expand            # the round trip: tabs to blanks and back
gvnix unexpand -t 4 tail.txt head.txt      # operands in any order; state carries across them
```

## 7. Look before running

```sh
gvnix unexpand -t 4 cols.txt --explain   # the plan: one Read, runs in process
# stage 1: unexpand -t 4 cols.txt --explain
#   runs: in process
#   input: bytes
#   output: rows gvnix.text {line, lineno}
#   lowering: opaque
# actions:
#   unexpand.read (Read) cols.txt
```

## 8. Errors

- A refused tab list: one or more messages, exit 1, nothing read, no `Try` line —
  `unexpand: tab size cannot be 0`, `unexpand: tab sizes must be ascending`,
  `unexpand: tab size contains invalid character(s): ‘x’`,
  `unexpand: tab stop is too large ‘…’`.
- A getopt error, in glibc's words with the `Try` line: `unexpand -f` (GNU has no `-f`),
  `unexpand -h`, `unexpand -V`, `unexpand -x`, `unexpand --tabs` with no value.
- A bad operand: `unexpand: nope: No such file or directory`, `unexpand: d: Is a directory` —
  one message per operand, the run continues with the next one, exit 1.
- Cancellation exits 130; a panic in the native stage is isolated by the core (exit 70).

## 9. Planned

Not in scope (spec card §2): nothing. `--no-utf8` is a uutils extension GNU does not have and
is refused like any other unknown option.