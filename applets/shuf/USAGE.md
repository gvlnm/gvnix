# `shuf` usage

`gvnix shuf` writes a random permutation of its input lines, exactly as GNU `shuf` 9.4 does,
and gives the lines it prints typed fields you can filter, route and reformat. The options
every command shares (`--sql`, `--select`, `--emit`, routing, ports, `explain`) are explained
once in [../USAGE.md](../USAGE.md); this page shows them on `shuf`.

Two ways to make a run repeatable, and they are not the same thing:

```sh
gvnix shuf --random-source=bytes.txt log.txt   # GNU's own bytes: the same order GNU gives
gvnix shuf --seed 2 log.txt                    # gvnix's own order; `GVNIX_SEED=2` is the same
```

`--random-source=FILE` is the reference's mechanism and its rules, run out included (`shuf:
bytes.txt: end of file`, exit 1): the file's bytes are consumed exactly as GNU consumes them,
so the output is byte-for-byte GNU's. `--seed`/`GVNIX_SEED` is the core's seed channel: a
stable order for one seed across runs, builds and platforms, and it is not — and cannot be —
GNU's order, because GNU asks the kernel for its bytes. Without either, a run permutes
differently every time; what is guaranteed then is that the output is a permutation.

The examples below use these seeds and sources, so their output is what you get.

## 1. As GNU `shuf`

```sh
gvnix shuf log.txt                       # a random permutation of the lines; no FILE = stdin
gvnix shuf -e a b c                      # the arguments are the lines (no input is read)
gvnix shuf -i 10-20                      # the numbers 10 through 20 are the lines
gvnix shuf -n 3 log.txt                  # at most 3 lines: a random sample, in random order
gvnix shuf -r -n 6 -i 1-49              # 6 lines drawn with replacement (a lottery)
gvnix shuf -r log.txt                    # endless: until a reader closes or you interrupt it
gvnix shuf -z records.nul                # records end at NUL, not at a newline
gvnix shuf -o sample.txt log.txt         # write to FILE instead of standard output
gvnix shuf --random-source=bytes.txt log.txt   # GNU's bytes, in GNU's order
gvnix shuf --help                        # this surface; `--version` for the version
```

Six things worth knowing before you reach for them:

* **One input.** `shuf a b` is GNU's `shuf: extra operand ‘b’` (exit 1), not two inputs
  merged: concatenate what you want shuffled. `-` is standard input.
* **`-e` and `-i` are alternatives, not inputs.** `shuf -e 0 -i 0-2` answers GNU's
  `cannot combine -e and -i options`; `-i 0-9 file` answers `extra operand ‘file’`. A second
  `-i`, `-o` or `--random-source` is refused too: `multiple -i options specified`,
  `multiple output files specified`.
* **`LO = HI + 1` is an empty input, not an error**: `shuf -i 5-4` prints nothing and exits
  0. `shuf -i 5-3` and `shuf -i 9-5` are not ranges at all — `shuf: invalid input range:
  ‘5-3’`, exit 1 — and neither is `shuf -i 1-1K` or `shuf -i -1-9`.
* **`-n` counts lines, not bytes, and takes no suffixes**: `-n 1K` is
  `shuf: invalid line count: ‘1K’`. `-n 0` prints nothing, exits 0, and does not even open
  nothing, exits 0, and does not even open the FILE: `shuf -n 0 /nonexistent` is exit 0.
* **`-o` is opened after the input is readable**, so `shuf -o notes.txt notes.txt` is safe,
  and a run that cannot read its input leaves the output file untouched rather than empty.
* **Memory**: `-n K` over a large or unseekable input keeps `K` lines (the reference's
  reservoir), never the input; `-i LO-HI -n K` never builds the range, it draws `K` values.
  `shuf -i 1-4000000000 -n 5` and `seq 1e7 | shuf -n 3` are ordinary commands here.

The shapes in one place, with the seed fixed so the answers are reproducible:

```sh
$ printf 'a\nb\nc\n' | gvnix shuf --seed 2   # a fixed seed: this same order every run
b
c
a
$ gvnix shuf --seed 2 -n 2 -e a b c        # a sample of two, in draw order
b
c
$ gvnix shuf --seed 2 -r -n 4 -e heads tails   # -r: the same line may come twice
heads
tails
tails
heads
$ gvnix shuf --random-source=/dev/zero -i 1-6   # zero bytes forever: every draw takes its first value
1                             # all-zero bytes: every draw takes the first value of its
2                             # range, so the permutation is the identity
3
4
5
6
$ gvnix shuf -i 5-4; echo $?             # LO = HI + 1: an empty input, and 0
0
$ gvnix shuf -i 5-3                      # any other inverted pair is not a range
shuf: invalid input range: ‘5-3’
$ printf 'a\0b\0c\0' | gvnix shuf -z --seed 2 | tr '\0' ' '   # -z keeps NUL records
b c a
```

## 2. Fields

`gvnix help shuf --schema` lists them; every one can be used in `--sql`, `--select`, routes
and templates, whatever the arguments are:

```sh
$ gvnix help shuf --schema   # the fields, whatever the arguments
coreutils.shuf@1
  line             Str        Free      linux,macos,windows,other-unix the line as GNU prints it (with -i: the number in decimal)
  n                U64        Free      linux,macos,windows,other-unix with -i: the number as an integer; NULL otherwise  (absent with these arguments)
  index            U64        Free      linux,macos,windows,other-unix 1-based position of the line in the input (line number, -e argument number, or n - LO + 1 with -i)
