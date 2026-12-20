# `seq` usage

`gvnix seq` prints a sequence of numbers exactly as GNU `seq` 9.4 does, and gives every
number typed fields you can filter, aggregate, route and reformat. The options every
command shares (`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `seq`.

## 1. As GNU `seq`

```sh
gvnix seq 3                      # 1 2 3 (one per line)
gvnix seq 3 7                    # FIRST LAST: 3 4 5 6 7
gvnix seq 1 2 9                  # FIRST INCREMENT LAST: 1 3 5 7 9
gvnix seq 5 -1 1                 # counting down: 5 4 3 2 1
gvnix seq 1 0.5 3                # 1.0 1.5 2.0 2.5 3.0 (precision of the most precise operand)
gvnix seq 1e3 1e3                # exponents: 1000
gvnix seq 0x10 0x12              # hexadecimal: 16 17 18
gvnix seq 18446744073709551615 18446744073709551617   # integers stay exact past 2^64
gvnix seq 5 1                    # nothing, exit 0
gvnix seq 1 inf | head -n 3      # endless; stops when the reader goes away
```

`-w`, `--equal-width` pads with leading zeros to the width of the two ends:

```sh
$ gvnix seq -w 8 11              # -w: zero-pad to the widest number
08
09
10
11
$ gvnix seq -w -3 2              # -3 -2 -1 00 01 02
```

`-s`, `--separator=STRING` goes **between** numbers; one newline ends the output:

```sh
$ gvnix seq -s, 1 5  # -s: this text goes between the numbers
1,2,3,4,5
$ gvnix seq -s ' + ' 1 4  # a separator of any length
1 + 2 + 3 + 4
$ gvnix seq --equal-width --separator=: 1 10  # the long option names
01:02:03:04:05:06:07:08:09:10
```

`-f`, `--format=FORMAT` is a printf-style floating-point format (`%f %e %g %a`, upper-case
too, with flags, width and precision) with text around it:

```sh
$ gvnix seq -f '%.3f' 1 3  # -f: a printf float format per number
1.000
2.000
3.000
$ gvnix seq -f 'img%03g.png' 1 3  # -f with text around it: a file name each
img001.png
img002.png
img003.png
$ gvnix seq -f '%e' 1 3           # 1.000000e+00 2.000000e+00 3.000000e+00
$ gvnix seq --format='%.1f' 1 3   # 1.0 2.0 3.0
```

Errors are GNU's: `seq 1 0 5` is `seq: invalid Zero increment value: ‘0’` (exit 1), and an
integer directive such as `-f '%x'` is `seq: format ‘%x’ has unknown %x directive`. Options
go before the operands (as in GNU: `seq 2 5 -s x` is `extra operand ‘x’`).

## 2. Fields

`gvnix help seq --schema <ARGS>` shows the fields for the arguments you are going to run.
Both are always present; what the arguments decide is the **type** of `n`, which is always
the type of the values in the rows:

```sh
$ gvnix help seq --schema 3 | grep ' n '      # every operand is an integer, and so is the range
  n                I64        Free      linux,macos,windows,other-unix the number (I64 when every operand is an integer)
$ gvnix help seq --schema 1 0.5 2 | grep ' n '    # a decimal operand: real
  n                F64        Free      linux,macos,windows,other-unix the number (I64 when every operand is an integer)
$ gvnix help seq --schema 1 inf | grep ' n '      # endless: nothing bounds the range, so real
  n                F64        Free      linux,macos,windows,other-unix the number (I64 when every operand is an integer)
```

| Field | Type | |
|---|---|---|
| `n` | integer or real | the value. An integer when every operand is spelled as an integer **and** the range the sequence prints stays inside `i64`; a real otherwise: a decimal operand (`seq 1 0.5 2`), an endless sequence (`seq 1 inf`), or a range crossing `i64::MAX` (`seq 9223372036854775806 9223372036854775808`) |
| `line` | text | the printed text, after `-f` and `-w`, without the separator |

`-f`, `-w` and `-s` change `line` and never `n` — `seq -f '%.1f' 3 --emit jsonl` prints
`{"n":1,"line":"1.0"}`. The announced type and the values are decided by one function, so
they never disagree: `/` and `%` are integer operations when the rows carry integers and
real operations when they carry reals:

```sh
$ gvnix seq 3 --sql "SELECT n / 2, n % 2"  # n is exact: / and % are integer ops
0	1
1	0
1	1
$ gvnix seq 0.5 1.5 --sql "SELECT n / 2"  # a decimal operand: n is real
0.25
0.75
$ gvnix seq 3 --sql "WHERE n = 'x'"            # the message names the column's type
seq: --sql "WHERE n = 'x'": column 7: cannot compare n (integer) with 'x' (text) (use CAST('x' AS INTEGER))
```

What stays exact is the text: `line` carries the full digits of a big integer even where `n`
is a real (`seq 18446744073709551615 18446744073709551617 --emit jsonl` prints
`{"n":1.8446744073709552e19,"line":"18446744073709551615"}`), and filtering on `line` is
how you select by the printed form — see §3.

## 3. Filter and aggregate

A `WHERE`, `ORDER BY` or `LIMIT` keeps `seq`'s own text, separator and padding included:

```sh
$ gvnix seq 20 --sql "WHERE n % 3 = 0"          # 3 6 9 12 15 18
$ gvnix seq -s, 10 --sql "WHERE n % 2 = 0"  # the separator stays: 2,4,6,8,10
2,4,6,8,10
$ gvnix seq -s " " 1 100 --sql "WHERE n % 15 = 0"  # the kept text: 15 … 90
15 30 45 60 75 90
$ gvnix seq -w 1 100 --sql "WHERE n > 97"  # WHERE sees the number: 098 099 100
098
099
100
$ gvnix seq -w 8 10 --sql "WHERE line = '09'"   # match the padded text
09
$ gvnix seq 10 --sql "ORDER BY n DESC LIMIT 3"  # 10 9 8
$ gvnix seq 10 --sql "WHERE n > 3" --sql "LIMIT 2"   # 4 5: each --sql runs on the last result
$ gvnix seq 1 inf --sql "WHERE n % 1000 = 0 LIMIT 3" # 1000 2000 3000, then stops
$ gvnix seq 0 0.1 1 --sql "WHERE n > 0.75"      # 0.8 0.9 1.0
$ gvnix seq -f "file-%02g.txt" 1 12 --sql "WHERE n % 4 = 0" --select line  # --select: the printed text
file-04.txt
file-08.txt
file-12.txt
```

Primes up to 60 (trial division by 2, 3, 5 and 7, which is enough below 121):

```sh
$ gvnix seq -s " " 2 60 --sql "WHERE n IN (2,3,5,7) OR (n % 2 <> 0 AND n % 3 <> 0 AND n % 5 <> 0 AND n % 7 <> 0)"  # the primes up to 60
2 3 5 7 11 13 17 19 23 29 31 37 41 43 47 53 59
```

Projections and aggregates print tab-separated columns:

```sh
$ gvnix seq 100 --sql "SELECT sum(n) AS total, avg(n) AS mean, count(*) AS rows"  # aggregates: 5050, 50.5, 100
5050	50.5	100
$ gvnix seq 10 --sql "SELECT n, n*n AS sq, n*n*n AS cube WHERE n > 7"  # computed columns per row
8	64	512
9	81	729
10	100	1000
$ gvnix seq 10 --sql "SELECT n % 3 AS r, count(*) AS c, sum(n) AS s GROUP BY n % 3 ORDER BY r"  # GROUP BY: count and sum per remainder
0	3	18
1	4	22
2	3	15
$ gvnix seq 1000 --sql "SELECT count(*) AS n7 WHERE n % 7 = 0"  # 142 multiples of 7 in 1..1000
142
$ gvnix seq 1 0.5 2 --sql "SELECT n, n * n AS sq"  # real rows: sq of 1.0, 1.5, 2.0
1.0	1.0
1.5	2.25
2.0	4.0
$ gvnix seq -s " " 10 --sql @odd        # .gvnix/filters/odd.sql holds: WHERE n % 2 = 1
1 3 5 7 9
```

A misspelt field is found before anything runs:
`seq: --sql 'WHERE nn > 1': column 7: unknown field 'nn' (fields: n, line)` (exit 1).

## 4. Other formats

```sh
$ gvnix seq 3 --emit jsonl  # --emit jsonl: one object per number
{"n":1,"line":"1"}
{"n":2,"line":"2"}
{"n":3,"line":"3"}
$ gvnix seq 1 0.5 2 --emit jsonl --select n  # --select: only the n field
{"n":1.0}
{"n":1.5}
{"n":2.0}
$ gvnix seq 3 --emit csv              # n,line / 1,1 / 2,2 / 3,3   (tsv: tab-separated)
$ gvnix seq 3 --emit 'fmt:{n:>4} -> {n:05}'  # fmt: your own layout per record
   1 -> 00001
   2 -> 00002
   3 -> 00003
$ gvnix seq 0 1024 4096 --emit 'fmt:{n|human:>6} {n|si}'  # {n|human}, {n|si}: 1.0K, 1.1k
     0 0
  1.0K 1.1k
  2.0K 2.1k
  3.0K 3.1k
  4.0K 4.1k
$ gvnix seq 3 --emit 'fmt:{{"id": {n}, "name": {line|json}}}'  # {{ }} is a literal brace
{"id": 1, "name": "1"}
{"id": 2, "name": "2"}
{"id": 3, "name": "3"}
$ gvnix seq 10 --sql 'SELECT n, n * 1.5 AS x WHERE n > 8' --emit 'fmt:{n:>3} {x:.1}'  # SQL columns in a fmt layout
  9 13.5
 10 15.0
$ gvnix seq 1 5 --emit msgpack | gvnix from msgpack --sql "WHERE n > 3" --emit jsonl  # msgpack between commands, filter, JSONL out
{"n":4,"line":"4"}
{"n":5,"line":"5"}
```

(`-s` does not apply to `--emit` formats: they write one record per number.)

## 5. Route numbers to ports

```sh
$ gvnix seq 10 --out_Big='n > 7' --port Big=big.txt --out_Even='n % 2 = 0' --port Even=even.txt  # each match goes to its port
1
3
5
7
$ cat big.txt even.txt          # first match wins: 8 9 10, then 2 4 6
```

A port gets `seq`'s text, with its separator; FizzBuzz in one pass, the multiples of 15
discarded:

```sh
$ gvnix seq -s " " 20 --out_Fizz='n % 15 = 0' --port Fizz=null: \
    --out_Three='n % 3 = 0' --port Three=three.txt --out_Five='n % 5 = 0' --port Five=five.txt  # FizzBuzz in one pass; null: discards
1 2 4 7 8 11 13 14 16 17 19
$ cat three.txt five.txt
3 6 9 12 18
5 10 20
```

The same rules kept in a file (`.gvnix/routes/fizz.yml`):

```yaml
version: 1
rules:
  - {out: FizzBuzz, when: "n % 15 = 0"}
  - {out: Fizz, when: "n % 3 = 0"}
  - {out: Buzz, when: "n % 5 = 0"}
ports:
  FizzBuzz: fizzbuzz.txt
  Fizz: fizz.txt
  Buzz: buzz.txt
```

```sh
$ gvnix seq -s " " 30 --routes @fizz  # the same rules kept in .gvnix/routes/fizz.yml
1 2 4 7 8 11 13 14 16 17 19 22 23 26 28 29
$ cat fizzbuzz.txt fizz.txt buzz.txt
15 30
3 6 9 12 18 21 24 27
5 10 20 25
```

More port shapes:

```sh
gvnix seq 6 --out_Odd='n % 2 = 1' --port Odd=fd:3 3>odd.txt          # stdout 2 4 6, odd.txt 1 3 5
gvnix seq 5 --out_All+=TRUE --port 'All=file:all.jsonl?format=jsonl'  # text on stdout, a JSONL copy
gvnix seq 4 --port 'out=file:nums.csv?format=csv'                     # stdout itself, as CSV
gvnix seq 5 --out_Big='n > 3' --port 'Big=file:big.txt?append=true'   # append 4 5 on every run
```

A rule without a port is refused before anything runs:
`seq: --out_X: no --port X=URI binding (rows are never dropped silently)` (exit 2).

## 6. In pipelines

```sh
$ gvnix run 'seq 100 | wc -l'  # gvnix run: a whole pipeline
100
$ gvnix run 'seq 1 inf | head -n 3'                      # 1 2 3; seq stops when head is done
$ gvnix run 'seq 10 --sql "WHERE n % 2 = 0" | tail -n 2' # 8 10
$ gvnix run 'seq 5 | cut -f n'                           # cut reads seq's field by name
$ gvnix run 'seq 3 | tee copy.txt | wc -l'               # 3, and copy.txt holds 1 2 3
$ gvnix run 'seq 10 > ten.txt'  # > writes the numbers to ten.txt
```

The next stage sees `n` only if it reads rows by field (`cut -f`); a text tool such as
`head` or `nl` sees `line`/`lineno`.

## 7. `seq` and `gvnix sql` with `range()`

`gvnix sql` generates numbers without `seq`: `range(start, stop[, step])` excludes `stop`,
`generate_series(start, stop)` includes it, and the field is `value`:

```sh
$ gvnix sql "SELECT sum(value) AS total FROM generate_series(1, 100)"   # = seq 100 --sql "SELECT sum(n) AS total"
5050
$ gvnix sql "SELECT value FROM range(10, 0, -3)"                         # = seq 10 -3 1
10
7
4
1
$ gvnix sql "SELECT value AS n FROM range(1, 4)" --emit 'fmt:item {n:03}'   # = seq -f 'item %03g' 3
item 001
item 002
item 003
$ gvnix run 'sql "SELECT value FROM range(0, 10) ORDER BY value DESC" | head -n 3'   # 9 8 7
```

Random values work in `seq`'s `--sql` too, and `--seed` (or `GVNIX_SEED`) makes them repeat;
the same seed gives the same values in both:

```sh
$ gvnix seq 5 --sql "SELECT n, random_int(1, 6) AS die" --seed 42  # --seed: the dice repeat
1	5
2	1
3	2
4	3
5	1
$ gvnix sql "SELECT random_int(1, 6) AS die FROM range(0, 5)" --seed 42    # 5 1 2 3 1
$ GVNIX_SEED=7 gvnix seq 3 --sql "SELECT n, round(random() * 100) AS pct"  # GVNIX_SEED works like --seed
1	39.0
2	2.0
3	90.0
```

Use `seq` when you want GNU's formatting (`-f`, `-w`, `-s`, decimals, exact big integers);
use `range()` for plain integer rows inside a query.

## 8. Look before running

```sh
$ gvnix explain 'seq 100 --sql "WHERE n % 7 = 0" | wc -l'  # the stages, the IO and the --sql plan
stage 1: seq 100 --sql 'WHERE n % 7 = 0'
  runs: in process
  input: bytes
  output: rows coreutils.seq {n, line}
  lowering: opaque
  + query: --sql 'WHERE n % 7 = 0'
    plan: Applet > Filter
    output: coreutils.seq {n, line} as the applet's text
stage 2: wc -l
  …
actions:
  seq.generate (Read)
  wc.read (Read)
gvnix seq 10 --out_Big='n > 7' --port Big=big.txt --explain   # shows the route and port.write on big.txt
gvnix seq 1000000 --dry-run --stats                            # authorized, not run
gvnix actions seq 10                                           # seq.generate, no resources
```

## 9. Planned

- `FROM` a command with `JOIN` in the full `gvnix sql` (M6), so a sequence can be joined with
  other rows.
- `shuf -i 1-16000 -n 100 --sql …` (M5) for random samples from a range.
