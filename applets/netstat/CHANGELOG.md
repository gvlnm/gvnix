# `netstat` changelog

## 0.1.4 — macOS (api-0.162)

- Works on macOS: TCP, UDP and unix sockets, with queues, processes and descriptors. macOS shows a
  program the TCP and UDP sockets of your own processes only, and all of them to root; a note after the
  table says when some are missing.
- Nothing changes on Linux or Windows.

## 0.1.3 — Windows (api-0.161)

- Works on Windows: TCP and UDP sockets, with their processes. A queue's size, which Windows does not
  say, is `-`, and null in the rows. Names come from Windows' own `hosts` and `services` files.
- Nothing changes on Linux.

## 0.1.2 — Windows (api-0.159)

- Where sockets cannot be read, the message names the system it runs on; it always said "linux".
- Nothing changes on Linux.

## 0.1.1 — unreleased

- The long-option table and usage text are the reference build's (net-tools 2.10 of Ubuntu
  22.04, measured with `cargo xtask gnu-run`): the usage loses gvnix's extra
  `<AF>=long names` line and is now GNU's byte for byte; `--econet` and `--ip6` are gone
  (`--debug` stays short-only, as GNU's longopts has no such name); the `AFTRANS_OPTS`
  words are one option value each, as in GNU's `longopts`, so the abbreviations `--a --i
  --l --r --t --v` list GNU's own possibilities and `--e` is `--extend` (`--e -t` prints
  the table, exit 0); `--tcpip` and `--bluetooth` are in the table; `-A local` is
  `Unknown address family \`local'.` with exit 1, as GNU's is. The known remainder: `--u`
  lists `'--udp' '--udplite' '--unix'` where GNU's table has a second `unix` entry and
  lists it twice (clap forbids one long name on two arguments; NOTES.md §5).

## 0.1.0 — unreleased

- Socket tables of net-tools 2.10's `netstat`: the `Active Internet connections` table with
  `-t -u -a -l -n -e -p -o -W -v -4 -6 -A`, the family words `--inet --inet6 --unix --tcp
  --udp --raw`, the counted `-e`, netstat's own usage text, the address-family list of
  `aftrans_opt`, `--version`, and the `usage(E_OPTERR)` exit 3 of two mode flags together.
- Not printed yet, and why: the `Active UNIX domain sockets` table (`CONTRACT_REQUEST.md` §1),
  `-r`, `-i`, `-s`, `-M`, `-g` (`NOTES.md` §2).
