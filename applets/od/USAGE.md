# `od` usage

`gvnix od` dumps files exactly as GNU `od` 9.4 does — same bytes, same addresses, same
`*` collapsing, same exit codes — and every line it prints is also a row with typed
fields you can filter, select and route. The options every command shares (`--sql`,
`--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `od`.

## 1. As GNU `od`

```sh
gvnix od file                    # octal 2-byte units, 16 per line (the default -t o2)
gvnix od -c file                 # printable characters or backslash escapes
gvnix od -tx1 file               # hex bytes; the address radix is -A d|o|x|n
gvnix od -tx1z file              # hex bytes, then the printable bytes in >…< (z)
gvnix od -j 100 -N 32 file       # skip 100 bytes, dump at most 32
gvnix od -S4 file                # only NUL-terminated strings of 4+ printable chars
gvnix od -v file                 # no * suppression of identical lines
gvnix od -w64 file               # 64 bytes per line (bare -w implies 32; no space: -w 64 reads 64 as a file)
gvnix od -t d  -t x2 file        # several formats: one line per block, one column per format
gvnix od -t fF -t fD file        # 4-byte floats and 8-byte doubles
gvnix od -t fL file              # 80-bit long doubles, GNU's exact text (e.g. 1.141592653589793116)
gvnix od --endian=big -t fD file # swap input bytes first
gvnix od file +10b               # traditional offset operand: -j 5120
gvnix od --traditional file +2 5       # the third form: a numeric pseudo-address label, (0000005)
gvnix od -B -D -e -F -H -I -L -O -X    # traditional aliases GNU accepts (its --help omits
                                       # them: -B=-t o2, -D=-t uI, -e/-F=-t fD, -H/-X=-t xI,
                                       # -I/-L=-t dL, -O=-t oI)
```

The whole §2 option surface of the spec card is implemented and GNU-verified. The
float letters GNU itself refuses on x86_64 Linux (`-t f2`, `-t fH`, `-t fB`) are
refused with GNU's own messages. The documented deviations are in `NOTES.md`.

## 2. Fields

`gvnix od` emits the text schema (`gvnix.text@1`) until rows are requested — then its
own `gvnix.od@1`:

| Field | Type | |
|---|---|---|
| `line` | text | one line as od prints it, without the terminator |
| `lineno` | u64 | 1-based number of od's output line |
| `offset` | u64 | the line's first byte offset, as the address column prints it |
| `bytes` | bytes | the raw input bytes the line dumps; Null for a `*` line and the final offset line |

`offset` is a SQL reserved word: quote it in a query (`"offset"`).

## 3. Filter, select

```sh
gvnix od -c data.bin --sql "WHERE bytes LIKE '%a%'"        # only lines whose bytes match
gvnix od -c data.bin --sql "WHERE line LIKE '0000010%'"    # the text column too
gvnix od -c data.bin --sql 'SELECT lineno WHERE "offset" > 0'   # SELECT: one field, one value per row
# 2
gvnix od -tx1 data.bin --select 'lineno,"offset"' --emit tsv   # --select: the named fields, tab-separated
# lineno  offset
# 1       0
# 2       7
gvnix od -c data.bin --sql @late         # .gvnix/filters/late.sql: WHERE "offset" > 1M
```

`--sql "WHERE …"` alone keeps od's own text; `SELECT`/`--select` print the named
fields (tab-separated when several).

## 4. Other formats

```sh
gvnix od -tx1 data.bin --select 'lineno,"offset"' --emit jsonl   # the same fields, one JSON object per row
# {"lineno":1,"offset":0}
gvnix od -c data.bin --select lineno,line --emit tsv      # with a header row
gvnix od -c data.bin --select lineno,line --emit csv      # commas instead of tabs, same header
gvnix od -c data.bin --select 'lineno,line' --emit 'fmt:{lineno:>3}  {line}'   # fmt: your own line format
#   1  0000000   a  \0   b  \n   x   x  \n
```

## 5. Route in one pass

```sh
gvnix od -c data.bin --out_Tail='"offset" > 0' --port 'Tail=file:tail.txt'   # tail rows (offset > 0) to a file
gvnix od -c data.bin --out_All+=TRUE --port 'All=file:dump.jsonl?format=jsonl'   # a JSONL copy; text on stdout
```

(See [../USAGE.md](../USAGE.md) §5–6 for the full routing and ports syntax.)

## 6. In pipelines

```sh
gvnix run 'od -c data.bin | wc -l'        # 2: od's rows flow into the next stage
gvnix od -c data.bin | head -1            # in a shell pipe: GNU text, byte for byte
```

## 7. Look before running

```sh
gvnix explain 'od -c data.bin'            # fields, lowering, actions
gvnix od -c --dry-run --stats data.bin    # authorized, not run
#   actions:  od.read (Read) data.bin
#   authorization: allowed
#   estimate: reads 1 file(s), N bytes
gvnix actions od -c data.bin              # the od.read action as JSON
```

## 8. Planned

- Nothing scheduled: the full GNU option surface is implemented and the differential
  suite is green (1568/1568 cases identical to coreutils 9.4). See `NOTES.md` for the
  documented deviations and `UPSTREAM.md` for what was reused from uutils.