# 22. Packages: more commands, signed

> gvnix 0.1.9 · [all guides](README.md)

gvnix is one program with its commands built in. Some things do not belong in it: a command with a
large database, one under another licence, or one that only you need. Those can come as
**packages**, and then work like the others: rows, `--sql`, `--emit`, ports, policies, Tab.

gvnix's own first package is `file`, which says what files hold. You can also make your own; this guide
does both.

## `file`: what files hold

```console
$ gvnix pkg install file
file-rules       0.1.9      user   installed the rules of `gvnix file`, from libmagic
file             0.1.9      user   installed what files hold, by their content
$ gvnix file *
manual:    PDF document, version 1.7
notes:     ASCII text
photo.bak: PNG image data, 640 x 480, 8-bit/color RGB, non-interlaced
run:       POSIX shell script, ASCII text executable
$ gvnix file -i photo.bak
photo.bak: image/png; charset=binary
```

It looks at the content, not at the name. The options are those of the program `file`: `-b` (no names), `-i`, `--mime-type`,
`--mime-encoding`, `-L` (follow links), `-` for standard input. The rows have more: `file`, `mime`, `encoding`, `description`,
`extensions`, `size`, `error`.

```sh
# pictures and PDFs, whatever they are called
gvnix file ~/Downloads/* --sql "SELECT file, mime, size WHERE mime LIKE 'image/%' OR mime LIKE '%pdf'"

# what a folder is made of
gvnix run 'find . -type f -print0 | file --files0-from=- --sql "SELECT mime, count(*) AS n, sum(size) AS bytes GROUP BY mime ORDER BY n DESC"'

# names that lie: called .jpg, and are something else
gvnix file *.jpg --sql "WHERE mime <> 'image/jpeg'"
```

- It opens regular files only, so a FIFO or a device never holds it up. Links are named, not followed, without `-L`.
- A broken or hostile file costs at most ten seconds; then the row has an `error`, and the next file follows.
- As with `file`, a file that cannot be read is a row with an `error`, and the exit status is still 0. In a script:
  `--sql "WHERE error IS NOT NULL"`.
- The type is a good guess, not a proof. Do not decide by it alone whether a file is safe.
- Most lines are those of `file` 5.45, but not all: [LIMITATIONS §17](../LIMITATIONS.md).

## 1. The commands

```sh
gvnix pkg list                  # what is installed
gvnix pkg list --available      # what the release of your gvnix offers
gvnix pkg install NAME          # from the release of your gvnix, with what it needs
gvnix pkg install ./FILE.tgz    # from a file
gvnix pkg update                # after an update of gvnix
gvnix pkg remove NAME
gvnix pkg verify                # every file against its signed sum
```

- root installs for all users, everyone else for themselves. `--system` and `--user` choose.
- A package belongs to one version of gvnix. After an update its command does not run; the message is the
  line to type: `gvnix pkg update`.
- Nothing is fetched unless you type `install`, `update` or `list --available`. gvnix remembers the last list it got, so a command
  that is missing can name the line to type: `unknown applet 'file': a package has it: gvnix pkg install file`.
- Only packages signed by a key that you trust are installed. There is no option to skip that.

## 2. Make one

A command that gives the names in a hosts file. It is a folder with these files:

```text
hosts/package.yml   hosts/LICENSE   hosts/README   hosts/bin/gvnix-hosts
```

`package.yml` says what the command takes and what its rows have. So `gvnix hosts --help` and Tab work
without starting it:

```yaml
form: 1
name: hosts
version: 0.1.9                 # of your gvnix
kind: command                  # or data
platform: linux-x86_64
license: MIT
about: the names in a hosts file
command:
  read_only: true              # it changes nothing
  operands: { name: FILE, about: "the file (/etc/hosts)", max: 1, files: true }
  fields:
    - { name: address, type: text, about: the address }
    - { name: name, type: text, about: one of its names }
  text: "{address:<16} {name}"   # a row as text
```

