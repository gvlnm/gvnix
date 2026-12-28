# gvnix compared with file managers, search tools and disk tools

*December 2026, for gvnix 0.1.3. What is said of other programs comes from their makers' pages, read on
2026-12-28 (links at the end). "Not found" means that those pages do not mention it, not that it is impossible.
Only plocate and `find` were measured here (§6). For BusyBox, GNU and uutils, see [COMPARISON.md](COMPARISON.md).*

## 1. In short

**Use what you have** to find a file by its name, to look at pictures, or to move files around. Explorer, Finder
and Everything keep an index for you, plocate answered much faster than gvnix here (§6), and a file manager has previews.

**gvnix is for the questions after that**, and not only about files:

- **One way to ask about the whole computer.** Files, folders, disks, processes, memory, open ports, connections,
  network addresses, users: each result is a table with the same filters.
- **Conditions, calculations and totals in SQL**, not only a search box.
- **What changed since:** sizes, permissions, owners, checksums, programs, open ports.
- **Your own questions**, with a form, to use again and to share. You are not limited to what the program came with.
- **On a page in your browser** with ready questions, or as commands for scripts. On Linux, macOS and Windows.

## 2. More than files

| Question | Explorer, Finder, GNOME Files, Dolphin | Search tools: Everything, plocate, FSearch | Disk tools: WizTree, WinDirStat, QDirStat | gvnix |
|---|---|---|---|---|
| Where is this file? | yes | **yes, at once** | some | yes |
| Biggest files and folders | files; folders in Dolphin | files, in some | **yes, with a picture** | yes, as a table |
| Total size by type or year | not found | not found | by type; by year in QDirStat | yes, by anything |
| Which programs use the memory? | no | no | no | yes: `ps` |
| Which program has this port open? | no | no | no | yes: `ss` |
| Which disk is nearly full? | shown per disk | no | some | yes: `df` |
| Whose permissions changed? | not found | not found | not found | yes: a snapshot |
| Is this file's content still the same? | not found | not found | not found | yes: checksums and a snapshot |

For processes and ports there are good programs of their own. On Windows, Process Explorer shows handles and DLLs,
and TCPView shows connections as they come and go. Both know more about their subject than gvnix. They do not
look at your files.

## 3. SQL on every result

The part after `--sql` works on every command that gives rows:

```sh
# files: big, and not touched for half a year
gvnix find ~ -type f --sql "WHERE size > 1G AND mtime < now() - 180d ORDER BY size DESC" --select path,size

# files: number, average and biggest per type
gvnix find ~ -type f --sql "SELECT ext(name) AS type, count(*) AS files, avg(size) AS mean, max(size) AS biggest
                            GROUP BY type HAVING count(*) > 100 ORDER BY files DESC"

# files: programs that run with their owner's rights (set-uid)
gvnix find /usr/bin -type f --sql "WHERE has_mode(mode, 'u+s')"

# processes: memory per program, all its processes together
gvnix ps -e --sql "SELECT comm AS program, count(*) AS processes, sum(rss) AS memory
                   GROUP BY comm ORDER BY memory DESC LIMIT 10"

# network: connections by state
gvnix ss -tan --sql "SELECT state, count(*) AS n GROUP BY state ORDER BY n DESC"

# disks: more than half full
gvnix df --sql "WHERE use_pct > 50" --select target,use_pct,avail
```

There are `AND`, `OR`, `NOT`, `LIKE`, `REGEXP`, `BETWEEN`, `CASE`, arithmetic, functions for texts, times and
permissions, and `count`, `sum`, `avg`, `min`, `max`. **There are no joins and no subqueries**: a query reads the
rows of one command. [SQL.md](SQL.md) has all of it. `--emit jsonl` and `--emit csv` write the rows for other programs.

You need no SQL on [the page](PLAYGROUND.md): choose a question, fill in its form, press Run. The query is shown, and
you can change it.

## 4. What changed since

Save a result under a name, and compare later. This works for files, checksums, processes, ports and more:

