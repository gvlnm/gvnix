# `factor` usage

`gvnix factor` prints the prime factors of its numbers exactly as GNU `factor` 9.4 does —
to any size (past `u128` too, with `num-bigint`) — and gives every line typed fields you can
filter, sort, route and reformat. The options every command shares (`--sql`, `--emit`,
routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows
them on `factor`.

## 1. As GNU `factor`

Numbers come from the operands; with none, from standard input (tokens separated by space,
tab and newline; blank runs skipped):

```sh
$ gvnix factor 12 1 0 2 97  # prime factors of each NUMBER operand
12: 2 2 3
1:
0:
2: 2
97: 97
$ printf '12 13\n  14\t15\n\n16' | gvnix factor  # numbers from stdin, whitespace-separated tokens
12: 2 2 3
13: 13
14: 2 7
15: 3 5
16: 2 2 2 2
```

`-h`, `--exponents` writes `p^e` instead of repeating the factor; `--help` and `--version`
print gvnix's own texts (the options and the numbers they act on are GNU's; the help text
describes this implementation). Options permute: `gvnix factor 8 -h` still prints `8: 2^3`.

Accepted spellings and errors are GNU's (spec card §7): leading spaces and one leading `+`
are skipped and the number printed canonically (`' +12'` → `12: 2 2 3`); anything else —
`'12 '`, `'\t12'`, `'+ 12'`, `'0x10'`, `''` — is `factor: ‘X’ is not a valid positive
integer` on stderr (exit 1) and the remaining numbers are still factored. A leading `-` is
an option: `gvnix factor -12` is getopt's `invalid option` message, nothing factored.

There is no size limit and no time limit: hard numbers take as long as they take, and
Ctrl-C (`ctx.cancelled()`) stops within ~100 ms, like any long computation:

```sh
$ gvnix factor 18446744073709551615 340282366920938463463374607431768211457  # past u64 and u128, with num-bigint
18446744073709551615: 3 5 17 257 641 65537 6700417
340282366920938463463374607431768211457: 59649589127497217 5704689200685129054721
```

## 2. Fields

`gvnix help factor --schema` shows them; all three are present on every row, no flag turns
any off. An invalid token produces no row at all, only the stderr message.

| Field | Type | |
|---|---|---|
| `n` | text | the number in canonical decimal (no `+`, no leading zeros); text because it may exceed `u64` |
| `factors` | text | the factors as printed after `: ` (space-separated, ascending; `p^e` with `-h`); empty for 0 and 1 |
| `line` | text | the whole output line, `n:` + ` factor`… |

## 3. Filter and reformat

`n` is text (it may hold numbers past `u128`), so compare it as a number with `CAST`:

```sh
$ gvnix factor --sql "WHERE CAST(n AS INTEGER) > 100" 12 360 1024  # keep rows whose number exceeds 100
360: 2 2 2 3 3 5
1024: 2 2 2 2 2 2 2 2 2 2
$ gvnix factor --sql "WHERE factors LIKE '%7%'" 91 97  # keep rows whose factors contain a 7
91: 7 13
97: 97
$ gvnix factor --emit jsonl 12 360  # one JSON object per row
{"n":"12","factors":"2 2 3","line":"12: 2 2 3"}
{"n":"360","factors":"2 2 2 3 3 5","line":"360: 2 2 2 3 3 5"}
```

## 4. In pipelines

```sh
$ gvnix run 'factor 12 | head -1'  # the same pipeline, planned as one string
12: 2 2 3
$ printf '12 13\n' | gvnix factor | gvnix tr ' ' '\n' | tail -1   # any stage downstream: the last factor of the first line
3
$ gvnix factor 360 | sort -t: -k2                      # in a shell pipe: GNU text
```

## 5. Look before running

```sh
$ gvnix explain 'factor 12 | head -1'  # what would run, and which actions it touches
stage 1: factor 12
  runs: in process
  input: bytes
  output: rows coreutils.factor {n, factors, line}
  lowering: opaque
…
actions:
  factor.compute (Read)
$ gvnix actions factor 12        # factor.compute (Read): stdin when no NUMBER is given
```

## 6. Planned

Every GNU option (`-h`/`--exponents`, `--help`, `--version`) is implemented, to any size.
Open, not scheduled: a faster factorisation core for very hard numbers — the ported rho is
correct but the debug build factors a hard 127-bit number in about a minute where GNU's GMP
needs milliseconds (spec card §7 pitfall 2 keeps the behaviour; G10 measures the gap).