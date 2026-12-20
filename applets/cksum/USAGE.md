# `cksum` usage

`gvnix cksum` prints and checks checksums exactly as GNU `cksum` 9.4 does — the 32-bit CRC by
default, SYSV and BSD sums, and any of eight digests with `-a` — and gives each file typed
fields: its name, its sum, the algorithm, the check verdict, and the byte or block count that
CRC/SYSV/BSD lines carry. Filter, project, route and reformat those fields with the options
every command shares, explained once in [../USAGE.md](../USAGE.md) and shown here on `cksum`.

Every output below is real: copied from a run of the commands as written, in a directory
holding `abc` (the three bytes `abc`), `notes.txt` (`hello world`), `passwd.copy` (one
`/etc/passwd`-shaped line), `we\ird` (a name with a backslash in it) and a file whose name is
`a<newline>b`.

## 1. As GNU `cksum`

```sh
gvnix cksum abc                     # the default: SUM SIZE NAME
# 1219131554 3 abc
gvnix cksum notes.txt passwd.copy   # one line per operand, in operand order
# 3733384285 12 notes.txt
# 2683717340 30 passwd.copy
gvnix cksum - < notes.txt           # the stage input, named `-`, is labelled
# 3733384285 12 -
gvnix cksum < /dev/null             # … and with no name at all when nothing named it
# 4294967295 0
```

That last line is worth knowing before you script with it: an empty input is
`4294967295 0`, not `0 0` — the CRC register starts at all-ones — and the count of bytes *is*
0.

`-a` picks the algorithm; the three "old" sums keep GNU's widths and GNU's units for the
count, and every other name is a digest, printed in BSD-tagged form:

```sh
gvnix cksum -a sysv abc             # SYSV: 512-byte blocks
# 294 1 abc
gvnix cksum -a bsd abc              # BSD: 1024-byte blocks, the sum in `%05u`
# 16556     1 abc
gvnix cksum -a md5 abc             # -a md5: the BSD-tagged digest line
# MD5 (abc) = 900150983cd24fb0d6963f7d28e17f72
gvnix cksum -a sha512 abc          # -a sha512: the same line, a longer digest
gvnix cksum -a sm3 abc             # -a sm3: SM3, in the same tagged form
gvnix cksum -a blake2b -l 256 abc   # -l is BLAKE2b's digest length, in bits
# BLAKE2b-256 (abc) = bddd813c634239723171ef3fee98579b94964e3bb1cb3e427262c8c068d52319
```

The names GNU accepts are `bsd`, `sysv`, `crc`, `md5`, `sha1`, `sha224`, `sha256`, `sha384`,
`sha512`, `blake2b`, `sm3`; `-amd5`, `--alg=md5` and `--algorithm=md5` are the same option, and
anything else is an error that lists them.

Three options change **how the line is written**, never what is computed:

```sh
gvnix cksum -a md5 --untagged abc   # --untagged: digest, two spaces, name
# 900150983cd24fb0d6963f7d28e17f72  abc
gvnix cksum -a md5 --untagged -b abc        # -b, --binary: a `*` for a marker
# 900150983cd24fb0d6963f7d28e17f72 *abc
gvnix cksum -a md5 -b abc           # in the tagged form there is no marker to change
# MD5 (abc) = 900150983cd24fb0d6963f7d28e17f72
gvnix cksum -a sha256 --base64 abc  # --base64: the digest in base64 instead of hex
# SHA256 (abc) = ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=
gvnix cksum -a md5 --raw abc | xxd  # --raw: the digest bytes and nothing else
# 00000000: 9001 5098 3cd2 4fb0 d696 3f7d 28e1 7f72  ..P.<.O...?}(..r
```