```
$ gvnix find . -type f --snapshot files
$ gvnix sha256sum conf/site.conf conf/key.pem app/run.sh --snapshot sums
$ gvnix ss -tuln --snapshot ports
  (later)
$ gvnix find . -type f --diff files --sql "WHERE field = 'mode'"
changed	./conf/key.pem	mode	600	644
$ gvnix sha256sum conf/site.conf conf/key.pem app/run.sh --diff sums
changed	app/run.sh	hash	2d27fbdf4e8c…	81db67b6a570…
$ gvnix ss -tuln --diff ports
added	tcp 127.0.0.1 18099 * NULL
```

A private key that everyone can read now, a script whose content is different, a port that was not open before.

Others compare too, but only files and sizes: dua (`dua diff OLD NEW`), the paid TreeSize, and Everything 1.5 (beta),
which keeps a journal of created, changed and deleted files. That journal is always on; a snapshot
exists only if you made it. Snapshots are not signed, so they are a help, not a proof against an attacker.

## 5. Your own questions, to keep and to share

Most programs in this list have a fixed set of features. Some keep a search for later: a Smart Folder on the Mac, a
saved search in Explorer. In gvnix the ready questions on the page are small text files called snippets, and you
make your own in the same way: a gvnix command, a title, and the fields of its form.

```yaml
version: 1
id: team.open-keys
title: Private keys that others can read
category: security
help: Key files that somebody else than the owner may read.
command: find {path} -type f -name {pattern} --sql "WHERE has_mode(mode, '/044') ORDER BY path" --select path,mode,owner,mtime
params:
  - name: path
    label: Folder
    type: path
    default: "~"
  - name: pattern
    label: File name
    type: text
    default: "*.pem"
```

Whoever opens it sees a form with two fields and a Run button, and needs to know neither `find` nor SQL.

- **Without writing a file:** change a ready question on the page, then "Save as my snippet". Earlier versions are kept.
- **Share it:** "Save as a file" and "Import…", or put a team's snippets in a Git repository.
- **Check it:** `gvnix serve --check --run` tries every snippet, so a mistake shows before somebody needs it.
- **It stays harmless:** a snippet runs one gvnix command that only reads. One with `rm` in it, or with a
  second command after `|` or `;`, is refused, and what somebody types in the form cannot become a command.

