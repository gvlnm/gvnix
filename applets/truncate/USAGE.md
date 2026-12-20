# `truncate` usage

Source: docs/applets/truncate.md (spec card) — behaviour is settled there, not here.

`gvnix truncate` shrinks or extends each FILE to a size, exactly as GNU `truncate` 9.4
does — same options, same size grammar, same messages, same exit codes. It prints
nothing when it succeeds: the file's new length is the only result, so the options every
command shares (`--sql`, `--select`, `--emit`, routing, ports, `explain`) are explained
once in [../USAGE.md](../USAGE.md); this page shows what they mean when there is nothing
to filter. A FILE that does not exist is created; a file made longer gets a sparse hole,
which reads as zeros and costs no blocks. Everything below was run against this build;
the output shown is the output it produced (the sizes read back with `stat -c %s`).

## 1. As GNU `truncate`

```sh
gvnix truncate -s 3 f                     # shrink to 3 bytes
gvnix truncate -s 12 f                    # grow to 12: the extra reads as zeros
gvnix truncate -s +2 f                    # grow by 2 from where it was
gvnix truncate -s -4 f                    # shrink by 4; past 0 it ends at 0
gvnix truncate -s '<2' f                  # at most 2 bytes: shrink 10 to 2, leave 1 alone
gvnix truncate -s '>9' f                  # at least 9 bytes: grow 5 to 9, leave 10 alone
gvnix truncate -s '/3' f                  # round down to a multiple of 3
gvnix truncate -s '%4' f                  # round up to a multiple of 4
gvnix truncate -r ref f                   # the size of another file
gvnix truncate -r ref -s +2 f             # two bytes more than the reference (relative only)
gvnix truncate -c -s 8 missing            # -c: never create; silent, exit 0
gvnix truncate -o -s 2 f                  # -o: SIZE counts blocks, not bytes
gvnix truncate -s 1K f                    # 1024; -s 1KB is 1000, -s 1KiB is 1024
gvnix truncate -s 5 -                     # a file named `-`, not standard input
gvnix truncate --size=+1 f                # the long form, and GNU's abbreviation (--siz=)
```

The size grammar is GNU's, in these details that are easy to get wrong:

* one `-s` covers **every** operand, and a later `-s` replaces an earlier one —
  `truncate -s 1 a -s 7 b` sizes *both* to 7;
* a lone letter — `K`, `M`, `G`, … in either case — is a power of 1024, and a trailing
  **uppercase** `B` makes it a power of 1000: `-s 1K` and `-s 1k` are 1024, `-s 1KB`,
  `-s 1kB` are 1000, and `-s 1KiB` is 1024 again. A lowercase `b` is no unit at all
  (`-s 1kb` and `-s 1Kb` are `Invalid number`), there is no `b` (512) suffix here, and no
  hexadecimal: `-s 0x10` is `Invalid number: ‘0x10’`;
* `<`, `>`, `/` and `%` are read by the program, so a shell quote is needed:
  `-s '<2'`, not `-s <2` (which the shell would take as an empty input redirect);
* `+` and `-` are relative, and a space may sit between a mode letter and its number
  (`-s '< 5'` is `<5`) but never between a sign and its number (`-s '- 5'` is refused);
* the arithmetic is exact and saturates at the greatest length a file can take, so
  `-s 9223372036854775807` reaches `ftruncate` and answers `File too large` while
  `-s +9223372036854775807` answers `overflow extending size of file ‘f’` and leaves the
  file alone.

```console
$ printf 1234567890 > f && stat -c %s f   # a 10-byte start for the block below
10
$ gvnix truncate -s +2 f && stat -c %s f   # +2: grow by 2
12
$ gvnix truncate -s /3 f && stat -c %s f   # /3: round down to a multiple of 3
12
$ gvnix truncate -s '%4' f && stat -c %s f   # '%4': round up to a multiple of 4
12
$ gvnix truncate -s -100 f && stat -c %s f   # -100: shrinking past 0 ends at 0
0
```

`-o` multiplies the size by the operand's own `st_blksize` (card §7 pitfall 3), so the
same argument means something different on every file system — the file below is on an
ext4 with a 4096-byte block:

