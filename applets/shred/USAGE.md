# `shred` usage

Source: docs/applets/shred.md (spec card) — behaviour is settled there, not here.

`gvnix shred` overwrites each FILE in place with random data, exactly as GNU `shred` 9.4
does — same options, same pass schedule, same `-v` names, same messages, same exit codes.
Everything it prints is the `-v` progress text on stderr; a plain run is silent, and the
result is the file itself: overwritten (and with `-u`, gone). The options every command
shares (`--sql`, `--select`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows what they mean when there is nothing to
filter. Overwriting is best effort: on copy-on-write and journaled file systems the old
data can survive (the GNU coreutils manual says so, and so does §6 of the card).

## 1. As GNU `shred`

```sh
gvnix shred f                        # 3 random passes (GNU's default), no progress text
gvnix shred -v f                     # one line per pass, on stderr
gvnix shred -n 1 f                   # a single pass
gvnix shred -z f                     # a final all-zeros pass to hide the shredding
gvnix shred -n 1 -z f                # the structural case: (random), then (000000)
gvnix shred -x f                     # do not round up to a file-system block
gvnix shred -s 5 f                   # overwrite the first 5 bytes only
gvnix shred -s 1K f                  # 1024; suffixes like K, M, G as GNU's
gvnix shred -u f                     # overwrite, then rename through shorter names and unlink
gvnix shred --remove=unlink f        # just unlink: no overwrite, no renaming
gvnix shred --remove=wipe f          # obfuscate the name, then unlink
gvnix shred -f ro                    # add write permission if the file refuses to open
gvnix shred --random-source=FILE f   # the random bytes come from FILE
gvnix shred -s 0x10 f                # GNU's size grammar accepts 0x hex
gvnix shred - -z                     # `-`: shred standard output, if it is a file
```

The `-v` lines name each pass by its pattern's first three bytes in hex (`000000`,
`ffffff`, `aaaaaa`, …) or `random`; `-n 1 -z` is the one case whose names do not depend
on the random source:

```console
$ printf 'secret\n' > f
$ gvnix shred -v -n 1 -z f   # -v: a line per pass; the names here are fixed
shred: f: pass 1/2 (random)...
shred: f: pass 2/2 (000000)...
$ od -c f | head -1
0000000
```

Larger `-n` mix in GNU's fixed patterns in GNU's order (measured against the reference
with `--random-source`, e.g. `-n 4` prints `(random) (ffffff) (000000) (random)` on a
fresh source of zeros):

```console
$ gvnix shred -v -n 4 --random-source=/dev/zero -s 4096 f   # GNU's fixed patterns in GNU's order
shred: f: pass 1/4 (random)...
shred: f: pass 2/4 (ffffff)...
shred: f: pass 3/4 (000000)...
shred: f: pass 4/4 (random)...
```

Without `-x` the size is rounded up to the file system's block size before the passes:
a 2-byte file is overwritten to 4096 bytes. With `-x`, `-s N` writes exactly `N` bytes
and the file keeps its own length:

```console
$ printf '1234567890' > f
$ gvnix shred -x -s 5 -z f && stat -c %s f   # -x: exactly -s bytes, size stays
10
$ od -c f | head -1
0000000  \0  \0  \0  \0  \0   6   7   8   9   0
```

`-u` obfuscates the directory entry through shorter names (`0000`, `000`, …) before the
unlink, and `-v` shows each rename:

```console
$ printf 'x' > f
$ gvnix shred -v -u f   # -u: through shorter names, then unlinked
shred: f: pass 1/3 (random)...
shred: f: pass 2/3 (random)...
shred: f: pass 3/3 (random)...
shred: f: removing
shred: f: renamed to 0
shred: f: removed
```

`-n 0` is valid: no overwrite passes, and `-z` / `-u` still work — the file becomes one
zero pass (rounded up to a block, as above) and nothing else:

```console
$ gvnix shred -v -n 0 -z f   # -n 0: no overwrite passes; -z still runs
shred: f: pass 1/1 (000000)...
```

A run is silent unless `-v`; a failed operand is named and the run goes on to the rest
and exits 1:

```console
$ gvnix shred a1 nodir a2; echo $?   # a bad operand: named, the run goes on
shred: nodir: failed to open for writing: No such file or directory
1
```

The errors the card pins (all exit 1):

```console
$ gvnix shred -s abc f; echo $?   # -s garbage: refused before any file opens
shred: invalid file size: ‘abc’
1
$ gvnix shred missing; echo $?   # a file that is not there: named, exit 1
shred: missing: failed to open for writing: No such file or directory
1
$ gvnix shred ro-file; echo $?          # a mode-444 file, without -f
shred: ro-file: failed to open for writing: Permission denied
1
```

A size error is answered in the option loop, before any operand is opened, so no file is
touched. With `-f`, a file that refuses to open gets owner-write permission (GNU *sets*
the mode to `S_IWUSR` there — the read bits go away, as the reference does) and the
overwrite proceeds. `-` names standard output: gvnix refuses it when stdout is a pipe, a
terminal, a FIFO or a socket, with GNU's own `shred: -: invalid file type`.

