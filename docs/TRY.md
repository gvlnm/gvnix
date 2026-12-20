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
curl -LO https://github.com/gvlnm/gvnix/releases/download/v0.1.0/gvnix-0.1.0-linux-x86_64.tar.gz
tar xzf gvnix-0.1.0-linux-x86_64.tar.gz      # arm64 Linux: gvnix-0.1.0-linux-arm64.tar.gz
cd gvnix-0.1.0-linux-x86_64
./gvnix du -d 1 -h ~ --sql "ORDER BY size DESC LIMIT 10"
./gvnix serve --open                          # the playground page, in your Windows browser
```

Use WSL 2: WSL 1 lacks parts of `/proc`. Windows' own processes are not shown, and your Linux
home is much faster than `/mnt/c`: [LIMITATIONS §14](LIMITATIONS.md).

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
curl -LO https://github.com/gvlnm/gvnix/releases/download/v0.1.0/gvnix-0.1.0-macos-universal.tar.gz
tar xzf gvnix-0.1.0-macos-universal.tar.gz
cd gvnix-0.1.0-macos-universal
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

For people who would rather click than type: a page in your browser with ready-made commands
("Biggest files", "Programs using the most memory", "Free space on each disk", …), a form for
their few settings, and the result as a table you can sort, filter and download.

```sh
gvnix serve                       # prints: open http://127.0.0.1:8090/#token=…
```

Open the printed address on the same computer, or start with `gvnix serve --open` and gvnix
opens it for you (`xdg-open`, `wslview` in WSL, `open` on a Mac). The token in it is new each start; without it
the page shows nothing. Everything the page runs **only reads**: a command that would write,
delete, run another program or send a signal is refused (`gvnix serve` runs each command with
a read-only policy), and `gvnix serve` refuses to run as root unless you give `--allow-root`.

- **What the server does:** `gvnix serve --logs info` prints each command's start and end
  (and how it ended: done, cancelled, page hung up, a limit) and every Cancel on the terminal;
  `--logs debug` adds every request. The default, `warn`, shows only wrong passwords and
  refusals.
- **Your own snippets:** "Save as my snippet" keeps a copy you can change in
  `~/.gvnix/snippets/`. `gvnix serve --check --run` tells you what is wrong with one.
- **Public snippets** are signed by the gvnix project; the page shows only bundles whose
  signature checks.
- **Another computer, the safe way: an SSH tunnel** (owner 2026-12-13). The server keeps
  listening on its own loopback; your SSH login carries the page, so nothing new is open on
  the network and nobody can try passwords against it:

  ```sh
  ssh -t -L 8090:127.0.0.1:8090 you@server gvnix serve   # prints open http://127.0.0.1:8090/#token=…
  ```

  Open the printed address in your own computer's browser: the tunnel brings it to the server.
  Keep the same port on both sides (`8090:…:8090`): the server answers only the address it
  printed. `-t` makes the server stop when you close the SSH session (or press Ctrl-C).
- **Another computer on a closed network** (a home or a lab you trust): give it a password,
  then listen on its address. The page is HTTPS: gvnix makes a self-signed certificate the first time (in
  `~/.gvnix/serve/tls/`, good for a year) and prints its fingerprint.

  ```sh
  gvnix serve --set-password                    # writes serve.password_hash to ~/.gvnix/config.yml
  gvnix serve --address 0.0.0.0:8090            # then https://that-computer:8090/ and sign in
  ```

  Your browser warns once that it does not know the certificate. Open the certificate from
  the warning, check its SHA-256 fingerprint is the one gvnix printed, then accept. A
  certificate of your own goes in `~/.gvnix/config.yml` under `serve:` as
  `tls: {cert: serve/cert.pem, key: serve/key.pem}`. `--insecure-http` serves plain HTTP
  (the password then crosses the network in clear; it warns at every start).
- **In the container (Linux):** the server must listen on your computer's own loopback, so use
  the host's network:
  `docker run --rm --user "$(id -u):$(id -g)" --network host -e HOME=/host$HOME -v /:/host:ro docker.io/gssmahadevan/gvnix serve`.
  Paths in the page are then under `/host`.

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