`--raw` takes the place of the whole line, so GNU allows it for one operand only. It is the
sum's bytes for the old algorithms too: `gvnix cksum --raw abc` gives the four bytes `48 aa 78
a2`, which is 1219131554 in big-endian order.

`-z` ends each line with NUL and stops escaping names, so a list of odd names survives a round
trip:

```sh
gvnix cksum -z abc notes.txt | od -c   # -z: NUL at each line end, names unescaped
# 0000000   1   2   1   9   1   3   1   5   5   4       3       a   b   c
# 0000020  \0   3   7   3   3   3   8   4   2   8   5       1   2       n
# 0000040   o   t   e   s   .   t   x   t  \0
```

### Escaping, and where it does not happen

A name holding `\` or a newline gets GNU's `\`-prefixed escaped line — for the digests even in
the tagged form:

```sh
gvnix cksum $'a\nb'                # a newline in a name breaks the CRC line
# 12738659 1 a
# b
gvnix cksum -a md5 $'a\nb'         # digests escape it: \n, and a \ starts the line
# \MD5 (a\nb) = 9dd4e461268c8034f5c8564e155c67a6
gvnix cksum -a md5 'we\ird'        # a backslash in the name is escaped, doubled
# \MD5 (we\\ird) = ff2e12eb99478ecc2a1538bc0626b822
```

The first line is the pitfall: with `-a crc` (the default) a newline in a name is *not*
escaped, so the line breaks. Only the CRC triggers GNU's escaping among the three old sums;
`sysv` and `bsd` print the name as it is, exactly as `cksum` does:

```sh
gvnix cksum -a bsd 'we\ird'        # bsd prints the name as it is, unescaped
# 51404     1 we\ird
gvnix cksum -a sysv 'we\ird'       # sysv too: no escaping outside the CRC
# 631 1 we\ird
```

### Checking a list

`-c` reads a list of checksum lines and checks the files they name. The list may be the tagged
or the untagged form, and a tag names the algorithm, so no `-a` is needed:

```sh
gvnix cksum -a md5 --tag abc notes.txt passwd.copy > sums.md5   # write a tagged md5 list
gvnix cksum -c sums.md5              # -c: one verdict per listed file
# abc: OK
# notes.txt: OK
# passwd.copy: OK          (exit 0)
gvnix run 'cksum -a md5 --tag abc notes.txt | cksum -c -'    # the list may be the stage input
```

An untagged list is different: without a tag the line says only "32 hex digits", and GNU lets
that stand only with `-a` naming the algorithm. `--untagged` output therefore needs `-a` to
come back, and so does `cksum`'s own default line, which is not a checksum list at all:

```sh
gvnix cksum -a md5 --untagged abc > untag.md5 && cat untag.md5   # untagged: digest and name only
# 900150983cd24fb0d6963f7d28e17f72  abc
gvnix cksum -c untag.md5             # refused: an untagged list needs -a to read
# cksum: untag.md5: no properly formatted checksum lines found      (exit 1)
gvnix cksum -a md5 -c untag.md5      # -a md5 names the algorithm: all OK
# abc: OK                                                (exit 0)
gvnix cksum abc > crc.lst && gvnix cksum -c crc.lst   # a CRC line is not a checksum list
# cksum: crc.lst: no properly formatted checksum lines found      (exit 1)
```

The five options below mean something only with `-c`. They change what is printed and what
fails, not what is checked. On a list holding one good line, one line naming a file that is
not there, one malformed line, and one more good line:

```sh
gvnix cksum -c bad.md5              # a missing file and a bad line, all at once
# abc: OK
# cksum: gone: No such file or directory                     (stderr)
# gone: FAILED open or read
# notes.txt: OK
# cksum: WARNING: 1 line is improperly formatted             (stderr)
# cksum: WARNING: 1 listed file could not be read            (stderr)      exit 1
gvnix cksum -c --quiet bad.md5      # --quiet: nothing for a file that matched
gvnix cksum -c --status bad.md5     # --status: nothing on stdout at all; the exit code says it
# cksum: gone: No such file or directory                                  exit 1
gvnix cksum -c -w bad.md5           # -w, --warn: a line per malformed line, with its number
# cksum: bad.md5: 3: improperly formatted MD5 checksum line  (stderr)
gvnix cksum -c --strict bad.md5     # --strict: a malformed line fails the run (exit 1),
                                   #           while without it the WARNING alone is exit 0
