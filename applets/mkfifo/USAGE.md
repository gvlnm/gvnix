# `mkfifo` usage

`gvnix mkfifo` creates named pipes exactly as GNU `mkfifo` 9.4 does: same options, same
messages, same exit codes. It prints nothing on success — every operand is either made or
reported as an error and the run goes on. The FIFOs are made through the core
(`mknod(2)`, as a `Write` action), so a policy decides before anything touches the disk
(the options shared by every command are in [../USAGE.md](../USAGE.md)).

Every example below was run against the binary; the session runs with `umask 022`, which
decides the mode of a FIFO made without `-m`.

## 1. As GNU `mkfifo`

```sh
$ umask 022
$ gvnix mkfifo pipe1 pipe2 pipe3; echo rc=$?   # three FIFOs at once
rc=0
$ ls -l pipe1 | cut -c1-10   # prw: the mode is a=rw under umask 022
prw-r--r--
```

Without `-m` the mode is `a=rw` under the umask (`0666 & ~umask` here, as pitfall 1 of
the spec card says). With `-m` the bits are exact — GNU `mkfifo`s and then `lchmod`s, and
so do we (card §7 pitfall 7), so the umask cannot take bits away:

```sh
$ gvnix mkfifo -m 600 secret; ls -l secret | cut -c1-10   # -m 600: exact, the umask cannot take bits
prw-------
$ gvnix mkfifo -m 'a=rw,u+x' weirdperm; ls -l weirdperm | cut -c1-10   # symbolic: chmod's own grammar
prwxrw-rw-
```

The mode is the one `chmod` takes: octal (`600`, `0`) or symbolic (`a=rw,u+x`, `u+x`,
`-w`). A bad one stops the run before any FIFO is made, and there is no "Try 'mkfifo
--help'" line after it (as GNU):

```sh
$ gvnix mkfifo -m bogus d; echo rc=$?   # invalid mode: the run stops before any FIFO
mkfifo: invalid mode
rc=1
$ gvnix mkfifo -m 1777 d; echo rc=$?          # the special bits are refused too
mkfifo: mode must specify only file permission bits
rc=1
```

Existing names are errors; the other operands are still tried (card §7 pitfall 4):

```sh
$ gvnix mkfifo pipe1; echo rc=$?   # an existing name is an error; the run goes on
mkfifo: cannot create fifo 'pipe1': File exists
rc=1
$ gvnix mkfifo nodir/x; echo rc=$?   # the other operands are still tried
mkfifo: cannot create fifo 'nodir/x': No such file or directory
rc=1
$ gvnix mkfifo; echo rc=$?   # no operand at all
mkfifo: missing operand
Try 'mkfifo --help' for more information.
rc=1
```

Names are bytes: spaces, quotes and control characters are allowed and are quoted the way
GNU's `quoteaf` quotes them (`'…'`, `"…"` when the name holds a `'`, `$'\n'` for control
bytes):

```sh
$ gvnix mkfifo "we'ird nodir4/x"; echo rc=$?   # names are bytes: quoted the way GNU quotes them
mkfifo: cannot create fifo "we'ird nodir4/x": No such file or directory
rc=1
```

Options may follow operands (GNU's option string has no leading `+`), long options may be
abbreviated as long as the prefix is unambiguous, `--` ends the options, and a repeated
`-m` takes the last one:

```sh
$ gvnix mkfifo d -m 600; echo rc=$?   # options may follow operands
rc=0
$ gvnix mkfifo -- --mode; echo rc=$?          # a FIFO called `--mode`
rc=0
$ gvnix mkfifo -m 777 -m 600 m; ls -l m | cut -c1-10   # a repeated -m: the last one wins
prw-------
```

`-Z` and `--context` are shown in `--help` but refused (card §3):

```sh
$ gvnix mkfifo -Z d; echo rc=$?   # SELinux/SMACK labels: shown in --help, refused
mkfifo: option '-Z' is not supported by gvnix yet
Try 'mkfifo --help' for more information.
rc=1
```

## 2. Fields

The schema is the standard text schema `gvnix.text@1` (card §4). A successful run produces
**no rows** — `mkfifo` prints nothing — so there is nothing to filter, project or reroute;
the mask is `line` present, `lineno` never, whatever the arguments (card §4.1). The
errors carry `errno` and `code` (04 §8) like every applet's do.

## 3. In pipelines

`mkfifo` reads no input: in `gvnix run` it drops whatever the stage before it wrote, and
feeds nothing to the stage after it.

```sh
```sh
$ gvnix run 'cat list.txt | mkfifo d | cat'     # d is made; nothing comes out of mkfifo
$ gvnix run 'cat a.txt | mkfifo f/x | cat'      # a failing mkfifo in the middle
```

A failing `mkfifo` in the middle of a pipeline gives its own status with
`GVNIX_PIPEFAIL=1` (see [../USAGE.md](../USAGE.md#7-pipelines)); the golden case
`mkfifo-pipefail` records the bytes.

## 4. Look before running

```sh
$ gvnix explain 'mkfifo -m 600 a b'   # the plan: two Write resources
stage 1: mkfifo -m 600 a b
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  mkfifo.create (Write) a, b
$ gvnix actions mkfifo -m 600 a b   # every operand a Write, the mode an attribute
{
  "actions": [
    {
      "attrs": { "mode": "600" },
      "class": "Write",
      "name": "mkfifo.create",
      "resources": [ { "path": "a" }, { "path": "b" } ]
    }
  ],
  "applet": "mkfifo"
}
```

Every operand is a `Write` resource of `mkfifo.create`, with the `mode` attribute of the
run, so a policy decides before anything touches the disk:

```sh
$ GVNIX_TEST_POLICY=deny gvnix mkfifo d; echo rc=$?   # a denied create: nothing made, exit 126
mkfifo: permission denied by policy: mkfifo.create on d
rc=126          # denied at the policy check; no FIFO was made
```

A query naming a field this schema does not have is refused before anything runs:

```sh
$ gvnix mkfifo d --sql "WHERE nope = 'x'"; echo rc=$?   # an unknown field: refused before the run
mkfifo: --sql "WHERE nope = 'x'": column 7: unknown field 'nope' (fields: line, lineno)
rc=1
```

## 5. Planned

- `-Z` / `--context` (SELinux/SMACK): refused today; they need a security-label API the
  core does not have.
- Windows: the platform has no FIFOs; every operand is an error with the core's message
  (card §6, NOTES.md).