Options look like this, and arrive checked:

```yaml
  options:
    - { name: brief, short: b, about: less }
    - { name: lines, short: n, about: how many, value: N, number: true }
    - { name: color, about: when, value: WHEN, values: [auto, always, never] }
```

The program can be in any language. It reads one [MessagePack](https://msgpack.org) map, the request,
and writes a map for each row. In Python, with the package `msgpack`:

```python
#!/usr/bin/env python3
import sys, msgpack
req = next(msgpack.Unpacker(sys.stdin.buffer))
file = (req["operands"] or ["/etc/hosts"])[0]
for line in open(file):
    words = line.split("#")[0].split()
    for name in words[1:]:
        sys.stdout.buffer.write(msgpack.packb({"address": words[0], "name": name}))
```

The request has more: `options`, `fields` (those that will be read: leave the others out when they cost
time), `filters`, and the folders of the package and of those that it needs
([all of it](../02-architecture.md#133-packages-commands-and-data-that-are-not-built-in-api-0173)).

A command that also reads standard input says `input: true`, or `input: on-request` for only when `-` is named. The value of an option that is a
file gets `file: true`; then policies are asked about it.

In Rust, the small crate `gvnix-program` in gvnix's source reads the request and writes the rows; `packages/file` uses it.

## 3. Sign it

In a copy of gvnix's source:

```sh
cargo xtask packages keygen me --out ~/keys          # once: me.key (keep it), me.pub
cargo xtask packages make --key ~/keys/me.key --id me --out ~/release ~/hosts
```

`~/release` now has the package and the signed list of the release. Until you trust the key, nobody can
install it:

```console
$ gvnix pkg install ~/release/gvnix-pkg-hosts-0.1.9-linux-x86_64.tgz
pkg: /home/you/release/gvnix-pkg-hosts-0.1.9-linux-x86_64.tgz: signed by key "me", which is not trusted here
```

Trust it by copying `me.pub` to `~/.gvnix/keys/`, or to `/etc/gvnix/keys/` for all users. Others must not be able
to write there.

## 4. Use it

```console
$ gvnix pkg install ~/release/gvnix-pkg-hosts-0.1.9-linux-x86_64.tgz
hosts            0.1.9      user   installed the names in a hosts file
$ gvnix hosts h
127.0.0.1        localhost
192.168.1.10     nas
192.168.1.10     files
$ gvnix hosts h --sql "WHERE name LIKE 'f%'" --emit jsonl
{"address":"192.168.1.10","name":"files"}
```

A program that was changed is not run:

```console
$ gvnix hosts h
hosts: the package is not used: bin/gvnix-hosts was changed
$ gvnix pkg verify
pkg: hosts: bin/gvnix-hosts was changed
hosts            0.1.9      user   bad       bin/gvnix-hosts was changed
```

`gvnix pkg install` with the same file puts it right.

## 5. Your own address

Put the files of `~/release` on a web server, or in a folder, and name it in `~/.gvnix/config.yml` or
`/etc/gvnix/config.yml`:

```yaml
packages:
  from: https://packages.example.com/gvnix/{version}
```

Then `gvnix pkg install hosts` and `gvnix pkg update` take them from there. The same way a network without the
internet gets gvnix's own. The signature counts, not the server.

`dir: /opt/gvnix-packages` in the same place moves the packages, when `/var/lib` is mounted `noexec`.

## 6. Policies and the audit log

A [policy](16-policies.md) can refuse installing (`"actions": ["pkg.install"]`), all commands of packages
(`"actions": ["pkg.run"]`) or one (`"applets": ["hosts"]`). The audit log has the path of the
program that ran, with the package and its version in it.

## What it does not do (yet)

- What a package's program does by itself is not checked by policies. It is a program like any other.
- gvnix's own packages are for Linux (x86_64, aarch64).
- `gvnix --list`, `install-links` and the page do not show packages' commands.
- No version ranges, no scripts at installation, no packages from strangers.
