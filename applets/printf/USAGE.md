# `printf` usage

`gvnix printf` formats its arguments exactly as GNU `printf` 9.4 does. Its output is text
rows (`line`, `lineno`) that you can filter, reformat and route. The options every command
shares (`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `printf`.

**`printf` takes every argument literally.** `gvnix printf '%s\n' --sql` prints `--sql`.
gvnix options go after the marker `--gvnix` ([../USAGE.md §10](../USAGE.md#10-when-a-gvnix-option-name-clashes)):

```sh
gvnix printf '%s=%d\n' a 1 b 2 --gvnix --emit jsonl     # {"line":"a=1"} {"line":"b=2"}
```

## 1. As GNU `printf`

`printf FORMAT [ARGUMENT]...`; the format is reused until every argument is consumed, and
nothing is added at the end (no newline unless the format has one).

```sh
$ gvnix printf '%s is %d years\n' Ann 42 Bob 7  # the format reuses for each argument
Ann is 42 years
Bob is 7 years
$ gvnix printf '%s,%s\n' a b c                 # a missing argument is '' or 0
a,b
c,
```

**Integers** `%d %i %u %o %x %X`; an argument may be decimal, `0x` hex, `0` octal, or `'c`
(the character's code):

```sh
$ gvnix printf '%x %X %o %#x %#o\n' 255 255 8 255 8  # hex, octal; # adds 0x / 0 prefix
ff FF 10 0xff 010
$ gvnix printf '%u %i\n' 0x1F 010  # arguments: 0x hex, a leading 0 is octal
31 8
$ gvnix printf '%d\n' "'A" '"z'  # 'c as an argument: the character's code
65
122
```

**Floating point** `%f %F %e %E %g %G %a %A` (x87 long double, like GNU):

```sh
$ gvnix printf '%.2f %e %E %g %G\n' 3.14159 1234.5 1234.5 0.0001 1e20  # the float formats: f e E g G
3.14 1.234500e+03 1.234500E+03 0.0001 1E+20
$ gvnix printf '%a %A %F\n' 3 1.5 2.5  # a/A: hexadecimal floats; F like f
0xcp-2 0XCP-3 2.500000
```

**Flags, width, precision, `*`** (`-` left, `+` sign, space, `#` alternate form, `0` zero
pad):

```sh
$ gvnix printf '%5s|%-5s|%05d|%+d|% d\n' ab cd 42 3 4  # width, left, zero-pad, + and space signs
   ab|cd   |00042|+3| 4
$ gvnix printf '%*d|%-*d|%.*f\n' 6 42 4 7 2 3.14159  # * takes width and precision from arguments
    42|7   |3.14
$ gvnix printf '%10.3s|\n' abcdef  # .3 truncates the string to 3 chars
       abc|
```

**Characters and strings** `%c %s`, `%b` (escapes in the argument), `%q` (shell-quoted),
`%%`:

```sh
$ gvnix printf '%c%c%c\n' hello world x  # %c: the first character of each argument
hwx
$ gvnix printf '%b\n' 'tab\there' 'stop\cnever'     # \c in %b ends all output
tab	here
stop
$ gvnix printf '%b\n' '\0101\x42'  # %b reads the escapes in the argument
AB
$ gvnix printf '%q\n' "it's" 'a b' '$HOME'  # %q: quoted so a shell reads it back
"it's"
'a b'
'$HOME'
$ gvnix printf '100%%\n'  # %% prints one percent sign
100%
```

**Escapes in the format**: `\n \t \\ \a \b \f \r \v \"`, `\NNN` (octal), `\xHH`, `\uHHHH`,
`\UHHHHHHHH`:

```sh
$ gvnix printf 'A\tB\\C\101\x42é\U0001F600\n'  # escapes in the format: \t \\ \101 \x42 \U…
A	B\CABé😀
```

Errors are GNU's: a bad number warns, prints 0 and carries on, then exits 1; `%n` is
refused (as in GNU):

```sh
$ gvnix printf '%d\n' x 5  # a bad number: warn, print 0, exit 1
printf: ‘x’: expected a numeric value
0
5
$ gvnix printf '%n'  # %n is refused, as GNU refuses it
printf: %n: invalid conversion specification
```

`--help` and `--version` are options only as the sole argument; `--` before the format is
skipped (`gvnix printf -- '-%s-\n' x` prints `-x-`).

## 2. Fields

`printf` has the text schema (`gvnix help printf --schema FORMAT ARGS…`):

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | one output line without its newline |
| `lineno` | u64 | 1-based line number; computed when a query or template names it |

Rows are the lines of the *output*, not the arguments: `gvnix printf 'x%s' a b --gvnix --emit
jsonl` is one row, `{"line":"xaxb"}`.

## 3. Filter and reformat (after `--gvnix`)

```sh
$ gvnix printf '%s=%d\n' a 1 b 2 c 3 --gvnix --sql "WHERE line LIKE 'b%'"  # --sql filters the output lines
b=2
$ gvnix printf '%s\n' z a m --gvnix --sql 'ORDER BY line DESC'  # ORDER BY reorders them
z
m
a
$ gvnix printf '%s %5.1f\n' cpu 93.25 mem 41.5 disk 88 --gvnix --sql "SELECT line WHERE regexp_like(line, '(9|8)[0-9]\.')"  # regexp_like picks lines by pattern
cpu  93.2
disk  88.0
$ gvnix printf '%s\n' z a m --gvnix --sql 'SELECT lineno, line'  # SELECT with lineno: the line's number
1	z
2	a
3	m
$ gvnix printf '%s=%d\n' a 1 b 2 c 3 --gvnix --emit jsonl  # --emit jsonl: one object per line
{"line":"a=1"}
{"line":"b=2"}
{"line":"c=3"}
$ gvnix printf '%s,%s\n' ann 30 bob 25 --gvnix --emit csv      # one column: line
line
"ann,30"
"bob,25"
$ gvnix printf '%s\n' a --gvnix --select line,lineno --emit tsv  # --select names the fields; tsv separates
line	lineno
a	1
$ gvnix printf '%s\n' alpha beta --gvnix --emit 'fmt:{lineno:>3}: {line|upper}'  # fmt: a layout per line
  1: ALPHA
  2: BETA
```

A query mistake is found before anything runs:
`printf: --sql 'x': column 1: unknown field 'x' (fields: line, lineno)` (exit 1).

## 4. Route lines

```sh
$ gvnix printf 'ok %d\nFAIL %d\n' 1 2 3 4 --gvnix --out_Fail="line LIKE 'FAIL%'" --port Fail=fail.txt  # matching lines go to fail.txt
ok 1
ok 3
$ cat fail.txt
FAIL 2
FAIL 4
gvnix printf '%s\n' a b --gvnix --out_All+=TRUE --port 'All=file:copy.jsonl?format=jsonl'  # a JSONL copy of every line
gvnix printf '%s\n' a b --gvnix --port 'out=file:out.csv?format=csv'  # the out port: stdout's text as CSV
```

## 5. In pipelines

```sh
$ gvnix run "printf '%s\n' 3 1 2 | wc -l"  # gvnix run: pipes work as in a shell
3
$ gvnix run "printf '%s\n' b a c --gvnix --sql 'ORDER BY line' | nl"  # the sorted lines, numbered by nl
     1	a
     2	b
     3	c
```

## 6. Look before running

```sh
$ gvnix explain "printf '%s\n' a b --gvnix --sql 'WHERE line = \"a\"'"  # the stage's IO and the query's plan
stage 1: printf '%s\n' a b --gvnix --sql 'WHERE line = "a"'
  runs: in process
  input: bytes
  output: rows gvnix.text {line}
  lowering: opaque
  + query: --sql 'WHERE line = "a"'
    plan: Applet > Filter
    output: gvnix.text {line, lineno} as the applet's text
actions:
  printf.print (Read)
gvnix actions printf '%s\n' a            # printf.print, no resources: arguments are data, never paths
```

## 7. Limits of the marker

- A lone `--gvnix` argument is always the marker, so `printf` cannot take the word `--gvnix`
  as an argument (GNU can). Spell it with an escape: `gvnix printf '\x2d-gvnix\n'`.
- After the marker only gvnix options are allowed.

## 8. Planned

Nothing beyond what is above: every GNU `printf` directive is in scope and implemented.
`%n` and positional arguments (`%1$s`) stay refused, as GNU refuses them (spec card §3).