## 2. Fields

None of its own. `shred` reads no port and emits no rows: the only text it produces is
the `-v` progress on stderr, and `--emit jsonl` writes zero bytes. Asking for a field
the schema does not have (`line` is the shared text field, always present) is an error
before any file is opened:

```console
$ gvnix shred -n 1 f --select bogus; echo $?   # an unknown field: refused, no file touched
shred: --select 'bogus': column 8: unknown field 'bogus' (fields: line, lineno)
1
```

## 3. Actions

`manifest()` lists three actions and `actions()` maps the arguments onto them exactly as
card §5 says: `shred.write` always, `shred.delete` with `-u`, `shred.set_mode` with `-f`.
No attributes ride along — the pass schedule is data the run reads, not policy input:

```console
$ gvnix actions shred f | grep '"name"'   # a plain run writes only
      "name": "shred.write",
$ gvnix actions shred -u f | grep '"name"'   # -u adds shred.delete
      "name": "shred.write",
      "name": "shred.delete",
$ gvnix actions shred -f -u f | grep '"name"'   # -f adds shred.set_mode
      "name": "shred.write",
      "name": "shred.delete",
      "name": "shred.set_mode",
```

Under a policy that refuses the write, the file is neither overwritten nor removed, and
the exit code is the auth-denied one (docs/04 §4):

```console
$ GVNIX_TEST_POLICY=deny gvnix shred -n 1 f; echo $?   # a denying policy: exit 126
shred: permission denied by policy: shred.write on f
126
```

## 4. In pipelines

`shred` reads no port and writes no rows (spec card §1): in a pipeline it is a silent
stage that does its work on the names its arguments carry, dropping whatever the upstream
stage sent — and the pipeline's status is the last stage's:

```console
$ gvnix run 'printf x | shred -n 1 -z -x -s 1 f | cat'; echo $?   # status 0: it is the last stage's
0
$ gvnix run 'shred -n 1 /nodir/x | cat'; echo $?   # shred's error does not fail the pipeline
shred: /nodir/x: failed to open for writing: No such file or directory
0
$ GVNIX_PIPEFAIL=1 gvnix run 'shred -n 1 /nodir/x | cat'; echo $?   # GVNIX_PIPEFAIL=1: it does
1
```

As the *first* stage with `-`, `shred` writes its passes into the pipe — which is not a
regular file, so it is refused exactly as GNU refuses it:

```console
$ gvnix run 'shred -n 1 - | cat'   # a pipe is not a regular file
shred: -: invalid file type
```

## 5. Plan without running

`--explain` shows the plan and does no file work; `--gvnix --dry-run` plans, authorizes,
and stops:

```console
$ printf 'x' > f
$ gvnix shred -u -f f --explain   # the plan; no file work at all
stage 1: shred -u -f f --explain
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  shred.write (Write) f
  shred.delete (Delete) f
  shred.set_mode (Write) f
$ gvnix shred -u f --gvnix --dry-run; ls f   # plans, authorizes, stops: f is still there
f
```

`lowering: opaque` is spec card §4.2: the pass schedule depends on the random source and
the file's size, so nothing is decided ahead of the run.

## 6. Known limits and planned

* **Copy-on-write and journaled file systems.** The overwrite is best effort there: the
  file system may write the new data elsewhere and keep the old blocks. This is GNU's own
  caveat (coreutils manual, and the `--help` text), not a gvnix difference.
* **`-` (stdout) cannot be rewound.** gvnix writes the passes through the output port,
  which is sequential: a multi-pass `-` appends instead of overwriting each pass from
  offset 0, and the port cannot be fsynced or truncated (`NOTES.md` carries the list).
* **`-u` renames through an existence check.** GNU's `renameat2(RENAME_NOREPLACE)` has no
  counterpart in the API, so the no-replace semantics are an existence check plus a
  rename; a race could still overwrite a name that appeared between the two
  (`NOTES.md`). The parent-directory `fsync` GNU does after each rename is skipped for
  the same reason.
* **Windows.** Nothing in this applet is platform-specific today (04 §6 keeps those
  paths in `src/platform/`); the overwrite itself works wherever files do.
* **Limits.** gvnix shreds regular files only: a FIFO or device operand is refused with
  `invalid file type` (GNU opens those and writes without end — see `NOTES.md`). `-n N`
  above 64 is refused (`shred: -n N: gvnix runs at most 64 passes`, exit 1, nothing
  written): 64 is a ceiling, above every published schedule, so `-n 35` runs all 35
  passes. `-s N` at or below the file's own size is never limited — those are the file's
  own bytes — and above it N grows the file up to 256 MiB; a size past both is refused
  before anything is written (`shred: NAME: -s N would grow the file past gvnix's limit
  of 268435456 bytes`, exit 1, no pass, no `-u`). gvnix never does less to a file's
  bytes than it was asked and still reports success.