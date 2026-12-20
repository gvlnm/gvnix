# `sum` usage

`gvnix sum` prints the BSD (16-bit, 1 KiB blocks) or System V (512-byte blocks) checksum and
block count of each file exactly as GNU `sum` from coreutils 9.4 does, and gives every operand
typed fields: its name, the checksum as printed, the algorithm, and the block count the line
carries. Filter, project, route and reformat those fields with the options every command
shares, explained once in [../USAGE.md](../USAGE.md) and shown here on `sum`.

Every output below is real: copied from a run of the commands as written, in a directory
holding `h.txt` (the six bytes `hello\n`), `empty.txt` (zero bytes) and `f.bin` (1500 bytes
of `a`).

## 1. As GNU `sum`

```sh
gvnix sum h.txt                    # the default is BSD: SUM BLOCKS NAME
# 36979     1 h.txt
gvnix sum h.txt empty.txt          # one line per operand, in operand order
# 36979     1 h.txt
# 00000     0 empty.txt
printf 'hello\n' | gvnix sum       # with no operand the line carries no name
# 36979     1
printf 'hello\n' | gvnix sum -     # `-` as an operand names the stage input `-`
# 36979     1 -
```

The two counts differ in what they count and in their widths: BSD prints the sum zero-padded
to five and 1024-byte blocks; System V prints the sum plain and 512-byte blocks:

```sh
gvnix sum -s h.txt                 # System V: `-s`, `--sysv`
# 542 1 h.txt
gvnix sum f.bin                    # BSD: 1500 bytes are two 1 KiB blocks
# 59649     2 f.bin
gvnix sum -s f.bin                 # … three 512-byte blocks under System V
# 14430 3 f.bin
gvnix sum -s empty.txt             # an empty input is `0 0`, and BSD's is `00000     0`
# 0 0
```

The last of `-r` and `-s` wins, bundled or not, as GNU's getopt does:

```sh
gvnix sum -sr h.txt                # BSD: the `r` came last
# 36979     1 h.txt
gvnix sum -rs h.txt                # System V: the `s` came last
# 542 1 h.txt
```

An operand that cannot be read does not stop the run — GNU reports it on stderr and carries
on with the other operands, exiting 1:

```sh
gvnix sum f.bin nonexist            # a missing operand: reported on stderr, exit 1
# 59649     2 f.bin
# sum: nonexist: No such file or directory      (stderr, exit 1)
gvnix sum some-dir/                 # a directory: Is a directory, exit 1
# sum: some-dir/: Is a directory                (stderr, exit 1)
```

`--help` prints GNU's own text; `--version` names gvnix, not GNU — the one deliberate
deviation, the same `cksum`, `date` and the digest family make (NOTES.md, "Deliberate
deviations").

## 2. Fields

`gvnix help sum --schema` lists them; they are the card's `coreutils.sum@1`, and every one can
be used in `--sql`, `--select`, routes and templates.

| Field | Type | |
|---|---|---|
| `file` | Path | the operand as given, `-` for the stage input named on the command line |
| `hash` | Str | the checksum as printed: decimal, the BSD sum zero-padded to 5 |
| `algo` | Str | `bsd` or `sysv` — which algorithm the row was computed with |
| `size` | U64 | the block count of the line's second column: 1024-byte blocks for `bsd`, 512-byte blocks for `sysv` |

`file` is present when an operand was given and never for a stdin read without one (spec card
§4.1); `hash`, `algo` and `size` are always. That is also why a row says `bsd` or `sysv` in
`algo`: once the text line is not in front of the reader, `size` alone cannot tell 1 KiB blocks
from 512-byte ones.

## 3. Filter, sort, aggregate

```sh
gvnix sum h.txt empty.txt f.bin --sql "WHERE size > 1"   # rows with more than one block
# 59649     2 f.bin
gvnix sum h.txt f.bin --sql "ORDER BY size DESC"   # biggest block count first
# 59649     2 f.bin
# 36979     1 h.txt
gvnix sum h.txt f.bin --sql "SELECT count(*) AS files"   # count the rows
# 2
gvnix sum -s h.txt f.bin --sql "WHERE algo = 'sysv'"   # rows by algorithm name
# 542 1 h.txt
# 14430 3 f.bin
gvnix sum -s --sql "SELECT file, hash, size" h.txt f.bin   # project three fields
# h.txt	542	1
# f.bin	14430	3
```

`WHERE size > 1` is the query worth knowing: the block count the line carries, typed, with no
`stat` and no parsing of the text — which files have more than one block, which are empty,
sorted by size.

## 4. Other formats

```sh
gvnix sum --emit jsonl h.txt f.bin   # each row as JSON, fields named
# {"file":"h.txt","hash":"36979","algo":"bsd","size":1}
# {"file":"f.bin","hash":"59649","algo":"bsd","size":2}
gvnix sum -s --emit jsonl f.bin     # `size` counts 512-byte blocks under sysv
# {"file":"f.bin","hash":"14430","algo":"sysv","size":3}
gvnix sum --emit csv h.txt f.bin     # CSV: a header line, then one row each
# h.txt,36979,bsd,1
# f.bin,59649,bsd,2
gvnix sum --emit 'fmt:{hash} {file}' h.txt   # a template over the row fields
# 36979 h.txt
```

`--emit csv`/`tsv` print a header line and one row per operand, with the same fields as the
JSONL rows; `--emit 'fmt:…'` is a format string over them.

## 5. Route in one pass

```sh
# the multi-block files to their own port, the rest to stdout
gvnix sum h.txt f.bin --out_Big="size > 1" --port Big=file:big.txt   # multi-block rows to big.txt
# stdout:  36979     1 h.txt
# big.txt: 59649     2 f.bin
```

A record that cannot be read carries an `errno` (`ENOENT`, `EISDIR`, …), so
`--err_Missing="errno = 'ENOENT'" --port Missing=file:miss.txt` splits missing operands from
unreadable ones the way `cksum`'s page does.

## 6. In a pipeline

Rows are written as they are made and each operand is read chunk by chunk into one fixed
buffer (`bounded_memory: true`), so a 100 MB operand costs a buffer, not a gigabyte, and
`gvnix sum big1 big2 … | head -n 1` stops after the first line. The text is GNU's, so shell
pipes see GNU's bytes:

```sh
printf 'hello\n' | gvnix sum                 # 36979     1
gvnix sum h.txt f.bin | grep f.bin           # 59649     2 f.bin
```

## 7. Schema

Before you write a query against the rows, `gvnix help sum --schema` lists their fields and
types; `--schema ARGS` shows the mask those arguments produce. (`gvnix retry` is not here:
`sum` has no check mode, so there is no check to retry.)

```sh
gvnix help sum --schema               # the row fields, to write --sql against
```

## 8. Planned

Nothing. Every GNU 9.4 option of `sum` is in scope (spec card §3: none is out), the fields
are the card's, and the only difference from GNU's output is `--version`, which names gvnix
(NOTES.md, "Deliberate deviations").