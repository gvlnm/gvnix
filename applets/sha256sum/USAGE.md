# `sha256sum` usage

`gvnix sha256sum` computes and checks SHA-256 digests exactly as GNU `sha256sum` 9.4 does,
and gives each file typed fields — its name, its digest, and in check mode the verdict —
that you can filter, project, route and reformat. The options every command shares (`--sql`,
`--select`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `sha256sum`.

Every output below is real: copied from a run of the commands as written, in a directory
holding `abc` (the three bytes `abc`), `notes.txt` (`hello world`) and `passwd.copy` (one
`/etc/passwd`-shaped line).

## 1. As GNU `sha256sum`

```sh
gvnix sha256sum abc                 # <digest><two spaces><name>
# ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  abc
gvnix sha256sum notes.txt passwd.copy      # one line per operand, in operand order
gvnix sha256sum                          # no operand: the stage input, named `-`
gvnix sha256sum - < notes.txt            # the same, named explicitly
# 5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03  -
```

`-b`/`-t` and `--tag` change the **line**, never the digest — on a GNU system there is no
difference between text and binary input, and the marker is a note about the mode:

```sh
gvnix sha256sum -b abc              # -b, --binary:   a `*` instead of the second space
# ba7816bf…15ad *abc
gvnix sha256sum -t abc              # -t, --text:     the default ` `
gvnix sha256sum --tag notes.txt     # --tag:          the BSD form
# SHA256 (notes.txt) = a948904f…a447
```

`-z` ends each line with NUL and stops escaping names, so a list of odd names survives a
round trip:

```sh
gvnix sha256sum -z abc notes.txt | xxd | tail -2      # `…  abc\0…  notes.txt\0`
```

A name that holds `\`, a newline or a carriage return is escaped, and the whole line starts
with `\` (which is how `sha256sum -c` knows to unescape it again):

```sh
gvnix sha256sum $'a\nb'           # the name is escaped, a \ starts the line
# \2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881  a\nb
```

### Checking a list

Write the list with a digest run, read it back with `-c`. The list may be in either output
form — the plain one or the `--tag` one — and comments and blank lines are skipped:

```sh
gvnix sha256sum abc notes.txt passwd.copy > sums.txt   # write the list to check back
gvnix sha256sum -c sums.txt             # -c: one verdict per listed file
# abc: OK
# notes.txt: OK
# passwd.copy: OK          (exit 0)
gvnix sha256sum --tag abc notes.txt > sums-tagged.txt && gvnix sha256sum -c sums-tagged.txt   # a tagged list checks back too
```

The five options below are useful only with `-c` (GNU refuses each of them without it).
They change what is printed and what fails, not what is checked:

```sh
gvnix sha256sum -c --quiet sums.txt    # --quiet:   nothing for a file that matches
gvnix sha256sum -c --status sums.txt   # --status:  nothing at all; the exit code says it
gvnix sha256sum -c -w bad.txt          # -w, --warn: one line per malformed line, naming it
                                      #              (`sums.txt: 3: improperly formatted
                                      #              SHA256 checksum line`)
gvnix sha256sum -c --strict bad.txt    # --strict:  a malformed line fails the run (exit 1)
                                      #            (without it the WARNING alone is not)
gvnix sha256sum -c --ignore-missing sums.txt   # a file that is not there is skipped, not failed
                                              # (a file that cannot be *read* still is)
```

A missing entry, a directory and an unreadable file all print
`name: FAILED open or read` on stdout and the reason on stderr, and the run exits 1:

```sh
gvnix sha256sum -c bad.txt             # a missing file: FAILED open or read, exit 1
# gone: FAILED open or read
# sha256sum: gone: No such file or directory           (stderr)
# sha256sum: WARNING: 1 listed file could not be read  (stderr)      exit 1
```

The order of the two streams is GNU's: stdout is line-buffered there, so a diagnostic always
comes after the line written before it.

## 2. Fields

`gvnix help sha256sum --schema` shows them; `--schema ARGS` shows the mask those arguments
produce, as below. They are the card's `coreutils.sha256sum@1`.

| Field | Type | |
|---|---|---|
| `file` | Path | the operand, or the file a checksum line names (`-` for the stage input) |
| `hash` | Str | the hex digest, lowercase, 64 characters |
| `algo` | Str | `sha256` — the algorithm the row was computed with |
| `status` | Str | check mode's verdict: `OK`, `FAILED`, `FAILED open or read`, or `missing` (a file `--ignore-missing` skipped) |

Which of them a run publishes is decided by one thing, `-c`
(`gvnix describe sha256sum [-c]`):

| arguments | present |
|---|---|
| anything without `-c` | `file`, `hash`, `algo` |
| with `-c` | `file`, `status` |

`--tag`, `-b`/`-t`, `-z`, `--quiet`, `--status`, `--strict` and `--ignore-missing` change the
text or the exit code, never the fields: `--tag` is a way of writing a digest, and `--status`
is GNU's decision to print nothing — the run still knows what it found
(`gvnix sha256sum -c --status sums.txt --emit jsonl` prints a row per file). `--status` and
`--quiet` change what is *printed*; the rows are data, and a user who asks for `--emit
jsonl` or `--sql` wants them.

## 3. Filter, sort, aggregate

A query after the stage sees these fields; with a `WHERE`/`ORDER BY`/`LIMIT` the surviving
rows are still written as GNU's lines, so the text is unchanged apart from the rows that are
gone:

```sh
gvnix sha256sum --sql "WHERE file LIKE '%.txt'" abc notes.txt passwd.copy   # rows by name pattern
# a948904f2f0f479b8f8197694b30184b0d2ed1c1cd2a1ec0fb85d299a192a447  notes.txt
gvnix sha256sum --sql "WHERE hash = 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad'" abc notes.txt   # find a row by its digest
gvnix sha256sum --sql "ORDER BY file DESC" abc notes.txt passwd.copy   # rows in reverse name order
gvnix sha256sum --sql "LIMIT 1" abc notes.txt      # only the first surviving row
gvnix sha256sum --sql "SELECT count(*) AS files" abc notes.txt passwd.copy   # count the rows
# 3
gvnix sha256sum --sql "SELECT algo, count(*) AS n GROUP BY algo" abc notes.txt   # a row per algorithm
# sha256	2
gvnix sha256sum -c sums.txt --sql "WHERE status <> 'OK'"      # only the files that did not match
gvnix sha256sum -c sums.txt --sql "SELECT file WHERE status = 'FAILED open or read'"   # the names that could not be read
```

A field the arguments do not compute is a plan-time error, not an empty column:
`gvnix sha256sum -c sums.txt --select hash` says
`field 'hash' is not computed by sha256sum with these arguments`, because a check run has no
digest to hand over.

## 4. Other formats

```sh
gvnix sha256sum --emit jsonl abc notes.txt      # each row as JSON, fields named
# {"file":"abc","hash":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad","algo":"sha256"}
# {"file":"notes.txt","hash":"a948904f2f0f479b8f8197694b30184b0d2ed1c1cd2a1ec0fb85d299a192a447","algo":"sha256"}
gvnix sha256sum -c sums.txt --emit jsonl       # check rows: file and status only
# {"file":"abc","status":"OK"}
gvnix sha256sum --emit tsv abc notes.txt       # TSV with a header line
gvnix sha256sum -c sums.txt --emit csv         # CSV: header, then the check rows
# file,status
# abc,OK
gvnix sha256sum --emit 'fmt:{file:>12}  {hash}' abc notes.txt   # a template over the row fields
#          abc  ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
#    notes.txt  a948904f2f0f479b8f8197694b30184b0d2ed1c1cd2a1ec0fb85d299a192a447
gvnix sha256sum -c bad.txt --emit 'fmt:{file} -> {status}'   # verdicts through a template
# gone -> FAILED open or read
gvnix sha256sum --select 'hash AS digest' --emit jsonl abc   # rename a field on the way out
# {"digest":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}
```

## 5. Route in one pass

```sh
# the digest of one file to a port, the rest to stdout
gvnix sha256sum notes.txt abc --out_One='file = "notes.txt"' --port One=file:one.txt   # one file's row to its own file
# stdout:  ba7816bf…15ad  abc
# one.txt: a948904f…a447  notes.txt

# the verdicts that are not OK to their own file, and the I/O records to another
gvnix sha256sum -c bad.txt --out_Bad="status <> 'OK'" --port Bad=file:bad-out.txt --err_Missing="errno = 'ENOENT'" --port Missing=file:miss.txt   # bad and I/O rows to files
# stdout:     (nothing: the only row went to Bad)
# bad-out.txt: gone: FAILED open or read
# miss.txt:    sha256sum: gone: No such file or directory
# stderr:      sha256sum: WARNING: 1 listed file could not be read

# a JSONL copy of every row, with GNU's text on stdout
gvnix sha256sum abc notes.txt --port 'out=file:sums.jsonl?format=jsonl' > sums.txt   # every row as JSONL, to a file
```

Only the records that carry an `errno` match an `errno = …` rule; the `WARNING:` lines and
the "no properly formatted checksum lines found" notice are diagnostics, not errors, and
stay on stderr — which is also why they do not fail a run GNU passes.

## 6. In a pipeline

Both directions work, and the stage reads its input in chunks: a 1 GiB file costs a buffer,
not a gigabyte (`gvnix run` plans each stage and `explain` shows what it decided).

```sh
gvnix run 'sha256sum abc notes.txt | sha256sum -c -'   # a digest run feeding a check run
# abc: OK
# notes.txt: OK        (a digest run feeding a check run, in one plan)
cat big.iso | gvnix sha256sum           # any reader of the multicall binary
# every row is written as it is made, so parallel runs may share one checksum file
find notes.txt abc | xargs -P4 -n 4 gvnix sha256sum >> sums   # parallel runs share one file
gvnix sha256sum -c sums                 # notes.txt: OK, abc: OK — whole lines, in some order
gvnix run 'sha256sum abc notes.txt passwd.copy | cat'   # GNU's text through a pipe
gvnix explain 'sha256sum abc notes.txt | cat'   # the plan, its stages and actions
# stage 1: sha256sum abc notes.txt
#   runs: in process
#   input: bytes
#   output: rows coreutils.sha256sum {file, hash, algo}
#   lowering: opaque
# …
# actions:
#   sha256sum.read (Read) abc, notes.txt
```

Because `-c` reads names out of the list as it goes, those files are the plan's
runtime-discovered paths: each is opened through the policy filesystem, so a grant that
allows the list but not the file it names is refused that file, and the run reports it as
GNU reports an unreadable one.

## 7. Snapshots: file integrity

Rows are keyed by `file` (api-0.141), so a snapshot of digests is a small integrity check:
`--diff` names each file whose `hash` changed, and the files added or removed. See the shared guide's §13 (`../USAGE.md`) for where snapshots live (`u:`/`s:`) and the diff rows' fields.

```sh
sudo gvnix sha256sum /etc/passwd /etc/group /etc/sudoers --snapshot s:auth-sums   # root: the baseline
sudo gvnix sha256sum /etc/passwd /etc/group /etc/sudoers --diff s:auth-sums --fail-on-change   # exit 1 when one changed
sudo gvnix find / -xdev -type f -perm /6000 -print0 | xargs -0 gvnix sha256sum --snapshot s:suid-sums   # every set-uid program
sudo gvnix find / -xdev -type f -perm /6000 -print0 | xargs -0 gvnix sha256sum --diff s:suid-sums --select change,key,field   # a replaced binary: changed hash
```

The same works with `md5sum`, `sha1sum`, `sha224sum`, `sha384sum`, `sha512sum`, `b2sum`,
`cksum` and `sum`. Keep a list of files to one `xargs` run (a few dozen set-uid programs are):
a second `--snapshot` of the same name is refused (the first is kept); `--snapshot-force`
replaces it, after an upgrade you have checked.

## 8. Schema and retry

Before you write a query against the rows, `gvnix help sha256sum --schema` lists their fields
and types; `--schema -c` shows the mask check mode gives. `gvnix retry` runs a check again
after a failure, which for a checksum list is the natural use:

```sh
gvnix help sha256sum --schema               # the row fields, to write --sql against
gvnix retry -v --tries 3 'sha256sum -c sums.txt'   # rerun the check until it passes; attempts on stderr
```

## 9. Planned

- **`cksum`'s family on the same code**: `md5sum`, `sha1sum`, `sha512sum` and `b2sum` are the
  same `digest.c` with another algorithm; `sha256sum` keeps its line parser and text in
  reach of that sharing (`src/line.rs` is already parameterised on the tag and the digest
  length by constants).
- **A `--raw`/`--base64` digest** and `--length`, which GNU gives `cksum` and not
  `sha256sum`; they would be new fields (`hash` in another encoding), not new text.
- **`--status` and the rows**: the review answered this one — the rows stay. `--status` and
  `--quiet` change what is printed; the rows are data (the sentence is in §2 above).
- **The core's `fopen ("")` rule** (CONTRACT_REQUEST.md §1): answered, api-0.63 — every `AuthFs`
  call gives `ENOENT` for an empty name, so the applet has no guard for it.
- **A `--version` write error** (NOTES.md, "Open questions" 6): the reference prints its
  message twice for `--version` and nothing for `--help`, both exit 1; here the core reports
  one `write error: <strerror>`. Unchanged, and stated rather than guessed at.
- Nothing else is out of scope: spec card §3 is empty, and every option GNU 9.4's
  `sha256sum` has is implemented here.
