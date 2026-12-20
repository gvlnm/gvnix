# `md5sum` usage

`gvnix md5sum` computes and checks MD5 digests exactly as GNU `md5sum` 9.4 does, and gives
each file typed fields — its name, its digest, and in check mode the verdict — that you can
filter, project, route and reformat. The options every command shares (`--sql`, `--select`,
`--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `md5sum`.

Every output below is real: copied from a run of the commands as written, in a directory
holding `abc` (the three bytes `abc`), `notes.txt` (`hello world` and a newline) and
`passwd.copy` (one `/etc/passwd`-shaped line).

## 1. As GNU `md5sum`

```sh
gvnix md5sum abc                  # <digest><two spaces><name>
# 900150983cd24fb0d6963f7d28e17f72  abc
gvnix md5sum notes.txt passwd.copy      # one line per operand, in operand order
gvnix md5sum                          # no operand: the stage input, named `-`
gvnix md5sum - < notes.txt            # the same, named explicitly
# 6f5902ac237024bdd0c176cb93063dc4  -
```

`-b`/`-t` and `--tag` change the **line**, never the digest — on a GNU system there is no
difference between text and binary input, and the marker is a note about the mode:

```sh
gvnix md5sum -b abc               # -b, --binary:   a `*` instead of the second space
# 900150983cd24fb0d6963f7d28e17f72 *abc
gvnix md5sum -t abc               # -t, --text:     the default ` `
gvnix md5sum --tag notes.txt      # --tag:          the BSD form
# MD5 (notes.txt) = 6f5902ac237024bdd0c176cb93063dc4
```

`-z` ends each line with NUL and stops escaping names, so a list of odd names survives a
round trip:

```sh
gvnix md5sum -z abc notes.txt | xxd | tail -2      # `…  abc\0…  notes.txt\0`
```

A name that holds `\`, a newline or a carriage return is escaped, and the whole line starts
with `\` (which is how `md5sum -c` knows to unescape it again):

```sh
gvnix md5sum $'a\nb'           # the name is escaped, a \ starts the line
# \d41d8cd98f00b204e9800998ecf8427e  a\nb
```

### Checking a list

Write the list with a digest run, read it back with `-c`. The list may be in either output
form — the plain one or the `--tag` one — and comments and blank lines are skipped:

```sh
gvnix md5sum abc notes.txt passwd.copy > sums.txt   # write the list to check back
gvnix md5sum -c sums.txt             # -c: one verdict per listed file
# abc: OK
# notes.txt: OK
# passwd.copy: OK          (exit 0)
gvnix md5sum --tag abc notes.txt > sums-tagged.txt && gvnix md5sum -c sums-tagged.txt   # a tagged list checks back too
```

The five options below are useful only with `-c` (GNU refuses each of them without it).
They change what is printed and what fails, not what is checked:

```sh
gvnix md5sum -c --quiet sums.txt    # --quiet:   nothing for a file that matches
gvnix md5sum -c --status sums.txt   # --status:  nothing at all; the exit code says it
gvnix md5sum -c -w bad.txt          # -w, --warn: one line per malformed line, naming it
                                   #              (`sums.txt: 3: improperly formatted
                                   #              MD5 checksum line`)
gvnix md5sum -c --strict bad.txt    # --strict:  a malformed line fails the run (exit 1)
                                   #            (without it the WARNING alone is not)
gvnix md5sum -c --ignore-missing sums.txt   # a file that is not there is skipped, not failed
                                           # (a file that cannot be *read* still is)
```

A missing entry, a directory and an unreadable file all print
`name: FAILED open or read` on stdout and the reason on stderr, and the run exits 1:

```sh
gvnix md5sum -c bad.txt             # a missing file: FAILED open or read, exit 1
# md5sum: gone: No such file or directory           (stderr)
# gone: FAILED open or read
# md5sum: WARNING: 1 listed file could not be read  (stderr)      exit 1
```

The order of the two streams is GNU's: stdout is line-buffered there, so a diagnostic always
comes after the line written before it.

## 2. Fields

`gvnix help md5sum --schema` shows them; `--schema ARGS` shows the mask those arguments
produce, as below. They are the card's `coreutils.md5sum@1`.

| Field | Type | |
|---|---|---|
| `file` | Path | the operand, or the file a checksum line names (`-` for the stage input) |
| `hash` | Str | the hex digest, lowercase, 32 characters |
| `algo` | Str | `md5` — the algorithm the row was computed with |
| `status` | Str | check mode's verdict: `OK`, `FAILED`, `FAILED open or read`, or `missing` (a file `--ignore-missing` skipped) |

Which of them a run publishes is decided by one thing, `-c`
(`gvnix describe md5sum [-c]`):

| arguments | present |
|---|---|
| anything without `-c` | `file`, `hash`, `algo` |
| with `-c` | `file`, `status` |

`--tag`, `-b`/`-t`, `-z`, `--quiet`, `--status`, `--strict` and `--ignore-missing` change the
text or the exit code, never the fields: `--tag` is a way of writing a digest, and `--status`
is GNU's decision to print nothing — the run still knows what it found
(`gvnix md5sum -c --status sums.txt --emit jsonl` prints a row per file). `--status` and
`--quiet` change what is *printed*; the rows are data, and a user who asks for `--emit
jsonl` or `--sql` wants them.

## 3. Filter, sort, aggregate

A query after the stage sees these fields; with a `WHERE`/`ORDER BY`/`LIMIT` the surviving
rows are still written as GNU's lines, so the text is unchanged apart from the rows that are
gone:

```sh
gvnix md5sum --sql "WHERE file LIKE '%.txt'" abc notes.txt passwd.copy   # rows by name pattern
# 6f5902ac237024bdd0c176cb93063dc4  notes.txt
gvnix md5sum --sql "WHERE hash = '900150983cd24fb0d6963f7d28e17f72'" abc notes.txt   # find a row by its digest
gvnix md5sum --sql "ORDER BY file DESC" abc notes.txt passwd.copy   # rows in reverse name order
gvnix md5sum --sql "LIMIT 1" abc notes.txt      # only the first surviving row
gvnix md5sum --sql "SELECT count(*) AS files" abc notes.txt passwd.copy   # count the rows
# 3
gvnix md5sum --sql "SELECT algo, count(*) AS n GROUP BY algo" abc notes.txt   # a row per algorithm
# md5	2
gvnix md5sum -c sums.txt --sql "WHERE status <> 'OK'"      # only the files that did not match
gvnix md5sum -c sums.txt --sql "SELECT file WHERE status = 'FAILED open or read'"   # the names that could not be read
```

A field the arguments do not compute is a plan-time error, not an empty column:
`gvnix md5sum -c sums.txt --select hash` says
`md5sum: --select 'hash': column 8: field 'hash' is not computed by md5sum with these arguments`,
because a check run has no digest to hand over.

## 4. Other formats

```sh
gvnix md5sum --emit jsonl abc notes.txt      # each row as JSON, fields named
# {"file":"abc","hash":"900150983cd24fb0d6963f7d28e17f72","algo":"md5"}
# {"file":"notes.txt","hash":"6f5902ac237024bdd0c176cb93063dc4","algo":"md5"}
gvnix md5sum -c sums.txt --emit jsonl       # check rows: file and status only
# {"file":"abc","status":"OK"}
gvnix md5sum --emit tsv abc notes.txt       # TSV with a header line
gvnix md5sum -c sums.txt --emit csv         # CSV: header, then the check rows
# file,status
# abc,OK
gvnix md5sum --emit 'fmt:{file:>12}  {hash}' abc notes.txt   # a template over the row fields
#          abc  900150983cd24fb0d6963f7d28e17f72
#    notes.txt  6f5902ac237024bdd0c176cb93063dc4
gvnix md5sum -c bad.txt --emit 'fmt:{file} -> {status}'   # verdicts through a template
# gone -> FAILED open or read
gvnix md5sum --select 'hash AS digest' --emit jsonl abc   # rename a field on the way out
# {"digest":"900150983cd24fb0d6963f7d28e17f72"}
```

## 5. Route in one pass

```sh
# the digest of one file to a port, the rest to stdout
gvnix md5sum notes.txt abc --out_One='file = "notes.txt"' --port One=file:one.txt   # one file's row to its own file
# stdout:  900150983cd24fb0d6963f7d28e17f72  abc
# one.txt: 6f5902ac237024bdd0c176cb93063dc4  notes.txt

# the verdicts that are not OK to their own file, and the I/O records to another
gvnix md5sum -c bad.txt --out_Bad="status <> 'OK'" --port Bad=file:bad-out.txt --err_Missing="errno = 'ENOENT'" --port Missing=file:miss.txt   # bad and I/O rows to files
# stdout:     (nothing: the only row went to Bad)
# bad-out.txt: gone: FAILED open or read
# miss.txt:    md5sum: gone: No such file or directory
# stderr:      md5sum: WARNING: 1 listed file could not be read

# a JSONL copy of every row, with GNU's text on stdout
gvnix md5sum abc notes.txt --port 'out=file:sums.jsonl?format=jsonl'   # every row as JSONL, to a file; stdout stays empty, so sums.txt is left alone
```

Only the records that carry an `errno` match an `errno = …` rule; the `WARNING:` lines and
the "no properly formatted checksum lines found" notice are diagnostics, not errors, and
stay on stderr — which is also why they do not fail a run GNU passes.

## 6. In a pipeline

Both directions work, and the stage reads its input in chunks: a 1 GiB file costs a buffer,
not a gigabyte (`gvnix run` plans each stage and `explain` shows what it decided).

```sh
gvnix run 'md5sum abc notes.txt | md5sum -c -'   # a digest run feeding a check run
# abc: OK
# notes.txt: OK        (a digest run feeding a check run, in one plan)
cat big.iso | gvnix md5sum           # any reader of the multicall binary
# every row is written as it is made, so parallel runs may share one checksum file
find notes.txt abc | xargs -P4 -n 4 gvnix md5sum >> sums   # parallel runs share one file
gvnix md5sum -c sums                 # notes.txt: OK, abc: OK — whole lines, in some order
gvnix explain 'md5sum abc notes.txt | cat'   # the plan, its stages and actions
# stage 1: md5sum abc notes.txt
#   runs: in process
#   input: bytes
#   output: rows coreutils.md5sum {file, hash, algo}
#   lowering: opaque
# stage 2: cat
#   …
# actions:
#   md5sum.read (Read) abc, notes.txt
```

Because `-c` reads names out of the list as it goes, those files are the plan's
runtime-discovered paths: each is opened through the policy filesystem, so a grant that
allows the list but not the file it names is refused that file, and the run reports it as
GNU reports an unreadable one.

## 7. Schema and retry

Before you write a query against the rows, `gvnix help md5sum --schema` lists their fields
and types; `--schema ARGS` shows the mask those arguments produce. `gvnix retry` runs a check
again after a failure, which for a checksum list is the natural use:

```sh
gvnix help md5sum --schema               # the row fields, to write --sql against
gvnix retry -v --tries 3 'md5sum -c sums.txt'   # rerun the check until it passes; attempts on stderr
```

## 8. Planned

- **The other members of the family** are the same code with another `Algo`: `md5sum` is
  `gvnix_applet_api::checksum` with `Family::Fixed(Algo::Md5)` in the `Program`, exactly as
  `sha256sum` has `Algo::Sha256`, and `sha1sum`/`sha512sum`/`b2sum` need only that line plus
  their own schema id and GNU `--help` text. Nothing in this directory is MD5-specific
  beyond those.
- **A `--raw`/`--base64` digest** and `--length`, which GNU gives `cksum` and not `md5sum`;
  they would be new fields (`hash` in another encoding), not new text.
- **`cksum`'s own family** (`cksum`, `sysvsum`, `bsdsum`) on the same module: the core's
  `Algo` already names them; the line format and the `-c` engine they need are not GNU's.
- Nothing else is out of scope: spec card §3 is empty, and every option GNU 9.4's `md5sum`
  has is implemented here.