gvnix cksum -c --ignore-missing bad.md5   # a file that is not there is skipped, not a failure:
# abc: OK
# notes.txt: OK
# cksum: WARNING: 1 line is improperly formatted             (stderr)      exit 0
```

`--ignore-missing` skips files that cannot be *found*; a file that cannot be *read* is still
`FAILED open or read`. If nothing at all was verified, GNU says so and fails, naming the list:
`cksum: sums.md5: no file was verified`, exit 1.

The order of the two streams is GNU's: stdout is line-buffered there, so a diagnostic always
comes after the line written before it.

## 2. Fields

`gvnix help cksum --schema` lists them; `--schema ARGS` marks the ones those arguments leave
out. They are the card's `coreutils.cksum@1`.

| Field | Type | |
|---|---|---|
| `file` | Path | the operand, or the file a checksum line names (`-` for the stage input) |
| `hash` | Str | the sum as printed: hex, or base64 with `--base64`, or the CRC/SYSV/BSD number as text |
| `algo` | Str | `crc`, `sysv`, `bsd`, `md5`, …, `blake2b-256` — the algorithm *and the units of `size`* |
| `status` | Str | check mode's verdict: `OK`, `FAILED`, `FAILED open or read`, or `missing` (a file `--ignore-missing` skipped) |
| `size` | U64 | the count the line carries: bytes for `crc`, 512-byte blocks for `sysv`, 1024-byte blocks for `bsd` |

Two things decide the mask, `-c` and the algorithm (`gvnix help cksum --schema ARGS`):

| arguments | present |
|---|---|
| `-a crc`, `-a sysv`, `-a bsd`, or no `-a` | `file`, `hash`, `algo`, `size` |
| any digest without `-c` | `file`, `hash`, `algo` |
| anything with `-c` | `file`, `status` |

`size` is here and not in `b2sum`'s or `sha256sum`'s schema because this command's own text
line carries it: `cksum a.txt` says `1219131554 3`, and the `3` would otherwise be the one part
of the line gvnix could not name. Since it is the same number GNU prints, `-a sysv` rows count
512-byte blocks and `-a bsd` rows 1024-byte ones; `algo` is what tells you which, which is why
there is no separate field for the unit. `--tag`, `-b`/`-t`, `-z`, `--quiet`, `--status`,
`--strict` and `--ignore-missing` change the text or the exit code, never the fields.

## 3. Filter, sort, aggregate

```sh
gvnix cksum --sql "WHERE size > 3" abc notes.txt passwd.copy   # rows with a count above 3
# 3733384285 12 notes.txt
# 2683717340 30 passwd.copy
gvnix cksum --sql "ORDER BY size DESC" abc notes.txt passwd.copy   # biggest count first
# 2683717340 30 passwd.copy
# 3733384285 12 notes.txt
# 1219131554 3 abc
gvnix cksum --sql "WHERE file LIKE '%.txt'" abc notes.txt passwd.copy   # rows by name pattern
# 3733384285 12 notes.txt
gvnix cksum --sql "LIMIT 1" abc notes.txt      # only the first surviving row
# 1219131554 3 abc
gvnix cksum --sql "SELECT count(*) AS files" abc notes.txt   # count the rows
# 2
gvnix cksum --sql "SELECT algo, count(*) AS n GROUP BY algo" abc notes.txt   # a row per algorithm
# crc	2
gvnix cksum -c sums.md5 --sql "WHERE status <> 'OK'"      # only the files that did not match
gvnix cksum -c bad.md5 --sql "SELECT file WHERE status = 'FAILED open or read'"   # the names that could not be read
# cksum: gone: No such file or directory                                    (stderr)
# gone
```

`WHERE size > 3` is the query this applet adds over the other two of its family: a checksum
line's byte count, typed, sorted, no `stat` needed. It is available only for the three old
sums — a digest line carries no count — so with `-a md5` the same query is a plan-time error
rather than an empty column:

```sh
gvnix cksum -a md5 --sql "SELECT size" abc   # plan-time error: a digest row has no size
# cksum: --sql 'SELECT size': column 8: field 'size' is not computed by cksum with these arguments
gvnix cksum -c sums.md5 --select hash       # and hash too: a check row has no digest
# cksum: --select 'hash': column 8: field 'hash' is not computed by cksum with these arguments
gvnix cksum --sql "WHERE nope = 1" abc      # an unknown field, refused before running
# cksum: --sql 'WHERE nope = 1': column 7: unknown field 'nope' (fields: file, hash, algo, status, size)
```

## 4. Other formats

```sh
gvnix cksum --emit jsonl abc notes.txt      # each row as JSON, fields named
# {"file":"abc","hash":"1219131554","algo":"crc","size":3}
# {"file":"notes.txt","hash":"3733384285","algo":"crc","size":12}
gvnix cksum -a md5 abc --emit jsonl      # a digest row has no size
# {"file":"abc","hash":"900150983cd24fb0d6963f7d28e17f72","algo":"md5"}
gvnix cksum -a sysv abc --emit jsonl     # and `size` means blocks here
# {"file":"abc","hash":"294","algo":"sysv","size":1}
gvnix cksum -c sums.md5 --emit jsonl       # check rows: file and status only
# {"file":"abc","status":"OK"}
# {"file":"notes.txt","status":"OK"}
# {"file":"passwd.copy","status":"OK"}
gvnix cksum -c bad.md5 --emit 'fmt:{file} -> {status}'   # a template over the row fields
# cksum: gone: No such file or directory                                     (stderr)
# abc -> OK
# gone -> FAILED open or read
# notes.txt -> OK
gvnix cksum abc --select 'hash AS digest' --emit jsonl   # rename a field on the way out
# {"digest":"1219131554"}
```

`--emit csv`/`tsv` print a header line and one row per file, with the same fields as the JSONL
rows; `--emit 'fmt:…'` is a format string over them (`gvnix help cksum --schema ARGS` says which
exist for your arguments).

## 5. Route in one pass

```sh
# the big files to their own port, the rest to stdout
gvnix cksum abc notes.txt --out_Big="size > 3" --port Big=file:big.txt   # rows over 3 to big.txt
# stdout:   1219131554 3 abc
# big.txt:  3733384285 12 notes.txt

