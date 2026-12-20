# `triage` usage: sending rows to ports in one pass

`gvnix triage [FILE…]` is a pass-through routing stage: every row it reads goes out again,
unchanged, and the **core** decides which rows go where. With `--out_<P>=COND`,
`--err_<P>=COND` and `--port P=URI` (reserved options every applet has —
[../USAGE.md](../USAGE.md), docs/04 §8) it splits one stream into several outputs in a
single pass: the errors of a job to one port, the interesting rows to another, the rest to
stdout. `triage` is gvnix's own command; there is no GNU counterpart, and it parses none of
the routing options itself — they are applied by the runner to what the stage emits, the
same way as on any other applet.

Why several outputs from one command beat `tee >(grep …)` and matching stderr text, with
measured examples: [docs/OUTPUTS.md](../../docs/OUTPUTS.md).

```sh
# triage the rows of a job: big ones to big.txt, the rest to stdout
gvnix seq 1000000 --out_Big='n > 100000' --port Big=big.txt   # the 900001 big rows to big.txt, the rest on

# errors to their own file, warnings to another, everything else on
gvnix find . --out_Err="errno != 0" --port Err=errors.txt \
                --out_Warn="level = 'WARN'" --port Warn=warnings.txt   # errors and warnings split off

# the rules in a file: --routes=@routes.yaml (02 §7)
gvnix from jsonl app.jsonl --routes=@routes.yaml   # the same rules, read from a YAML file

# triage is a stage like any other: it reads files or standard input, and
# its output goes on down the pipeline
cat rows.txt | gvnix triage --out_A='line ~ ERROR' --port A=errors.txt | wc -l   # NOTE: ~ is refused today; LIKE 'ERROR%' works
```

## Command line

```sh
gvnix triage [FILE…]                    # the input, row for row
gvnix triage --mode=first               # the pilot's only mode (the default)
```

| Option | What it does |
|---|---|
| `--out_<P>=COND` | the core's: rows whose condition holds go to port `P` (first match wins) |
| `--err_<P>=COND` | the core's: error records go to port `P` |
| `--port P=URI` | the core's: what port `P` writes to — `file`, `fd:`, `null:`, `stdout`, a profile `@name` (02 §7) |
| `--routes=@FILE` | the core's: the rules as YAML instead of on the command line |
| `--mode=first` | the first condition that holds takes the row — the default, and the only value in the pilot |
| `--matcher=…` | F8, refused: `radix`, `aho`, `regexset`, `hash` |

`--mode=all` and `--mode=goto` are F8 too: they stay in `--help`, and
`triage: option '--mode=all' is not supported by gvnix yet` is what they get (exit 1).

Every port a rule names must be bound (`--port P=…`), and every bound port must be used by
a rule of its kind; otherwise the run is refused before it starts, with exit 2 — rows are
never dropped silently.

## Fields

The rows are whatever comes in: from files and standard input a byte stream, so the fields
are the text schema's `line` and `lineno`; behind a structured stage (`from jsonl`, `ls`,
`find`, `seq`, …) the rows travel with the producer's own fields, and a condition reads
those (`from jsonl app.jsonl --out_Err="level = 'ERROR'"`). `--sql`, `--select` and
`--emit` work on the same rows as everywhere else ([../USAGE.md](../USAGE.md)).

A condition compares like everywhere else: a text field against an integer needs a cast —
`line < 1000` is refused with `cannot compare line (text) with 1000 (integer) (use CAST(line
AS INTEGER))`, and `CAST(line AS INTEGER) < 1000` is the way.

## Planned

- `--mode=all` (every matching rule takes the row) and `--mode=goto` (F8).
- The fast matchers `--matcher=radix|aho|regexset|hash` (F8).