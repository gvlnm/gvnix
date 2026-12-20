# `tr` usage

`gvnix tr` translates, squeezes and deletes bytes of its standard input exactly as GNU `tr`
9.4 does. Its output is text rows (`line`, `lineno`), one per output line, that you can
filter, count, reformat and route. The options every command shares (`--sql`, `--emit`,
routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows
them on `tr`.

The outputs below come from `poem.txt` (`The quick brown fox jumps over the lazy dog.`, an
empty line, two more sentences), `passwd` (3 `:`-separated account lines), `app.log` (4 log
lines, two of them `ERROR`) and `app.jsonl` (3 JSON log records).

## 1. As GNU `tr`

`tr` reads only the standard input; it takes no file operands.

```sh
echo 'Hello, World' | gvnix tr a-z A-Z                 # translate SET1 to SET2
# HELLO, WORLD
echo 'Hello, World' | gvnix tr '[:lower:]' '[:upper:]' # also alnum alpha blank cntrl digit graph print punct space xdigit
# HELLO, WORLD
echo hello | gvnix tr a-y b-z      # SET1 and SET2 of equal length, position by position
# ifmmp
echo abcde | gvnix tr abcde xy                         # a short SET2 repeats its last character
# xyyyy
echo abcde | gvnix tr -t abcde xy                      # -t: truncate SET1 to SET2's length
# xycde
echo a1b22c333 | gvnix tr -d '[:digit:]'               # -d: delete
# abc
echo a1b22c333 | gvnix tr -cd '[:digit:]\n'            # -c (-C): the complement of SET1
# 122333
echo 'too    many   spaces' | gvnix tr -s ' '          # -s: squeeze repeats
# too many spaces
echo 'hello world' | gvnix tr -ds lo ' '               # -ds: delete SET1, then squeeze SET2
# he wrd
echo abcdef | gvnix tr a-f '[x*3]yz'                   # [c*n]: n copies; [c*]: fill SET2
# xxxyzz
echo 'e é è' | gvnix tr '[=e=]' E                      # [=c=]: equivalence class
# E é è
gvnix tr -s '[:space:]' '\n' < poem.txt                # one word per line
gvnix tr : '\t' < passwd                               # escapes: \n \t \\ \NNN (octal) …
printf 'x\r\ny\r\n' | gvnix tr -d '\r'                 # CRLF to LF
```

**`tr` works on bytes**, as GNU does: a multibyte character is several bytes, and each is
translated on its own.

```sh
echo café | gvnix tr é e | od -c        # é is two bytes; both become e
# 0000000   c   a   f   e   e  \n
printf 'caf\351\n' | gvnix tr '\351' e  # a Latin-1 byte, by its octal value
# cafe
```

Mistakes are GNU's messages and exit codes:

```sh
gvnix tr a b poem.txt      # file operands: tr reads only stdin, so "extra operand"
# tr: extra operand ‘poem.txt’
# Try 'tr --help' for more information.
```

Every GNU option is supported.

## 2. Fields

`tr` has the text fields (`gvnix help tr --schema a-z A-Z`):

| Field | Type | |
|---|---|---|
| `line` | text, or bytes when the output line is not UTF-8 | one line of `tr`'s **output**, without the newline |
| `lineno` | u64 | 1-based output line number |

The rows are the output's lines: `tr -d '\n'` makes one row of the whole input, and
`tr ' ' '\n'` makes one row per word.

## 3. Filter, count, aggregate

```sh
gvnix tr -s '[:space:]' '\n' < poem.txt --sql "SELECT lower(line) AS word, count(*) AS n
    GROUP BY lower(line) ORDER BY n DESC, word LIMIT 3"   # word frequencies
# quick	2
# the	2
# box	1
gvnix tr -cs '[:alpha:]' '\n' < poem.txt --sql "WHERE length(line) >= 6" --select line   # WHERE on the row length, --select line
# liquor
# vexingly
# zebras
gvnix tr a-z A-Z < app.log --sql "WHERE regexp_expr(line, '/ERROR/ and /DB/')"   # regexp_expr with and, over the output
# 2026-11-14 10:00:05 ERROR DB TIMEOUT AFTER 3S
```

## 4. Other formats

```sh
gvnix tr : '\t' < passwd --emit jsonl   # --emit jsonl: each output line a row
# {"line":"alice\tx\t1000\t1000\tAlice Smith\t/home/alice\t/bin/bash","lineno":1}
# …
gvnix tr -d '\n' < poem.txt --emit jsonl                  # one row
# {"line":"The quick brown fox jumps over the lazy dog.Pack my box with five dozen liquor jugs.How vexingly quick daft zebras jump!","lineno":1}
printf 'caf\351\n' | gvnix tr a A --emit jsonl            # output that is not UTF-8 stays bytes
# {"line":{"$bytes":"Y0Fm6Q=="},"lineno":1}
gvnix tr -s '[:space:]' '\n' < poem.txt --emit 'fmt:{lineno:>2} {line|upper}' --sql "LIMIT 3"   # fmt template: widths and {line|upper}
#  1 THE
#  2 QUICK
#  3 BROWN
gvnix tr a-z A-Z --in jsonl < app.jsonl                   # decoded records, fields joined by tabs
# 2026-11-14T10:00:01Z	INFO	API	STARTED
# 2026-11-14T10:00:05Z	ERROR	DB	TIMEOUT AFTER 3S
# 2026-11-14T10:00:09Z	WARN	API	SLOW REQUEST
```

## 5. Route in one pass

```sh
# ERROR lines as CSV to err.csv, the rest to stdout
gvnix tr a-z A-Z < app.log --out_Err="line LIKE '%ERROR%'" --port 'Err=file:err.csv?format=csv'   # ERROR rows to err.csv, the rest to stdout
# 2026-11-14 10:00:01 INFO API STARTED
# 2026-11-14 10:00:09 WARN API SLOW REQUEST
#   (err.csv: line,lineno / 2026-11-14 10:00:05 ERROR DB TIMEOUT AFTER 3S,2 / …,4)
gvnix tr -s '[:space:]' '\n' < poem.txt --out_All+=TRUE --port 'All=file:words.jsonl?format=jsonl' > words.txt   # += copies every word to words.jsonl
gvnix tr -d '\r' < app.log --port 'out=file:clean.jsonl?format=jsonl'   # the out port: stdout itself as a JSONL file
```

`tr` opens no files, so it has no I/O error records to route with `--err_*`.

## 6. In pipelines

```sh
gvnix run 'cat poem.txt | tr -cs "[:alpha:]" "\n" | wc -l'    # count words
# 23
gvnix run 'ls src | tr a-z A-Z'   # tr upper-cases a pipeline's text
# LIB.RS
# MAIN.RS
gvnix run 'tr a-z A-Z < passwd | cut -d: -f1'   # tr feeding cut: the fields still line up
# ALICE
# BOB
# DAEMON
```

## 7. Look before running

```sh
gvnix explain 'tr a-z A-Z < passwd | cut -d: -f1'   # explain: what each stage does
# stage 1: tr a-z A-Z
#   runs: in process
#   input: bytes
#   output: text (gvnix.text {line, lineno})
#   lowering: opaque
# stage 2: cut -d: -f1
# …
gvnix tr a-z A-Z --sql "WHERE line LIKE '%ERROR%'" --explain   # --explain with a query
```

## 8. Planned

Nothing specific to `tr` is scheduled; every GNU option is in. Multibyte characters in sets
are not planned: GNU `tr` 9.4 works on bytes, and so does `gvnix tr`.
