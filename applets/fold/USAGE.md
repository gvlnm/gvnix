# `fold` usage

`gvnix fold` wraps lines to a width exactly as GNU `fold` 9.4 does. Its output is text rows
(`line`, `lineno`), one per output piece, that you can filter, reformat and route. The
options every command shares (`--sql`, `--emit`, routing, ports, `explain`) are explained
once in [../USAGE.md](../USAGE.md); this page shows them on `fold`.

The outputs below come from `poem.txt`:

```text
The quick brown fox jumps over the lazy dog.

Pack my box with five dozen liquor jugs.
How vexingly quick daft zebras jump!
```

## 1. As GNU `fold`

```sh
gvnix fold -w 20 poem.txt            # break at column 20 (default 80), even inside a word
# The quick brown fox 
# jumps over the lazy 
# dog.
# 
# Pack my box with fiv
# e dozen liquor jugs.
# How vexingly quick d
# aft zebras jump!
gvnix fold -s -w 20 poem.txt         # -s: break after the last blank that fits
# The quick brown fox 
# jumps over the lazy 
# dog.
# 
# Pack my box with 
# five dozen liquor 
# jugs.
# How vexingly quick 
# daft zebras jump!
gvnix fold -15 poem.txt              # the obsolete -WIDTH form
gvnix fold -w 10 tabs.txt            # a TAB moves to the next multiple of 8; backspace and CR count too
gvnix fold -b -w 10 tabs.txt         # -b: count bytes, so a TAB is one
gvnix fold -w 30 - < poem.txt        # - is the standard input
```

Columns are counted per byte, as GNU 9.4 does: `café crème` is 12 columns wide, not 10, so a
multibyte character can be split at the width. The width must be a positive number; the
messages are GNU's:

```sh
gvnix fold -w 0 poem.txt   # the width must be positive: GNU's own message
# fold: invalid number of columns: ‘0’: Numerical result out of range
```

Every GNU option is supported.

## 2. Fields

`fold` has the text fields:

```sh
gvnix help fold --schema -w 20   # the schema, with -w 20 baked into fold's behaviour
```

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | one output piece, without the newline (a trailing blank kept by `-s` stays) |
| `lineno` | u64 | 1-based number of the output piece |

## 3. Filter, number, aggregate

```sh
gvnix fold -s -w 20 poem.txt --sql "WHERE length(line) > 18"     # pieces that nearly fill the width
# The quick brown fox 
# jumps over the lazy 
# How vexingly quick 
gvnix fold -s -w 20 poem.txt --sql "SELECT count(*) AS pieces, max(length(line)) AS widest"   # aggregate over the pieces
# 9	20
gvnix fold -s -w 20 poem.txt --sql "WHERE regexp_expr(line, '/^[A-Z]/ and not /^How/')"   # regexp_expr: regular expressions in SQL
# The quick brown fox 
# Pack my box with 
```

## 4. Other formats

```sh
gvnix fold -s -w 20 poem.txt --emit jsonl   # each piece as one JSON object
# {"line":"The quick brown fox ","lineno":1}
# {"line":"jumps over the lazy ","lineno":2}
# {"line":"dog.","lineno":3}
# …
gvnix fold -s -w 20 poem.txt --emit 'fmt:|{line:<20}|'          # show the box
# |The quick brown fox |
# |jumps over the lazy |
# |dog.                |
# …
gvnix fold -s -w 20 poem.txt --emit 'fmt:{lineno:>2} {line|trim}'   # number, drop the trailing blank
#  1 The quick brown fox
#  2 jumps over the lazy
#  3 dog.
# …
gvnix fold -s -w 25 --in jsonl < app.jsonl     # wrap decoded records (fields joined by tabs)
```

## 5. Route in one pass

```sh
gvnix fold -s -w 20 poem.txt --out_Short='length(line) < 10' --port Short=short.txt   # short pieces to short.txt, the rest to stdout
# The quick brown fox 
# jumps over the lazy 
# Pack my box with 
# five dozen liquor 
# How vexingly quick 
# daft zebras jump!
#   (short.txt: dog., an empty line, jugs.)
gvnix fold -w 20 poem.txt nope --err_Missing="errno = 'ENOENT'" --port 'Missing=file:err.jsonl?format=jsonl'   # the error record as JSONL
#   (err.jsonl: {"applet":"fold","path":"nope","errno":"ENOENT","code":2,"message":"nope: No such file or directory","lineno":null})
gvnix fold -s -w 20 poem.txt --port 'out=file:wrapped.jsonl?format=jsonl'   # the wrapped poem itself, as JSONL
```

## 6. In pipelines

```sh
gvnix run 'cut -d" " -f3- app.log | fold -s -w 16'     # app.log: "2026-11-14 10:00:01 INFO api started", …
# INFO api started
# ERROR db 
# timeout after 3s
# WARN api slow 
# request
# ERROR api 
# connection reset
gvnix run 'fold -s -w 20 poem.txt | wc -l'   # the wrapped poem: 9 pieces
# 9
```

## 7. Look before running

```sh
gvnix explain 'cut -d" " -f3- app.log | fold -s -w 16'   # the plan: cut then fold, in process
gvnix fold -s -w 20 poem.txt --sql "WHERE length(line) > 18" --explain   # the plan with the filter attached
```

## 8. Planned

Nothing specific to `fold` is scheduled; every GNU option is in.
