# `split` usage

`gvnix split` cuts a file into pieces exactly as GNU `split` 9.4 does: `PREFIXaa`, `PREFIXab`,
… by lines, by bytes, by whole-line byte counts, or into N chunks, with the same suffix
rules. Its data goes to **files** — what it prints is only the `--verbose` diagnostics, and
those are rows you can filter, route and reformat. The options every command shares
(`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `split`.

Everything below was run with this applet. The two example files are six and eight lines:

```console
$ cat people.tsv
Anna	3
Bert	7
Cora	1
Dana	9
Elin	4
Folke	6
$ cat words.txt
alpha
bravo
charlie
delta
echo
foxtrot
golf
hotel
```

## 1. As GNU `split`

```sh
gvnix split -l 2 people.tsv      # xaa (Anna, Bert), xab (Cora, Dana), xac (Elin, Folke)
gvnix split -b 8 words.txt       # exactly 8 bytes each: xaa is "alpha\nbr", xab is "avo\nchar", …
gvnix split -C 10 words.txt      # at most 10 bytes of WHOLE lines: one word per file, a line
                                # longer than 10 is cut anyway
gvnix split words.txt            # no size: 1000 lines per file, so all of words.txt in xaa
```

`-n CHUNKS` decides the number of pieces instead of their size:

```sh
gvnix split -n 3 words.txt       # 3 files of size/3 bytes, the first size%3 one byte longer
gvnix split -n 2/3 words.txt     # the 2nd of 3 to stdout, no files at all
gvnix split -n l/3 words.txt     # 3 files, never splitting a line: alpha..charlie, delta..foxtrot, golf hotel
gvnix split -n l/1/3 words.txt   # the 1st of those to stdout
gvnix split -n r/3 words.txt     # round robin by line: xaa alpha/delta/golf, xab bravo/echo/hotel, xac charlie/foxtrot
gvnix split -n r/2/3 words.txt   # only the 2nd of those to stdout
gvnix split -e -n 10 people.tsv  # -e: no files for the pieces the input did not reach.
                                # without it, all 10 exist and the last three are empty
gvnix split -u -n r/3 words.txt  # -u is accepted; the round robin is unbuffered either way
```

The names themselves:

```sh
gvnix split -d -a 3 people.tsv             # x000, x001, … (numeric instead of alphabetic)
gvnix split --numeric-suffixes=5 -a 2 people.tsv   # start at 05
gvnix split -x people.tsv                  # x00, x01, … (hex)
gvnix split --hex-suffixes=10 -a 2 people.tsv      # start at 10
gvnix split -a 1 -l 3 words.txt            # xa xb xc: suffixes of length 1. On a 30-line file,
gvnix split -a 1 -l 1 nums.txt             # …this is where they run out:
                                          # split: output file suffixes exhausted   (exit 1)
gvnix split --additional-suffix=.txt -l 4 words.txt   # xaa.txt xab.txt
gvnix split -l 2 words.txt part            # partaa partab partac partad: PREFIX is the 2nd operand
gvnix split -t "$(printf '\t')" -l 1 people.tsv      # records are tab-separated, not line-separated:
                                          # xaa "Anna", xab "3", xac "Bert", …
gvnix split --verbose -l 3 words.txt   # --verbose: the creating diagnostics are the only output
# creating file 'xaa'
# creating file 'xab'
# creating file 'xac'
```

`split` with no FILE, or with `-`, reads standard input: `gvnix seq 6 | gvnix split -l 2`.
Sizes take the GNU suffixes (`b` 512, `k`/`K` 1024, `m`, `M`, `G` … up to `Q`, a second `B`
or `D` for powers of 1000, `iB` for powers of 1024). A `-t` argument is one byte: `-t '\0'`
means NUL and cuts on NUL; anything longer is `split: multi-character separator ‘xy’`
(exit 1, no `Try` line), exactly as GNU. Asking for two ways to split at once is a usage
error, with the `Try` line:

```console
$ gvnix split -l 2 -b 3 words.txt   # two ways at once: usage error, with the Try line
split: cannot split in more than one way
Try 'split --help' for more information.
```

A second, *different* `-t` is the same kind of one-line refusal
(`split: multiple separator characters specified`); repeating the same one is fine.

What is not implemented is refused, in GNU's words plus the `Try` line:

```console
$ gvnix split --filter 'wc -c' -l 2 words.txt   # --filter is not implemented yet
split: option '--filter' is not supported by gvnix yet
Try 'split --help' for more information.
```

## 2. Fields

`gvnix help split --schema` shows the schema (`gvnix.text@1`); what a run actually *has* is
decided by the arguments, and that is the point of `gvnix describe`:

```console
$ gvnix describe split --verbose | head -7      # (abridged)
{ "applet": "split", "lowering": "Opaque", "output": "Rows", "present": ["line"], … }
$ gvnix describe split | head -6                # (abridged)
{ "applet": "split", "lowering": "Opaque", "output": "Bytes", "present": [], … }
```

| Field | Type | Present |
|---|---|---|
| `line` | text (bytes if not UTF-8) | with `--verbose`: one diagnostic, `creating file 'xaa'` |
| `lineno` | u64 | never: the diagnostics are not numbered. It can still be *used* in `--sql` and in routes on a `--verbose` run, which is how `WHERE lineno > 2` below works. |

With no `--verbose` the mask is empty, the run's kind is bytes, and a structured run produces
no rows — the pieces are only in the files. That is the card's §4.1 mask, and G6
(`split-describe`, `split-describe-default`) pins it. Asking for a field the arguments do
not print is an error, not a silent empty column:

```console
$ echo a | gvnix split --sql 'WHERE nosuch = 1'   # an unknown field: refused before anything runs
split: --sql 'WHERE nosuch = 1': column 7: unknown field 'nosuch' (fields: line, lineno)
```

## 3. Filter, reformat, route

The rows are the diagnostics, so SQL and routes act on **which names get reported**, never on
which pieces get written — every file is written whatever the SQL says:

```sh
gvnix split --emit jsonl --verbose -l 1 < people.tsv   # the diagnostics as JSON records
# {"line":"creating file 'xaa'"}
# {"line":"creating file 'xab'"}
# {"line":"creating file 'xac'"}
gvnix split --verbose --sql "WHERE lineno > 2" -l 1   # stdout: xac, xad. xaa..xad are all written.
gvnix split --emit jsonl --select line --verbose -l 1  # a projection cannot widen the mask
gvnix split --verbose -l 1 --out_Two="lineno = 2" --port 'Two=file:two.txt'   # the second diagnostic to two.txt
# creating file 'xaa'                                    two.txt: creating file 'xab'
```

A pipeline that keeps going gets the pieces; `--verbose` is what makes the passing-on visible:

```sh
gvnix run 'cat words.txt | split --verbose -l 3 | grep xab'   # split mid-pipeline: pieces, and the names
# creating file 'xab'
```

## 4. In pipelines

`split` is a sink: inside `gvnix run` it is usually the last stage, and what it produces are
files. A later stage that stops reading ends the run quietly, with the pieces written so far
(status 0, no diagnostic). A stage whose status you want is the one a shell pipeline hides —
`GVNIX_PIPEFAIL=1` makes a failing middle stage's status the pipeline's, which `sh` does not
do. The G7 cases pin both, and the memory behaviour: 1 GiB through
`split -b 1m | cat`, and 1 GiB through `split -n 4`, stay under 64 MiB of growth. Pieces are
streamed one at a time, and `-n` — which needs the input's size before it can cut — takes it
from `stat` for a regular file or copies any other input to an unnamed temporary file in the
run's temporary directory, as `split.c`'s `copy_to_tmpfile` does.

## 5. Look before running

```console
$ gvnix explain 'cat words.txt | split -l 2 | cat' | sed -n '/stage 2/,/^$/p'   # the plan: split is a sink
stage 2: split -l 2
  runs: in process
  input: bytes
  output: text (gvnix.text {})
  lowering: opaque
```

```console
$ gvnix actions split -l 2 people.tsv   # the writes: split.write names the whole family
{ "actions": [
    { "class": "Read",  "name": "split.read",  "resources": [ { "path": "people.tsv" } ] },
    { "class": "Write", "name": "split.write", "resources": [ { "path": "x*" } ],
      "attrs": { "suffix_pattern": "alphabet=alphabetic length=auto" } } ] }
```

`split.write` names the whole family, not the files one by one, because the names are what
the suffix generator decides as the run goes; the `suffix_pattern` attribute says which
alphabet and length it was asked for (`-d` gives `alphabet=numeric`, `-x` `alphabet=hex`,
`-a 3` `length=3`). A sandbox that denies the pattern refuses the run before anything is
written (G8's `split-auth-denied`); with `--dry-run` the same run prints its plan and
creates nothing.

## 6. Planned

- `--filter=COMMAND` (card §3): each piece written through a shell command with `$FILE` set.
  It is an Exec action, so it waits for the post-pilot work on Exec; until then the option is
  refused rather than quietly doing something else.
- Re-deriving the `split.c:N` references in the code comments against the pinned source
  (NOTES.md, open question 1).
