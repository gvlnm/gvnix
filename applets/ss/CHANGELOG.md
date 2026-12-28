# `ss` changelog

## 0.1.2 — Windows (api-0.161)

- Works on Windows: TCP and UDP sockets, with their processes. A queue's size, which Windows does not
  say, is `-`, and null in the rows. Names come from Windows' own `hosts` and `services` files.
- `-s` counts the sockets itself there; `-x` alone says that unix sockets cannot be listed.
- Nothing changes on Linux.

## 0.1.1 — unreleased

- Long-option abbreviations resolve against iproute2 6.1.0's whole `long_opts` table
  (ss.c:5476), as glibc's `getopt_long` does: `--in` is ambiguous (`'--info'
  '--inet-sockopt'`, exit 255), `--q`/`--query` is `--socket` (`--q=1` answers
  `"1" is illegal socket table id`), and an ambiguous prefix lists its candidates in the
  reference's table order (`--s`: `'--sctp' '--socket' '--summary'`). `--in` was the core's
  reserved input-format option's exact name, so the applet now claims it (04 §8).

## 0.1.0 — unreleased

- Initial implementation.
