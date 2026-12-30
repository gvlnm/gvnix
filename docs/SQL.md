# SQL in gvnix

`gvnix help sql` prints this page. `gvnix help functions` prints only the function list.

Every command takes `--sql`: a query over the rows the command produces. There is no
`FROM`: a query always reads the command's own output. The `WHERE` may be left out.

    gvnix ls -lR --sql "SELECT size/1M AS mib, octal(mode) AS perm, path
                        WHERE size > 1M AND kind = 'file' ORDER BY size DESC"
    gvnix ls -l --sql "size > 1M"                     # a bare condition is a WHERE
    gvnix ps -e --sql "SELECT pid, user, rss/1M AS mib, comm ORDER BY rss DESC LIMIT 5"
    gvnix cat app.log --sql "WHERE line ILIKE '%error%'"

## 1. Where SQL goes

| Where | What it does |
|---|---|
| `--sql "…"` | filters, sorts, picks or groups the rows; may repeat, each runs on the previous result |
| `--select a,b` | shorthand for `--sql "SELECT a, b"` |
| `--sql @name` | a saved query: `filters/name.sql` in `./.gvnix`, `$GVNIX_HOME` (default `~/.gvnix`), then `/etc/gvnix`; `@path/file.sql` reads a file |
| `--out_NAME='cond'` | a condition that sends matching rows to the port `NAME` (`gvnix help ls` lists the ports; see USAGE.md §5) |
| `gvnix sql "… FROM range(1, 10)"` | the one place with a `FROM`: a table function (section 9) |

When the result keeps the command's own fields (only `WHERE`, `ORDER BY`, `LIMIT`), it is
printed in the command's own format: `ls -l --sql "size > 1M"` still looks like `ls -l`.
A `SELECT` list or an aggregate prints its columns separated by tabs; `--emit csv`,
`--emit jsonl` and the other formats print the same rows with names.

## 2. Fields

`gvnix help APPLET --schema` lists the fields of an applet, with their types:

    gvnix help ls --schema        # name path dir kind size blocks mode mode_str nlink uid …
    gvnix help ps --schema        # pid ppid user state rss pcpu start cputime comm args …
    gvnix help df --schema        # source fstype size used avail use_pct target …
    gvnix help cat --schema       # line lineno

You never have to ask for a field: when a query names one that the arguments do not
compute, the command computes it (`ls --sql "size > 1M"` works without `-l`).

## 3. Clauses

    SELECT [DISTINCT] expr [AS name], …      (* is every field; *, expr AS x adds one)
    WHERE condition
    GROUP BY expr, …
    HAVING condition
    ORDER BY expr [ASC|DESC], …              (a number is a column of the SELECT list)
    LIMIT n [OFFSET m]

Every clause is optional, and they come in this order. Not supported: `FROM` (except in
`gvnix sql`), joins, subqueries, `UNION`, window functions (`OVER`). A query is checked
before the command runs; a mistake is reported with its column and exit status 1:

    ls: --sql 'WHERE sise > 1': column 7: unknown field 'sise'

## 4. Values

| Kind | Written as |
|---|---|
| integer | `42`, `-7` |
| real | `1.5`, `2.0e3` |
| text | `'it''s'` (a quote is doubled); `"x"` is a field when one is named `x`, else text |
| boolean | `TRUE`, `FALSE` |
| unknown | `NULL` |
| size | a number followed directly by a unit: `1K`, `10M`, `1.5G`, `500KB` (below) |
| duration | a number followed directly by a unit: `30s`, `15m`, `7d` (below) |
| time | text compared with a time field: `mtime > '2026-01-01'`, or `now()` |

**Sizes** are integers, in bytes. The unit letter is upper case (`m` is minutes):

| Unit | Bytes | Unit | Bytes |
|---|---|---|---|
| `K` `k` `KiB` | 1 024 | `KB` `kB` | 1 000 |
| `M` `MiB` | 1 024² = 1 048 576 | `MB` | 1 000 000 |
| `G` `GiB` | 1 024³ | `GB` | 1 000³ |
| `T` `TiB` | 1 024⁴ | `TB` | 1 000⁴ |
| `P` `PiB` | 1 024⁵ | `PB` | 1 000⁵ |
| `E` `EiB` | 1 024⁶ | `EB` | 1 000⁶ |

A size is a number like any other, so it works in arithmetic: `size > 1M`,
`size/1M` (whole MiB), `size/1.0/1G` (GiB with decimals), `blocks * 1K`.

**Durations:** `ns`, `us`, `ms`, `s`, `m` (minutes), `h`, `d`, `w`:
`mtime > now() - 7d`, `cputime > 90s`, `within_last(mtime, 12h)`.

