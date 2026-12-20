# `b2sum` usage

`gvnix b2sum` computes and checks BLAKE2b digests exactly as GNU `b2sum` 9.4 does, and gives
each file typed fields — its name, its digest, its algorithm, and in check mode the verdict —
that you can filter, project, route and reformat. The options every command shares
(`--sql`, `--select`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `b2sum`.

Every output below is real: copied from a run of the commands as written, in a directory
holding `abc` (the three bytes `abc`), `notes.txt` (`hello world`) and `passwd.copy` (one
`/etc/passwd`-shaped line).

## 1. As GNU `b2sum`

```sh
gvnix b2sum abc                 # <digest><two spaces><name>
# ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d
# 87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923  abc
gvnix b2sum notes.txt passwd.copy     # one line per operand, in operand order
gvnix b2sum                           # no operand: the stage input, named `-`
gvnix b2sum - < notes.txt             # the same, named explicitly
# 021ced8799296ceca557832ab941a50b4a11f83478cf141f51f933f653ab9fbcc
# 05a037cddbed06e309bf334942c4e58cdf1a46e237911ccd7fcf9787cbc7fd0  -
```

The default BLAKE2b digest is 512 bits, 128 hex digits — the same width as `sha512sum`'s;
that length is part of the format, and `-c` insists on it (see §3).

`-l`/`--length=BITS` sets the digest length: a multiple of 8, at most 512, and `0` means 512
(the default). This is what `b2sum` has that the fixed-length checksum applets do not:

```sh
gvnix b2sum -l 256 abc             # a 256-bit digest: 64 hex digits
# bddd813c634239723171ef3fee98579b94964e3bb1cb3e427262c8c068d52319  abc
gvnix b2sum -l 128 abc             # -l 128: a 128-bit digest, 32 hex digits
# cf4ab791c62b8d2b2109c90275287816  abc
gvnix b2sum -l 0 abc               # 0 is 512, so the same line as the default
```

`-b`/`-t` and `--tag` change the **line**, never the digest — on a GNU system there is no
difference between text and binary input, and the marker is a note about the mode:

```sh
gvnix b2sum -b abc              # -b, --binary:  a `*` instead of the second space
# ba80a53f…09923 *abc
gvnix b2sum -t abc              # -t, --text:    the default ` `, as above
gvnix b2sum --tag notes.txt     # --tag:         the BSD form
# BLAKE2b (notes.txt) = 021ced8799296ceca557832ab941a50b4a11f83478cf141f51f933f653ab9fbcc05a037cddbed06e309bf334942c4e58cdf1a46e237911ccd7fcf9787cbc7fd0
```

With `--tag`, a length other than 512 is named in the tag: `BLAKE2b-BITS`:

```sh
gvnix b2sum --tag -l 128 abc       # the tag names a length: BLAKE2b-128
# BLAKE2b-128 (abc) = cf4ab791c62b8d2b2109c90275287816
```

`-z`, `--zero` ends each line with NUL instead of a newline and stops escaping names, so a
list of odd names survives a round trip through `xargs -0`:

```sh
gvnix b2sum -z abc notes.txt | od -c | tail -2   # -z: NUL at each line end, names unescaped
# … d   4   0   0   9   9   2   3           n   o   t   e   s   .   t   x
# … t  \0
```

A name that holds `\`, a newline or a carriage return is escaped, and the whole line starts
with `\` — which is how `b2sum -c` knows to unescape it again. In a diagnostic GNU quotes the
name instead (`'a'$'\n''b'`).

### Checking a list

Write the list with a digest run, read it back with `-c`. The list may be in either output
form — the plain one or the `--tag` one — and comments and blank lines are skipped:

```sh
gvnix b2sum abc notes.txt passwd.copy > sums.txt   # write the list to check back
gvnix b2sum -c sums.txt             # -c: one verdict per listed file
# abc: OK
# notes.txt: OK
# passwd.copy: OK          (exit 0)
```

A list written with Windows line endings works too: the CR is dropped before the name. A
`-c` run reads each line's digest length from the line itself (`src/digest.c:852-866`), so a
list made with `-l 256` checks back without needing `-l` again.

The five options below exist **only** in check mode. `-c` reads its lists from the operands
(or, with `-c -`, from the stage input), so `-c` combined with `-b`, `-t` or `--tag` is a
usage error, as it is for GNU:

```sh
gvnix b2sum -c --quiet sums.txt   # --quiet:  no `OK` lines; failures still show
gvnix b2sum -c --status sums.txt  # --status: no output at all; the exit code answers
gvnix b2sum -c --strict  sums.txt # --strict: a malformed line makes the run fail
gvnix b2sum -c -w        sums.txt # -w, --warn: name each malformed line as it is read
gvnix b2sum -c --ignore-missing sums.txt  # skip files that are not there, silently
```

What each one does, on a directory where `sums.txt` is good and `wrong.txt` holds one line
with the right shape and the wrong digest:

```sh
gvnix b2sum -c sums.txt wrong.txt   # a wrong digest: FAILED, exit 1
# abc: OK
# notes.txt: OK
# passwd.copy: OK
# abc: FAILED
# b2sum: WARNING: 1 computed checksum did NOT match        (exit 1)

gvnix b2sum -c --quiet sums.txt wrong.txt   # --quiet: only the FAILED lines show
# abc: FAILED                                    (only the failure; exit 1)

gvnix b2sum -c --status sums.txt wrong.txt   # --status: silence; the exit code says it
#                                                (nothing at all; exit 1)

gvnix b2sum -c -w bad.txt          # bad.txt holds a line that is not a checksum line
# b2sum: bad.txt: 1: improperly formatted BLAKE2b checksum line
# b2sum: bad.txt: no properly formatted checksum lines found  (exit 1)

gvnix b2sum -c s2.txt            # s2.txt: one good line and one malformed one
# b2sum: WARNING: 1 line is improperly formatted
# abc: OK                                              (exit 0)
gvnix b2sum -c --strict s2.txt   # the same list, --strict
# abc: OK
# b2sum: WARNING: 1 line is improperly formatted      (same output, exit 1)
```

The exit status is GNU's tally, not "did anything print a `FAILED`": a list of good lines and
one malformed line exits **0** while printing `WARNING: 1 line is improperly formatted`, and
`--ignore-missing` with nothing verifiable exits 1 with `no file was verified`.

## 2. The fields

`gvnix --gvnix-introspect b2sum` names them. Digest mode gives one row per file, check mode
one row per checked entry:

| field | type | digest mode | check mode |
|---|---|---|---|
| `file` | text | the operand as named | the name the list line gave |
| `hash` | text | the 128 hex digits | not in the row |
| `algo` | text | `blake2b` (`blake2b-256` with `-l 256`) | not in the row |
| `status` | text | not in the row | `OK`, `FAILED`, `MISSING` |

A check-mode row is `{file, status}` and a digest-mode row is `{file, hash, algo}`; which
fields a run carries is visible in `--explain`'s `output:` line, and `--select` rejects a
field the mode does not have.

```sh
gvnix b2sum --select file,hash abc notes.txt   # project two fields, tab-separated
# abc      ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923
# notes.txt        021ced8799296ceca557832ab941a50b4a11f83478cf141f51f933f653ab9fbcc05a037cddbed06e309bf334942c4e58cdf1a46e237911ccd7fcf9787cbc7fd0
```

## 3. Queries and formats

`--sql` runs over the same fields, so an integrity check of a subset is one command:

```sh
gvnix b2sum --sql "WHERE file = 'notes.txt'" abc notes.txt   # keep one row, by name
# 021ced8799296ceca557832ab941a50b4a11f83478cf141f51f933f653ab9fbcc05a037cddbed06e309bf334942c4e58cdf1a46e237911ccd7fcf9787cbc7fd0  notes.txt
```

`--emit` picks the encoding; the row shape is the table above:

```sh
gvnix b2sum --emit jsonl abc       # the row as JSON, fields named
# {"file":"abc","hash":"ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923","algo":"blake2b"}

gvnix b2sum -l 256 --emit jsonl abc   # the algo names the length: blake2b-256
# {"file":"abc","hash":"bddd813c634239723171ef3fee98579b94964e3bb1cb3e427262c8c068d52319","algo":"blake2b-256"}

gvnix b2sum -c --emit jsonl sums.txt wrong.txt   # check rows: file and status only
# {"file":"abc","status":"OK"}
# {"file":"notes.txt","status":"OK"}
# {"file":"passwd.copy","status":"OK"}
# {"file":"abc","status":"FAILED"}
```

(`--emit csv`, `tsv`, `msgpack`, `cbor`, `bson` and `ljsonl` are the same rows in other
encodings; `--emit text`, the default, prints GNU's line for every row, which is what makes
a pipeline stage byte-identical to GNU.)

## 4. Routing the errors

A missing file is an *error record* in gvnix, so it can be pulled out of stderr and put in a
port, while the run keeps GNU's status:

```sh
gvnix b2sum --err_Missing="errno = 'ENOENT'" --port Missing=missing.txt abc nope   # the missing file's error to its own port
# ba80a53f…09923  abc                                (exit 1, GNU's)

cat missing.txt
# b2sum: nope: No such file or directory
```

The `WARNING:` lines, `-w`'s notices, `no properly formatted checksum lines found` and
`no file was verified` are **not** error records — GNU gives them no errno — so an
`errno = …` rule never catches them. See `NOTES.md`, behaviour pin 5.

## 5. In a pipeline, and `explain`

```sh
gvnix b2sum --explain -c sums.txt   # the plan, its stage and its actions
# stage 1: b2sum --explain -c sums.txt
#   runs: in process
#   input: bytes
#   output: rows coreutils.b2sum {file, status}
#   lowering: opaque
# actions:
#   b2sum.read (Read) sums.txt
```

As any gvnix stage, `b2sum` reads the stage input and writes its rows as they are ready, so it
drops into a pipeline without buffering the whole input:

```sh
gvnix cat big.bin | gvnix b2sum -l 256          # digest the stage input, named `-`
gvnix b2sum sums.txt | gvnix b2sum -c -         # a digest run feeding a check run
```

## 6. Schema and retry

Before you write a query against the rows, `gvnix help b2sum --schema` lists their fields and
types; `--schema ARGS` shows the mask those arguments produce. `gvnix retry` runs a check
again after a failure, which for a checksum list is the natural use:

```sh
gvnix help b2sum --schema               # the row fields, to write --sql against
gvnix retry -v --tries 3 'b2sum -c sums.txt'   # rerun the check until it passes; attempts on stderr
```