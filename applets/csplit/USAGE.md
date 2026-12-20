# `csplit` usage

`gvnix csplit` cuts a file into pieces at line numbers and regular-expression matches,
exactly as GNU `csplit` 9.4 does: it writes `xx00`, `xx01`, … through the write grant and
prints each piece's size on stdout. Its data goes to **files**; the sizes it prints are rows
you can filter, route and reformat. The options every command shares (`--sql`, `--emit`,
routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows
them on `csplit`.

Everything below was run with this applet. The two example files are ten lines each:

```console
$ cat seq10.txt
1
2
3
4
5
6
7
8
9
10
$ cat rx.txt
l1
l2
x
l4
x
l6
x
l8
x
l10
```

## 1. As GNU `csplit`

```sh
gvnix csplit seq10.txt 4        # pieces 1..3 and 4..10; prints 6 and 15
gvnix csplit rx.txt /x/         # cut at the first line matching x (BRE, as grep -G)
gvnix csplit rx.txt '%x%'       # skip to the match without writing a piece: one piece
gvnix csplit rx.txt /x/+2       # the piece runs two lines past the match
gvnix csplit rx.txt /x/-1       # the piece stops one line before the match
gvnix csplit rx.txt '/x/' '{*}' # repeat until the pattern no longer matches
gvnix csplit seq10.txt '/[0-9]/' '{2}'   # repeat exactly twice more
gvnix csplit rx.txt '/x/' --suppress-matched   # the matched line is not written
```

The names and the noise:

```sh
gvnix csplit -f pre seq10.txt 4         # pre00, pre01, …
gvnix csplit -n 3 seq10.txt 4           # xx000, xx001 (three digits instead of two)
gvnix csplit -f pre -n 3 -b '%03d.txt' seq10.txt 4   # pre000.txt, pre001.txt; -b beats -n
gvnix csplit -s seq10.txt 4             # no sizes on stdout, pieces still written
gvnix csplit -k seq10.txt 4 /nomatch/   # keep the pieces even when a pattern fails
gvnix csplit -z seq10.txt /1/ /5/       # drop empty pieces, number the kept ones 00, 01
gvnix seq 1 10 | gvnix csplit - 4       # FILE of `-` is the standard input
```

A pattern that fails ends the run with exit 1; the pieces written so far are removed unless
`-k` was given, and their sizes were already printed:

```console
$ gvnix csplit seq10.txt 20
21
csplit: ‘20’: line number out of range
$ ls xx*
$ gvnix csplit seq10.txt x
csplit: ‘x’: invalid pattern
```

Not implemented: nothing. Every in-scope option (card §2) is accepted, and out-of-scope ones
do not exist in GNU 9.4's `csplit` either.

## 2. Fields

`gvnix explain 'csplit seq10.txt 4'` shows the schema: rows `coreutils.csplit
{file, bytes}`, one per piece, lowered `opaque`.

| Field | Type | Present |
|---|---|---|
| `file` | text | rows requested (`--emit`, `--select`, `--sql`, routes) |
| `bytes` | u64 | rows requested |
| `line` | text | always: the size line as GNU prints it |

In text mode each piece prints its size, exactly as GNU; the rows are the same numbers with
the piece's name attached.

## 3. Filter, reformat, route

The rows are the sizes, so SQL and routes act on **which pieces get reported**, never on
which pieces get written — every piece is written whatever the SQL says:

```sh
gvnix csplit --emit jsonl seq10.txt 4
# {"file":"xx00","bytes":6}
# {"file":"xx01","bytes":15}
gvnix csplit --select file seq10.txt 4          # stdout: xx00, xx01
gvnix csplit --emit jsonl --sql 'WHERE bytes > 10' seq10.txt 4
# {"file":"xx01","bytes":15}
gvnix csplit --emit 'fmt:{file} {bytes}' seq10.txt 4
# xx00 6
# xx01 15
```

A route splits the reported pieces; the rest still flows on:

```console
$ gvnix csplit seq10.txt 4 --out_Big='bytes > 10' --port 'Big=file:big.txt'
6                                              # stdout keeps the small piece
$ cat big.txt
15                                             # the big one went to the port
```

## 4. In pipelines

`csplit` reads one file or stdin and writes pieces: inside `gvnix run` it is usually the
middle or last stage, and what it produces are files plus the sizes. A pipeline that keeps
going gets the pieces; a downstream that stops reading is noticed at the next piece the run
closes, not as an error (the `csplit-early-close` G7 case pins it). A failing middle stage's
status becomes the pipeline's with `GVNIX_PIPEFAIL=1`, which `sh` does not do:

```console
$ gvnix run 'cat seq10.txt | csplit - 4 | head -1'
6
$ GVNIX_PIPEFAIL=1 gvnix run 'cat seq10.txt | csplit nosuch.txt 1 | cat'
csplit: cannot open 'nosuch.txt' for reading: No such file or directory   (exit 1)
```

## 5. Look before running

```console
$ gvnix explain 'csplit seq10.txt 4'
stage 1: csplit seq10.txt 4
  runs: in process
  input: bytes
  output: rows coreutils.csplit {file, bytes}
  lowering: opaque
actions:
  csplit.read (Read) seq10.txt
  csplit.write (Write) xx*
  csplit.delete (Delete) xx*
```

`csplit.write` names the whole `xx*` family with the suffix format as an attribute (`-b
'%03d.txt'` gives `suffix_format: "%03d.txt"`), because the names are decided as the run
goes; a sandbox that denies the pattern refuses the run before anything is written (G8's
`csplit-auth-denied`). With `--dry-run` the same run prints its plan and creates nothing.

## 6. Planned

- Nothing open: every in-scope option of the card (§2) is implemented, and
  [NOTES.md](NOTES.md) records the one place gvnix reports a write error earlier than GNU
  does.