**Times** written as text are `YYYY-MM-DD[ HH:MM[:SS[.fraction]]][Z|±HH[:MM]]` (a `T`
may replace the space), read as UTC when no offset is written.

## 5. Operators

From the tightest to the loosest; use parentheses when in doubt.

| Operator | Meaning |
|---|---|
| `-x` | negation |
| `*` `/` `%` | multiply, divide, remainder |
| `+` `-` | add, subtract |
| `\|\|` | join two texts: `name \|\| '.bak'` |
| `=` `==` `<>` `!=` `<` `<=` `>` `>=` | compare |
| `x BETWEEN a AND b`, `x NOT BETWEEN a AND b` | `a <= x AND x <= b` |
| `x IN (a, b, …)`, `x NOT IN (…)` | equal to one of them |
| `x LIKE 'p'`, `ILIKE`, `NOT LIKE` | pattern: `%` any run, `_` one character; `ILIKE` ignores case; `ESCAPE '!'` |
| `x REGEXP 're'` | a regular expression matches somewhere in x |
| `x IS [NOT] NULL`, `x IS [NOT] ABSENT` | unknown values (section 7) |
| `NOT` `AND` `OR` | logic |
| `CASE WHEN c THEN a [WHEN …] [ELSE b] END` | the first branch whose condition holds |
| `CAST(x AS type)` | `INTEGER`, `REAL`, `TEXT`, `BOOLEAN` (and their usual synonyms) |

## 6. Arithmetic and types

- **Integer `/` integer drops the fraction** (as SQLite): `7 / 2` is `3`, `size/1M` is
  whole MiB and `0` for a file under 1 MiB. Make one side real for decimals:
  `size/1.0/1M`, or `round(size/1.0/1M, 1)` for one decimal.
- Dividing by zero, or `%` by zero, gives `NULL`. An integer that overflows becomes real.
- `time - time` is a duration; `time ± duration` is a time; a duration times or divided by
  a number is a duration; **a duration divided by a duration is a real number**:
  `(now() - mtime) / 1d` is the age in days, `cputime / 1s` the seconds.
- A duration printed on its own is in nanoseconds (`29572132772956770ns`): divide it by
  `1d`, `1h` or `1s` for a readable number.
- Text compared with a time is read as a time (`mtime < '2026-06-01'`).

## 7. Unknown values

