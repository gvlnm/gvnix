# `sha384sum` usage

`gvnix sha384sum` computes and checks SHA-384 digests exactly as GNU `sha384sum` 9.4 does, and
gives each file typed fields — its name, its digest, its algorithm, and in check mode the
verdict — that you can filter, project, route and reformat. The options every command shares
(`--sql`, `--select`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `sha384sum`.

Every output below is real: copied from a run of the commands as written, in a directory
holding `abc` (the three bytes `abc`), `notes.txt` (`hello world`) and `passwd.copy` (one
`/etc/passwd`-shaped line).

## 1. As GNU `sha384sum`

```sh
gvnix sha384sum abc                 # <digest><two spaces><name>
# cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed
# 8086072ba1e7cc2358baeca134c825a7  abc
gvnix sha384sum notes.txt passwd.copy     # one line per operand, in operand order
gvnix sha384sum                           # no operand: the stage input, named `-`
gvnix sha384sum - < notes.txt             # the same, named explicitly
# fdbd8e75a67f29f701a4e040385e2e23986303ea10239211af907fcbb83578b3
# e417cb71ce646efd0819dd8c088de1bd  -
```

A SHA-384 digest is 96 hex digits, 32 more than `sha256sum`'s 64; that length is part of
the format, and `-c` insists on it (see §3).

`-b`/`-t` and `--tag` change the **line**, never the digest — on a GNU system there is no
difference between text and binary input, and the marker is a note about the mode:

```sh
gvnix sha384sum -b abc              # -b, --binary:  a `*` instead of the second space
# cb00753f…825a7 *abc
gvnix sha384sum -t abc              # -t, --text:    the default ` `, as above
gvnix sha384sum --tag notes.txt     # --tag:         the BSD form
# SHA384 (notes.txt) = fdbd8e75a67f29f701a4e040385e2e23986303ea10239211af907fcbb83578b3e417cb71ce646efd0819dd8c088de1bd
```

`-z`, `--zero` ends each line with NUL instead of a newline and stops escaping names, so a
list of odd names survives a round trip through `xargs -0`:

```sh
gvnix sha384sum -z abc notes.txt | od -c | tail -4   # -z: NUL at each line end, names unescaped
# 0000260   6   4   6   e   f   d   0   8   1   9   d   d   8   c   0   8
# 0000300   8   d   e   1   b   d           n   o   t   e   s   .   t   x
# 0000320   t  \0
# 0000322
```

A name that holds `\`, a newline or a carriage return is escaped, and the whole line starts
with `\` — which is how `sha384sum -c` knows to unescape it again:

```sh
gvnix sha384sum $'a\nb'           # the name is escaped, a \ starts the line
# \cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7  a\nb
```

### Checking a list

Write the list with a digest run, read it back with `-c`. The list may be in either output
form — the plain one or the `--tag` one — and comments and blank lines are skipped:

```sh
gvnix sha384sum abc notes.txt passwd.copy > sums.txt   # write the list to check back
gvnix sha384sum -c sums.txt             # -c: one verdict per listed file
# abc: OK
# notes.txt: OK
# passwd.copy: OK          (exit 0)
```

A list written with Windows line endings works too: the CR is dropped before the name.

The five options below exist **only** in check mode. `-c` reads its lists from the operands
(or, with `-c -`, from the stage input), so `-c` combined with `-b`, `-t` or `--tag` is a
usage error, as it is for GNU:

```sh
gvnix sha384sum -c --quiet sums.txt   # --quiet:  no `OK` lines; failures still show
gvnix sha384sum -c --status sums.txt  # --status: no output at all; the exit code answers
gvnix sha384sum -c --strict  sums.txt # --strict: a malformed line makes the run fail
gvnix sha384sum -c -w        sums.txt # -w, --warn: name each malformed line as it is read
gvnix sha384sum -c --ignore-missing sums.txt  # skip files that are not there, silently
```

What each one does, on a directory where `sums.txt` is good and `wrong.txt` holds one line
with the right shape and the wrong digest:

```sh
gvnix sha384sum -c sums.txt wrong.txt   # a wrong digest: FAILED, exit 1
# abc: OK
# notes.txt: OK
# passwd.copy: OK
# abc: FAILED
# sha384sum: WARNING: 1 computed checksum did NOT match        (exit 1)

gvnix sha384sum -c --quiet sums.txt wrong.txt   # --quiet: only the FAILED lines show
# abc: FAILED                                    (only the failure; exit 1)

gvnix sha384sum -c --status sums.txt wrong.txt   # --status: silence; the exit code says it
#                                                (nothing at all; exit 1)

gvnix sha384sum -c -w bad.txt          # bad.txt holds `deadbeef  abc`
# sha384sum: bad.txt: 1: improperly formatted SHA384 checksum line
# sha384sum: bad.txt: no properly formatted checksum lines found  (exit 1)

gvnix sha384sum -c s2.txt            # s2.txt: three good lines and one malformed one
# abc: OK
# notes.txt: OK
# passwd.copy: OK
# sha384sum: WARNING: 1 line is improperly formatted      (exit 0)
gvnix sha384sum -c --strict s2.txt   # the same list, --strict
#                                                       (same output, exit 1)
```

The exit status is GNU's tally, not "did anything print a `FAILED`": a list of good lines and
one malformed line exits **0** while printing `WARNING: 1 line is improperly formatted`, and
`--ignore-missing` with nothing verifiable exits 1 with `no file was verified`.

## 2. The fields

`gvnix --gvnix-introspect sha384sum` names them. Digest mode gives one row per file, check mode
one row per checked entry:

| field | type | digest mode | check mode |
|---|---|---|---|
| `file` | text | the operand as named | the name the list line gave |
| `hash` | text | the 96 hex digits | not in the row |
| `algo` | text | `sha384` | not in the row |
| `status` | text | not in the row | `OK`, `FAILED`, `MISSING` |

A check-mode row is `{file, status}` and a digest-mode row is `{file, hash, algo}`; which
fields a run carries is visible in `--explain`'s `output:` line, and `--select` rejects a
field the mode does not have.

```sh
gvnix sha384sum --select file,hash abc notes.txt   # project two fields, tab-separated
# abc	cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7
# notes.txt	fdbd8e75a67f29f701a4e040385e2e23986303ea10239211af907fcbb83578b3e417cb71ce646efd0819dd8c088de1bd
```

## 3. Queries and formats

`--sql` runs over the same fields, so an integrity check of a subset is one command:

```sh
gvnix sha384sum --sql "WHERE file = 'notes.txt'" abc notes.txt   # keep one row, by name
# fdbd8e75…de1bd  notes.txt
```

`--emit` picks the encoding; the row shape is the table above:

```sh
gvnix sha384sum --emit jsonl abc       # the row as JSON, fields named
# {"file":"abc","hash":"cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7","algo":"sha384"}

gvnix sha384sum --emit 'fmt:{file} {hash}' abc notes.txt   # a template over the row fields
# abc cb00753f…825a7
# notes.txt fdbd8e75…de1bd

gvnix sha384sum -c --emit jsonl sums.txt wrong.txt   # check rows: file and status only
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
gvnix sha384sum --err_Missing="errno = 'ENOENT'" --port Missing=missing.txt abc nope   # the missing file's error to its own port
# cb00753f…825a7  abc                                (exit 1, GNU's)

cat missing.txt
# sha384sum: nope: No such file or directory
```

The `WARNING:` lines, `-w`'s notices, `no properly formatted checksum lines found` and
`no file was verified` are **not** error records — GNU gives them no errno — so an
`errno = …` rule never catches them. See `NOTES.md`, behaviour pin 5.

## 5. In a pipeline, and `explain`

```sh
gvnix sha384sum --explain -c sums.txt   # the plan, its stage and its actions
# stage 1: sha384sum --explain -c sums.txt
#   runs: in process
#   input: bytes
#   output: rows coreutils.sha384sum {file, status}
#   lowering: opaque
# actions:
#   sha384sum.read (Read) sums.txt
```

As any gvnix stage, `sha384sum` reads the stage input and writes its rows as they are ready:
one digest per operand reaches the next stage before the following operand is opened, and one
verdict per list line is written before the next line of the list is read. `gvnix sha384sum -
| gvnix sort` therefore behaves as `sha384sum | sort` does, and the `--sql` rows that come
after the digest are rendered by the core's query stage.

## 6. Schema and retry

Before you write a query against the rows, `gvnix help sha384sum --schema` lists their fields
and types; `--schema ARGS` shows the mask those arguments produce. `gvnix retry` runs a check
again after a failure, which for a checksum list is the natural use:

```sh
gvnix help sha384sum --schema               # the row fields, to write --sql against
gvnix retry -v --tries 3 'sha384sum -c sums.txt'   # rerun the check until it passes; attempts on stderr
```

## 7. What is not here

`sha384sum` has no `-l`/`--length` (that is `b2sum`'s) and no `-a`/`--algorithm` (that is
`cksum`'s); the algorithm is fixed. `--check` combined with `-b`, `-t` or `--tag` is a usage
error, as in GNU. There is nothing planned for this command beyond what is above: everything
GNU 9.4 has is in §1, and the shared options are in [../USAGE.md](../USAGE.md).
