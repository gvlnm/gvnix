# `nl` usage

`gvnix nl` numbers lines exactly as GNU `nl` 9.4 does. Its output is text rows (`line`,
`lineno`) you can filter, reformat and route. The options every command shares (`--sql`,
`--emit`, routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this
page shows them on `nl`.

The outputs below come from `poem.txt`:

```text
The quick brown fox jumps over the lazy dog.

Pack my box with five dozen liquor jugs.
How vexingly quick daft zebras jump!
```

## 1. As GNU `nl`

```sh
gvnix nl poem.txt                    # number non-empty body lines (-b t), width 6, then a TAB
#      1	The quick brown fox jumps over the lazy dog.
#        
#      2	Pack my box with five dozen liquor jugs.
#      3	How vexingly quick daft zebras jump!
gvnix nl -ba poem.txt                # -b a: every line;  -b n: none
#      1	The quick brown fox jumps over the lazy dog.
#      2	
#      3	Pack my box with five dozen liquor jugs.
#      4	How vexingly quick daft zebras jump!
gvnix nl -b pquick poem.txt          # -b pBRE: only lines matching a POSIX basic regex
#      1	The quick brown fox jumps over the lazy dog.
#        
#        Pack my box with five dozen liquor jugs.
#      2	How vexingly quick daft zebras jump!
gvnix nl -n ln poem.txt              # -n ln left, rn right (default), rz zero-padded
# 1     	The quick brown fox jumps over the lazy dog.
# …
gvnix nl -n rz -w 3 poem.txt         # -w: number width
# 001	The quick brown fox jumps over the lazy dog.
#     
# 002	Pack my box with five dozen liquor jugs.
# 003	How vexingly quick daft zebras jump!
gvnix nl -s '. ' -w 2 poem.txt       # -s: separator instead of TAB
#  1. The quick brown fox jumps over the lazy dog.
#     
#  2. Pack my box with five dozen liquor jugs.
#  3. How vexingly quick daft zebras jump!
gvnix nl -v 10 -i 10 poem.txt        # -v first number, -i increment
#     10	The quick brown fox jumps over the lazy dog.
#        
#     20	Pack my box with five dozen liquor jugs.
#     30	How vexingly quick daft zebras jump!
gvnix nl -ba -l 2 blanks.txt         # -l N: N empty lines in a row count as one
gvnix nl src/main.rs src/lib.rs      # several files: one numbering across them
```

Unnumbered lines get the width and separator as spaces, as in GNU.

**Sections.** A line holding only `\:\:\:` starts a header, `\:\:` a body, `\:` a footer;
the delimiter line prints as an empty line and numbering restarts at each new page
(`-p`: it does not). `-h` and `-f` take the same styles as `-b` (default `n`), `-d` changes
the two delimiter characters:

```sh
gvnix nl -ha -fa sections.txt        # sections.txt: \:\:\:, Title, \:\:, body one, (empty), body two, \:, foot
# 
#      1	Title
# 
#      1	body one
#        
#      2	body two
# 
#      1	foot
printf '@@@\nh\n@@\nb\n' | gvnix nl -d @@ -ha   # -d: two delimiter characters, here @@ and @
```

Every GNU option is supported.

## 2. Fields

`nl` has the text fields (`gvnix help nl --schema -ba`):

```sh
gvnix help nl --schema -ba   # the schema, with -ba baked into nl's behaviour
```

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | the output line, **number and separator included** |
| `lineno` | u64 | 1-based output line number, counting unnumbered lines too |

`nl`'s own number is part of `line`; it is not a field of its own. With `-ba`, the
default `-v 1 -i 1` and no section lines, it equals `lineno`.

## 3. Filter, number, aggregate

```sh
gvnix nl poem.txt --sql "WHERE line LIKE '%quick%'"       # numbers first, then filter
#      1	The quick brown fox jumps over the lazy dog.
#      3	How vexingly quick daft zebras jump!
gvnix nl -ba poem.txt --sql "WHERE lineno % 2 = 0"   # keep the even lines: 2 (blank) and 4
#      2	
#      4	How vexingly quick daft zebras jump!
gvnix nl -ba src/lib.rs --sql "WHERE regexp_expr(line, '/fn / and not /test/')"   # regexp_expr: regular expressions inside SQL
#      1	pub fn add(a: i32, b: i32) -> i32 {
#      6	fn t() { assert_eq!(add(1, 2), 3); }
gvnix nl -ba poem.txt --sql "SELECT count(*) AS n, max(length(line)) AS widest"   # aggregate: how many lines, which is widest
# 4	51
gvnix nl poem.txt --select lineno   # project only lineno: 1, 2, 3, 4
```

To number only the lines a filter keeps, filter first and number after, in a pipeline
(section 6).

## 4. Other formats

```sh
gvnix nl poem.txt --emit jsonl   # each numbered line as one JSON object
# {"line":"     1\tThe quick brown fox jumps over the lazy dog.","lineno":1}
# {"line":"       ","lineno":2}
# {"line":"     2\tPack my box with five dozen liquor jugs.","lineno":3}
# {"line":"     3\tHow vexingly quick daft zebras jump!","lineno":4}
gvnix nl -ba poem.txt --emit csv   # CSV, header and all
gvnix nl -ba poem.txt --emit 'fmt:{lineno:03}: {line}'   # a template of your own
# 001:      1	The quick brown fox jumps over the lazy dog.
# 002:      2	
# …
gvnix nl -w2 --in jsonl < app.jsonl      # number decoded records (fields joined by tabs)
#  1	2026-11-14T10:00:01Z	INFO	api	started
#  2	2026-11-14T10:00:05Z	ERROR	db	timeout after 3s
#  3	2026-11-14T10:00:09Z	WARN	api	slow request
```

## 5. Route in one pass

```sh
gvnix nl -ba poem.txt --out_Empty="line NOT LIKE '%.%' AND line NOT LIKE '%!%'" --port Empty=empty.txt   # the empty line to empty.txt, the rest to stdout
#      1	The quick brown fox jumps over the lazy dog.
#      3	Pack my box with five dozen liquor jugs.
#      4	How vexingly quick daft zebras jump!
gvnix nl -ba poem.txt --out_All+=TRUE --port 'All=file:numbered.jsonl?format=jsonl'  # a JSONL copy too
gvnix nl poem.txt nope --err_Missing="errno = 'ENOENT'" --port Missing=missing.txt   # the missing file's error, routed to its own port
gvnix nl poem.txt --port 'out=file:numbered.csv?format=csv'   # CSV to a file: format= is the port's
```

## 6. In pipelines

```sh
gvnix run 'cat app.log --sql "WHERE line LIKE '"'"'%ERROR%'"'"'" | nl -w2 -s") "'   # number what is left
#  1) 2026-11-14 10:00:05 ERROR db timeout after 3s
#  2) 2026-11-14 10:01:00 ERROR api connection reset
gvnix run 'ls src | nl'   # number the directory listing
#      1	lib.rs
#      2	main.rs
gvnix run 'nl -ba src/lib.rs | head -n 2'   # number, then stop after two lines
#      1	pub fn add(a: i32, b: i32) -> i32 {
#      2	    a + b
```

## 7. Look before running

```sh
gvnix explain 'cat app.log | nl -ba | wc -l'     # three in-process stages, nl reads cat's text
gvnix nl -ba poem.txt --sql "WHERE lineno > 2" --explain   # the plan: nl runs in process, then the filter
```

## 8. Planned

Nothing specific to `nl` is scheduled; every GNU option is in. A field for `nl`'s own number
is not part of its schema.
