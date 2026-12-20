# `mknod` usage

`gvnix mknod` creates special files exactly as GNU `mknod` 9.4 does: same operands, same
messages, same exit codes. It prints nothing on success — the node is either made or
reported as an error. The node is made through the core (`mknod(2)` with the packed
`rdev` from `fs::makedev`, as a `Write` action), so a policy decides before anything
touches the disk (the options shared by every command are in
[../USAGE.md](../USAGE.md)).

One node per run: unlike `mkfifo`, `mknod` takes exactly one NAME. Every example below
was run against the binary as an unprivileged user; the sessions run with `umask 022`,
which decides the mode of a node made without `-m`.

## 1. As GNU `mknod`

```sh
$ umask 022
$ gvnix mknod pipe1 p; echo rc=$?        # a FIFO: nothing printed, rc 0
rc=0
$ ls -l pipe1 | cut -c1-10
prw-r--r--
```

Without `-m` the mode is `a=rw` under the umask (`0666 & ~umask` here). With `-m` the
bits are exact — a full octal specification (`777`) is not masked by the umask, and the
symbolic one is applied to the `a=rw` base (card §2), so the umask cannot take bits
away:

```sh
$ gvnix mknod -m 600 secret p; ls -l secret | cut -c1-10   # -m 600: the exact bits, umask cannot take any
prw-------
$ gvnix mknod -m 'a=rw,u+x' weirdperm p; ls -l weirdperm | cut -c1-10   # a symbolic -m, on the a=rw base
prwxrw-rw-
```

The TYPE is the first operand's first byte — `p` (and `pipe`), `c` (and `character`),
`u`, `b` — with `MAJOR MINOR` required for a device and refused for a FIFO. The numbers
are `0x…` hex, leading-`0` octal, else decimal (card §2):

```sh
$ gvnix mknod d p 1; echo rc=$?             # a FIFO takes no numbers
mknod: extra operand ‘1’
Try 'mknod --help' for more information.
rc=1
$ gvnix mknod d pipe; echo rc=$?             # the mnemonic is a FIFO
rc=0
$ gvnix mknod f z 1 2; echo rc=$?            # an unknown TYPE
mknod: invalid device type ‘z’
Try 'mknod --help' for more information.
rc=1
```

Device nodes need the privileges the kernel asks for. Unprivileged — as in the reference
container — GNU's `mknod` and ours both get `Operation not permitted` from the kernel;
the numbers are parsed first, so a bad one is refused before any syscall (pitfall 5):

```sh
$ gvnix mknod f c 1 3; echo rc=$?       # a device node: EPERM unprivileged
mknod: f: Operation not permitted
rc=1
$ gvnix mknod f c 0x1 3; echo rc=$?          # the hex number parsed, then the same
mknod: f: Operation not permitted
rc=1
$ gvnix mknod f c 4294967296 1; echo rc=$?   # over the 32-bit bound: refused, unquoted
mknod: invalid major device number ‘4294967296’
rc=1
```

The mode is the one `chmod` takes: octal (`600`, `0`) or symbolic (`a=rw,u+x`, `u+x`,
`-w`). A bad one stops the run before the node is made, and there is no "Try 'mknod
--help'" line after it (as GNU):

```sh
$ gvnix mknod -m bogus d p; echo rc=$?  # a bad -m stops the run, no Try line
mknod: invalid mode
rc=1
$ gvnix mknod -m 1777 d p; echo rc=$?        # the special bits are refused too
mknod: mode must specify only file permission bits
rc=1
```

The operand-count errors are GNU's, form by form (card §7 pitfall 4):

```sh
$ gvnix mknod; echo rc=$?               # no operand at all
mknod: missing operand
Try 'mknod --help' for more information.
rc=1
$ gvnix mknod pipe1; echo rc=$?              # NAME but no TYPE (pipe1 exists by now)
mknod: missing operand after ‘pipe1’
Try 'mknod --help' for more information.
rc=1
$ gvnix mknod f c; echo rc=$?               # TYPE without the numbers
mknod: missing operand after ‘c’
Special files require major and minor device numbers.
Try 'mknod --help' for more information.
rc=1
$ gvnix mknod pipe1 p; echo rc=$?           # an existing name is an error
mknod: pipe1: File exists
rc=1
$ gvnix mknod nodir/x p; echo rc=$?         # the missing parent is named as typed
mknod: nodir/x: No such file or directory
rc=1
```

