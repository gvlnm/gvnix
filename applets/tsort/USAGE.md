# `tsort` usage

`gvnix tsort` reads pairs of names — each pair says "the first comes before the second" — and
prints one name per line in an order consistent with all of them, or reports a loop. It is
GNU coreutils **9.4**'s `tsort`, algorithm and all: the order it prints is GNU's, not "a"
topological order. The options every command shares (`--sql`, `--emit`, `--in`, routing,
ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows them on
`tsort`.

The example files are these three (every output below is from them):

```sh
printf 'main util\nmain net\nutil text\nnet text\ndb text\n' > deps.txt
printf 'b a\na b\nc c\n'                                 > loop.txt
printf 'a b\nc\n'                                        > odd.txt
```

## 1. As GNU `tsort`

```sh
gvnix tsort deps.txt                    # the FILE's pairs, printed in GNU's own order
# db
# main
# net
# util
# text
printf 'a b\nb c\n' | gvnix tsort          # with no FILE, or with `-`, it reads standard input
# a
# b
# c
printf 'x y\nz w\n' | gvnix tsort          # the queue is in strcmp order, not first-seen order:
# x                                       # two unrelated chains interleave
# z
# y
# w
gvnix tsort -                              # `-` is standard input
gvnix tsort -- deps.txt                    # after `--` the operand is a name in any case
```

The two ways a graph refuses to be sorted, both exit 1:

```sh
gvnix tsort loop.txt                   # a loop: printable names first, then the report, exit 1
# c                                       # everything printable first, on stdout
# a
# b
# tsort: loop.txt: input contains a loop: # then the loop's members, on stderr
# tsort: a
# tsort: b
gvnix tsort odd.txt                    # an odd token count is refused, exit 1
# tsort: odd.txt: input contains an odd number of tokens
```

`c c` in `loop.txt` is *not* a loop: a name related to itself makes a node and no edge, and
`c` comes out first. Only `--help` and `--version` are options; there are no one-letter
options, because GNU 9.4 has none:

```sh
gvnix tsort -w                             # tsort: invalid option -- 'w' … exit 1
gvnix tsort --help                         # Usage: tsort [OPTION] [FILE]
```

Separators are space, tab and newline — nothing else. `\r`, `\v` and multi-byte characters
are name bytes; `gvnix tsort` never decodes a name, so a name may be any bytes but a separator
or a NUL (a NUL ends a name, as in GNU).

## 2. Fields

`gvnix help tsort --schema` shows them:

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | one node's name, without the newline |
| `lineno` | u64 | **never present**: a node belongs to no input line |

The present mask is `{line}` for every argument vector (`gvnix describe tsort`), which is why
`--emit jsonl` rows carry `line` alone.

```sh
gvnix help tsort --schema   # line, and lineno listed but never present
```

## 3. Filter, aggregate

`--sql` sees the nodes in the order the sort produced them; an `ORDER BY` is the only thing
that reorders them.

```sh
gvnix tsort deps.txt --sql "WHERE line LIKE '%t%'"   # filter the sorted nodes
# net
# util
# text
gvnix tsort deps.txt --sql "SELECT line ORDER BY line DESC"   # ORDER BY: the only reordering
# util
# text
# net
# main
# db
gvnix tsort deps.txt --sql 'SELECT count(*) AS n'   # aggregate: how many nodes
# 5
```

## 4. Other formats

```sh
printf 'a b\nb c\n' | gvnix tsort --emit jsonl   # each node as one JSON object
# {"line":"a"}
# {"line":"b"}
# {"line":"c"}
gvnix tsort deps.txt --emit 'fmt:node <{line}>'   # a template of your own
# node <db>
# …
gvnix tsort deps.txt --port 'out=deps.tsv?format=tsv'   # the nodes as a TSV file
# deps.tsv:
# line
# db
# main
# net
# util
# text
```

## 5. Records: `--in` and `from`

`--in FMT` decodes the **stage input** before `tsort` sees it (a FILE operand is read raw, as
it always is with GNU tools). Each record contributes its text, which becomes a token:

```sh
printf '{"name":"a"}\n{"name":"b"}\n{"name":"b"}\n{"name":"c"}\n' | gvnix tsort --in jsonl   # --in decodes records first
# a
# b
# c
```

## 6. Route in one pass

```sh
gvnix tsort deps.txt --out_Tail="line = 'text'" --port Tail=tail.txt   # 'text' to tail.txt, the rest to stdout
# db
# main
# net
# util                    # to stdout
# tail.txt: text          # routed aside, in the same pass
```

A loop is not an error record: the nodes go to the ports, and the report goes to *stderr* with
exit 1, so route errors on `--err_*` like any other command ([../USAGE.md §5](../USAGE.md)).

## 7. In pipelines

```sh
gvnix run 'tsort deps.txt | grep text'   # the sorted names through a filter
# text
gvnix run 'printf "a b\nb c\n" | tsort | cat'   # tsort reading the pipeline's text
# a
# b
# c
gvnix run 'tsort loop.txt | head -1'    # one node downstream is enough to pull; the loop
                                       # report still reaches stderr (GNU's answer, not an
                                       # error of the pipeline: exit 0 without `pipefail`)
```

`tsort` holds the whole graph before it prints anything — the order cannot be known before the
last token is read — so a `tsort` stage is a *sink* for its input and a slow-starting source
for its output. It is the one place where `gvnix` cannot beat GNU's memory use: `1 000 000`
tokens are 500 000 relations and 1 000 000 interned names, all live at once.

## 8. Look before running

```sh
gvnix explain 'tsort deps.txt | cut -f1'   # the plan: tsort then cut, one file resource
# stage 1: tsort deps.txt
#   runs: in process
#   input: bytes
#   output: text (gvnix.text {line})
#   lowering: opaque
# stage 2: cut -f1
#   …
# actions:
#   tsort.read (Read) deps.txt
#   cut.read (Read)
gvnix actions tsort deps.txt            # one tsort.read, resource: the operand
gvnix tsort deps.txt --dry-run --stats  # … estimate: reads 1 file(s), 46 bytes
```

With no operand there is no path resource at all (`tsort.read` asks for the stage input, which
the core has already authorized), and `--help`/`--version` ask for nothing: glibc ends the
option loop there, so no file is opened.

## 9. Not implemented, on purpose

| | |
|---|---|
| `-w` | a hidden no-op in uutils "needed for POSIX compatibility"; GNU 9.4 has no `-w` at all, and refuses it (spec card §3) |
| `-h`, `-V` | GNU 9.4's `tsort` has no one-letter options: both are `invalid option`, exit 1 |
| more than one FILE | GNU takes one operand and calls a second one `extra operand`; so do we |
| a streaming mode | impossible: the first node is not printable before the last edge is read (spec card §1, §11: `bounded_memory` is false) |
