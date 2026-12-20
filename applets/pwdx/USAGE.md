# `pwdx` usage

`gvnix pwdx` is procps-ng 4.0.4's `pwdx` — prints the current working directory of each named
process. Same options, same operand rules, same bytes of output, same exit codes. It differs in
what it *answers*: every found process is also a row of typed fields (`pid`, `cwd`) you can
filter, project, route and reformat. The options every command shares (`--sql`, `--emit`,
`--select`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `pwdx`.

The examples below ran over the test fixture (`applets/pwdx/tests/fixtures/proc`, a small `/proc`
tree read through the `GVNIX_TEST_PROC` test hook): their output is real, the processes are not.
It holds pid 1 (cwd `/`), pid 77 (cwd `/srv/build`) and pid 500, a process whose cwd cannot be
read — the shape another user's process has.

## 1. As procps' `pwdx`

```sh
gvnix pwdx 77          # 77: /srv/build
gvnix pwdx 1 77 99999  # one line per operand, in argument order; the missing one says so on stderr
gvnix pwdx /proc/1     # the /proc/ form, echoed as typed
gvnix pwdx 077         # strtol's zeros are not the kernel's spelling: 077: No such process
gvnix pwdx -h          # procps' own usage text; --help prints the same
gvnix pwdx -V          # pwdx from procps-ng 4.0.4
```

```
$ gvnix pwdx 77 1 99999   # in argument order; the missing pid on stderr, status 1
77: /srv/build
1: /
99999: No such process            # (on stderr; stdout is the two lines above)
$ echo $?
1
$ gvnix pwdx /proc/1   # the /proc/ form, echoed as typed
/proc/1: /
$ gvnix pwdx self   # 'self' is not a pid: procps' message
pwdx: invalid process id: self
```

The exit status is 1 when any operand was not printed — a pid that is not there, a cwd that
cannot be read, an operand that is not a pid — and 0 when every operand printed. That is
procps' rule: the status is `retval`, accumulated over the operand loop.

## 2. As typed rows

The same run is a `gvnix.pwdx@1` table — one row per *found* process, `{ pid, cwd }`, both
fields always present (card §4.1). The operand the row answers to is printed by the text
formatter, exactly as the command line typed it; the missing operands never become rows.

```sh
gvnix help pwdx --schema   # the two fields: pid and cwd
gvnix pwdx 77 1 --emit jsonl   # the rows as JSONL
gvnix pwdx 77 1 --select pid --emit jsonl   # projected down to just pid
gvnix pwdx 77 1 --sql "WHERE pid > 50"   # the kept rows print as pwdx's text
```

```
$ gvnix pwdx 77 1 --emit jsonl   # one row per found process
{"pid":77,"cwd":"/srv/build"}
{"pid":1,"cwd":"/"}
$ gvnix pwdx 77 1 --sql "WHERE pid > 50"   # only 77 passes, as pwdx's text
77: /srv/build
```

`cwd` is bytes: a working directory that is not valid UTF-8 stays bytes in the row rather than
being replaced (04 §7).

## 3. In a pipeline

`pwdx` reads no input of its own — its whole input is the operand list — so a pipe into it is
drained and dropped, and its own output is one line per found process:

```sh
cat list | gvnix pwdx 77 | cat          # list is never read; 77: /srv/build passes through
gvnix pwdx 77 1 | head -n 1             # the run stops at the broken pipe, clean
gvnix pwdx 99999 | cat                  # nothing on stdout; the status is 1 under pipefail
```

## 4. Route in one pass

The rows can go their own way while the text stays on stdout:

```sh
gvnix pwdx 77 1 --out_Build="cwd = '/srv/build'" --port Build=file:build.txt   # the build row to a file, the rest stdout
```