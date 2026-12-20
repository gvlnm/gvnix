# `base32` usage

`gvnix base32` encodes and decodes base32 exactly as GNU `base32` 9.4 does. Its output is
text rows (`line`, `lineno`): encoded lines when encoding, the decoded text's lines when
decoding. The options every command shares (`--sql`, `--emit`, routing, ports, `explain`)
are explained once in [../USAGE.md](../USAGE.md); this page shows them on `base32`.

## 1. As GNU `base32`

```sh
$ echo hello | gvnix base32                       # standard input (or FILE, or -)
NBSWY3DPEB3W64TMMQFA====
$ gvnix base32 hello.txt > hello.b32  # encode a file to hello.b32
$ gvnix base32 -d hello.b32                       # -d, --decode
hello
$ echo NBSWY3DPEB3W64TMMQFA==== | gvnix base32 --decode  # --decode: the long name of -d
hello
```

`-w`, `--wrap=COLS` wraps encoded lines (default 76, `0`: never, and then no final newline):

```sh
$ gvnix base32 -w 40 long.txt                     # long.txt: 120 × 'x'
PB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DY
PB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DY
PB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DY
PB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DY
PB4HQ6DYPB4HQ6DYPB4HQ6DY
gvnix base32 --wrap=0 long.txt                    # one line, no newline at the end
```

The alphabet has no lowercase, and decoding accepts only canonical padding — both GNU's
rules (NOTES.md 2):

```sh
$ echo mfrgg=== | gvnix base32 -d  # no lowercase in the alphabet: invalid input
base32: invalid input
$ echo MFRGG=== | gvnix base32 -d  # upper case decodes to abc
abc
$ echo MFRG | gvnix base32 -d                     # a partial group writes nothing
base32: invalid input
```

`-i`, `--ignore-garbage` drops every character outside the alphabet before decoding:

```sh
$ echo 'MFRG G===' | gvnix base32 -d              # the valid prefix is written, then exit 1
abbase32: invalid input
$ echo 'MFRG G===' | gvnix base32 -di  # -i drops the space first
abc
$ printf 'MFRG\x01G===' | gvnix base32 --decode --ignore-garbage  # -i drops other garbage too
abc
```

Errors are GNU's (all exit 1):

```sh
$ gvnix base32 nope.txt  # a missing file: GNU's message
base32: nope.txt: No such file or directory
$ gvnix base32 -w x hello.txt  # -w wants a number
base32: invalid wrap size: ‘x’
$ gvnix base32 a b  # at most one FILE operand
base32: extra operand ‘b’
Try 'base32 --help' for more information.
```

Empty input encodes to nothing (no newline).

## 2. Fields

`base32` has the text schema over its own output (`gvnix help base32 --schema`):

| Field | Type | |
|---|---|---|
| `line` | text, or bytes if not UTF-8 | one output line without its newline |
| `lineno` | u64 | 1-based line number |

Decoded binary that is not UTF-8 stays bytes; in JSON it is `{"$bytes": "<base64>"}`:

```sh
$ printf '\xff\xfe\n' | gvnix base32 | gvnix base32 -d --emit jsonl  # not UTF-8: bytes as {"$bytes"}
{"line":{"$bytes":"//4="},"lineno":1}
```

## 3. Filter and reformat

On encoded lines:

```sh
$ gvnix base32 -w 40 long.txt --emit jsonl  # the encoded lines: line, lineno
{"line":"PB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DY","lineno":1}
…
$ gvnix base32 -w 40 long.txt --sql 'SELECT count(*) AS lines, sum(length(line)) AS chars'  # aggregates over them
5	192
$ gvnix base32 -w 40 long.txt --sql 'WHERE lineno = 2'  # by line number
PB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DYPB4HQ6DY
$ gvnix base32 -w 40 long.txt --emit 'fmt:{line:.10}…'  # fmt: first 10 chars of each line
PB4HQ6DYPB…
…
$ printf 'hi' | gvnix base32 --emit csv  # csv: a header and one row
line,lineno
NBUQ====,1
```

On decoded text (`log.b32` holds `user=ann`, `ERROR boom`, `user=bob`, encoded):

```sh
$ gvnix base32 -d log.b32 --sql "WHERE line LIKE 'ERROR%'"  # filter the decoded text
ERROR boom
$ gvnix base32 -d log.b32 --emit jsonl --select lineno,line  # named fields, one object per line
{"lineno":1,"line":"user=ann"}
{"lineno":2,"line":"ERROR boom"}
{"lineno":3,"line":"user=bob"}
$ gvnix base32 -d log.b32 --emit 'fmt:{lineno}: {line}'  # lineno in the layout
1: user=ann
2: ERROR boom
3: user=bob
```

## 4. Route lines and errors

```sh
$ gvnix base32 -d log.b32 --out_Err="line LIKE 'ERROR%'" --port Err=errors.txt  # ERROR lines go to errors.txt
user=ann
user=bob
$ cat errors.txt
ERROR boom
```

Error records (`applet`, `path`, `errno`, `code`, `message`) go to a port instead of
stderr; the exit status stays GNU's (1):

```sh
$ gvnix base32 nope --err_Missing="errno = 'ENOENT'" --port 'Missing=file:missing.jsonl?format=jsonl'  # the missing file: an ENOENT record
$ cat missing.jsonl
{"applet":"base32","path":"nope","errno":"ENOENT","code":2,"message":"nope: No such file or directory","lineno":null}
$ printf 'MFRGG===MFRG' | gvnix base32 -d --port 'err=file:err.jsonl?format=jsonl'  # a partial group: prefix, then a record
abc
$ cat err.jsonl
{"applet":"base32","path":null,"errno":null,"code":null,"message":"invalid input","lineno":null}
```

## 5. In pipelines

```sh
$ gvnix run 'base32 log.txt | base32 -d'           # round trip
user=ann
ERROR boom
user=bob
$ gvnix run 'base32 -d log.b32 | wc -l'  # the decoded lines counted
3
$ gvnix run 'cat log.txt | base32 -w 8 | head -n 2'  # the wrapped encoded lines, from stdin
OVZWK4R5
MFXG4CSF
$ gvnix run 'base32 -d log.b32 | cut -d= -f2 --sql "WHERE line NOT LIKE '"'"'ERROR%'"'"'"'  # text after the pipe, filtered
ann
bob
```

## 6. Look before running

```sh
$ gvnix explain 'base32 -d log.b32 | wc -l'  # both stages and their actions
stage 1: base32 -d log.b32
  runs: in process
  input: bytes
  output: text (gvnix.text {line, lineno})
  lowering: opaque
stage 2: wc -l
  …
actions:
  base32.read (Read) log.b32
  wc.read (Read)
gvnix actions base32 -d log.b32           # base32.read on log.b32
```

## 7. Planned

Every GNU `base32` option is in scope and implemented. Open, not scheduled (NOTES.md, open
question 2): whether a bytes transform such as `base32` should expose something other than
the text rows of its output (one row per whole output, or a `bytes` field).