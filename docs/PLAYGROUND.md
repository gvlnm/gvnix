# The playground page: gvnix in your browser

No commands to learn: `gvnix serve` opens a page in your browser with ready-made tasks
("Biggest files", "Programs using the most memory", "Free space on each disk", …). Pick one,
fill in its small form, press Run, and the answer comes back as a table you can sort, filter
and download: for Excel, as CSV, TSV, JSON, JSON Lines, Markdown or a web page, or copied. **It changes
nothing unless you ask**: commands only read, and files go only when you select them and confirm.

![The playground page](img/playground.png)

## Start it (pick one)

**Linux or WSL** (x86-64; for arm64 use `gvnix-0.1.9-linux-arm64`):

```sh
curl -LO https://github.com/gvlnm/gvnix/releases/download/v0.1.9/gvnix-0.1.9-linux-x86_64.tar.gz
tar xzf gvnix-0.1.9-linux-x86_64.tar.gz
./gvnix-0.1.9-linux-x86_64/gvnix serve --open
```

**macOS** (Apple silicon and Intel; a preview, see [LIMITATIONS §13](LIMITATIONS.md)):

```sh
curl -LO https://github.com/gvlnm/gvnix/releases/download/v0.1.9/gvnix-0.1.9-macos-universal.tar.gz
tar xzf gvnix-0.1.9-macos-universal.tar.gz
./gvnix-0.1.9-macos-universal/gvnix serve --open
```

**Windows** (a preview): the `.zip` with an icon, [DESKTOP.md](DESKTOP.md).

**Docker or Podman on Linux** (your files are mounted read-only under `/host`):

```sh
docker run --rm --user "$(id -u):$(id -g)" --network host -e HOME=/host$HOME \
  -v /:/host:ro docker.io/gssmahadevan/gvnix gvnix serve
```

`--open` opens your browser. Without it (and in the container), gvnix prints an address like
`http://127.0.0.1:8090/#token=…`: open it in a browser **on the same computer**. The token is
new each start; without it the page shows nothing. Ctrl-C stops the server.

There is one server for each user. When it runs already, also as the icon of the desktop preview,
`gvnix serve --open` opens its page, and `gvnix serve` prints its address.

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
one, rename or delete it. The file indexes (below) are there as well.
A snapshot keeps names, sizes and times, never what is in the files. On the command line they are
`--snapshot NAME` and `--diff NAME` ([guide 11](guides/11-snapshots.md)); both see the same ones.

## Find files at once

**File indexes**, above the list, makes a list of all files in a folder. "Find files by name" then answers
at once, also on a big disk.

