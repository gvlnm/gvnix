# `sha512sum` usage

`gvnix sha512sum` computes and checks SHA-512 digests exactly as GNU `sha512sum` 9.4 does, and
gives each file typed fields — its name, its digest, its algorithm, and in check mode the
verdict — that you can filter, project, route and reformat. The options every command shares
(`--sql`, `--select`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `sha512sum`.

Every output below is real: copied from a run of the commands as written, in a directory
holding `abc` (the three bytes `abc`), `notes.txt` (`hello world`) and `passwd.copy` (one
`/etc/passwd`-shaped line).

## 1. As GNU `sha512sum`

```sh
gvnix sha512sum abc                 # <digest><two spaces><name>
# ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a
# 2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f  abc
gvnix sha512sum notes.txt passwd.copy     # one line per operand, in operand order
gvnix sha512sum                           # no operand: the stage input, named `-`
gvnix sha512sum - < notes.txt             # the same, named explicitly
# db3974a97f2407b7cae1ae637c0030687a11913274d578492558e39c16c017de
# 84eacdc8c62fe34ee4e12b4b1428817f09b6a2760c3f8a664ceae94d2434a593  -
```

A SHA-512 digest is 128 hex digits, twice the width of `sha256sum`'s; that length is part of
the format, and `-c` insists on it (see §3).

`-b`/`-t` and `--tag` change the **line**, never the digest — on a GNU system there is no
difference between text and binary input, and the marker is a note about the mode:

```sh
gvnix sha512sum -b abc              # -b, --binary:  a `*` instead of the second space
# ddaf35a1…ca49f *abc
gvnix sha512sum -t abc              # -t, --text:    the default ` `, as above
gvnix sha512sum --tag notes.txt     # --tag:         the BSD form
# SHA512 (notes.txt) = db3974a97f2407b7cae1ae637c0030687a11913274d578492558e39c16c017de84eacdc8c62fe34ee4e12b4b1428817f09b6a2760c3f8a664ceae94d2434a593
```

`-z`, `--zero` ends each line with NUL instead of a newline and stops escaping names, so a
list of odd names survives a round trip through `xargs -0`:

```sh
gvnix sha512sum -z abc notes.txt | od -c | tail -2   # -z: NUL at each line end, names unescaped
# 0000400   3   4   a   5   9   3           n   o   t   e   s   .   t   x
# 0000420   t  \0
```

A name that holds `\`, a newline or a carriage return is escaped, and the whole line starts
with `\` — which is how `sha512sum -c` knows to unescape it again:

```sh
gvnix sha512sum $'a\nb'           # the name is escaped, a \ starts the line
# \ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f  a\nb
```

### Checking a list

Write the list with a digest run, read it back with `-c`. The list may be in either output
form — the plain one or the `--tag` one — and comments and blank lines are skipped:

```sh
gvnix sha512sum abc notes.txt passwd.copy > sums.txt   # write the list to check back
gvnix sha512sum -c sums.txt             # -c: one verdict per listed file
# abc: OK
# notes.txt: OK
# passwd.copy: OK          (exit 0)
```

A list written with Windows line endings works too: the CR is dropped before the name.

The five options below exist **only** in check mode. `-c` reads its lists from the operands
(or, with `-c -`, from the stage input), so `-c` combined with `-b`, `-t` or `--tag` is a
usage error, as it is for GNU:

```sh
gvnix sha512sum -c --quiet sums.txt   # --quiet:  no `OK` lines; failures still show
gvnix sha512sum -c --status sums.txt  # --status: no output at all; the exit code answers
gvnix sha512sum -c --strict  sums.txt # --strict: a malformed line makes the run fail
gvnix sha512sum -c -w        sums.txt # -w, --warn: name each malformed line as it is read
gvnix sha512sum -c --ignore-missing sums.txt  # skip files that are not there, silently
```

What each one does, on a directory where `sums.txt` is good and `wrong.txt` holds one line
with the right shape and the wrong digest:

```sh
gvnix sha512sum -c sums.txt wrong.txt   # a wrong digest: FAILED, exit 1
# abc: OK
# notes.txt: OK
# passwd.copy: OK
# abc: FAILED
# sha512sum: WARNING: 1 computed checksum did NOT match        (exit 1)

gvnix sha512sum -c --quiet sums.txt wrong.txt   # --quiet: only the FAILED lines show
# abc: FAILED                                    (only the failure; exit 1)

gvnix sha512sum -c --status sums.txt wrong.txt   # --status: silence; the exit code says it
#                                                (nothing at all; exit 1)

gvnix sha512sum -c -w bad.txt          # bad.txt holds `deadbeef  abc`
# sha512sum: bad.txt: 1: improperly formatted SHA512 checksum line
# sha512sum: bad.txt: no properly formatted checksum lines found  (exit 1)

gvnix sha512sum -c s2.txt            # s2.txt: three good lines and one malformed one
# abc: OK
# notes.txt: OK
# passwd.copy: OK
# sha512sum: WARNING: 1 line is improperly formatted      (exit 0)
gvnix sha512sum -c --strict s2.txt   # the same list, --strict
#                                                       (same output, exit 1)
```

The exit status is GNU's tally, not "did anything print a `FAILED`": a list of good lines and
one malformed line exits **0** while printing `WARNING: 1 line is improperly formatted`, and
`--ignore-missing` with nothing verifiable exits 1 with `no file was verified`.

## 2. The fields

`gvnix --gvnix-introspect sha512sum` names them. Digest mode gives one row per file, check mode
one row per checked entry:

| field | type | digest mode | check mode |
|---|---|---|---|
| `file` | text | the operand as named | the name the list line gave |
| `hash` | text | the 128 hex digits | not in the row |
| `algo` | text | `sha512` | not in the row |
| `status` | text | not in the row | `OK`, `FAILED`, `MISSING` |

A check-mode row is `{file, status}` and a digest-mode row is `{file, hash, algo}`; which
fields a run carries is visible in `--explain`'s `output:` line, and `--select` rejects a
field the mode does not have.

```sh
gvnix sha512sum --select file,hash abc notes.txt   # project two fields, tab-separated
# abc     ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f
# notes.txt       db3974a97f2407b7cae1ae637c0030687a11913274d578492558e39c16c017de84eacdc8c62fe34ee4e12b4b1428817f09b6a2760c3f8a664ceae94d2434a593
```

## 3. Queries and formats

`--sql` runs over the same fields, so an integrity check of a subset is one command:

```sh
gvnix sha512sum --sql "WHERE file = 'notes.txt'" abc notes.txt   # keep one row, by name
# db3974a97f2407b7cae1ae637c0030687a11913274d578492558e39c16c017de…4a593  notes.txt
```

`--emit` picks the encoding; the row shape is the table above:

```sh
gvnix sha512sum --emit jsonl abc       # the row as JSON, fields named
# {"file":"abc","hash":"ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f","algo":"sha512"}

gvnix sha512sum --emit 'fmt:{file} {hash}' abc notes.txt   # a template over the row fields
# abc ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a…ca49f
# notes.txt db3974a97f2407b7cae1ae637c0030687a11913274d578492558e39c16c017de…4a593

gvnix sha512sum -c --emit jsonl sums.txt wrong.txt   # check rows: file and status only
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
gvnix sha512sum --err_Missing="errno = 'ENOENT'" --port Missing=missing.txt abc nope   # the missing file's error to its own port
# ddaf35a1…ca49f  abc                                (exit 1, GNU's)

cat missing.txt
# sha512sum: nope: No such file or directory
```

The `WARNING:` lines, `-w`'s notices, `no properly formatted checksum lines found` and
`no file was verified` are **not** error records — GNU gives them no errno — so an
`errno = …` rule never catches them. See `NOTES.md`, behaviour pin 5.

## 5. In a pipeline, and `explain`

```sh
gvnix sha512sum --explain -c sums.txt   # the plan, its stage and its actions
# stage 1: sha512sum --explain -c sums.txt
#   runs: in process
#   input: bytes
#   output: rows coreutils.sha512sum {file, status}
#   lowering: opaque
# actions:
#   sha512sum.read (Read) sums.txt
```

As any gvnix stage, `sha512sum` reads the stage input and writes its rows as they are ready:
one digest per operand reaches the next stage before the following operand is opened, and one
verdict per list line is written before the next line of the list is read. `gvnix sha512sum -
| gvnix sort` therefore behaves as `sha512sum | sort` does, and the `--sql` rows that come
after the digest are rendered by the core's query stage.

## 6. Schema and retry

Before you write a query against the rows, `gvnix help sha512sum --schema` lists their fields
and types; `--schema ARGS` shows the mask those arguments produce. `gvnix retry` runs a check
again after a failure, which for a checksum list is the natural use:

```sh
gvnix help sha512sum --schema               # the row fields, to write --sql against
gvnix retry -v --tries 3 'sha512sum -c sums.txt'   # rerun the check until it passes; attempts on stderr
```

## 7. What is not here

`sha512sum` has no `-l`/`--length` (that is `b2sum`'s) and no `-a`/`--algorithm` (that is
`cksum`'s); the algorithm is fixed. `--check` combined with `-b`, `-t` or `--tag` is a usage
error, as in GNU. There is nothing planned for this command beyond what is above: everything
GNU 9.4 has is in §1, and the shared options are in [../USAGE.md](../USAGE.md).
