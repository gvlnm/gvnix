# The playground page: gvnix in your browser

No commands to learn: `gvnix serve` opens a page in your browser with ready-made tasks
("Biggest files", "Programs using the most memory", "Free space on each disk", …). Pick one,
fill in its small form, press Run, and the answer comes back as a table you can sort, filter
and download: for Excel, as CSV, TSV, JSON, JSON Lines, Markdown or a web page, or copied. **Everything it runs only
reads**: nothing on your computer is changed.

![The playground page](img/playground.png)

## Start it (pick one)

**Linux or WSL** (x86-64; for arm64 use `gvnix-0.1.2-linux-arm64`):

```sh
curl -LO https://github.com/gvlnm/gvnix/releases/download/v0.1.2/gvnix-0.1.2-linux-x86_64.tar.gz
tar xzf gvnix-0.1.2-linux-x86_64.tar.gz
./gvnix-0.1.2-linux-x86_64/gvnix serve --open
```

**macOS** (Apple silicon and Intel; a preview, see [LIMITATIONS §13](LIMITATIONS.md)):

```sh
curl -LO https://github.com/gvlnm/gvnix/releases/download/v0.1.2/gvnix-0.1.2-macos-universal.tar.gz
tar xzf gvnix-0.1.2-macos-universal.tar.gz
./gvnix-0.1.2-macos-universal/gvnix serve --open
```

**Docker or Podman on Linux** (your files are mounted read-only under `/host`):

```sh
docker run --rm --user "$(id -u):$(id -g)" --network host -e HOME=/host$HOME \
  -v /:/host:ro docker.io/gssmahadevan/gvnix gvnix serve
```

`--open` opens your browser. Without it (and in the container), gvnix prints an address like
`http://127.0.0.1:8090/#token=…`: open it in a browser **on the same computer**. The token is
new each start; without it the page shows nothing. Ctrl-C stops the server.

## What changed since…?

A download, an update or an app's `pip install` filled the disk: with what? Under **What changed?**
are questions that compare now with an earlier moment.

1. Before you change something (or once a week), open one, choose the folder, and press **Save
   snapshot…**. Give it a name, such as `before update`, or keep the date it offers.
2. Later, open it again, choose the snapshot in the list, and press **Run**.

| Question | Answers |
|---|---|
| What grew in this folder? | the folders that take more space, new ones included |
| What did pip install add? | packages that came, went or grew in your Python environments |
| Which program's cache grew? | pip, uv, npm, browsers, … |
| New, deleted and changed files | in any folder |
| Which disk got fuller? | every disk, by how much |
| Programs started and ended; whose memory grew? | the processes |
| New open ports | what waits for connections now and did not before |

Any other question about folders, files, disks, programs or connections has **Save snapshot…** too,
and then **Compare with…**. **Snapshots**, above the list, shows all of them: compare any two, look at
one, rename or delete it. The weeks that `gvnix updatedb` keeps for `locate` are there as well.
A snapshot keeps names, sizes and times, never what is in the files. On the command line they are
`--snapshot NAME` and `--diff NAME` ([guide 11](guides/11-snapshots.md)); both see the same ones.

## Is it safe?

- The page listens only on your own computer (`127.0.0.1`) unless you say otherwise.
- Every command it runs is read-only: anything that would write, delete, run another program
  or send a signal is refused.
- The one thing it writes, when you ask for it, is a snapshot in gvnix's own folder (`~/.gvnix`).
- It refuses to run as root unless you give `--allow-root`.

## More

- **What the server does:** `gvnix serve --logs info` prints each command's start and end
  (and how it ended: done, cancelled, page hung up, a limit) and every Cancel on the terminal;
  `--logs debug` adds every request. The default, `warn`, shows only wrong passwords and
  refusals.
- **Your own snippets:** "Save as my snippet" keeps a copy you can change in
  `~/.gvnix/snippets/`. `gvnix serve --check --run` tells you what is wrong with one.
- **Public snippets** are signed by the gvnix project; the page shows only bundles whose
  signature checks.
- **Another computer, the safe way: an SSH tunnel.** The server keeps listening on its own
  loopback; your SSH login carries the page, so nothing new is open on the network and nobody
  can try passwords against it:

  ```sh
  ssh -t -L 8090:127.0.0.1:8090 you@server gvnix serve   # prints open http://127.0.0.1:8090/#token=…
  ```

  Open the printed address in your own computer's browser: the tunnel brings it to the server.
  Keep the same port on both sides (`8090:…:8090`): the server answers only the address it
  printed. `-t` makes the server stop when you close the SSH session (or press Ctrl-C).
- **Another computer on a closed network** (a home or a lab you trust): give it a password,
  then listen on its address. The page is HTTPS: gvnix makes a self-signed certificate the
  first time (in `~/.gvnix/serve/tls/`, good for a year) and prints its fingerprint.

  ```sh
  gvnix serve --set-password                    # writes serve.password_hash to ~/.gvnix/config.yml
  gvnix serve --address 0.0.0.0:8090            # then https://that-computer:8090/ and sign in
  ```

  Your browser warns once that it does not know the certificate. Open the certificate from
  the warning, check its SHA-256 fingerprint is the one gvnix printed, then accept. A
  certificate of your own goes in `~/.gvnix/config.yml` under `serve:` as
  `tls: {cert: serve/cert.pem, key: serve/key.pem}`. `--insecure-http` serves plain HTTP
  (the password then crosses the network in clear; it warns at every start).
- **In the container:** `--network host` is needed because the server listens on your
  computer's own loopback (Linux only: Docker Desktop on Mac and Windows works differently, so
  use the binary there). The image runs a command by its name, so it is `gvnix serve`, not
  `serve`. Paths in the page are under `/host`.
- What the page does not do yet: [LIMITATIONS §12](LIMITATIONS.md).