Names are bytes: spaces, quotes and control characters are allowed, and the system
errors quote them the way GNU's `quotef` does (`"…"` when the name needs it, bare when
it does not):

```sh
$ gvnix mknod "we'ird nodir4/x" p; echo rc=$?   # a name needing quotes is quoted in the error
mknod: "we'ird nodir4/x": No such file or directory
rc=1
```

Options may follow operands (GNU's option string has no leading `+`), long options may
be abbreviated as long as the prefix is unambiguous, `--` ends the options, and a
repeated `-m` takes the last one:

```sh
$ gvnix mknod d p -m 600; echo rc=$?    # options may follow the operands
rc=0
$ gvnix mknod -- --mode p; echo rc=$?       # a node called `--mode`
rc=0
$ gvnix mknod -m 777 -m 600 m p; ls -l m | cut -c1-10   # a repeated -m: the last one wins
prw-------
```

GNU's `mknod` has no `-h`; an unknown option is the option error (measured):

```sh
$ gvnix mknod -h; echo rc=$?            # no -h in GNU's mknod: invalid option
mknod: invalid option -- 'h'
Try 'mknod --help' for more information.
rc=1
```

`-Z` and `--context` are shown in `--help` but refused (card §3):

```sh
$ gvnix mknod -Z d p; echo rc=$?        # -Z is in --help but refused (card §3)
mknod: option '-Z' is not supported by gvnix yet
Try 'mknod --help' for more information.
rc=1
```

## 2. Fields

The schema is the standard text schema `gvnix.text@1` (card §4). A successful run
produces **no rows** — `mknod` prints nothing — so there is nothing to filter, project
or reroute; the mask is `line` present, `lineno` never, whatever the arguments (card
§4.1). The errors carry `errno` and `code` (04 §8) like every applet's do.

## 3. In pipelines

`mknod` reads no input: in `gvnix run` it drops whatever the stage before it wrote, and
feeds nothing to the stage after it.

```sh
$ gvnix run 'cat a.txt | mknod g p | cat'   # g is made; nothing comes out of mknod
```

A failing `mknod` in the middle of a pipeline gives its own status with
`GVNIX_PIPEFAIL=1` (see [../USAGE.md](../USAGE.md#7-pipelines)); the golden case
`mknod-pipefail` records the bytes.

## 4. Look before running

```sh
$ gvnix explain 'mknod -m 600 a c 1 3'   # the plan: mknod.create on a, a Write
stage 1: mknod -m 600 a c 1 3
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  mknod.create (Write) a
$ gvnix actions mknod -m 600 a c 1 3    # the action's attrs and its Write resource
{
  "actions": [
    {
      "attrs": {
        "major": "1",
        "minor": "3",
        "mode": "600",
        "type": "c"
      },
      "class": "Write",
      "name": "mknod.create",
      "resources": [
        {
          "path": "a"
        }
      ]
    }
  ],
  "applet": "mknod"
}
```

The NAME operand is the one `Write` resource of `mknod.create`, with the operands
**as typed** in the attributes (`pipe` stays `pipe`, `0x1` stays `0x1`), so a policy
decides before anything touches the disk:

```sh
$ GVNIX_TEST_POLICY=deny gvnix mknod x p; echo rc=$?   # the policy refuses before the node is made
mknod: permission denied by policy: mknod.create on x
rc=126          # denied at the policy check; no node was made
```

A query naming a field this schema does not have is refused before anything runs:

```sh
$ gvnix mknod x p --sql "WHERE nope = 'x'"; echo rc=$?   # an unknown field: refused before anything runs
mknod: --sql "WHERE nope = 'x'": column 7: unknown field 'nope' (fields: line, lineno)
rc=1
```

## 5. Planned

- `-Z` / `--context` (SELinux/SMACK): refused today; they need a security-label API the
  core does not have.
- Windows: the platform has no device numbers to make (`fs::makedev` is `None` there);
  a device operand is refused as `invalid device <major> <minor>` and a FIFO cannot be
  made at all (card §6, NOTES.md).