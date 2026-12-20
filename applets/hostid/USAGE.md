# `hostid` usage

`gvnix hostid` prints the host's numeric identifier as eight lower-case hexadecimal digits,
exactly as GNU `hostid` 9.4 does, and gives it as one row (`gvnix.text@1`: the identifier as
`line`). The options every command shares (`--sql`, `--select`, `--emit`, routing, ports,
`explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows them on
`hostid`.

The examples print `007f0101`, which is the number of the core's test hook, not this
machine's. Set it first to reproduce them; with it unset you see your own identifier:

```sh
export GVNIX_TEST_HOSTID=7f0101   # 127.0.1.1's identifier, as gethostid computes it
```

## 1. As GNU `hostid`

```sh
$ gvnix hostid                    # the host's numeric identifier, `%08x`
007f0101
$ gvnix hostid --help             # print the help and exit 0
$ gvnix hostid --version          # print the version and exit 0
```

The number is glibc's `gethostid`: `/etc/hostid` if it exists, else the host name's IPv4
address with its 16-bit halves swapped, else 0. There are no options to choose anything else
and no short options: `hostid x` is `extra operand ‘x’` and `hostid -h` is
`invalid option -- 'h'`, both exit 1, as in GNU 9.4. Long options may be abbreviated to any
unambiguous prefix (`--h`, `--ve`). Elsewhere than Linux the core cannot compute the
identifier and `hostid` reports that (exit 1).

For tests, `GVNIX_TEST_HOSTID=HEX` (1-8 hex digits) pins the identifier; a malformed value is
an error, so a mistyped test never prints the machine's:

```sh
$ GVNIX_TEST_HOSTID=0 gvnix hostid   # pinned to zero: 00000000
00000000
$ GVNIX_TEST_HOSTID=deadbeefg gvnix hostid   # a malformed value: refused, never the machine's
hostid: GVNIX_TEST_HOSTID: want 1-8 hex digits   # exit 1
```

## 2. Fields

`gvnix help hostid --schema` shows the schema. `hostid` fills one field of `gvnix.text@1`:

| Field | Type | |
|---|---|---|
| `line` | text | the identifier, as eight hex digits: `007f0101` |
| `lineno` | u64 | absent — `hostid` reads no input stream, so no row came from a line of one |

One row, always: `hostid` has no operands and no input, and it is the only row the core sees.
The text and the field are the same bytes; there is nothing to project and nothing to push
down, so lowering is `opaque` (see [../USAGE.md](../USAGE.md) §1) — a query that names a
field `hostid` does not have is refused rather than quietly empty:

```sh
$ gvnix hostid --sql "WHERE line = '007f0101'"      # the row is 007f0101, so it prints
007f0101
$ gvnix hostid --sql "WHERE line = 'deadbeef'"      # a row that is not deadbeef prints nothing
$ gvnix hostid --sql "WHERE host = 'x'"   # an unknown field: refused, not quietly empty
hostid: --sql "WHERE host = 'x'": column 7: unknown field 'host' (fields: line, lineno)   # exit 1
```

## 3. Reformat, count, route

```sh
$ gvnix hostid --emit jsonl   # the row as JSON
{"line":"007f0101"}
$ gvnix hostid --emit 'fmt:{line} host'   # a template of the one field
007f0101 host
$ gvnix hostid --select line                  # the only field there is
007f0101
$ gvnix hostid --emit tsv   # TSV: header and all
line
007f0101
$ gvnix hostid --out_M="line = '007f0101'" --port M=file:id.txt   # the row matches: it goes, not stdout
$ cat id.txt
007f0101
$ gvnix hostid --port 'out=file:n.jsonl?format=jsonl'        # stdout itself, as JSONL
$ cat n.jsonl
{"line":"007f0101"}
```

Because the identifier arrives as a field, a machine's own answer can drive a route without
parsing text — `--out_Local="line < '80000000'"` compares it as text in the row's encoding.

## 4. In pipelines

```sh
$ gvnix run 'hostid | wc -l'                  # hostid emits exactly one line
1
$ gvnix run 'hostid | xargs echo id:'   # the row as text downstream
id: 007f0101
$ gvnix run 'hostid | hostid | wc -l'         # the second ignores the pipe: still one line
1
```

`hostid` reads no stdin, so an upstream stage cannot feed it; what it prints is the same
number in or out of a pipeline. A downstream that stopped reading is not an error: `hostid`
stops and succeeds (02 §8).

## 5. Look before running

```sh
$ gvnix hostid --explain   # the plan: one hostid.read
stage 1: hostid --explain
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  hostid.read (Read)
$ gvnix actions hostid                        # one action, no resources: nothing is opened
$ gvnix hostid --dry-run                      # planned and authorized, not run
```

`hostid.read` is the whole of it — class `Read`, no resources, because the identifier comes
from the core (`gethostid(3)` as glibc computes it: `/etc/hostid`, else the host name's
address, else 0) and `hostid` opens no file. A policy that refuses it stops the run before
any reading, with no output:

```sh
$ GVNIX_TEST_POLICY=deny gvnix hostid          # the test hook for a DenyAll policy
hostid: permission denied by policy: hostid.read  # exit 126
```

## 6. Planned

- Nothing for the GNU options: `--help` and `--version` are all `hostid` has, and both are
  supported.
- macOS, FreeBSD and Windows test runs (future track F7). The identifier `hostid` reports
  comes from the core's `RunCtx::host_id()`, whose platform code lives in
  `crates/gvnix-run/src/host/`; nothing in the applet is Linux-specific. Elsewhere than
  Linux the core returns `Unsupported` and `hostid` reports it (exit 1, spec card §6).