```console
$ printf x > f
$ gvnix truncate -o -s 2 f && stat -c %s f     # this file's st_blksize is 4096
8192
$ gvnix truncate -o -s 9223372036854775807 f; echo $?   # blocks overflow: refused, exit 1
truncate: overflow in 9223372036854775807 * 4096 byte blocks for file 'f'
1
```

`-r` reads the reference's length without opening it, and combines with a *relative*
`-s` only; the reference is measured before any operand is touched, so a missing
reference costs the whole run — even under `-c`, which covers the operands:

```console
$ gvnix truncate -r ref f && stat -c '%n %s' f   # -r: the reference's size
f 8
$ gvnix truncate -r ref -s +2 f && stat -c '%n %s' f   # -r with a relative -s: 2 more
f 10
$ gvnix truncate -r ref -s 5 f; echo $?   # -r needs a relative -s: refused
truncate: you must specify a relative ‘--size’ with ‘--reference’
Try 'truncate --help' for more information.
1
$ gvnix truncate -c -r missingref f; echo $?   # a missing reference costs the whole run, -c or not
truncate: cannot stat 'missingref': No such file or directory
1
```

A successful run is silent; a failed operand is named and the run goes on to the rest
and exits 1 (card §7 pitfall 1):

```console
$ rm -f a b; gvnix truncate -s 4 a /nodir/x b; echo $?   # the failing operand is named; the rest are made
truncate: cannot open '/nodir/x' for writing: No such file or directory
1
$ stat -c '%n %s' a b
a 4
b 4
```

The four ways to ask the question wrongly, all exit 1 (there is no exit-2 path in this
tool, whatever the option error is):

```console
$ gvnix truncate f; echo $?   # no -s and no -r: refused
truncate: you must specify either ‘--size’ or ‘--reference’
Try 'truncate --help' for more information.
1
$ gvnix truncate -s 5; echo $?   # no file operand
truncate: missing file operand
Try 'truncate --help' for more information.
1
$ gvnix truncate -s abc f; echo $?   # a size that is not a number
truncate: Invalid number: ‘abc’
1
$ gvnix truncate -s '%0' f; echo $?   # rounding by zero is refused
truncate: division by zero
1
```

A size error is one line, with no `Try` line, and it is answered inside the option loop
— before a later `-Q` is even looked at, and before any file is opened. A special file
is opened, sized, and refused by the kernel, and the message carries the length the run
had worked out:

```console
$ gvnix truncate -s abc -Q f; echo $?   # the size error comes before a later -Q
truncate: Invalid number: ‘abc’
1
$ gvnix truncate -s 5 /dev/null; echo $?   # a special file: opened, sized, refused by the kernel
truncate: failed to truncate '/dev/null' at 5 bytes: Invalid argument
1
```

## 2. Fields

None. `truncate` computes no field: a plain run is the reference's side effect and it
prints nothing (spec card §4: Output = none). The shared options still apply to its
(empty) output — `--emit jsonl` writes zero bytes, `--select` and `--sql` run over zero
rows. Asking for a field that is not in the schema is an error before any file is
opened:

```console
$ gvnix truncate -s 3 f --select bogus   # an unknown field: error before any file work
truncate: --select 'bogus': column 8: unknown field 'bogus' (fields: line, lineno)
$ echo $?
1
```

`--select line` is not an error — `line` is the shared text field — it just projects
nothing:

```console
$ gvnix truncate -s 3 f --select line --emit jsonl   # --select line: zero rows, exit 0
$ echo $?
0
```

## 3. Actions

`truncate` writes every operand and reads a `-r` reference; the plan's `actions:` block
(or `gvnix actions truncate …`) shows exactly that, and the write carries the size the run
was asked for — GNU's letters and the units still expanded, so `-s '<1K'` is `<1024` and
the mode is visible to a policy:

```console
$ gvnix actions truncate -s 3 f   # the write carries the size it was asked for
{
  "actions": [
    {
      "attrs": {
        "size": "3"
      },
      "class": "Write",
      "name": "truncate.write",
      "resources": [
        {
          "path": "f"
        }
      ]
    }
  ],
  "applet": "truncate"
}
$ gvnix actions truncate -r ref -s '<1K' f   # units expanded: policy sees <1024
{
  "actions": [
    {
      "class": "Read",
      "name": "truncate.read",
      "resources": [
        {
          "path": "ref"
        }
      ]
    },
    {
      "attrs": {
        "size": "<1024"
      },
      "class": "Write",
      "name": "truncate.write",
      "resources": [
        {
          "path": "f"
        }
      ]
    }
  ],
  "applet": "truncate"
}
```

