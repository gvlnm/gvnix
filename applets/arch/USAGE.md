# `arch` usage

`gvnix arch` prints the machine hardware name exactly as GNU `arch` 9.4 (Ubuntu build) does —
the same bytes as `uname -m` — and gives it as one row of the shared text schema. The options
every command shares (`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `arch`.

The examples show one machine's values. To reproduce them exactly, set the core's test hook
first — with it unset, `arch` reports your own system:

```sh
export GVNIX_TEST_UNAME="Linux myhost 6.8.0-147-generic #147-Ubuntu SMP PREEMPT_DYNAMIC Thu Sep 24 11:33:16 UTC 2026 x86_64"
```

## 1. As GNU `arch`

`arch` has no options of its own beyond `--help` and `--version` (spec card §2):

```sh
$ gvnix arch                           # the machine hardware name
x86_64
$ gvnix arch --                        # `--` ends option parsing; there are none
x86_64
```

Errors are GNU's (`arch x` is the only operand complaint, exit 1):

```sh
$ gvnix arch x                  # an extra operand: GNU's complaint, exit 1
arch: extra operand ‘x’
Try 'arch --help' for more information.
$ gvnix arch -x                 # an unknown option: GNU's complaint, exit 1
arch: invalid option -- 'x'
Try 'arch --help' for more information.
```

## 2. Fields

The output is the shared text schema `gvnix.text@1` (spec card §4): `line`, always present —
there are no custom fields, and `arch` has no input lines to number, so `lineno` is not
part of its output.

| Field | Type | |
|---|---|---|
| `line` | text | the machine hardware name, as `uname -m` |

The gvnix features of [../USAGE.md](../USAGE.md) §1 work on that one field:

```sh
$ gvnix arch --emit jsonl                       # the one row as a JSON object
{"line":"x86_64"}
$ gvnix arch --sql "WHERE line = 'x86_64'"      # filter the one row
x86_64
$ gvnix arch --select line --emit jsonl         # project the only field
{"line":"x86_64"}
```

A row is one line, so `arch` composes like any source — it drops whatever is in front of it:

```sh
$ printf 'A\nB\n' | gvnix arch   # whatever is in front: dropped, one line out
x86_64
```

## 3. Route in one pass

The one row routes like everywhere else:

    gvnix arch --out_X="line = 'x86_64'" --port X=file:arch.txt   # the row to arch.txt, nothing on stdout
    gvnix help arch --schema   # line, and lineno listed but never present

## Planned

Nothing: `arch` is complete against its spec card (docs/applets/arch.md). Its `--help`
listing is final; the card has no out-of-scope flags.