# `uname` usage

`gvnix uname` prints system information exactly as GNU `uname` 9.4 (Ubuntu build) does, and
gives it as one row with a typed field per item. The options every command shares
(`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `uname`.

The examples show one machine's values. To reproduce them exactly, set the core's test hook
first — with it unset, `uname` reports your own system:

```sh
export GVNIX_TEST_UNAME="Linux myhost 6.8.0-147-generic #147-Ubuntu SMP PREEMPT_DYNAMIC Thu Sep 24 11:33:16 UTC 2026 x86_64"
```

## 1. As GNU `uname`

```sh
$ gvnix uname                            # the kernel name (-s)
Linux
$ gvnix uname -a                         # --all
Linux myhost 6.8.0-147-generic #147-Ubuntu SMP PREEMPT_DYNAMIC Thu Sep 24 11:33:16 UTC 2026 x86_64 x86_64 x86_64 GNU/Linux
$ gvnix uname -s                         # --kernel-name (alias --sysname)
Linux
$ gvnix uname -n                         # --nodename
myhost
$ gvnix uname -r                         # --kernel-release (alias --release)
6.8.0-147-generic
$ gvnix uname -v                         # --kernel-version
#147-Ubuntu SMP PREEMPT_DYNAMIC Thu Sep 24 11:33:16 UTC 2026
$ gvnix uname -m                         # --machine
x86_64
$ gvnix uname -p                         # --processor
x86_64
$ gvnix uname -i                         # --hardware-platform
x86_64
$ gvnix uname -o                         # --operating-system
GNU/Linux
```

The order is always `s n r v m p i o`, whatever the order of the flags:

```sh
$ gvnix uname -mrs   # GNU's fixed order, whatever the flags say
Linux 6.8.0-147-generic x86_64
$ gvnix uname --kernel-name --machine   # the long forms, same order
Linux x86_64
```

`-p` and `-i` print the machine, as the pinned (Debian/Ubuntu-patched) GNU does; where they
are `unknown`, `-a` leaves them out. Long options may be abbreviated (`--operating`,
`--hardware`). Errors are GNU's: `uname -x` is `invalid option -- 'x'`, `uname x` is
`extra operand ‘x’` (exit 1).

## 2. Fields

`gvnix help uname --schema -a` shows them. A field is computed when its flag is given
(`-a`: all of them); without flags only `kernel_name` is. A query does not have to wait for
the flag: when `--sql`, `--select`, a route or an `--emit 'fmt:…'` template names a field,
`uname` computes it too (*pushdown*, [../USAGE.md](../USAGE.md) §1) — every field comes
from the one `uname(2)` call, so asking for another costs nothing. What `uname` **prints**
does not change: the text stays the fields the flags select, in GNU's order; only the rows
carry the fields a query named.

| Field | Type | Flag | |
|---|---|---|---|
| `kernel_name` | text | `-s` | uname(2) sysname, e.g. `Linux` |
| `nodename` | text | `-n` | the host name |
| `kernel_release` | text | `-r` | e.g. `6.8.0-147-generic` |
| `kernel_version` | text | `-v` | the kernel build version |
| `machine` | text | `-m` | e.g. `x86_64` |
| `processor` | text | `-p` | the machine here; `unknown` where the platform has none |
| `hardware_platform` | text | `-i` | as `processor` (`i?86` → `i386`) |
| `operating_system` | text | `-o` | e.g. `GNU/Linux` |

A query names the fields it reads; it never needs the flag of one it does not print:

```sh
$ gvnix uname --select nodename,machine                          # no flag asks for either
myhost	x86_64
$ gvnix uname --sql "WHERE machine = 'x86_64'"                   # machine is tested, not shown
Linux
$ gvnix uname --sql "WHERE machine = 'x86_64'" --emit jsonl      # the row carries what it read
{"kernel_name":"Linux","machine":"x86_64"}
$ gvnix uname -r --sql "WHERE machine = 'x86_64'"                # the flags decide the text
6.8.0-147-generic
$ gvnix uname --emit 'fmt:{nodename} {machine}'                  # a template names what it prints
myhost x86_64
$ gvnix uname --out_M="machine = 'x86_64'" --port M=file:m.txt   # so does a route
$ cat m.txt                                                     # the row matched: uname's text
Linux
$ gvnix uname -a --select nodename,machine                       # -a works as before
myhost	x86_64
```

## 3. Select, test and reformat

```sh
$ gvnix uname --sql 'SELECT nodename, machine, operating_system'   # no -a: the query names them
myhost	x86_64	GNU/Linux
$ gvnix uname -a --sql 'SELECT nodename, machine, operating_system'   # -a: they are all read already
myhost	x86_64	GNU/Linux
$ gvnix uname -a --sql "SELECT regexp_extract(kernel_release, '^[0-9]+[.][0-9]+') AS series"   # the kernel series, from -r
6.8
$ gvnix uname -m --sql "SELECT machine = 'x86_64' AS is_x86"   # a test as a column: true
true
$ gvnix uname -sr --sql "WHERE kernel_release LIKE '6.%'"     # the row, as uname's text, or nothing
Linux 6.8.0-147-generic
$ gvnix uname --emit jsonl   # only kernel_name: the one field without a flag
{"kernel_name":"Linux"}
$ gvnix uname -a --emit jsonl   # all eight fields as JSON
{"kernel_name":"Linux","nodename":"myhost","kernel_release":"6.8.0-147-generic","kernel_version":"#147-Ubuntu SMP PREEMPT_DYNAMIC Thu Sep 24 11:33:16 UTC 2026","machine":"x86_64","processor":"x86_64","hardware_platform":"x86_64","operating_system":"GNU/Linux"}
$ gvnix uname -a --emit csv --select kernel_name,machine,operating_system   # CSV of the chosen columns
kernel_name,machine,operating_system
Linux,x86_64,GNU/Linux
$ gvnix uname -a --emit tsv --select nodename,kernel_release   # the same, tab-separated
nodename	kernel_release
myhost	6.8.0-147-generic
$ gvnix uname -a --emit 'fmt:{nodename}: {kernel_name} {kernel_release} ({machine}, {operating_system})'   # a one-line inventory
myhost: Linux 6.8.0-147-generic (x86_64, GNU/Linux)
```

## 4. Route

A host inventory: append this machine's record to a JSONL file when it runs a 6.x kernel,
otherwise print it:

```sh
gvnix uname -a --out_New="kernel_release >= '6'" --port 'New=file:inv.jsonl?format=jsonl&append=true'   # the record to inv.jsonl, stdout stays empty
gvnix uname -a --port 'out=file:host.jsonl?format=jsonl'      # stdout itself as a JSONL file
```

## 5. In pipelines

```sh
$ gvnix run 'uname -a | wc -w'   # 16 words: the text is unchanged
16
$ gvnix run 'uname -a | cut -f machine'          # cut reads uname's field by name
x86_64
```

## 6. Look before running

```sh
$ gvnix uname -a --explain   # the plan: one uname.read
stage 1: uname -a --explain
  runs: in process
  input: bytes
  output: rows coreutils.uname {kernel_name, nodename, kernel_release, kernel_version, machine, processor, hardware_platform, operating_system}
  lowering: opaque
actions:
  uname.read (Read)
gvnix actions uname -a                           # uname.read, no resources
```

## 7. Planned

- macOS, FreeBSD and Windows test runs (future track F7).