```

| Field | Type | |
|---|---|---|
| `line` | text | the line as it is printed: text when it is UTF-8, raw bytes otherwise. With `-i`, the number in decimal |
| `n` | u64 | the printed line as an integer — only with `-i`, where every line is one |
| `index` | u64 | where the line came from: its line number in the input, its `-e` argument number, or `n - LO + 1` with `-i` |

`n` is only **computed** when the arguments can produce it, and a query or template that names
it is one of the ways it is asked for (what [../USAGE.md §1](../USAGE.md) calls pushdown).
Without `-i`, `--schema` marks the field absent and the run never parses a line as a number:

```sh
$ gvnix help shuf --schema -i 5-8   # with -i, n becomes a computable number
coreutils.shuf@1
  line             Str        Free      linux,macos,windows,other-unix the line as GNU prints it (with -i: the number in decimal)
  n                U64        Free      linux,macos,windows,other-unix with -i: the number as an integer; NULL otherwise
  index            U64        Free      linux,macos,windows,other-unix 1-based position of the line in the input (line number, -e argument number, or n - LO + 1 with -i)
```

`shuf` shuffles, so it is not a `GROUP BY` and nothing of it is pushed into the stage before
it: `gvnix explain` says `lowering: opaque` for every argument vector, and a `WHERE` runs on
the rows as they are emitted (which means it sees the sample `-n` chose, not a filter applied
before the draw).

## 3. Filter, sort, aggregate

```sh
$ gvnix shuf -i 1-9 -n 5 --seed 2 --sql "WHERE n > 5"     # -n chose 5 values; keep those above 5
9
6
7
$ gvnix shuf -i 1-9 -n 4 --seed 2 --sql "ORDER BY n DESC"  # the sample, ordered
9
6
4
3
$ gvnix shuf -e a b c --seed 2 --select index             # which argument went where
2
3
1
```

`--select` names fields; the text output prints them instead of the command's own lines. A
query over `-i` is the useful one, because `n` is a real number there; over a text input
`line` is all there is, so filter with `LIKE`/regexes on it and leave the arithmetic to a
command that parses it.

## 4. Other formats

```sh
$ gvnix shuf -i 5-8 --seed 2 --emit jsonl   # each drawn value as one JSON record
{"line":"5","n":5,"index":1}
{"line":"6","n":6,"index":2}
{"line":"8","n":8,"index":4}
{"line":"7","n":7,"index":3}
$ gvnix shuf -i 5-8 --seed 2 --emit 'fmt:{index}: {line}'   # a template of your own
2: 6
4: 8
1: 5
3: 7
```

`--emit` and the templates are [../USAGE.md §3](../USAGE.md). What `shuf` guarantees is only
about its own rows: with `-z` the records keep their NUL separation in text output, and a line
without a final delimiter gets one, as GNU's does.

## 5. Route in one pass

```sh
$ gvnix shuf -i 1-6 --seed 2 --out_Big='n > 3' --port Big=big.txt   # rows above 3 to big.txt, the rest to stdout
3
1
2
$ cat big.txt
6
5
4
```

and a missing input as a record instead of a line of stderr:

```sh
$ gvnix shuf no-such-file --err_Missing="errno = 'ENOENT'" --port Missing=missing.txt; echo $?   # the missing input as a record
1
$ cat missing.txt
shuf: no-such-file: No such file or directory
```

The rules, ports and `+=` copies are [../USAGE.md §5](../USAGE.md). The error records carry
`errno` and `code` (`ENOENT` above), the exit code is still the command's, and `-o FILE` is
the command's own output file — a port is a second way to take the *rows*.

## 6. In pipelines

```sh
$ gvnix run 'cat log.txt | shuf -n 2'          # one process; shuf gets bytes, not a file
c
a
$ gvnix run 'shuf -i 1-40 -n 5 | sort -n'     # shuf's rows feed sort
17
20
24
25
38
$ gvnix shuf -r -e heads tails | head -3       # the endless -r ends when the reader closes
heads
tails
tails
```

Through `gvnix run`, a stage before `shuf` hands over bytes, so with `-n` the sample is taken
as the input streams — the reference's reservoir, `K` lines held, and no seek. A stage after
it can ask for `line`, `n` or `index` by name; a shell pipe gives the next command the plain
text instead. `gvnix shuf -r …` with nothing to stop it runs until a reader closes or you
interrupt it, and then the run reports the cancellation, not a failure.

## 7. Look before running

```sh
gvnix explain 'shuf -i 1-9 --sql "WHERE n > 4"'   # fields, lowering, the query's place
gvnix actions shuf -o out.txt log.txt             # shuf.read on log.txt, shuf.write on out.txt
gvnix help shuf --schema                          # which fields your arguments compute
```

```
$ gvnix explain 'shuf -i 1-9 --sql "WHERE n > 4"'   # the plan below: one opaque stage
stage 1: shuf -i 1-9 --sql 'WHERE n > 4'
  runs: in process
  input: bytes
  output: rows coreutils.shuf {line, n, index}
  lowering: opaque
  + query: --sql 'WHERE n > 4'
    plan: Applet > Filter
    output: coreutils.shuf {line, n, index} as the applet's text
```

## 8. Planned

- Nothing of `shuf` is pushed into the plan: the permutation needs every line before the first
  one can be chosen, so `lowering` stays `opaque` and a `WHERE` runs after the stage.
- `FROM shuf(…)` in the full `gvnix sql` (M6).
- uutils' `--random-seed=N` is deliberately **not** offered: GNU 9.4 has no such option, so
  `gvnix shuf --random-seed=x` is GNU's `unrecognized option '--random-seed=x'`. The
  reproducible-order knob here is the core's `--seed`/`GVNIX_SEED`
  ([../USAGE.md §10](../USAGE.md)), and the byte-exact one is `--random-source`.

Every GNU 9.4 option of `shuf` is in scope: none is refused.
