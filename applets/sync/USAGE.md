# `sync` usage

`gvnix sync` flushes cached writes to storage exactly as GNU `sync` 9.4 does: same options,
same messages, same exit codes. It prints nothing on success — with no FILE every file
system is flushed (`sync(2)`); with FILEs each one is flushed (`fsync`), only its data
(`-d`, `fdatasync`) or its whole file system (`-f`, `syncfs`). The syscalls all go through
the core (`fs::sync_all_filesystems`, `AuthFs::open_for_sync` → `SyncHandle`, api-0.123),
so a policy decides before anything touches the disk (the options shared by every command
are in [../USAGE.md](../USAGE.md)).

Every example below was run against the binary.

## 1. As GNU `sync`

```sh
$ gvnix sync; echo rc=$?                    # every file system
rc=0
$ gvnix sync file1 dir; echo rc=$?          # just these, in order
rc=0
$ gvnix sync -d file1; echo rc=$?           # data only (fdatasync)
rc=0
$ gvnix sync -f dir; echo rc=$?             # the file system holding dir (syncfs)
rc=0
```

A FILE that cannot be opened is named and the run goes on (card §7 pitfall 4):

```sh
$ gvnix sync nosuch; echo rc=$?   # a missing FILE is named, the run goes on, rc=1
sync: error opening 'nosuch': No such file or directory
rc=1
```

`-d` with no FILE is refused, and `-d` with `-f` is refused — both without a "Try" line,
before any FILE is touched (card §7 pitfalls 2–3):

```sh
$ gvnix sync -d; echo rc=$?   # -d needs a FILE: refused before any disk work, rc=1
sync: --data needs at least one argument
rc=1
$ gvnix sync -d -f dir; echo rc=$?   # -d with -f is refused, rc=1
sync: cannot specify both --data and --file-system
rc=1
```

`-` is a FILE called `-`, not the pipeline's input (`sync` reads no input):

```sh
$ echo a | gvnix sync -; echo rc=$?   # '-' is a FILE named -, not the input, rc=1
sync: error opening '-': No such file or directory
rc=1
```

Names are bytes: spaces, quotes and control characters are allowed and are quoted the way
GNU's `quoteaf` quotes them (`'…'`, `"…"` when the name holds a `'`, `$'\n'` for control
bytes):

```sh
$ gvnix sync "we'ird name"; echo rc=$?   # odd names are quoted GNU's way, rc=1
sync: error opening "we'ird name": No such file or directory
rc=1
```

Options may follow operands (GNU's option string `"df"` has no leading `+`), long options
may be abbreviated as long as the prefix is unambiguous (`--dat` is `--data`), `--` ends
the options, and a repeated flag is the same flag:

```sh
$ gvnix sync dir -d; echo rc=$?   # options may follow operands, rc=0
rc=0
$ gvnix sync -- --data; echo rc=$?          # a FILE called `--data`
sync: error opening '--data': No such file or directory
rc=1
```

There is no `-h` or `-V` (GNU's option string has neither); `-h` is the invalid option it
looks like:

```sh
$ gvnix sync -h; echo rc=$?   # GNU has no -h: the invalid option it looks like, rc=1
sync: invalid option -- 'h'
Try 'sync --help' for more information.
rc=1
```

## 2. Fields

The schema is the standard text schema `gvnix.text@1` (card §4). A successful run produces
**no rows** — `sync` prints nothing — so there is nothing to filter, project or reroute;
the mask is `line` present, `lineno` never, whatever the arguments (card §4.1). The
errors carry `errno` and `code` (04 §8) like every applet's do, and an error route takes
them off stderr (the golden case `sync-err-route` pins the record's bytes):

```sh
$ gvnix sync nope --emit jsonl; echo rc=$?   # a success prints no rows; the error goes to stderr
sync: error opening 'nope': No such file or directory
rc=1
```

## 3. In pipelines

`sync` reads no input: in `gvnix run` it drops whatever the stage before it wrote, and
feeds nothing to the stage after it.

```sh
$ gvnix run 'cat list.txt | sync file1 | cat'   # file1 is flushed; nothing comes out of sync
```

A failing `sync` in the middle of a pipeline gives its own status with `GVNIX_PIPEFAIL=1`
(see [../USAGE.md](../USAGE.md#7-pipelines)); the golden case `sync-pipefail` records the
bytes.

## 4. Look before running

```sh
$ gvnix explain 'sync -d a b'   # the plan and the sync.file actions, run nothing
stage 1: sync -d a b
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  sync.file (Read) a, b
$ gvnix actions sync -f a   # the actions as JSON, with the mode attribute
{
  "actions": [
    {
      "attrs": { "mode": "file-system" },
      "class": "Read",
      "name": "sync.file",
      "resources": [ { "path": "a" } ]
    }
  ],
  "applet": "sync"
}
```

With no FILE the action is `sync.all` (Write, no resources — `sync(2)`, not a path
operation); with FILEs, `sync.file` (Read — the core checks the open as a read) with
`Path(each FILE)` and the `mode` attribute (`file`, `data` or `file-system`), so a policy
decides before anything touches the disk:

```sh
$ GVNIX_TEST_POLICY=deny gvnix sync; echo rc=$?   # a policy refusal stops before any syscall, rc=126
sync: permission denied by policy: sync.all
rc=126
$ GVNIX_TEST_POLICY=deny gvnix sync f; echo rc=$?   # the same for a FILE: sync.file refused, rc=126
sync: permission denied by policy: sync.file on f
rc=126
```

A query naming a field this schema does not have is refused before anything runs:

```sh
$ gvnix sync f --sql "WHERE nope = 'x'"; echo rc=$?   # unknown field: refused before running, rc=1
sync: --sql "WHERE nope = 'x'": column 7: unknown field 'nope' (fields: line, lineno)
rc=1
```

## 5. Planned

Nothing: every option of GNU `sync` 9.4 is implemented (`-d`, `-f`, `--help`,
`--version`). Platform notes (card §6): on macOS `-f` falls back to `sync(2)` inside the
core; on Windows a FILE is flushed (`sync_all`) and with no FILE nothing is done, exit 0.