1. Choose **File indexes**, give the folder (`~`, `/`, `C:\`), and a description if you like. A name is
   offered from the folder. Press **Make the index**. A home folder takes seconds, a whole disk several
   minutes.
2. Open "Find files by name". It searches the newest index; choose another one in the list.
3. An index does not follow later changes. **Update** reads the folder again.

Indexes are your own files, in `~/.gvnix/locate`: names, sizes and times, never what is in the files.
The page never writes the system's index, not even for an administrator. Two of them can be compared
under **Snapshots**. A home folder of a million files makes an index of about 100 MB; plocate's would have 11
MB, but it keeps only names, no sizes, times or owners. An index of the whole computer (`/`) leaves out other computers' disks and what only
looks like files (`/proc`), and on macOS the other disks (`/Volumes`).

## The pictures before the names

Results that list files show what each one is: a folder, a link, a picture, a program. Point at it for
the word. gvnix takes it from the kind that the file system reports (for `find` and `ls` also when your
command does not show it) and then from the ending of the name; it does not look into the file, so a
program called `holiday.jpg` has the sign of a picture. A sheet drawn in dots means "file or folder": the
command did not say. Downloads and copies have the names only.

## Free some space

Open **Biggest files**, **Old downloads** or another list of files, and tick the ones you do not need.
**Delete…** shows each file with its full path and size before anything happens. Then choose:

- **Move to the Trash** (Windows: the Recycle Bin), the default: you can still take the files back, and
  the space is free once you empty it.
- **Delete permanently**: free at once, and gone. You have to select it each time.

Files for which the Recycle Bin has no room stay, unless you choose to delete them permanently: Windows
would destroy older files in it. A file stays too when it changed after the window showed it, or after
the list did, if that has its size and time. On Windows, files in network folders stay. The window warns about files of a Git repository, of installed
packages, of folders that a cloud copies, and about second names of a file, which free nothing.

Folders are not deleted here. In some folders nothing is: their files are listed as everywhere, with a
lock instead of a box.

| System | Always protected |
|---|---|
| Linux | `/bin`, `/sbin`, `/usr` (with `/usr/bin` and `/usr/sbin`), `/lib*`, `/etc`, `/boot`, `/dev`, `/proc`, `/sys`, `/var/lib`, `/var/db`, `/snap`, `/nix/store` |
| macOS | `/System`, `/Library`, `/Applications`, `/bin`, `/sbin`, `/usr`, `/etc`, `/dev`, `/cores`, `/opt/homebrew`, `/var/db`, `/var/root`, `/var/vm`, `/var/protected`; in your `Library`: `Keychains`, `Preferences`, `Accounts`, `Mail`, `Messages`, `Calendars`; inside programs (`.app`) and photo libraries |
| Windows | `C:\Windows`, `C:\Program Files`, `C:\Program Files (x86)`, `C:\ProgramData`, `C:\Recovery`, `C:\Boot`, `C:\EFI`, the page file and its like; in your `AppData`: Windows' own data and the stored passwords |
| All | `.ssh` and `.gnupg` in your home folder, gvnix's own folder, the Trash |

Add your own under **Settings**, "Protected folders". An administrator can add more in `config.yml` in
gvnix's folder (`~/.gvnix`; Windows: `%LOCALAPPDATA%\gvnix`), which count from the next start. The ones above stay
protected whatever either says. "Files can be deleted from results" turns all of this off.

```yaml
serve:
  protected:
    - ~/Documents/Taxes
    - /data/photos
```

**Activity** has a line for each file: when, its path, its size, and how.

## Filter without SQL

**Filter…**, beside Run, opens the conditions of a question, or of a command you typed, as a form:

- **+ Condition** asks one thing: *Name contains report*, *Size is more than 100 MiB*, *Modified in the last 30 days*,
  *Type of file is one of iso, zip*. The choices fit the field: texts, numbers, sizes, dates, or a list of words.
- **+ Group** puts conditions together: *all*, *any* or *none* of them must be true. A group can hold groups.
- **Advanced**, at the end of a text's choices: *matches a regular expression*, such as `^a.*b[0-9]+`. It looks anywhere in the
  text unless `^` and `$` hold it. When it cannot be read, the page says why.
- **Sort by** and **show at most**. The limit counts after the filter: you get 50 that match, not the matches among 50.

"This means" says the whole filter in a sentence, and "The same as SQL" shows what gvnix runs. **Count matches** tells
how many there are; it reads as much as Run does. **Undo all** goes back, and **Save as my snippet** keeps it.

"Is not" and "none" also show results that do not have the value at all, such as a process whose program file you may not
see; the box beside it turns that off. A day begins and ends by your computer's clock. A condition that the form does not
know is shown as SQL and stays as it is.

## Many questions at once

The light on a tab says how its question stands: yellow, it waits for its turn; blue, it runs; green, it is
finished; red, it ended with an error. Three run at a time, in the order in which you asked, for all windows of the page
together. **Cancel** also takes one out of the queue. There are at most 8 tabs: a new one closes the oldest.

All running questions together take at most half of the computer's processors, and give way to your other programs. On
Linux and macOS they pause for moments to keep to that; on Windows the system sees to it. The numbers are under Settings,
Limits. Reading a slow disk is not limited.

## Open a terminal

**Open a terminal**, under System and "Frequently used", opens a window with `gvnix sh` or your usual shell, in a folder
you choose. It offers the terminals that this computer has:

| System | Looked for |
|---|---|
| Windows | the one chosen in Windows, Windows Terminal, the old console window, Alacritty, WezTerm; with `gvnix sh`, Windows PowerShell, PowerShell 7 or the Command Prompt |
| macOS | Terminal, iTerm, xterm (of XQuartz), Ghostty, kitty, Alacritty, WezTerm |
| Linux with a desktop | the system's choice, GNOME Terminal, Ptyxis, Konsole, Xfce, MATE, Terminator, Ghostty, kitty, Alacritty, WezTerm, foot, xterm |

The window is an ordinary terminal: there, commands can change and delete files. It stays when gvnix ends. The page can
only name an entry of this list, a shell and a folder, never a command. It is not there when the page has a password or
another address, and for root or an administrator. Settings can turn it off, and so can a policy (`gvnix.serve.terminal`).

## What is important to you

Click a category, such as **Disk**, to see all its questions with what each one answers. Give one a **priority**: high
ones come first there, in the list on the left and under "Frequently used"; low ones come last. You can also sort by
name and by how often you asked.

## Settings

**Settings**, above the list and in the icon's menu, has them in groups. The search finds one also by what
is wrong ("taken", "timed out"). A change counts at once; a dot marks what you changed.

| Setting | |
|---|---|
| Colours | light, dark, or as the system |
| Port | 8090. When another program has it, the page names that program. A new port is tried before it is kept, then the page goes there by itself |
| Use HTTPS on this computer | no: [why, and what changes](#why-does-the-address-say-http) |
| The page can open a terminal | yes |
| Files can be deleted from results | yes |
| Protected folders | your own, besides the ones above |
| Questions at the same time | 3, at most 4; more wait for their turn |
| Questions that wait | 10; one more is refused |
| Most processor use | 50% of the computer for all of them together; other programs come first in any case |
| Longest time for a question | 5 minutes, at most 60 |
| Most rows in a result | 10,000 |

`gvnix serve --address …` counts more than the port there. A password, a certificate of your own and other
addresses are not settings of the page: it must not be able to open itself to a network.

**Stored here** shows how much room snapshots, file indexes and the page's own data take. Indexes and snapshots
whose making was stopped can leave large files behind; they are listed as "Unfinished", to delete them. The
question "Space used by gvnix's snapshots and indexes", under Disk, lists each file.

## What was done here

**Activity**, above the list, shows what was deleted on the page (files with their size, where they went,
and which stayed and why; also snapshots, indexes and snippets) and which questions were asked. Choose a
category, or press the small log sign beside a category's name. The values you typed are not in it. A snippet
that you deleted can be brought back there. **Settings** clears the questions.

Settings, your own snippets, the open tabs with what you typed in them, and these logs are in one SQLite database,
`~/.gvnix/serve/gvnix-serve.sqlite`. A new version of gvnix finds them there. The first start takes over what
0.1.2 and before kept in `serve/*.jsonl` and in `snippets/my.*.snippet.yml`, and leaves the old files in folders
named `imported`.

## Is it safe?

- The page listens only on your own computer (`127.0.0.1`) unless you say otherwise. What goes there never reaches
  a network ([more](#why-does-the-address-say-http)).
- Every command it runs, also one you type, is read-only: anything that would write, delete, run another program
  or send a signal is refused.
- It starts no other program, except a terminal window when you ask for one ([above](#open-a-terminal)).
- It writes only what you ask for: snapshots, file indexes and your own snippets, in gvnix's own folder (`~/.gvnix`).
- It deletes only files that you tick in a list and confirm ([above](#free-some-space)). It takes no
  path from anywhere else. This is off when the page has a password or another address, and for root
  or an administrator. Through an SSH tunnel it works, on the computer you signed in to.
- It refuses to run as root unless you give `--allow-root`.

## Why does the address say http?

Because the address is `http://127.0.0.1`: this computer itself. HTTPS protects what crosses a network, and this
crosses none.

| Who | Could they read the page's key or its results? |
|---|---|
| Others on your network or Wi-Fi | no: it never gets there |
| Other users of this computer | not by listening, which needs an administrator's rights. The key is new at each start, and only your user can read where it is kept |
| An administrator, or a harmful program that runs as you | yes, and your files too, with HTTPS as well |

For another computer it is different, so there gvnix always uses HTTPS and a password, unless you give `--insecure-http`.

**You can have HTTPS here too:** Settings, "Use HTTPS on this computer", or `gvnix serve --https` for one start. It is off at first because
your browser will warn that the connection is not private: gvnix makes its certificate itself, and
nobody that the browser trusts has signed it. The page shows the certificate's SHA-256 fingerprint before it changes, so that you can compare
it with the one in the warning. Some browsers ask again after some days, and all do after a year, when gvnix makes a new
certificate. Old bookmarks with `http://` still find the page. gvnix does not install a certificate authority of its
own to avoid the warning: whoever stole its key could pretend to be any website to you.

## More

- **What the server does:** `gvnix serve --logs info` prints each command's start and end
  (and how it ended: done, cancelled, page hung up, a limit) and every Cancel on the terminal;
  `--logs debug` adds every request. The default, `warn`, shows only wrong passwords and
  refusals.
- **Your own snippets:** "Save as my snippet" keeps a copy that you can change. **Versions…** brings an earlier one
  back, **Save as a file** gives you a `.snippet.yml` for somebody else, and **Import…**, beside "Snippets: User",
  takes one in. Files that you put into `~/.gvnix/snippets/` yourself are shown as well; the page does not change
  them. `gvnix serve --check --run` tells you what is wrong with any of them.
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