That is also its limit: no other programs, no pipelines and no changes to files yet. The guide:
[your own and your team's snippets](guides/20-playground-and-team-snippets.md).

## 6. Finding by name: the `locate` family

| | Index holds | Size, date in a search | Kept up to date | State |
|---|---|---|---|---|
| **plocate** (Linux) | paths | no | once a day, by a timer | maintained |
| mlocate (Linux) | paths | no | once a day | archived; plocate took its place |
| GNU locate | paths | no | usually each night | maintained |
| **Everything**, with `es` (Windows) | path, size, date | yes | **at once**, from the NTFS journal | maintained |
| Locate32 (Windows) | path, size, dates | yes | when you update it | last build 2012 |
| FSearch (Linux) | path, size, date | yes | watches the folders | maintained |
| `fd` (all) | no index: reads the disk | yes | always right | maintained |
| gvnix `locate` (all) | path, kind, size, date | yes, with SQL | when you update it | preview |

- **Everything** needs its program running, and administrator rights or its service for NTFS. `es` writes CSV and JSON.
- plocate and mlocate have one index for all users, and show each user only what they may see. gvnix
  makes an index for you alone.

Measured on Linux, `/usr` with 261,717 entries, the median of 7 runs with a warm cache. Both programs printed the same
lines in all four searches:

| | plocate 1.1.19 | gvnix 0.1.3 |
|---|---|---|
| Make the index | **0.49 s** | 0.99 s |
| Its size | **4.8 MB** | 22.1 MB |
| `libssl.so` (4 results) | **1.6 ms** | 112 ms |
| `-i readme` (894 results) | **5.9 ms** | 140 ms |
| A regular expression (231 results) | **19 ms** | 112 ms |
| A name that does not exist | **2.8 ms** | 113 ms |
| The 20 biggest files over 50 MB | not possible | **20 ms** (GNU `find` with `sort`: 623 ms) |

**For names alone, take plocate, or Everything on Windows.** The index of gvnix is bigger because it has sizes and dates, and that
is what the last row needs.

## 7. The programs one by one

**File managers**

| | Good at | Search | Not found |
|---|---|---|---|
| Windows Explorer | already there, content search from an index | size, date and kind with AND, OR, NOT, and ranges, typed | folder sizes, totals by type, compare |
| macOS Finder, Spotlight | already there; saved searches that stay current | rows with any, all or none; more in raw queries | totals by type, compare |
| GNOME Files | simple to use | date, type, text | size, AND and OR, totals |
| KDE Dolphin | folder sizes in the list, thumbnails | type, date, rating, tags, text | size, totals |

**What fills the disk**

| | System | Good at | Cost |
|---|---|---|---|
| WizTree | Windows, macOS, Linux | very fast on NTFS, picture, totals by type, CSV | free for private use only |
| WinDirStat | Windows | picture, duplicates by content, CSV and JSON | free (GPL) |
| TreeSize Free | Windows | folder sizes, fast on NTFS | free for private use only; compare and CSV are in the paid ones |
| SpaceSniffer | Windows | a picture to zoom into, filters | free |
| QDirStat | Linux | picture, totals by type and by year | free (GPL) |
| Baobab, Filelight | Linux; Filelight on Windows too | rings that show it at a glance | free (GPL) |
| GrandPerspective | macOS | picture, saved filters | free (GPL); 2.99 USD in the App Store |
| OmniDiskSweeper | macOS | biggest first, nothing to learn | free |
| DaisyDisk | macOS | picture, previews, cloud disks | 9.99 USD |
| ncdu, dust, dua | terminal | quick; ncdu and dua delete, dua compares | free |

The fast ones on Windows read the table of files of an NTFS disk directly. That needs an administrator. gvnix
walks the folders with your own rights: slower, and it sees what you may see.

## 8. What gvnix does not do

- **No picture of the disk**, no previews, no thumbnails, no drag and drop. Keep your file manager.
- **Its index is not live.** It is as old as your last `updatedb`; without an index gvnix reads the disk each time.
- **It deletes files, not folders**, on the page: to the Trash or Recycle Bin, or permanently if you choose that.
- **No duplicates by content** with one click. Files of the same size are one query away; compare their
  checksums before you delete one.
- **It is a preview.** On Windows and macOS some commands are missing or show less: [LIMITATIONS.md](LIMITATIONS.md).

## Sources

File managers: [Explorer's query syntax](https://learn.microsoft.com/en-us/windows/win32/search/-search-3x-advancedquerysyntax),
[Finder](https://support.apple.com/guide/mac-help/narrow-your-search-results-mh15155/mac),
[Spotlight queries](https://developer.apple.com/library/archive/documentation/Carbon/Conceptual/SpotlightQuery/Concepts/QueryFormat.html),
[GNOME Files](https://help.gnome.org/users/gnome-help/stable/files-search.html.en),
[Dolphin](https://docs.kde.org/stable_kf6/en/dolphin/dolphin/quick-tips.html).
Search: [Everything](https://www.voidtools.com/support/everything/), [`es`](https://www.voidtools.com/support/everything/command_line_interface/),
[Locate32](https://sourceforge.net/projects/locate32/), [plocate](https://plocate.sesse.net/), [mlocate](https://pagure.io/mlocate),
[GNU findutils](https://www.gnu.org/software/findutils/), [FSearch](https://github.com/cboxdoerfer/fsearch/wiki/Search-syntax),
[fd](https://github.com/sharkdp/fd).
Disks: [WizTree](https://diskanalyzer.com/), [WinDirStat](https://windirstat.net/),
[TreeSize editions](https://www.jam-software.com/treesize/editions.shtml),
[SpaceSniffer](http://www.uderzo.it/main_products/space_sniffer/), [QDirStat](https://github.com/shundhammer/qdirstat),
[Baobab](https://apps.gnome.org/Baobab/), [Filelight](https://apps.kde.org/filelight/),
[GrandPerspective](https://grandperspectiv.sourceforge.net/), [OmniDiskSweeper](https://www.omnigroup.com/more),
[DaisyDisk](https://daisydiskapp.com/), [ncdu](https://dev.yorhel.nl/ncdu), [dust](https://github.com/bootandy/dust),
[dua](https://github.com/Byron/dua-cli).
Processes and ports: [Process Explorer](https://learn.microsoft.com/en-us/sysinternals/downloads/process-explorer),
[TCPView](https://learn.microsoft.com/en-us/sysinternals/downloads/tcpview).