# the verdicts that are not OK to one file, the I/O records to another
gvnix cksum -c bad.md5 --out_Bad="status <> 'OK'" --port Bad=file:bad-out.txt --err_Missing="errno = 'ENOENT'" --port Missing=file:miss.txt   # bad and I/O rows to files
# stdout:      abc: OK
#              notes.txt: OK
# bad-out.txt: gone: FAILED open or read
# miss.txt:    cksum: gone: No such file or directory
# stderr:      cksum: WARNING: 1 line is improperly formatted
#              cksum: WARNING: 1 listed file could not be read

# a JSONL copy of every row, with GNU's text on stdout
gvnix cksum abc notes.txt --port 'out=file:sums.jsonl?format=jsonl'   # every row as JSONL, to a file
```

Only records that carry an `errno` match an `errno = …` rule; the two `WARNING:` lines are
diagnostics, not errors, so they stay on stderr — which is also why they do not fail a run that
GNU passes.

## 6. In a pipeline

Both directions work, and the stage reads in 8 KiB chunks: 1 GiB costs a buffer, not a
gigabyte.

```sh
gvnix run 'cksum -a md5 --tag abc notes.txt | cksum -c -'   # a digest run feeding a check run
# abc: OK
# notes.txt: OK        (a digest run feeding a check run, in one plan)
printf 'abc' | gvnix cksum -a md5 -   # the stage input, named - on the line
# MD5 (-) = 900150983cd24fb0d6963f7d28e17f72
gvnix explain 'cksum abc notes.txt'   # the plan, its stage and its actions
# stage 1: cksum abc notes.txt
#   runs: in process
#   input: bytes
#   output: rows coreutils.cksum {file, hash, algo, size}
#   lowering: opaque
# actions:
#   cksum.read (Read) abc, notes.txt
```

Because `-c` reads names out of the list as it goes, those files are the plan's
runtime-discovered paths: each is opened through the policy filesystem, so a grant that allows
the list but not the file it names is refused that file, and the run reports it as GNU reports
an unreadable one (`gone: FAILED open or read`, exit 1).

Nothing is held back to the end: rows are written as they are made, so
`gvnix cksum … | head -n 1` stops after the first line, and parallel runs may share one
checksum file.

## 7. Schema and retry

Before you write a query against the rows, `gvnix help cksum --schema` lists their fields and
types; `--schema ARGS` shows the mask those arguments leave out. `gvnix retry` runs a check
again after a failure, which for a checksum list is the natural use:

```sh
gvnix help cksum --schema               # the row fields, to write --sql against
gvnix retry -v --tries 3 'cksum -c sums.md5'   # rerun the check until it passes; attempts on stderr
```

## 8. Planned

- **`--debug`** (spec card §3): GNU says which CRC implementation it picked —
  `cksum: using pclmul hardware support` — and carries on. Ours is listed in `--help` and
  refused, like every other out-of-scope flag of the pilot. NOTES.md, "Deliberate deviations".
- **`--bench-whole`/`--bench-immediate`/`--bench-one-shot`** and `--help`'s `-h`: out of scope
  for the pilot per the card; the first three are not GNU options at all, and GNU 9.4's `cksum`
  has no `-h`.
- **`--bench-as-fast`**: likewise out of scope. It is not a `cksum` option: it belongs to
  coreutils' internal benchmarking module and appears in this `--help` only because `cksum` and
  `md5sum` share `digest.c` with the tools that use it.
- Nothing else is out of scope: every option of GNU 9.4's `cksum` that is in spec card §2 is
  implemented here, and the fields are the card's.
