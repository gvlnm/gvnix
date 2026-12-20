# `sysctl` usage

`gvnix sysctl` reads kernel parameters from `/proc/sys`. It is compatible with procps-ng 4.0.4's `sysctl` for read operations. Writing (`-w`, `VARIABLE=VALUE`) is not supported in version 0.1. The options every command shares (`--sql`, `--emit`, routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows them on `sysctl`.

## Reading parameters

Read a single parameter:

```console
$ gvnix sysctl kernel.ostype
kernel.ostype = Linux
```

Read multiple parameters:

```console
$ gvnix sysctl kernel.ostype kernel.osrelease
kernel.ostype = Linux
kernel.osrelease = 6.8.0
```

Use slashes instead of dots (both work):

```console
$ gvnix sysctl kernel/ostype
kernel.ostype = Linux
```

## Listing all parameters

List all readable parameters (sorted by name):

```console
$ gvnix sysctl -a
dev.cdrom.info = CD-ROM information, Id: cdrom.c 3.20 2003/12/17
...
kernel.ostype = Linux
...
```

Parameters that cannot be read (permission denied) print a note on stderr but do not
fail the run, and write-only keys are skipped silently — as procps does (NOTES.md 4).

## Structured output

Every variable is also a row of the `gvnix.sysctl@1` schema (`{key, value}`, spec card §4),
so `sysctl` composes with the rest of the pipeline. Ask for the rows with `--emit jsonl`:

```console
$ gvnix sysctl kernel.ostype --emit jsonl
{"key":"kernel.ostype","value":"Linux"}
```

The value is the file's bytes with its final newline removed — the bytes the GNU text
below splits into `key = value` lines, so the final newline is not part of the value.
A file that holds only a newline (`kernel.hotplug`) has value `""`; a 0-byte file has
no line, so a plain read emits no row for it.

The GNU text above is the row formatter. `-n` changes what the text looks like, not
the row; `-N` is the exception: it lists a key without opening its file (as procps
does), so a `-N` row carries the `key` with no `value` (`null` in `--emit jsonl`):

```console
$ gvnix sysctl -N kernel.ostype --emit jsonl
{"key":"kernel.ostype","value":null}
```

`-b` prints the raw value bytes, not rows, so it refuses a structured consumer up
front (`--emit` anything but text, `--sql`, `--select`, a routed output port):

```console
$ gvnix sysctl -b kernel.ostype --emit jsonl
sysctl: -b prints raw values; it cannot be combined with --sql/--select/--emit
$ echo $?
1
```

## Filtering output

Show only values (no key names):

```console
$ gvnix sysctl -n kernel.ostype
Linux
```

Show only key names (no values):

```console
$ gvnix sysctl -N kernel.ostype
kernel.ostype
```

Filter by pattern (extended regex):

```console
$ gvnix sysctl -r '^kernel\.os' -a
kernel.osrelease = 6.8.0
kernel.ostype = Linux
```

## Error handling

Ignore errors for missing parameters:

```console
$ gvnix sysctl -e nonexistent.param
$ echo $?
0
```

Without `-e`, a missing parameter fails the run: the exit code is the number of failed
keys, as procps does.

An unknown or ambiguous option (or one missing its argument) prints its message on
stderr and the whole usage text on **stdout**, and exits 0 — as procps does, so a
script reading either stays byte-compatible:

```console
$ gvnix sysctl --du kernel.ostype 2>&1 1>/dev/null
sysctl: unrecognized option '--du'
$ echo $?
0
```

Unique abbreviations of every long option work (`--de`, `--dr`, `--dry-run`); an
abbreviation of more than one option is ambiguous:

```console
$ gvnix sysctl --d
sysctl: option '--d' is ambiguous; possibilities: '--deprecated' '--dry-run'
```

```console
$ gvnix sysctl nonexistent.param
sysctl: cannot stat /proc/sys/nonexistent/param: No such file or directory
$ echo $?
1

$ gvnix sysctl no.such other.missing
sysctl: cannot stat /proc/sys/no/such: No such file or directory
sysctl: cannot stat /proc/sys/other/missing: No such file or directory
$ echo $?
2
```

## Multi-line values

Some parameters have multi-line values. Each line is printed with the key name:

```console
$ gvnix sysctl dev.cdrom.info
dev.cdrom.info = CD-ROM information, Id: cdrom.c 3.20 2003/12/17
dev.cdrom.info = 
dev.cdrom.info = drive name:
...
```

## Not supported (0.1)

Writing parameters (`-w`, `VARIABLE=VALUE`) is not supported in version 0.1:

```console
$ gvnix sysctl -w kernel.ostype=Test
sysctl: setting parameters is not supported yet
$ echo $?
1
```

Writing will be added in a future version as an Admin action.

## Options

- `-a, -A, -X, --all`: List all parameters
- `-n, --values`: Show only values
- `-N, --names`: Show only names
- `-e, --ignore`: Ignore errors (missing parameters)
- `-r, --pattern REGEX`: Filter by extended regex
- `-q, --quiet`: Quiet mode (no output when writing, not applicable in 0.1)
- `-b, --binary`: Binary output (raw value bytes, no keys, no newlines; refuses
  `--sql`/`--select`/`--emit`/routed output — they carry rows, not bytes)
- `--deprecated`: Include the parameters procps marks deprecated in `-a` listings
- `--dry-run`: procps' option ("print the key and values but do not write"); a no-op on
  reads, since 0.1 refuses every write. Accepted for compatibility, including its
  abbreviations (`--dr`)
- `-h, --help`: Show help
- `-V, --version`: Show version

## Examples

Read network parameters:

```console
$ gvnix sysctl -r '^net\.ipv4\.' -a
```

Check a specific setting:

```console
$ gvnix sysctl -n kernel.domainname
(none)
```

List all VM parameters:

```console
$ gvnix sysctl -r '^vm\.' -a
```