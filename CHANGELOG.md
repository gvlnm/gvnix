# Changelog

What changed for users of gvnix. Each command has its own version and a detailed
`applets/NAME/CHANGELOG.md`; `gvnix NAME --gvnix-version` prints the version you have.

## 0.1.9 (2027-01-02)

- New commands: `gzip`, `gunzip` and `zcat`, compatible with GNU gzip 1.12. `gzip -l` gives rows, so `--sql`, `--emit jsonl` and
  ports work with it. An unfinished file is private and goes when something fails; the source stays until its replacement is
  complete. See [gzip's usage](applets/gzip/USAGE.md).
- **Changed:** ports pack and unpack. `--port out=file:log.jsonl.gz` (or `.bz2`, `.xz`, `.zst`; files and S3 objects) writes a packed
  file; before, it wrote plain text under that name. What is packed already is not packed again. `--port in=s3://…` unpacks by
  the first bytes, except for commands about the bytes themselves, such as `gunzip` and `sha256sum`. `?compress=none` turns it
  off, `?compress=gzip|bzip2|xz|zstd` asks for a format. See [guide 13](docs/guides/13-ports.md).
- **New: `gvnix pkg`**, for more commands and data in signed packages: `list`, `install`, `update`, `remove`, `verify`. A package's command has rows,
  `--sql`, ports and policies as a built-in one. Nothing unsigned is installed, and nothing is fetched unless you type `install`, `update` or
  `list --available` (what the release offers). You can make and sign your own. See [guide 22](docs/guides/22-packages.md).
- **New: `gvnix file`**, the first package (`gvnix pkg install file`): what files hold, by their content, with the options and the text of `file`, and as
  rows: `gvnix file * --sql "WHERE mime LIKE 'image/%'"`. It opens regular files only, and no file can hold it up. Where it differs from `file`:
  [LIMITATIONS §17](docs/LIMITATIONS.md).
- **New: several inputs.** `--port in=` can be given more than once, for S3 objects and files. Each input has its own fields, which are put
  together by name; only those a query reads have to agree. They are read at the same time (`?parallel=N`), in order or, faster, with `?order=any`. `*` stands for all
  objects or files that fit (`in=s3://logs/2027/01/*.gz`). The profile of a port can name the schema of its
  records, or one for each version of a log (`schemas:`, by date, name or fields), and `--schema-required` refuses an input without one.
  Its `select:` gives fields of different names one name, for every query.
- **New: `--emit jsonl+schema`**, JSON lines that begin with the names and types of their fields. gvnix reads them back with the same types; with
  `--schema-required` a log in JSON lines may bring its schema in this way.
  Web addresses are inputs as well
  (`'in=https://HOST/PATH?QUERY#cred=NAME'`, our settings after the `#`). `source` names the input of a row, and `?on_error=skip` goes on without an
  input that fails. Before, only the last `--port in=` was read, without a word. See [guide 13](docs/guides/13-ports.md).
- **Changed:** when an input breaks (a cut download, a damaged record), an S3 output is not written, in the whole pipeline. Before, the
  result from half the input took the place of the object that was there. A file keeps what was written, as after `>`.
- **Changed:** a field that first appears after the first 100 records, or that a `--schema` file lacks, is an error only when the query reads it.
- **Changed:** the audit log no longer has the query of a web address (`https://host/path?***`), for `curl` and all other commands: it may hold
  a key, as in a signed link.
- Fixed: `--port out=…` added a newline when the output did not end with one. Text was not harmed; packed and other binary files
  were: `gzip` reported them as damaged. A command whose whole output goes to a file or an S3 object now writes its own bytes
  there, as `> FILE` does. To write such files with 0.1.8 or older, use `> FILE`.
- New commands: `bzip2`, `bunzip2` and `bzcat`, compatible with bzip2 1.0.8, with the same care for your files. See
  [bzip2's usage](applets/bzip2/USAGE.md).
- New commands: `xz`, `unxz` and `xzcat`, compatible with xz 5.4.5, for `.xz` and `.lzma` files, with a limit for the memory
  (`--memlimit`) and packing on several threads (`-T`). `xz -l` gives rows. See [xz's usage](applets/xz/USAGE.md).
- New commands: `zstd`, `unzstd` and `zstdcat`, compatible with zstd 1.5.5: fast, with levels from `--fast` to `--ultra -22` and
  packing on several threads (`-T0`). `zstd -l` gives rows. See [zstd's usage](applets/zstd/USAGE.md).
- New command: `tar`, compatible with GNU tar 1.35: store, list, unpack and add to archives, plain or packed with gzip, bzip2, xz or zstd,
  without another program. Nothing is unpacked outside of the folder, whatever names and links the archive has, and links in the
  folder are never followed. `tar -t` gives rows, so `--sql`, `--emit jsonl`, `--snapshot` and `--diff` work with it. See
  [tar's usage](applets/tar/USAGE.md).
- New commands: `zip` and `unzip`, compatible with Info-ZIP zip 3.0 and unzip 6.0. An archive is replaced only when the new one is
  complete. Nothing is unpacked outside of the folder; links in it are never followed, and archives that grow without end are stopped.
  `unzip` also reads lzma, zstd and xz members, and archives from a pipe, a web address or S3 (`unzip -l - --port in=https://…`).
  `unzip -l` gives rows, so `--sql`, `--emit jsonl`, `--snapshot` and `--diff` work with it. Encrypted archives are not read or written.
  See the usage of [zip](applets/zip/USAGE.md) and [unzip](applets/unzip/USAGE.md).
- `ls --icons` (gvnix's own option): an icon before each name for folders, links, pictures, archives, source code and so on. It needs a
  [Nerd Font](https://www.nerdfonts.com/) in your terminal, or `GVNIX_ICONS=emoji` for emoji. `--icons=auto` shows them only on a
  terminal; JSON, ports and snapshots never get them.
- `gvnix serve`: a small picture before each file in a result: folder, link, picture, video, archive, source code, program and
  others. What kind of file it is comes from the ending of its name. Downloads and copies do not have the pictures.

## 0.1.8 (2027-01-01)

- `ls --color=auto` and `--color=always`: colours as GNU `ls` has them, from `LS_COLORS` or with GNU's own. Until now gvnix
  refused both, so `alias ls='ls --color=auto'` ended in an error. JSON, ports and snapshots never get colours.
- `ls`: small corrections for broken links and for `--time-style=+`; see `applets/ls/CHANGELOG.md`.

## 0.1.7 (2026-12-31)

- `gvnix secret list` says which files have encrypted values, and which secrets are not used because an earlier place has the
  same name; `gvnix secret check` says where a secret came from: the environment, the file or Vault. See
  [guide 15](docs/guides/15-secrets.md#10-where-a-secret-comes-from-and-mixing-the-places).
- One secret can have its fields in several places: in a file, `password: "@cred:db-server.password"` takes the field of
  another secret, from Vault, the environment or another file. The `hosts:` of both count.
- Windows: secrets can be in files, as on Linux. gvnix looks at who has rights to the file and its folder, refuses it when others
  than you, SYSTEM and Administrators do, and prints the command that puts it right. Before, it refused every file.
- A secret with a `-` in its name can come from the environment: `ops-bot` is `GVNIX_CRED_OPS_BOT__TOKEN`.

## 0.1.6 (2026-12-31)

- Secrets can be stored encrypted (Linux with a TPM 2.0): `gvnix secret init` makes a key that only this computer's
  TPM gives back, with a PIN if you want one, and `gvnix secret set NAME FIELD` stores a value with it. Commands use such a
  secret as before; plain files keep working. See [guide 15](docs/guides/15-secrets.md#8-store-it-encrypted-linux-with-a-tpm).
- Telegram: any command can write to people and groups through your bot, `--port 'out=telegram://CHAT?cred=NAME'`; only
  the bot's token is needed, as a secret. `gvnix ports chats NAME` shows the chats' numbers.
  See [guide 13](docs/guides/13-ports.md#5-telegram-a-message-to-the-people-on-duty).
- Secrets from Vault or OpenBao: `~/.gvnix/vault.yml` names the server and the secrets that come from it, and `@cred:NAME`
  reads them there. Login with AppRole or a token, which can itself be stored encrypted.
  See [guide 15](docs/guides/15-secrets.md#9-from-vault-or-openbao).
- The Tab key completes gvnix's commands, their options and values, the fields in `--sql` and `--select`, stored ports and
  snapshots. `gvnix sh` does it by itself; for bash, zsh and fish add `source <(gvnix completion bash)` (or `zsh`; fish:
  `gvnix completion fish | source`) to the shell's start file. `--plain` also does it for `ls`, `cp` and the others.

## 0.1.5 (2026-12-30)

- The page of `gvnix serve` has a filter builder: **Filter…** beside Run. Conditions, groups (all, any, none), regular
  expressions, sorting and counting, without writing SQL; built-in questions and typed commands open in it too.
  See [PLAYGROUND.md](docs/PLAYGROUND.md#filter-without-sql).
- SQL: `LIKE`, `ILIKE` and `REGEXP` also search lists, such as the command line of `ps`: `args ILIKE '%--port 80%'`.
- SQL: a `--sql` with thousands of conditions ended gvnix with "stack overflow". Up to 6000 operators now work, also where a
  program has little stack, and more are refused with a message.
- `gvnix describe --unavailable COMMAND …` also lists the fields that the command cannot give with these options.

## 0.1.4 (2026-12-29)

- The page of `gvnix serve` has a setting "Use HTTPS on this computer". It counts at once, shows the certificate's
  fingerprint before your browser warns, and sends old `http://` bookmarks on. It is off at first; `--https` still does it for one start.
- The page and [PLAYGROUND.md](docs/PLAYGROUND.md#why-does-the-address-say-http) say why the address on your own computer is
  `http`, who could read what goes there, and who could not.

## 0.1.3 (2026-12-29)

A preview for the desktop. Windows has a download for the first time, with an icon near the clock that opens the page;
on every system the page answers many more questions.

### The page (`gvnix serve`)

- `gvnix serve` in a container stops at once on `docker stop`, `podman stop` and Ctrl-C. It ignored
  them, and was killed after 10 seconds. The commands of the page now end with it, also when it is
  stopped by `kill` or Ctrl-C.
- The page of `gvnix serve` has its questions about ports and connections on macOS, and those about
  ports, connections, addresses, adapters and memory on Windows.
- The page of `gvnix serve` answers "what changed?": save a snapshot under a name, later choose it from a
  list, and see which folders grew, what `pip install` added, which files, programs and ports are new.
  All snapshots are on one page, to compare, look at, rename and delete.
- File indexes: the page makes the index that "Find files by name" needs, of the folder you choose, with a
  name and a description, and updates and deletes it. Two of them can be compared
  (`gvnix snapshot diff locate/OLD locate/NEW`).
- Commands on the page have their SQL in double quotes, so that a text can be added as it is:
  `--sql "WHERE name LIKE '%report%'"`. They also work pasted into Windows' own terminal.
- The page has settings, in a tree with a search, also from the icon's menu: port, colours, protected folders, limits. When
  another program has the port, the page names it.
- One server for each user: a second `gvnix serve --open` opens the page of the first. Without `--open` it prints the
  address and ends with status 1.
- Your own snippets, the tabs, the settings and the logs are in one database that new versions find again
  (`~/.gvnix/serve/gvnix-serve.sqlite`). Snippets have versions, and go out and in as files. **Changed:** the page no
  longer changes snippet files that it did not make; `serve/history.jsonl` and `serve/deleted.jsonl` are no longer written.
- The page shows how much room snapshots and file indexes take, and deletes what stopped commands left of them.
- Three questions run at a time, and ten more wait for their turn (both can be set). A light on each tab says how it
  stands: waiting, running, finished, error.
- The page's commands take at most half of the computer's processors together (can be set), at a low priority.
- "Open a terminal" on the page opens a window of a terminal that the computer has (Windows Terminal, iTerm, Konsole, …)
  with `gvnix sh` or the usual shell, in a chosen folder. It can be turned off.
- On the page, a column such as `sum(rss) AS memory` is shown like the field it is made of: 1.7 GiB, not 1809350656.
- A click on a category shows its questions with their descriptions. You can give each a priority, and sort by it, by name
  and by how often it was asked.
- Activity: a log on the page of everything deleted there and of the questions asked, for each category.
- A command's messages are above its rows on the page: a few lines, and all of them on a click.
- Free some space: tick files in a result and move them to the Trash (Windows: the Recycle Bin), or
  delete them permanently when you select that. System folders are protected, and `serve: protected:` in
  `config.yml` adds yours. Commands on the page still only read.
- The page has 70 new questions, in four new groups too: what changed, log files, projects and code
  (Python environments and their packages, build folders, caches), and security checks.
- The page saves a result for Excel, as CSV, TSV, JSON, JSON Lines, Markdown or a web page, or copies it: the
  rows you see, in their order.
- A parameter of a `gvnix serve` snippet can have another default on some systems
  (`default_on: {windows: SYSTEM}`), and a snippet another command (`command_on`).

### An icon, for people who use no terminal

- The icon's menu has "Open a terminal": a window with `gvnix sh`, on Windows and macOS.
- An icon in the Windows taskbar, `gvnix-tray.exe`, for people who use no terminal. Its menu opens
  the page, stops and starts it, and starts it when you log in. Quit ends everything it started.
- The same icon for the macOS menu bar: `gvnix.app`, made on a Mac with
  `crates/gvnix-tray/macos/build.sh`. `docs/DESKTOP.md` tells about both. The app itself is
  no download yet, because Apple has not checked it.

### Commands and documents

- `tail -F` always says when a followed name is deleted. It could miss that when a link stood there. (`tail` 0.2.5)
- [COMPARISON-FILES.md](docs/COMPARISON-FILES.md): gvnix beside file managers, `locate`, Everything and disk tools.
- `PRIVACY.md` says what gvnix stores on your computer and when it uses the network. It sends nothing
  to its makers.
- `ps -w`, `ps -ef ww`, `ps auxww` and `ps --cols N` work. On a terminal `ps` cuts a line at the window's
  edge, as on Linux; `ww` shows all of it.
- `updatedb` 0.1.2: an index of the whole computer has `/etc`, not `//etc`, and leaves out the folders and file
  systems it is told to. If you made one, run `updatedb` again.
- A file index is half as large: `updatedb`'s databases no longer hold lookup tables for sizes, times and
  owners, which saved almost no time. Indexes that you have still work; update them to have small ones.
- `--diff NAME`: a query may name the row's own fields, also for added and removed rows
  (`gvnix ps -e --diff procs --select change,pid,comm,args`). `gvnix snapshot diff` takes `--sql`,
  `--select` and `--emit`, and `gvnix snapshot rows NAME` prints a snapshot's rows. A parent process
  that changes now counts as another process in `ps`.
- A policy rule can leave actions alone: `except_actions`.
- `--gvnix-version` of `curl`, `free`, `kill`, `pkill` and `netstat` prints their version; it printed an older one.

### macOS

- `id` and group names on macOS: a list was read in a way that is not allowed for its address.
- `ss` and `netstat` work on macOS, for the sockets of your own programs; with `sudo`, for everyone's.
- `ps` on macOS: `--select psr` and `--select wchan` are errors now; they were always empty there.

### Windows (a preview)

- `ps`, `df` and `uptime` work on Windows. What Windows does not have is shown as missing, not as 0.
- As administrator, `ps` on Windows shows the user, program and arguments of other people's
  processes and of the services.
- `--snapshot`, `--diff` and `gvnix snapshot` work on Windows. gvnix's folder there is
  `%LOCALAPPDATA%\gvnix`, and only you and the system can read what is in it.
- Times on Windows are in the computer's time zone; they were in UTC.
- On Windows gvnix no longer reads `\etc\gvnix`, a folder that any user could make there.
- `ls`, `stat` and `find` know the number of links, the file's number and its blocks on Windows.
- `gvnix serve` works on Windows, for your own computer only (`127.0.0.1`). It refuses to start as
  administrator.
- On Windows the commands of the page end with `gvnix serve`, also when it is killed, and each may
  use 2 GiB of memory at most.
- `gvnix sh` works on Windows: a command lost its name there (`cat x` ran `gvnix x`), and no pipeline
  started.
- `gvnix sh` without a script gives a prompt on Windows, with editing, history, Tab and Ctrl-C. It
  said "the terminal can't be switched to raw mode on this platform".
- The prompt of `gvnix sh` comes back at once after `notepad` and other programs with windows of their
  own. It waited for their end, and no key could stop that.
- On Windows a path has one kind of separator: the one it was typed with, and `/` in `gvnix sh`. It was
  a mix: `C:\Users\me/file`.
- `ss` and `netstat` work on Windows: TCP and UDP, with the process of each socket (`-p`).
- `curl` and the ports take `https:` on Windows. Windows itself checks the certificate.
- `free` on Windows shows what is really free; it was often 0. `uname -a` says `Windows` and the number
  of the last update, and `Darwin` on macOS, where it said `unknown`.
- A link of `gvnix install-links` runs on Windows also when it is typed in full: `gv-ls.exe`, `LS.EXE`.
- `mv`, `ln` and `install` work with paths such as `C:\a\f.txt` on Windows; `mv C:\a\f.txt C:\b` failed.
- `kill`, `pkill`, `free`, `ip` and `ping` work on Windows. `kill` ends a process at once, whatever the signal,
  and refuses those that Windows cannot run without.
- A command that is not made for the system, such as `vmstat` on Windows, says so in a note when it fails.
- `gvnix install-links` works on Windows: `ls`, `grep`, `sed` and the rest under their own names, or
  as `gv-ls`, …, without WSL and without administrator rights.
- On Windows and macOS a command that shows a column the system has no values for says so after its
  table: `ps: note: not known on windows: tty`. Only on a terminal; `GVNIX_NOTES=off` turns it off.
  The page's list of a command's fields says `(not on Windows)` or `(not on macOS)`.

## 0.1.2 (2026-12-26)

Fewer ways to lead `cp`, `mv` and `install` elsewhere while they run, and fixes to them. Please
update if you use them in directories that other users can write to.

### Security

Each of these needs another user who can write to a directory the command works in, and who puts
something else at a name while it runs. GNU coreutils 9.4 has most of these races too.
`docs/LIMITATIONS.md` §15 says what remains.

- **`install`: once it has made or entered a directory, putting a link or another directory at
  its name redirects nothing**, and what it made gets the owner, mode and times, not what has the
  name by then. What is already at a name when `install` gets there is used, as in GNU.
  (`install` 0.1.2)
- **The same for `mv` of a directory to another file system**, on the source's side and the
  destination's. A further hard link is made to the file that was copied and to no other, and
  only directories that were copied are emptied. (`mv` 0.1.3)
- **The same for `cp -R` and `cp -a`**, for everything below an operand, on both sides. The target
  directory, and those `--parents` makes in it, are entered once for all operands. The operands'
  own paths are looked up by name, as in GNU. (`cp` 0.1.5)
- **`mv` into an existing directory** enters it once: all operands go there, as with GNU's.
  (`mv` 0.1.3)

### Fixed

- `mv` moves FIFOs and sockets to another file system, and trees deeper than 2,000 directories.
- `install -D` and `-d` make parent directories with mode 755 whatever the umask, as GNU's does
  (a default ACL and the setgid bit of the parent work as before).
- `cp --parents` leaves the directories it makes with the mode GNU's does, and copies nothing when
  one of them cannot be made. `cp` into a directory that can be entered but not listed works.
- `cp --update=none -u` keeps existing files. `cp -rL DIR LINK`, where LINK leads to DIR, stops
  instead of copying it into itself again and again, and `cp` reports a further hard link it could not make.
- `mv` to another file system does not remove a source directory it could only list in part.
- The downloads and the image no longer contain the names of folders on the machine that built them.

### Windows (an experiment, no download yet)

- Built from source, the everyday file commands work: `cp`, `mv` (also between drives), `rm`,
  `du`, `chmod` for the read-only flag, `touch -d`, `ln`, `install`, `mktemp`, `whoami`,
  `hostname`, `id`, `uname`. `docs/LIMITATIONS.md` §16 says what does not.
  (`rm` 0.1.4, `rmdir` 0.1.2, `mktemp` 0.1.2)

### Documentation

- A guide with check scripts to copy: [Wait for a build, a deployment or a
  migration](docs/guides/21-wait-for-a-job.md).

### For applet authors

- API 0.151 to 0.156: open, create, rename and link relative to an open directory
  (`DirHandle`), `AuthFs::at`, one entry by directory handle or by path, and `Pinned`, an entry
  held for changes to its owner, mode and times. `ErrnoExt` gives the same error numbers on
  Windows as on Unix. Nothing to change in existing applets.

## 0.1.1 (2026-12-24)

A security release. Please update if you run `mv`, `tail -F` or `chmod -R` where other users can
write, or if you use policy files.

### Security

Each of these needs another user who can write to the directory the command works on, and who swaps
a file or directory there for a symbolic link while it runs. All were found by our own tests.

- **`mv` of a directory to another file system could take files from somewhere else.** With a link
  swapped in for a subdirectory of the source, files of the link's target were moved to the
  destination. (`mv` 0.1.2)
- **`tail -F` and `--follow=name` followed a link that replaced the file**, and printed what it
  points to. They now say so, as GNU tail does, and go on when a file is back. A log that is a link
  from the start is still followed when the link changes. A FIFO put there no longer stops
  `tail`. (`tail` 0.2.4)
- **`chmod -R` could change the mode of a link's target** on kernels before 6.6, and in containers
  whose system-call filter does not know the newer call. GNU chmod 9.4 has this race too.
- **Policy rules with `actions` or `applets` and `paths` now apply to files found during a
  walk.** In 0.1.0 a rule against deleting under `/srv/backups` stopped
  `rm /srv/backups/x`, but not `rm -r /srv` or `find /srv -delete`. The sample
  `restricted.policy.json` uses such rules. Rules written with `class` were not affected.

Races that remain, in GNU's tools too: [LIMITATIONS §15](docs/LIMITATIONS.md).

### New

- **`retry` 0.3.0 tells "not yet" from "failed for good".** `--retry-on LIST` and
  `--stop-on LIST` name the exit statuses to wait on and the ones to give up on. A final
  failure ends the wait at once with the command's own status; running out of tries or time
  exits 124.
- **`retry --capture`** puts each attempt's output into its row: `stdout`, `stderr` and
  `truncated`, the last 64 KiB of each (`--capture-max` changes that). Off by default, because
  output can hold secrets. Every row also has `ended` beside `started`.
- **`ps -o etime` and `-o etimes`**: how long a process has been running, as procps prints it.

### Fixed

- **`gvnix serve`** no longer refuses a command with "4 commands are running already" when one
  of the four has just ended.
- `mv` to another file system keeps extended attributes (`user.*`), and exits 0 when the times, the
  owner or the mode cannot be kept there, as GNU mv does. It exited 1 although the move had
  succeeded.
- `netstat`: `--help` is net-tools' own text, and abbreviated long options work as there.
  `--econet`, `--ip6`, `--debug` and `-A local`, which net-tools does not have, are gone.
- `find … -exec COMMAND {} +` exits 1 when COMMAND cannot be started, as GNU find does; it
  printed the message but exited 0.

### Security tests

- `cargo xtask security NAME` stops a command before every path it looks up and swaps the path for
  a link there, so a race is tested every time and not by luck. 55 cases for 13 commands: `chgrp
  chmod chown cp id install kill mv rm sort split tail whoami`.
- Nineteen commands have regression tests for the security bugs published for uutils
  coreutils in 2026: `comm cp cut env expr install ln mkdir mkfifo mktemp rm rmdir sort split
  tail touch tr uniq wc`.

### For applet authors

- API 0.150: extended attributes of an open file (`ReadHandle::xattrs`,
  `WriteHandle::set_xattr`). Nothing to change in existing applets.
- API 0.149: a child's output can be captured (`spawn_gvnix_captured`,
  `spawn_external_captured`, `ExternalChild::wait_captured`). Nothing to change in existing
  applets.
- API 0.148: the policy fix above. Applets need no change.

## 0.1.0 (2026-12-20)

The first release: one binary with GNU-compatible Unix commands that can also pass typed rows.

- The commands are listed in the [README](README.md#the-commands). Their text output, messages
  and exit statuses follow GNU, procps-ng, iproute2 and the other originals, and are tested
  against them.
- `--sql`, `--select` and typed output (JSON lines, CSV and others) on every command that has
  rows; `gvnix help sql`.
- Named output ports, with files, S3, MQTT and NATS as targets (S3, MQTT and NATS are previews).
- `--snapshot` and `--diff`: what changed since last time.
- Policy files and an audit log.
- `gvnix sh`, and `gvnix serve`, a local page to try commands in.
- Linux on x86-64 and arm64, a container image, and a macOS preview.

[LIMITATIONS](docs/LIMITATIONS.md) lists what does not work yet.
