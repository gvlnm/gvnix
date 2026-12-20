# `basenc` usage

`gvnix basenc` encodes and decodes in thirteen text encodings: GNU's eight, exactly as GNU
`basenc` 9.4 does, plus the binary-to-text encodings GNU lacks (Ascii85, RFC 1924 base85,
base58, base36, basE91 — gvnix extras, owner 2026-12-05). Its output is text rows (`line`,
`lineno`): encoded lines when encoding, the decoded text's lines when decoding. The options
every command shares (`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `basenc`.

## 1. As GNU `basenc`

Exactly one encoding option must be given; the last one wins:

```sh
$ printf 'Hello, World' | gvnix basenc --base64       # standard input (or FILE, or -)
SGVsbG8sIFdvcmxk
$ gvnix basenc --base32 hello.txt > hello.b32         # a FILE operand
$ gvnix basenc -d --base32 hello.b32                  # -d, --decode
Hello, World
```

The thirteen encodings, on the same 12 bytes (`hello.txt`: `Hello, World`):

```sh
$ gvnix basenc --base64    hello.txt                  # RFC 4648 §4, as base64
SGVsbG8sIFdvcmxk
$ gvnix basenc --base64url hello.txt                  # RFC 4648 §5: - and _ instead of + and /
SGVsbG8sIFdvcmxk
$ gvnix basenc --base32    hello.txt                  # RFC 4648 §6
JBSWY3DPFQQFO33SNRSA====
$ gvnix basenc --base32hex hello.txt                  # RFC 4648 §7
91IMOR3F5GG5ERRIDHI0====
$ gvnix basenc --base16    hello.txt                  # hex, upper case
48656C6C6F2C20576F726C64
$ gvnix basenc --base2msbf hello.txt                  # bits as 0/1, most significant bit first
0100100001100101011011000110110001101111001011000010000001010111011011110111
00100110110001100100
$ gvnix basenc --base2lsbf hello.txt                  # …least significant bit first
0001001010100110001101100011011011110110001101000000010011101010111101100100
11100011011000100110
$ gvnix basenc --z85       hello.txt                  # ZeroMQ Z85 (85 symbols, . to #)
nm=QNz.92jz/PV8
$ gvnix basenc --ascii85   hello.txt                  # gvnix extra: Adobe Ascii85, framed <~ ~>
<~87cURD_*#4DfTZ)~>
$ gvnix basenc --base85    hello.txt                  # gvnix extra: RFC 1924 base85
NM&qnZ!92JZ*pv8
$ gvnix basenc --base58    hello.txt                  # gvnix extra: Bitcoin alphabet, no 0OIl
2NEpo7TZsLBYdvo5V
$ gvnix basenc --base36    hello.txt                  # gvnix extra: 0-9a-z
2678lx5gwjgomuxbcdg
$ gvnix basenc --base91    hello.txt                  # gvnix extra: basE91
>OwJh>}AQ;r@@YG
```

`--base64url` differs from `--base64` only where the bytes map to `+` or `/`:

```sh
$ printf '\xfb\xef\xbf\xfe' | gvnix basenc --base64  # the bytes that map to + and /
+++//g==
$ printf '\xfb\xef\xbf\xfe' | gvnix basenc --base64url  # …and - and _ in base64url
---__g==
```

`-w`, `--wrap=COLS` wraps encoded lines (default 76, `0`: never, and then no final newline):

```sh
$ gvnix basenc --base64 -w 20 xx.txt                  # xx.txt: 60 × 'x'
eHh4eHh4eHh4eHh4eHh4
eHh4eHh4eHh4eHh4eHh4
eHh4eHh4eHh4eHh4eHh4
eHh4eHh4eHh4eHh4eHh4
$ gvnix basenc --base64 -w 0 xx.txt                   # one line, no newline at the end
eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4
```

`-i`, `--ignore-garbage` drops every character outside the alphabet before decoding.
Without it, GNU writes the decodable prefix, then reports and exits 1:

```sh
$ printf 'SGVsbG8s!!IFdvcmxk' > bad.b64
$ gvnix basenc -d --base64 bad.b64  # garbage in: the prefix, then a report, exit 1
Hello,basenc: invalid input
$ echo $?
1
$ gvnix basenc -di --base64 bad.b64  # -i drops the garbage first
Hello, World
```

Newlines are skipped inside every decoder's input; with `-i` everything else outside the
alphabet is too. `--base16` decodes upper case only, as GNU 9.4 does (lower case needs `-i`).

The extras follow the same rules, with two notes: `--z85` encodes only lengths that are a
multiple of 4 characters (anything else is `invalid input (length must be multiple of 4
characters)`), and `--base58`/`--base36` turn the whole input into one number, so both
directions are capped at 256 KiB of number (the conversion is quadratic; the decode side
counts the significant symbols before converting, so a large text never finishes either):

```sh
$ head -c 262145 /dev/zero | gvnix basenc --base58  # past the 256 KiB cap: refused
basenc: input too large for --base58 (limit 256 KiB)
```

Errors are GNU's (all exit 1):

```sh
$ gvnix basenc hello.txt  # no encoding option: refused
basenc: missing encoding type
Try 'basenc --help' for more information.
$ gvnix basenc --base64 a b  # at most one FILE operand
basenc: extra operand ‘b’
Try 'basenc --help' for more information.
$ gvnix basenc --base64 -w x hello.txt  # -w wants a number
basenc: invalid wrap size: ‘x’
$ gvnix basenc --base64 nope.txt  # a missing file: GNU's message
basenc: nope.txt: No such file or directory
$ gvnix basenc --base32 /tmp  # a directory: read error, exit 1
basenc: read error: Is a directory
```

Empty input encodes to nothing (no newline).

## 2. Fields

`gvnix help basenc --schema --base64` shows them (the schema needs one encoding option,
because `basenc` refuses a command line without one); every field can be used in `--sql`,
`--select`, routes and templates:

| Field | Type | |
|---|---|---|
| `line` | text, or bytes if not UTF-8 | one output line without its newline |
| `lineno` | u64 | 1-based line number |

Decoded binary that is not UTF-8 stays bytes; in JSON it is `{"$bytes": "<base64>"}`:

```sh
$ printf '\xff\xfe\n' | gvnix basenc --base16 | gvnix basenc --base16 -d --emit jsonl  # not UTF-8: bytes as {"$bytes"}
{"line":{"$bytes":"//4="},"lineno":1}
```

## 3. Filter and reformat

On encoded lines:

```sh
$ gvnix basenc --base64 -w 20 xx.txt --emit jsonl  # the encoded lines: line, lineno
{"line":"eHh4eHh4eHh4eHh4eHh4","lineno":1}
…
$ gvnix basenc --base64 -w 20 xx.txt --sql 'SELECT count(*) AS lines, sum(length(line)) AS chars'  # aggregates over them
4	80
$ gvnix basenc --base64 -w 20 xx.txt --sql 'WHERE lineno = 2'  # by line number
eHh4eHh4eHh4eHh4eHh4
$ gvnix basenc --base64 -w 20 xx.txt --emit 'fmt:{line:.10}…'  # fmt: first 10 chars of each line
eHh4eHh4eH…
…
$ printf 'hi' | gvnix basenc --base64 --emit csv  # csv: a header and one row
line,lineno
aGk=,1
```

On decoded text (`log.b32` holds `user=ann`, `ERROR boom`, `user=bob`, base32-encoded):

```sh
$ gvnix basenc -d --base32 log.b32 --sql "WHERE line LIKE 'ERROR%'"  # filter the decoded text
ERROR boom
$ gvnix basenc -d --base32 log.b32 --emit jsonl --select lineno,line  # named fields, one object per line
{"lineno":1,"line":"user=ann"}
{"lineno":2,"line":"ERROR boom"}
{"lineno":3,"line":"user=bob"}
$ gvnix basenc -d --base32 log.b32 --emit 'fmt:{lineno}: {line}'  # lineno in the layout
1: user=ann
2: ERROR boom
3: user=bob
```

## 4. Route lines and errors

```sh
$ gvnix basenc -d --base32 log.b32 --out_Err="line LIKE 'ERROR%'" --port Err=errors.txt  # ERROR lines go to errors.txt
user=ann
user=bob
$ cat errors.txt
ERROR boom
```

Error records (`applet`, `path`, `errno`, `code`, `message`) go to a port instead of
stderr; the exit status stays GNU's (1):

```sh
$ printf 'SGVsbG8s!!' > bad2.b64
$ gvnix basenc -d --base64 bad2.b64 --port 'err=file:err.jsonl?format=jsonl'  # the error record to a JSONL port
Hello,basenc: invalid input
$ cat err.jsonl
{"applet":"basenc","path":null,"errno":null,"code":null,"message":"invalid input","lineno":null}
$ gvnix basenc --base64 nope --err_Missing="errno = 'ENOENT'" --port 'Missing=file:missing.jsonl?format=jsonl'  # the missing file: an ENOENT record
$ cat missing.jsonl
{"applet":"basenc","path":"nope","errno":"ENOENT","code":2,"message":"nope: No such file or directory","lineno":null}
```

## 5. In pipelines

```sh
$ gvnix run 'basenc --base32 log.txt | basenc -d --base32'   # round trip
user=ann
ERROR boom
user=bob
$ gvnix run 'basenc --base64 hw.txt | basenc -d --base64'  # the same round trip, base64
Hello, World
$ gvnix run 'basenc --base32 log.txt | basenc -d --base32 | wc -l'  # the decoded lines counted
3
$ gvnix basenc --base64 hw.txt | head -c 12   # in a shell pipe: GNU text
SGVsbG8sIFdv
```

## 6. Look before running

```sh
$ gvnix explain 'basenc --base64 hw.txt | basenc -d --base64'  # both stages and their actions
stage 1: basenc --base64 hw.txt
  runs: in process
  input: bytes
  output: text (gvnix.text {line, lineno})
  lowering: opaque
stage 2: basenc -d --base64
  …
actions:
  basenc.read (Read) hw.txt
  basenc.read (Read)
$ gvnix actions basenc --base64 hw.txt    # basenc.read on hw.txt
```

## 7. Planned

Every in-scope flag — GNU's eight encodings, the five extras, `-d`, `-i`, `-w`, one `FILE`
operand — is implemented. Open, not scheduled: whether a bytes transform such as `basenc`
should expose something other than the text rows of its output (the same open question
`base64` carries), and lifting the 256 KiB cap on `--base58`/`--base36` (the conversion is
quadratic — 1 MiB would take about 7 s even on `num-bigint`, spec card §7.9 — so a higher
cap would need chunked big-number arithmetic, not a schedule).
