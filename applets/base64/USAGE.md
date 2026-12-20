# `base64` usage

`gvnix base64` encodes and decodes base64 exactly as GNU `base64` 9.4 does. Its output is
text rows (`line`, `lineno`): encoded lines when encoding, the decoded text's lines when
decoding. The options every command shares (`--sql`, `--emit`, routing, ports, `explain`)
are explained once in [../USAGE.md](../USAGE.md); this page shows them on `base64`.

## 1. As GNU `base64`

```sh
$ echo hello | gvnix base64                       # standard input (or FILE, or -)
aGVsbG8K
$ gvnix base64 hello.txt > hello.b64  # encode a file to hello.b64
$ gvnix base64 -d hello.b64                       # -d, --decode
hello world
$ echo aGVsbG8gd29ybGQK | gvnix base64 --decode  # --decode: the long name of -d
hello world
```

`-w`, `--wrap=COLS` wraps encoded lines (default 76, `0`: never, and then no final newline):

```sh
$ gvnix base64 -w 40 long.txt                     # long.txt: 120 × 'x'
eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4
eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4
eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4
eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4
gvnix base64 --wrap=0 long.txt                    # one line, no newline at the end
```

`-i`, `--ignore-garbage` drops every character outside the alphabet before decoding:

```sh
$ echo 'aGVs-bG8g-d29y-bGQK' | gvnix base64 -d   # the valid prefix is written, then exit 1
helbase64: invalid input
$ echo 'aGVs-bG8g-d29y-bGQK' | gvnix base64 -di  # -i drops the dashes first
hello world
$ echo 'aGVs bG8g d29y bGQK' | gvnix base64 --decode --ignore-garbage  # -i drops other garbage too
hello world
```

Errors are GNU's (all exit 1):

```sh
$ gvnix base64 nope.txt  # a missing file: GNU's message
base64: nope.txt: No such file or directory
$ gvnix base64 -w x hello.txt  # -w wants a number
base64: invalid wrap size: ‘x’
$ gvnix base64 a b  # at most one FILE operand
base64: extra operand ‘b’
Try 'base64 --help' for more information.
```

Empty input encodes to nothing (no newline).

## 2. Fields

`base64` has the text schema over its own output (`gvnix help base64 --schema`):

| Field | Type | |
|---|---|---|
| `line` | text, or bytes if not UTF-8 | one output line without its newline |
| `lineno` | u64 | 1-based line number |

Decoded binary that is not UTF-8 stays bytes; in JSON it is `{"$bytes": "<base64>"}`:

```sh
$ printf '\xff\xfe\n' | gvnix base64 | gvnix base64 -d --emit jsonl  # not UTF-8: bytes as {"$bytes"}
{"line":{"$bytes":"//4="},"lineno":1}
```

## 3. Filter and reformat

On encoded lines:

```sh
$ gvnix base64 -w 40 long.txt --emit jsonl  # the encoded lines: line, lineno
{"line":"eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4","lineno":1}
…
$ gvnix base64 -w 40 long.txt --sql 'SELECT count(*) AS lines, sum(length(line)) AS chars'  # aggregates over them
4	160
$ gvnix base64 -w 40 long.txt --sql 'WHERE lineno = 2'  # by line number
eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4eHh4
$ gvnix base64 -w 40 long.txt --emit 'fmt:{line:.10}…'  # fmt: first 10 chars of each line
eHh4eHh4eH…
…
$ printf 'hi' | gvnix base64 --emit csv  # csv: a header and one row
line,lineno
aGk=,1
```

On decoded text (`log.b64` holds `user=ann`, `ERROR boom`, `user=bob`, encoded):

```sh
$ gvnix base64 -d log.b64 --sql "WHERE line LIKE 'ERROR%'"  # filter the decoded text
ERROR boom
$ gvnix base64 -d log.b64 --emit jsonl --select lineno,line  # named fields, one object per line
{"lineno":1,"line":"user=ann"}
{"lineno":2,"line":"ERROR boom"}
{"lineno":3,"line":"user=bob"}
$ gvnix base64 -d log.b64 --emit 'fmt:{lineno}: {line}'  # lineno in the layout
1: user=ann
2: ERROR boom
3: user=bob
```

## 4. Route lines and errors

```sh
$ gvnix base64 -d log.b64 --out_Err="line LIKE 'ERROR%'" --port Err=errors.txt  # ERROR lines go to errors.txt
user=ann
user=bob
$ cat errors.txt
ERROR boom
```

Error records (`applet`, `path`, `errno`, `code`, `message`) go to a port instead of
stderr; the exit status stays GNU's (1):

```sh
$ gvnix base64 nope --err_Missing="errno = 'ENOENT'" --port 'Missing=file:missing.jsonl?format=jsonl'  # the missing file: an ENOENT record
$ cat missing.jsonl
{"applet":"base64","path":"nope","errno":"ENOENT","code":2,"message":"nope: No such file or directory","lineno":null}
$ printf 'aGVsbG8K!!!' | gvnix base64 -d --port 'err=file:err.jsonl?format=jsonl'  # garbage: the prefix, then a record
hello
$ cat err.jsonl
{"applet":"base64","path":null,"errno":null,"code":null,"message":"invalid input","lineno":null}
```

## 5. In pipelines

```sh
$ gvnix run 'base64 log.txt | base64 -d'           # round trip
user=ann
ERROR boom
user=bob
$ gvnix run 'base64 -d log.b64 | wc -l'  # the decoded lines counted
3
$ gvnix run 'cat log.txt | base64 -w 8 | head -n 2'  # the wrapped encoded lines, from stdin
dXNlcj1h
bm4KRVJS
$ gvnix run 'base64 -d log.b64 | cut -d= -f2 --sql "WHERE line NOT LIKE '"'"'ERROR%'"'"'"'  # text after the pipe, filtered
ann
bob
```

## 6. Look before running

```sh
$ gvnix explain 'base64 -d log.b64 | wc -l'  # both stages and their actions
stage 1: base64 -d log.b64
  runs: in process
  input: bytes
  output: text (gvnix.text {line, lineno})
  lowering: opaque
stage 2: wc -l
  …
actions:
  base64.read (Read) log.b64
  wc.read (Read)
gvnix actions base64 -d log.b64           # base64.read on log.b64
```

## 7. Planned

Every GNU `base64` option is in scope and implemented. Open, not scheduled (NOTES.md, open
question 2): whether a bytes transform such as `base64` should expose something other than
the text rows of its output (one row per whole output, or a `bytes` field).
