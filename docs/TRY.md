# Try gvnix on your own files, read-only

The image `docker.io/gssmahadevan/gvnix` runs on x86-64 (Linux, WSL, Docker Desktop on Windows and on
Intel Macs) and arm64 (Apple silicon Macs, arm64 Linux); Docker and Podman pick the right one.
It holds gvnix and nothing else, so to look at your own files you mount them into it
**read-only** (`:ro` or `readonly`): the commands can read them, nothing can change them.

Every command takes `--examples`: `docker run --rm docker.io/gssmahadevan/gvnix du --examples`.

## Linux

```sh
# Docker: run as yourself, so the container reads only what you can read
g() { docker run --rm --user "$(id -u):$(id -g)" -v /:/host:ro -w "/host$PWD" docker.io/gssmahadevan/gvnix "$@"; }
g df -h /host                  # the disk / is on
g du -sh /host/usr/share       # how big
g du -d 1 -h .                 # the directory you are in (it is /host/... inside)
g find /host/var/log -type f --sql "SELECT path, size ORDER BY size DESC LIMIT 5"
g ls -l --sql "ORDER BY size DESC LIMIT 5" .   # the five biggest here

# Podman (rootless) already runs as you; --userns=keep-id shows your files as yours, not root's
podman run --rm --userns=keep-id -v /:/host:ro docker.io/gssmahadevan/gvnix df -h /host
```

- Your files are under `/host` inside the container: `/home/you` is `/host/home/you`.
  `-w "/host$PWD"` starts the command in the directory you are in, so `.` works.
- `--user` matters with Docker: without it the container runs as root and can read every file
  on the machine (`/etc/shadow` too). With it, a directory you may not read gives
  `Permission denied`, as with GNU `du` and `find`.
- Owner names come from the image's `/etc/passwd`, where uid 1000 is `app`. To see your own
  names, add `-v /etc/passwd:/etc/passwd:ro -v /etc/group:/etc/group:ro`.
- `df` with no operand lists the container's own mounts and every mount under `/host`; give it
  a path (`df -h /host /host/home`) for the disks you care about.
- SELinux (Fedora, RHEL): do not add `:z` or `:Z` to a mount of `/` (it relabels your system's
  files). Add `--security-opt label=disable` instead.

## WSL (Windows Subsystem for Linux)

WSL is x86-64 Linux: the Linux lines above work as they are, inside WSL, with Docker Desktop's
WSL integration or Docker installed in WSL. Your Windows drives are under `/mnt/c`, … there:

```sh
docker run --rm --user "$(id -u):$(id -g)" -v /mnt/c:/c:ro docker.io/gssmahadevan/gvnix \
  du -d 1 -h /c/Users/YOU/Documents
```

Reading Windows drives from WSL is slow: start with one folder, not all of `C:`.

### The native binary in WSL (or any Linux)

One static file, no Docker. Download it in WSL's shell, not in Windows:

```sh
curl -LO https://github.com/gvlnm/gvnix/releases/download/v0.1.5/gvnix-0.1.5-linux-x86_64.tar.gz
tar xzf gvnix-0.1.5-linux-x86_64.tar.gz      # arm64 Linux: gvnix-0.1.5-linux-arm64.tar.gz
cd gvnix-0.1.5-linux-x86_64
./gvnix du -d 1 -h ~ --sql "ORDER BY size DESC LIMIT 10"
./gvnix serve --open                          # the playground page, in your Windows browser
```

Use WSL 2: WSL 1 lacks parts of `/proc`. Windows' own processes are not shown, and your Linux
home is much faster than `/mnt/c`: [LIMITATIONS §14](LIMITATIONS.md).

## Windows (the native programs, preview)

No Docker and no WSL: a `.zip` with `gvnix.exe` and an icon that opens the page. It is not signed, so Windows
may warn; [DESKTOP.md](DESKTOP.md) says what to compare first. In PowerShell:

```powershell
curl.exe -LO https://github.com/gvlnm/gvnix/releases/download/v0.1.5/gvnix-0.1.5-windows-x86_64.zip
tar -xf gvnix-0.1.5-windows-x86_64.zip
cd gvnix-0.1.5-windows-x86_64
.\gvnix du -d 1 -h $env:USERPROFILE\Documents
.\gvnix-tray                                    # the icon and the page
```

What does not work there yet: [LIMITATIONS §16](LIMITATIONS.md).

## Windows (PowerShell, Docker Desktop)

```powershell
docker run --rm --mount "type=bind,source=C:\,target=/c,readonly" docker.io/gssmahadevan/gvnix df -h /c
docker run --rm --mount "type=bind,source=$env:USERPROFILE\Documents,target=/docs,readonly" `
  docker.io/gssmahadevan/gvnix du -d 1 -h /docs
