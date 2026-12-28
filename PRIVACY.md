# Privacy policy of gvnix

*Last changed: 2026-12-28.*

This policy is for the gvnix program for Windows, macOS and Linux, also when it comes from the
Microsoft Store.

**gvnix collects nothing about you, and sends nothing to its makers.** It has no account, no
advertising, no usage statistics, no crash reports and no check for new versions.

## What gvnix reads

gvnix shows you things about your own computer: files and folders, disks, running programs, memory
and network connections. It reads them when you run a command or press Run, with the rights of
your own user account. The results stay on your computer.

The gvnix page in your browser comes from gvnix on your own computer. As the icon starts it, only
that computer can open it.

## What gvnix stores, on your computer only

| What | Where |
|---|---|
| A short line for each Run on the page: the command's name (such as `ls`), which question it was, the time, the number of rows, and whether it worked. Not the folder you typed, and not the results. The page can clear them | the page's database, `serve/gvnix-serve.sqlite` in gvnix's folder |
| Your settings, your own snippets with their earlier versions, the page's open tabs and what you typed in their forms | the same database |
| Snapshots, when you ask for one: the results of a command, such as the names of your files, or your programs and the words they were started with. The page lists them and deletes them | `snapshots` in gvnix's folder |
| File indexes, when you make one (also with `updatedb`): the names, sizes and times of the files in a folder, and your description of it. The page lists them and deletes them | `locate` in gvnix's folder |
| What you delete on the page: when, the path, the size, whether to the Trash or for good, and in which question you selected it | the same database |
| Light or dark, and which groups of the list are open; with a password also the open tabs | your browser's storage for that page |
| While the page runs: its address and its key | `serve/server.json` in gvnix's folder, which only you can read |
| The commands you type at the prompt of `gvnix sh` | `.brush_history` in your home folder |
| On Linux and macOS, only if the computer's administrator turns it on: an audit log of the commands run | where the administrator says |
| Files that you tell a command to write | where you say |

gvnix's folder is `%LOCALAPPDATA%\gvnix` on Windows and `.gvnix` in your home folder on macOS and
Linux. To delete everything, delete that folder and `.brush_history`, and clear the browser's data for
`127.0.0.1`. When you remove the Microsoft Store version, Windows deletes its folder too, but not
`.brush_history`. If you used the `.zip` version before, both share one folder, and it stays until you
delete it.

## When gvnix uses the network

- **When you ask for it.** Commands such as `curl` and `ping`, and options that read from or write to
  a server, connect to the address you give. That server sees your IP address and what you send, as
  with any other program. Its own privacy policy applies.
- **When Windows checks a certificate.** For an `https:` address, Windows itself may ask the
  certificate's issuer whether it is still valid, or fetch a missing root certificate from Microsoft.
- **When you press "About gvnix" and go to the releases page**, your browser opens github.com.

## What others do

If you install gvnix from the Microsoft Store, Microsoft handles the download, updates and, if you
allow it in Windows, reports of crashes. The makers of gvnix can see the totals that Microsoft
gives to every publisher. [Microsoft's privacy statement](https://privacy.microsoft.com/privacystatement)
says more.

## Changes and questions

Changes to this policy appear on this page with their date. Questions: open an issue at
<https://github.com/gvlnm/gvnix/issues>. An issue is public, so leave out anything private.
