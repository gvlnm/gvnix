# `fmt` usage

`gvnix fmt` reflows each paragraph to a width exactly as GNU `fmt` 9.4 does: it joins the
lines of a paragraph and breaks them again at the best spots for the width, so the result
reads evenly. Its output is text rows (`line`, `lineno`), one per output line, that you can
filter, reformat and route. The options every command shares (`--sql`, `--emit`, routing,
ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows them on
`fmt`.

The outputs below come from `poem.txt`:

```text
The quick brown fox jumps over the lazy dog.

Pack my box with five dozen liquor jugs.
How vexingly quick daft zebras jump!
```

## 1. As GNU `fmt`

```sh
gvnix fmt poem.txt                    # default width 75; paragraphs joined and re-broken
# The quick brown fox jumps over the lazy dog.
# 
# Pack my box with five dozen liquor jugs.  How vexingly quick daft
# zebras jump!
gvnix fmt -w 20 poem.txt              # -w: reflow at 20 columns
# The quick brown
# fox jumps over the
# lazy dog.
# 
# Pack my box with
# five dozen liquor
# jugs.  How vexingly
# quick daft zebras
# jump!
gvnix fmt -20 poem.txt                # the obsolete -WIDTH form (first option only)
gvnix fmt -s -w 20 poem.txt           # -s: split only — never joins two input lines
# The quick brown
# fox jumps over the
# lazy dog.
# 
# Pack my box with
# five dozen liquor
# jugs.
# How vexingly quick
# daft zebras
# jump!
gvnix fmt -g 20 poem.txt              # -g: aim for 20, allow up to 30 (goal + 10)
# The quick brown fox
# jumps over the lazy dog.
# 
# Pack my box with five
# dozen liquor jugs.
# How vexingly quick
# daft zebras jump!
gvnix fmt -u -w 40 poem.txt           # -u: uniform spacing — one space inside a sentence,
# The quick brown fox jumps over the #     two after a sentence end
# lazy dog.
# 
# Pack my box with five dozen liquor
# jugs.  How vexingly quick daft zebras
# jump!
gvnix fmt -c -w 8 poem.txt            # -c: crown margins — the first line of a paragraph
                                     #     keeps its indent, the rest hang two spaces further
                                     #     in (see golden `fmt-crown`)
gvnix fmt -t -w 20 poem.txt           # -t: tagged paragraphs — the first line of a
                                     #     paragraph keeps its indent, continuations get three
# The quick brown fox
#    jumps over the
#    lazy dog.
# …
gvnix fmt -p '> ' -w 30 mail.txt      # -p: only reflow lines carrying the prefix (mail, comments)
# > Dear Sir, please reformat
# > this mail.
# 
# > Best,
gvnix fmt -w 30 - < poem.txt          # - is the standard input
```

A paragraph ends at a blank line, at an indentation change, or at EOF; a line longer than
the width is broken where it falls; blank lines are kept. Columns are counted per byte, as
GNU 9.4 does: `café crème` is 11 columns wide, not 10. The width must fit `xdectoint`
(below 2501 for `-w`, below 2³⁰ before overflow); the messages are GNU's:

```sh
gvnix fmt -w 2501 poem.txt   # above the width limit: GNU's own message
# fmt: invalid width: ‘2501’: Numerical result out of range
```

Every GNU option is supported: `-c`, `-s`, `-t`, `-u`, `-p PREFIX`, `-w WIDTH`, `-g GOAL`,
`-WIDTH`, `--help`, `--version`, and any number of FILE operands.

## 2. Fields

`fmt` has the text fields:

```sh
gvnix help fmt --schema -w 20   # the schema, with -w 20 baked into fmt's behaviour
```

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | one output line, without the newline |
| `lineno` | u64 | 1-based number of the output line |

## 3. Filter, number, aggregate

```sh
gvnix fmt -w 20 poem.txt --sql "WHERE length(line) > 18"     # lines that nearly fill the width
# jugs.  How vexingly
gvnix fmt -w 20 poem.txt --sql "SELECT count(*) AS lines, max(length(line)) AS widest"   # aggregate over the reflow
# 9	19
gvnix fmt -w 20 poem.txt --sql "WHERE regexp_expr(line, '/^[A-Z]/')"   # regexp_expr: regular expressions in SQL
# The quick brown
# Pack my box with
# jugs.  How vexingly
```

## 4. Other formats

```sh
gvnix fmt -w 20 poem.txt --emit jsonl   # each line as one JSON object
# {"line":"The quick brown","lineno":1}
# {"line":"fox jumps over the","lineno":2}
# {"line":"lazy dog.","lineno":3}
# …
gvnix fmt -w 20 poem.txt --emit 'fmt:|{line:<20}|'          # show the box
# |The quick brown     |
# |fox jumps over the  |
# |lazy dog.           |
# …
```

## 5. Route in one pass

```sh
gvnix fmt -p '> ' -w 30 mail.txt --out_Prefix="regexp_expr(line, '/^> /')" --port Prefix=file:quoted.txt   # quoted lines to quoted.txt, the rest to stdout
gvnix fmt -w 20 poem.txt --port 'out=file:wrapped.jsonl?format=jsonl'   # the reflow itself, as JSONL
```

## 6. In pipelines

```sh
gvnix run 'cat draft.txt | fmt -w 60 | wc -l'   # reflow a draft, count the lines it takes
gvnix run 'fmt -s -w 72 notes.txt | head -n 5'   # split long lines, keep the structure
```

`fmt` is streaming: it formats as it reads and starts writing on the first paragraph, so
`yes | fmt` and `fmt big.txt | head` stop as soon as the reader is gone.

## 7. Look before running

```sh
gvnix explain 'cat draft.txt | fmt -w 60 | wc -l'   # the plan: three stages, all in process
gvnix fmt -w 20 poem.txt --sql "WHERE length(line) > 18" --explain   # the plan with the filter attached
```

## 8. Planned

Nothing specific to `fmt` is scheduled; every GNU option is in.