The size is claimed only when `-s` gave one: with `-r ref f` alone there is no `attrs`,
because the length belongs to another file. `--help`, `--version` and a size the run
refuses in the option loop claim nothing at all.

Under a policy that refuses the write, no file is created and no file changes length, and
the exit code is the auth-denied one (docs/04 §4):

```console
$ GVNIX_TEST_POLICY=deny gvnix truncate -s 3 f   # a denied write: nothing changes, exit 126
truncate: permission denied by policy: truncate.write on f
$ echo $?
126
```

## 4. In pipelines

`truncate` reads no input (spec card §1: Input = none) and writes no rows: in a pipeline
it is a silent stage that does its work on the names its arguments carry, and the
pipeline's status is the last stage's.

```console
$ gvnix run 'truncate -s 2 p | cat'; echo $?   # a silent stage; p is sized, pipeline is 0
0
$ stat -c %s p
2
```

A failing `truncate` inside a pipeline still prints its diagnostic, but the status that
comes out of the pipeline is `cat`'s, unless pipefail is on (`GVNIX_PIPEFAIL=1`, as in the
shell):

```console
$ gvnix run 'truncate -s 2 /nodir/x | cat'; echo $?   # the diagnostic prints; cat's status wins
truncate: cannot open '/nodir/x' for writing: No such file or directory
0
$ GVNIX_PIPEFAIL=1 gvnix run 'truncate -s 2 /nodir/x | cat'; echo $?   # with pipefail: the failure is the status
truncate: cannot open '/nodir/x' for writing: No such file or directory
1
```

## 5. Plan without running

`--explain` shows the plan and does no file work; `--gvnix --dry-run` plans, authorizes,
and stops:

```console
$ gvnix truncate -s 4 dry --explain   # the plan; no file work happens
stage 1: truncate -s 4 dry --explain
  runs: in process
  input: bytes
  output: text (gvnix.text {})
  lowering: opaque
actions:
  truncate.write (Write) dry
$ gvnix truncate -s 4 dry --gvnix --dry-run   # dry-run: plans, authorizes, stops
stage 1: truncate -s 4 dry --gvnix --dry-run
  runs: in process
  input: bytes
  output: text (gvnix.text {})
  lowering: opaque
actions:
  truncate.write (Write) dry
authorization: allowed
$ stat dry; echo $?
stat: cannot statx 'dry': No such file or directory
1
```

`lowering: opaque` is spec card §4.2: the length a relative or rounded `-s` means is read
off the file when it is open, so no argument can be turned into a plan operation ahead of
the run. `--explain` lists the actions without their attributes; `gvnix actions` prints
them (section 3).

## 6. Known limits and planned

* **A `-r` reference that is a directory** is the one behaviour that is not GNU's. GNU
  opens the reference and asks `lseek(fd, 0, SEEK_END)`, which fails or gives the file
  system's greatest offset (`File too large` on ext4, `Invalid argument` on tmpfs); the
  applet has no seek on a read handle, so it takes the directory's `st_size` and sizes the
  operand to it. `applets/truncate/docs/04-api-request.md` asks the api for the seek, and
  `applets/truncate/NOTES.md` ("What a `-r` reference's length is") carries every
  measurement. Everything else about a reference — a regular file, a mode-`000` file, a
  symlink, a device, a socket — matches.
* **A FIFO named as an operand** is refused with `cannot open 'fifo' for writing: No such
  device or address`, which is what GNU's `O_NONBLOCK` open answers; the core's open
  options have no `O_NONBLOCK`, and a plain open of a FIFO with no reader would wait
  forever. A FIFO as the *reference* is answered the same way, where GNU would block. Both
  wait on the same api request.
* **Windows.** Nothing in this applet is platform-specific today (04 §6 keeps those paths
  in `src/platform/`), and the shared options keep working on its empty output; `-o` is the
  one option whose number is the file system's, and `st_blksize` has no meaning there.
* The `-o` block count is the operand's own `st_blksize` (512 when its metadata carries
  none), which is why `-o -s 2` above is 8192 bytes on one disk and something else on
  another. A new file takes the block size of the directory it is created in.