- `NULL` is a value nobody knows (a file's birth time on a file system that keeps none).
- `ABSENT` is a field the command did not compute. `IS NULL` is true for both;
  `IS ABSENT` only for the second.
- A comparison with an unknown value is unknown, and `WHERE` keeps only rows whose
  condition is true: `NOT (x > 1)` does not keep a row where `x` is `NULL`.
- `ORDER BY` puts unknown values last with `ASC` and first with `DESC`.
- `coalesce(a, b)` and `ifnull(a, b)` replace an unknown value.

## 8. Matching text

    gvnix ls -R --sql "WHERE name LIKE '%.log'"                  # case-sensitive
    gvnix ls -R --sql "WHERE name ILIKE '%.jpg'"                 # any case
    gvnix ls -R --sql "WHERE name REGEXP '^[0-9]{4}-'"
    gvnix cat app.log --sql "WHERE regexp_like(line, 'timeout|refused', 'i')"
    gvnix ls -R --sql "WHERE regexp_expr(name, '/\.log$/ and not /^tmp/i')"

`LIKE`, `ILIKE` and `REGEXP` also search a list, as its parts joined by spaces:
`ps -e --sql "WHERE args ILIKE '%--port 80%'"`.

`regexp_expr` combines regular expressions between slashes (`/…/imsx`) with `not`, `and`,
`or` (or `!`, `&`, `|`) and parentheses; each is matched alone, so nothing backtracks.

## 9. Functions

<!-- BEGIN functions (generated by `cargo xtask sync-applets`; do not edit) -->
**Scalar functions**

| Function | What it does |
|---|---|
| `abs(x number) -> number` | absolute value |
| `basename(p text) -> text` | the last component of a path |
| `coalesce(a, b, …) -> any` | the first argument that is not NULL or ABSENT |
| `dirname(p text) -> text` | a path without its last component ('.' when there is none) |
| `ext(p text) -> text` | the extension of a path's last component, without the dot ('' when none) |
| `has_mode(mode integer\|text, bits text) -> boolean` | whether mode has all the bits ('4000', 'u+s', 'o+w'), or any of them with a leading / ('/6000': set-uid or set-gid), as find -perm; mode may be octal text (a diff row's old/new) |
| `hostname() -> text` | this system's host name, as `uname -n` |
| `ifnull(a, b) -> any` | a, or b when a is NULL or ABSENT |
| `json_get(doc text, path text) -> any` | the value at a JSONPath ($.a.b, $.a[0], $["k"]) of a JSON text |
| `length(s text\|list) -> integer` | characters in a text (bytes when it is not UTF-8), elements of a list |
| `lower(s text) -> text` | lowercase (Unicode; ASCII only for non-UTF-8 text) |
| `ltrim(s text) -> text` | s without leading spaces |
| `now() -> time` | the stage's current time |
| `nullif(a, b) -> any` | NULL when a = b, else a |
| `octal(n integer) -> text` | n in octal digits: octal(mode) is '4755' for a set-uid rwxr-xr-x |
| `random() -> float` | a uniform random number in [0, 1) per row (volatile; --seed N or GVNIX_SEED repeats a run; not cryptographic) |
| `random_int(lo integer, hi integer) -> integer` | a uniform random integer with lo <= n <= hi per row (volatile; NULL when lo > hi) |
| `regexp_expr(s text, expr text) -> boolean` | a pattern expression: /re/flags atoms with not, and, or and parentheses ('/\.log$/ or (not /^tmp/i and /2026/)') |
| `regexp_extract(s text, re text [, group integer]) -> text` | the first match of re in s, or of its group; '' when there is no match |
| `regexp_like(s text, re text [, flags text]) -> boolean` | whether re matches anywhere in s (s REGEXP re); flags: i case-insensitive, m, s, x |
| `replace(s text, from text, to text) -> text` | every occurrence of from in s replaced by to |
| `round(x number [, digits integer]) -> real` | x rounded half away from zero |
| `rtrim(s text) -> text` | s without trailing spaces |
| `substr(s text, start integer [, len integer]) -> text` | characters of s from start (1-based), SQLite's rules for 0 and negatives |
| `trim(s text) -> text` | s without leading and trailing spaces |
| `upper(s text) -> text` | uppercase (Unicode; ASCII only for non-UTF-8 text) |
| `within_last(t time, d duration) -> boolean` | whether t lies between now() - d and now() |

**Aggregate functions**

| Function | What it does |
|---|---|
| `avg(x number) -> real` | mean of the known values (NULL for none) |
| `count(*) \| count(x) -> integer` | rows in the group, or the values of x that are not NULL/ABSENT |
| `max(x) -> x` | largest known value |
| `min(x) -> x` | smallest known value |
| `sum(x number) -> number` | sum of the known values (NULL for none) |

**Table functions**

| Function | What it does |
|---|---|
| `generate_series(start, stop [, step]) -> {value integer}` | rows start, start+step, … up to and including stop (step 1 by default; negative counts down) |
| `range(start, stop [, step]) -> {value integer}` | rows start, start+step, … stopping before stop (step 1 by default; negative counts down) |
<!-- END functions -->

Aggregates (`count`, `sum`, `avg`, `min`, `max`) make one row per group: every field in
the `SELECT` list must then be in the `GROUP BY` or inside an aggregate.
`count(DISTINCT x)` counts different values.

Table functions are the `FROM` of `gvnix sql`, which has no command before it:

    gvnix sql "SELECT value, value * 1K AS bytes FROM range(1, 5)"
    gvnix sql "SELECT random_int(1, 6) AS die FROM range(0, 10)" --seed 42

## 10. Examples

    # the 10 biggest files, in MiB with one decimal
    gvnix ls -lR --sql "SELECT round(size/1.0/1M, 1) AS mib, path
                        WHERE kind = 'file' ORDER BY size DESC LIMIT 10"

    # space per extension
    gvnix ls -R --sql "SELECT ext(name) AS ext, count(*) AS files, sum(size)/1M AS mib
                       WHERE kind = 'file' GROUP BY ext(name)
                       HAVING count(*) > 10 ORDER BY mib DESC"

    # files not changed for 90 days, with their age in days
    gvnix ls -lR --sql "SELECT round((now() - mtime) / 1d) AS days, path
                        WHERE kind = 'file' AND mtime < now() - 90d ORDER BY mtime"

    # set-uid or set-gid programs, and world-writable files
    gvnix find /usr --sql "WHERE kind = 'file' AND has_mode(mode, '/6000')"
    gvnix find . --sql "SELECT octal(mode) AS perm, path
                        WHERE kind = 'file' AND has_mode(mode, 'o+w')"

    # file systems more than 80% full
    gvnix df --sql "WHERE use_pct > 80"

    # processes using more than 1 GiB of memory (rss is in bytes)
    gvnix ps -e --sql "SELECT pid, user, rss/1M AS mib, comm WHERE rss > 1G ORDER BY rss DESC"

    # names, sizes and times as CSV, for a spreadsheet
    gvnix ls -lR --sql "SELECT path, size, mtime WHERE kind = 'file'" --emit csv
