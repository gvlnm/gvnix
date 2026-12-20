# `pr` usage

`gvnix pr` paginates and columnates files exactly as GNU `pr` 9.4 does, and gives every
printed row two typed fields you can filter, sort and route. The options every command
shares (`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `pr`.

## 1. As GNU `pr`

```sh
gvnix pr file.txt                    # one page per 66 lines, dated header and trailer
cat file.txt | gvnix pr              # stdin works, the header says the date only
gvnix pr a.txt b.txt                 # each file gets its own pages and header
gvnix pr -3 a.txt b.txt              # three columns; -2, -12: any count (digits accumulate)
gvnix pr -a -3 a.txt                 # columns across instead of down
gvnix pr -s': ' -2 a.txt             # single-character column separator (-S is a string)
gvnix pr -m a.txt b.txt              # merge: the files side by side, one column each
gvnix pr -t a.txt                    # no header, trailer or pagination (pipe this)
gvnix pr -T a.txt                    # no headers, and form feeds never split pages
gvnix pr -F a.txt                    # form feeds as page separators instead of newlines
gvnix pr -f                          # pages joined by form feeds, not newlines (-F's twin)
gvnix pr +2:5 a.txt                  # pages 2 through 5 (--pages=2:5)
gvnix pr -l 40 -w 60 a.txt           # page length and width (-W: also truncate)
gvnix pr -n a.txt                    # number lines: 5 digits, then a TAB
gvnix pr -n:3 a.txt                 # ':' as the separator, its own width (-n2: digits)
gvnix pr -N 10 -n a.txt             # start counting at 10
gvnix pr -D'%Y/%m/%d' a.txt          # header date in your format (--date-format)
gvnix pr -h'Chapter 1' a.txt         # centered string as the page header (--header)
gvnix pr -o 8 a.txt                  # indent every line (--indent)
gvnix pr -d a.txt                    # double-space the output
gvnix pr -e -i4 a.txt                # expand input tabs / replace spaces with output tabs (width 4)
gvnix pr -c a.txt                    # hat and octal notation for control characters (-v)
gvnix pr -J a.txt                    # join full lines: no column alignment, tabs kept
gvnix pr -r bad.txt a.txt            # skip files that cannot be opened, silently
```

Refused, with GNU's own message: nothing — every GNU `pr` option in scope is here
(`--help` lists them all). As in GNU, optional values are glued (`-n2`, not `-n 2`),
and `-s`/`-S` take a glued value only.

## 2. Fields

`gvnix help pr --schema -t` shows them; both are present for every invocation (the
fields are the printed rows themselves, card §4.1):

| Field  | Type | |
|---|---|---|
| `line`   | text | one output row as `pr` prints it — the page body line; under `-n` the number prefix and TAB are part of it |
| `lineno` | u64  | counts the printed rows, from 1 |

Plan lowering is `opaque`: the fields are the text `pr` would print, so `--sql` and
`--select` never change the pagination.

```sh
gvnix help pr --schema -t   # line and lineno, present for every invocation
```

## 3. Filter, project, route

```sh
gvnix pr -t a.txt --sql "WHERE lineno > 10"        # printed rows 11.. (still GNU text)
gvnix pr -t a.txt --sql "WHERE line LIKE '%TODO%'" # find within the page body
gvnix pr -n a.txt --sql "WHERE lineno = 3" --select line --emit jsonl   # one numbered row as JSON
# {"line": "    3\tsome text"}
gvnix pr -t a.txt --select line --emit tsv         # rows only, TSV out
gvnix pr -t a.txt --out_Two='lineno = 2' --port Two=file:two.txt   # row 2 to two.txt, the rest to stdout
# "a" on stdout, "b" in two.txt
```

`line` sees the *printed* row: a `-W` truncation or a column layout is part of what the
field holds.

## 4. In pipelines

```sh
gvnix run 'cat a.txt | pr -t -n | cut -f2-'        # number, then strip the numbers
gvnix pr -t src/*.rs | gvnix wc -l                 # count the printed rows
gvnix pr -t a.txt | gvnix grep TODO                 # in a shell pipe: GNU text out
```

A `pr` stage keeps its whole page layout; use `-t` when the consumer wants plain rows.

## 5. Look before running

```sh
gvnix explain 'pr -3 a.txt b.txt | wc -l'    # fields, actions, pushdown
gvnix actions pr a.txt b.txt                 # pr.read on a.txt, pr.read on b.txt
gvnix pr --dry-run a.txt                     # authorized, not run
```

Error records carry `applet`, `path`, `errno`, `code`, `message` — a file that cannot
be opened gets its record and, without `-r`, a warning on stderr and exit 1.

## 6. Planned

- Pushdown and `FROM pr('/data')` in the full `gvnix sql` (later milestone).
- Nothing else: the GNU surface is complete (card §2 says all flags are in scope).