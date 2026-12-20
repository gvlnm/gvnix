# `nproc` usage

`gvnix nproc` prints the number of processing units available to the current process, exactly
as GNU `nproc` 9.4 does, and gives it as one row (`gvnix.text@1`: the number as `line`). The
options every command shares (`--sql`, `--select`, `--emit`, routing, ports, `explain`) are
explained once in [../USAGE.md](../USAGE.md); this page shows them on `nproc`.

The examples print 4 and 8, which are the numbers of the core's test hook, not this machine's.
Set it first to reproduce them; with it unset you see your own counts:

```sh
export GVNIX_TEST_CPUS="4 8"     # 4 available to this process, 8 installed
```

## 1. As GNU `nproc`

```sh
$ gvnix nproc                      # the processors this process may use (affinity mask)
4
$ gvnix nproc --all                # the processors that are installed
8
$ gvnix nproc --ignore=3           # as few of those as are left after excluding 3
1
$ gvnix nproc --ignore 2           # the value may follow the option as its own argument
2
$ gvnix nproc --help               # print the help and exit 0
$ gvnix nproc --version            # print the version and exit 0
```

`--ignore` never takes the count below 1, and an `OMP_NUM_THREADS` / `OMP_THREAD_LIMIT` in the
environment is honoured the way GNU's is (the first comma field, and a cap applied before the
exclusion); an unparsable one is ignored:

```sh
$ gvnix nproc --ignore=99          # more than there are: 1, not 0 and not an error
1
$ OMP_NUM_THREADS=3 gvnix nproc    # the variable *is* the count
3
$ OMP_NUM_THREADS=42 OMP_THREAD_LIMIT=2 gvnix nproc   # capped, not the variable
2
$ OMP_NUM_THREADS=3 gvnix nproc --all                 # `--all` ignores the variable
8
```

There are no operands and no short options: `nproc x` is `extra operand ‘x’` and `nproc -a` is
`invalid option -- 'a'`, both exit 1, as in GNU 9.4. Long options may be abbreviated to any
unambiguous prefix (`--a`, `--ig=2`). `--ignore=x` is `invalid number: ‘x’`, and so is a
`--ignore=` value too large to be a number (`Value too large for defined data type`).

## 2. Fields

`gvnix help nproc --schema` shows the schema. `nproc` fills one field of `gvnix.text@1`:

| Field | Type | |
|---|---|---|
| `line` | text | the number, as digits: `4` |
| `lineno` | u64 | absent — `nproc` reads no input stream, so no row came from a line of one |

One row, always: `nproc` has no operands and no input, and it is the only row the core sees.
The text and the field are the same bytes; there is nothing to project and nothing to push
down, so lowering is `opaque` (see [../USAGE.md](../USAGE.md) §1) — a query that names a
field `nproc` does not have is refused rather than quietly empty:

```sh
$ gvnix nproc --sql "WHERE line = '4'"      # the row is 4, so it prints
4
$ gvnix nproc --sql "WHERE line = '8'"      # a row that is not 8 prints nothing
$ gvnix nproc --sql "WHERE cpus = 4"   # a field that is not there: refused
nproc: --sql 'WHERE cpus = 4': column 7: unknown field 'cpus' (fields: line, lineno)   # exit 1
```

## 3. Reformat, count, route

```sh
$ gvnix nproc --emit jsonl   # the one row as one JSON record
{"line":"4"}
$ gvnix nproc --all --emit jsonl   # the installed count instead
{"line":"8"}
$ gvnix nproc --emit 'fmt:{line} processors'   # a template of your own
4 processors
$ gvnix nproc --select line                  # the only field there is
4
$ gvnix nproc --emit tsv   # TSV: a header row, then the value
line
4
$ gvnix nproc --out_M="line = '4'" --port M=file:four.txt   # the row matches: it goes, not stdout
$ cat four.txt
4
$ gvnix nproc --port 'out=file:n.jsonl?format=jsonl'        # stdout itself, as JSONL
$ cat n.jsonl
{"line":"4"}
```

Because the count arrives as a field, a machine's own answer can drive a route without
parsing text — `--out_Big="line >= '8'"` compares it as a number.

## 4. In pipelines

```sh
$ gvnix run 'nproc | wc -l'                  # nproc emits exactly one line
1
$ gvnix run 'nproc | xargs echo threads:'   # the number feeds the next stage
threads: 4
$ gvnix run 'nproc --all | nproc --ignore=1'  # the last stage counts the machine, not the pipe
3
```

`nproc` reads no stdin, so an upstream stage cannot feed it; what it prints is the same
number in or out of a pipeline. A downstream that stopped reading is not an error: `nproc`
stops and succeeds (02 §8).

## 5. Look before running

```sh
$ gvnix nproc --explain   # the plan: one nproc.read
stage 1: nproc --explain
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  nproc.read (Read)
$ gvnix actions nproc                        # one action, no resources: nothing is opened
$ gvnix nproc --dry-run                      # planned and authorized, not run
```

`nproc.read` is the whole of it — class `Read`, no resources, because the counts come from the
core (`sched_getaffinity`, `_SC_NPROCESSORS_CONF`) and the environment, and `nproc` opens no
file. A policy that refuses it stops the run before any counting, with no output:

```sh
$ GVNIX_TEST_POLICY=deny gvnix nproc              # the test hook for a DenyAll policy
nproc: permission denied by policy: nproc.read  # exit 126
$ GVNIX_TEST_POLICY=deny gvnix nproc --all --ignore=1     # no flag makes a run more privileged
nproc: permission denied by policy: nproc.read  # exit 126
```

## 6. Planned

- Nothing for the GNU options: `--all`, `--ignore=N`, `--help` and `--version` are all
  supported, and `nproc` has no others.
- macOS, FreeBSD and Windows test runs (future track F7). The counts `nproc` reports come
  from the core's `RunCtx::cpus()`, whose platform code lives in `crates/gvnix-run/src/host/`;
  nothing in the applet is Linux-specific.