docker run --rm --mount "type=bind,source=$env:USERPROFILE\Downloads,target=/dl,readonly" `
  docker.io/gssmahadevan/gvnix find /dl -type f --sql "SELECT path, size ORDER BY size DESC LIMIT 10"
```

- `--mount … readonly` says the same as `-v …:ro` without the colons a drive letter adds.
- Docker Desktop shows Windows files with Linux owners and modes it makes up; names, sizes and
  times are the real ones. Walking a whole drive through it is slow: start with one folder.

## macOS (the native binary, preview)

One file runs on Apple silicon and Intel Macs (macOS 11 or later), with no Docker:

```sh
curl -LO https://github.com/gvlnm/gvnix/releases/download/v0.1.5/gvnix-0.1.5-macos-universal.tar.gz
tar xzf gvnix-0.1.5-macos-universal.tar.gz
cd gvnix-0.1.5-macos-universal
./gvnix df -h ~
./gvnix du -d 1 -h ~/Documents --sql "ORDER BY size DESC LIMIT 10"
./gvnix ls -lR ~/Projects --snapshot before       # … work … then:
./gvnix ls -lR ~/Projects --diff before
./gvnix serve --open                              # the playground page, on this Mac only
```

- Downloaded with `curl`, the file runs at once. Downloaded in a browser, macOS quarantines
  it ("cannot be opened because the developer cannot be verified"): the binary is not
  notarized yet. `xattr -d com.apple.quarantine gvnix` clears that for this one file.
- The commands take GNU's options (`ls --sort=size`, `du -d 1`), not BSD's: they are the
  same gvnix on Linux and the Mac. `gvnix install-links --prefixed ~/.local/bin` adds `gv-ls`,
  `gv-du`, … beside the Mac's own tools (see "Without a container").
- What is not on macOS yet (`free`, `vmstat`, `ss`, …): [LIMITATIONS §13](LIMITATIONS.md).

## macOS (Docker Desktop)

```sh
docker run --rm -v "$HOME:/home/me:ro" docker.io/gssmahadevan/gvnix du -d 1 -h /home/me/Documents
docker run --rm -v "$HOME:/home/me:ro" docker.io/gssmahadevan/gvnix \
  find /home/me/Downloads -type f -size +100M --sql "SELECT path, size ORDER BY size DESC"
```

- Docker Desktop shares `/Users`, `/Volumes`, `/private`, `/tmp` and `/var/folders` by default
  (Settings → Resources → File sharing); other paths, `/` among them, are refused.
- macOS may ask whether Docker may read Documents, Desktop or Downloads: allow it, or pick
  another folder.
- `df` reports the shared folder as Docker's Linux VM sees it, not the Mac's own disk layout.

## The playground page (`gvnix serve`)

For people who would rather click than type: ready-made tasks in your browser, results as
tables, read-only. How to start it on Linux, WSL, macOS or in the container, and how to reach
it from another computer: [PLAYGROUND.md](PLAYGROUND.md).

## Without a container

gvnix is one static Linux binary. Inside the image it is `/usr/bin/gvnix`; the release page
has it for x86-64 and arm64 Linux (see "The native binary in WSL (or any Linux)" above); to
build it from source see the [README](../README.md#try-it). Run as yourself, it reads what you can read, like
the tools it replaces.

Next to your GNU tools (docs/02 §3.5): `gv-` names on `PATH`, which never clash with
anything, and, only if you want gvnix to answer for `ls`, `sort` and the rest, the plain
names in a folder you put first on `PATH`:

```sh
gvnix install-links --prefixed ~/.local/bin          # gv-ls, gv-find, gv-sort, … gv-sh
export PATH="$HOME/.local/bin:$PATH"                 # only if it says ~/.local/bin is not on PATH
gv-ls -l --sql "SELECT name, size ORDER BY size DESC LIMIT 3"

gvnix install-links --plain ~/.local/lib/gvnix/bin   # optional: ls, find, sort, …
export PATH="$HOME/.local/lib/gvnix/bin:$PATH"       # in your shell's profile
```

`--dry-run` lists what it would do. It never replaces a file that is not a link to gvnix
(it lists it as skipped), and `gvnix install-links --remove DIR` takes its links away again.
The plain folder has no `sh` unless you add `--with-sh`.

The Tab key completes commands, options, their values and the fields of `--sql` and `--select`. `gvnix sh` does it by
itself; for your own shell add one line to its start file (with `--plain` also for `ls`, `sort` and the rest):

```sh
source <(gvnix completion bash)      # ~/.bashrc, bash 4 or newer
source <(gvnix completion zsh)       # ~/.zshrc, after compinit
gvnix completion fish | source       # ~/.config/fish/config.fish
```
