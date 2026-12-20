# `paste` usage

`gvnix paste` merges lines of files side by side exactly as GNU `paste` 9.4 does, and
every output row is a value you can filter, project, route and reformat. The options
every command shares (`--sql`, `--emit`, routing, ports, `explain`) are explained once
in [../USAGE.md](../USAGE.md); this page shows them on `paste`.

## 1. As GNU `paste`

```sh
gvnix paste a.txt b.txt          # line 1 of each joined by TAB, …
# 1^Ix$   2^Iy$   3^I$          (a.txt=1 2 3, b.txt=x y: the finished column
#                               keeps its position — see §1 notes)
gvnix paste -d ',;' a.txt b.txt c.txt   # -d LIST: the delimiters cycle by column
# 1,x;p$  2,y;q$  3,;r$         # the delimiter LIST cycles by COLUMN position and
#                             restarts at every row (GNU, src/paste.c:221)
gvnix paste -s -d+ a.txt         # one file at a time: its lines join onto ONE row
# 1+2+3$
printf '1\n2\n3\n4\n' | gvnix paste - -   # '-': the stage input, alternating lines
# 1^I2$   3^I4$                 # every `-` is the stage input, read alternating
#                               lines (spec card pitfall 2)
gvnix paste -z a.bin b.bin       # lines end at NUL, not newline (GNU -z)
gvnix paste -- -d,x              # `--` ends options: `-d,x` is a file name
gvnix paste file with\ space.txt b.txt   # a name with a space is an operand too
# spaces, newlines and invalid bytes in names are operands like any other
gvnix paste a.txt nope; echo rc=$?   # a missing file: fatal, nothing printed
# paste: nope: No such file or directory   rc=1     (parallel: fatal, nothing printed;
#                                             in `-s` the merge continues)
```

`-d` details, as the reference (its `collapse_escapes`, src/paste.c:89-152): the list
is used by BYTES; `\\n \\t \\\\ \\0` (also `\\b \\f \\r \\v`) are escapes; a `\\0`
entry is the EMPTY delimiter (writes nothing, still takes its slot); `-d ''` means
`-d '\0'`; a LIST ending with an unescaped backslash is the one fatal option error:
`paste: delimiter list ends with an unescaped backslash: <arg>`, exit 1, no `Try` line.

## 2. Fields

`paste` is a text transform (spec card §4): its rows are `gvnix.text@1` — both fields
are always present (§4.1), plan lowering is `opaque`, there is no pushdown.

```sh
gvnix help paste --schema   # help --schema: the fields, both always present
# gvnix.text@1
#   line             StrOrBytes Free  …  one text line without the terminator
#   lineno           U64        Free  …  1-based number of the line in the stream …
```

| Field | Type | Meaning |
|---|---|---|
| `line` | Str/Bytes | one merged output row: the columns joined by the delimiter (UTF-8 when the bytes are, raw Bytes otherwise) |
| `lineno` | U64 | 1-based number of the output row |

## 3. Filter, project, aggregate on them

```sh
gvnix paste a.txt b.txt --sql "WHERE lineno > 1"      # rows 2… of the merge
# 2	y$   3	$
gvnix paste -d, a.txt b.txt --sql "WHERE line = '1,x'"   # the predicate sees the MERGED row
# 1,x                                  # the predicate sees the MERGED row
gvnix paste a.txt b.txt --select line --emit jsonl   # --select line: lineno is dropped
# {"line":"1\tx"}
# {"line":"2\ty"}
# {"line":"3\t"}                     # projection: `lineno` is dropped
gvnix paste a.txt b.txt --sql "SELECT line WHERE lineno % 2 = 1"   # SELECT keeps the odd rows
# 1	x$   3	$
```

`--emit jsonl` on a plain run shows the rows themselves:

```sh
gvnix paste a.txt b.txt --emit jsonl   # --emit jsonl: the rows themselves
# {"line":"1\tx","lineno":1}
# {"line":"2\ty","lineno":2}
# {"line":"3\t","lineno":3}
```

## 4. Ports and error records

```sh
gvnix paste a.txt b.txt --out_Two="lineno = 2" --port Two=file:two.txt   # rows the condition matches go to two.txt
# stdout: 1	x$ 3	$ ; two.txt: 2	y$          # split rows by a condition
gvnix paste nope.txt a.txt --err_Missing="errno = 'ENOENT'" \
     --port "Missing=file:missing.jsonl?format=jsonl"   # a missing file: an error record with its errno
# missing.jsonl: {"applet":"paste","path":"nope.txt","errno":"ENOENT","code":2,
#   "message":"nope.txt: No such file or directory","lineno":null}
```

## 5. In pipelines

```sh
gvnix run 'cat a.txt | paste - b.txt | cat'   # '-' is the stage input operand
# 1	x$  2	y$  3	$                     # the stage input is one operand
gvnix explain 'paste a.txt b.txt'   # explain: what the stage does
# stage 1: paste a.txt b.txt
#   runs: in process
#   input: bytes
#   output: rows gvnix.text {line, lineno}
#   lowering: opaque
# actions:
#   paste.read (Read) a.txt, b.txt
```

Both operands are read in turn, never one to its end before the other (bounded memory
on a diamond — a 1 GiB merge keeps RSS growth under 64 MiB), and a downstream that
closes early (`… | paste - - | head -1`) stops the merge.

Memory is bounded by the LONGEST LINE per column: one line of each operand is held
while it is read, as `nl` and `comm` do, and GNU writes a long line byte by byte
instead. A file of ordinary lines therefore costs nothing extra (the 64 MiB bound
above); a single very long line costs its own length per column that reads it —
measured with one 64 MiB line, `paste L a` peaks at 68 MiB and `paste L L` at 134
MiB, where GNU stays at 2.1 MiB (NOTES.md keeps the table). One operand without
`-s` is streamed chunk by chunk and stays bounded whatever the line length is.

## Planned

- Naming the two input edges of a graph diamond on the command line (F9 port syntax,
  04 §4) — until then the two-port behaviour is proven by `tests/diamond.rs`
  (`in0`/`in1` with spill and bounded edges) and `paste-diamond` in the pipeline suite
  uses the one-edge shape.
- No other option is planned: every GNU `paste` option is already in scope (card §3 is
  empty), and this applet has no custom schema — rows stay `gvnix.text@1` (card §4).
