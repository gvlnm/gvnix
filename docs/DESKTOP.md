# gvnix without a terminal: Windows and macOS

**A preview.** For Windows 11 (x86-64) there is a download:
[gvnix-0.1.7-windows-x86_64.zip](https://github.com/gvlnm/gvnix/releases/download/v0.1.7/gvnix-0.1.7-windows-x86_64.zip).
The app for macOS is no download yet, because Apple has not checked it: [build it](#build-it), or use the page
from a terminal ([PLAYGROUND.md](PLAYGROUND.md)).

gvnix is a set of Unix commands, and a page in your browser from which you can use them without
typing: which folders are biggest, which programs use the most memory, what changed since
yesterday. The page works only on your own computer. Nothing is sent anywhere, and
nothing is changed unless you ask: it can save a snapshot or a file index in gvnix's own folder, and move files that you
tick in a list to the Trash or Recycle Bin.

![The page after a click on "Biggest folders" and Run](img/desktop-page.png)

Pick a question on the left, change its form if you like, and press **Run**.
[PLAYGROUND.md](PLAYGROUND.md) says more about the page, and [COMPARISON-FILES.md](COMPARISON-FILES.md) when
Explorer, Finder, Everything or WizTree is the better choice.

## Start

| | Windows | macOS (13 or later) |
|---|---|---|
| 1 | Unpack the whole `.zip` into a folder that you keep | Open the `.dmg` and drag gvnix to Applications |
| 2 | Double-click `gvnix-tray.exe` | Open gvnix |
| 3 | The page opens; a blue `>_` icon is near the clock, perhaps behind the arrow `^` | The page opens; a `>_` icon is in the menu bar |

The icon's menu (on Windows a right click):

| Entry | What it does |
|---|---|
| Open gvnix | opens the page, and starts gvnix first when it is stopped |
| Open a terminal | opens a terminal window with `gvnix sh`, a shell with all of gvnix's commands. You need no path and no `PATH`; `exit` ends it. `type netstat` says whether gvnix's command or the system's runs |
| Settings… | opens the page at its settings: the port, protected folders, limits |
| Stop, Start | the icon is grey while gvnix is stopped |
| Start when I log in | off until you tick it |
| About gvnix | the version, and where to find releases |
| Quit | stops everything that gvnix has started |

When gvnix stops by itself, the first line of the menu says why.

## Questions from your system

- **Windows: "Windows protected your PC".** The preview is not signed. Compare the file's checksum
  with the one on the releases page, then choose "More info" and "Run anyway". Where Smart App
  Control is on, Windows does not start it at all.
- **macOS: "gvnix would like to access files in your Documents folder".** You ran a command that looks
  there. If you say no, that folder is missing from the results; everything else works.
- **The browser says "Not secure", or the address begins with `http`.** The address `127.0.0.1` is your own computer, and what
  goes there never reaches a network. [Why, and how to have HTTPS](PLAYGROUND.md#why-does-the-address-say-http).
- **It does not run as administrator** on Windows: the page would then have an administrator's rights.

## Remove it

Untick "Start when I log in", choose Quit, and delete the folder or the app. Snapshots and the page's
history are in `%LOCALAPPDATA%\gvnix` on Windows and in `~/.gvnix` on macOS. What you typed at
the prompt of `gvnix sh` is in `.brush_history` in your home folder. [PRIVACY.md](../PRIVACY.md) lists
everything that gvnix stores.

## What does not work yet

[LIMITATIONS.md](LIMITATIONS.md): §16 for Windows, §13 for macOS.

## Build it

- **Windows**, on Linux with zig, cargo-zigbuild, llvm-rc and zip: `make windows` makes the `.zip` in
  `dist/`. `make windows-store` packs the same programs for the Microsoft Store (`.msix`).
- **macOS**, on a Mac with Xcode's command line tools, from a `gvnix` built with `--features desktop`
  (for Intel Macs too when that `gvnix` holds both programs, joined with `lipo`):
  `crates/gvnix-tray/macos/build.sh GVNIX VERSION OUTDIR`, then `dmg.sh APP FILE.dmg` there.
