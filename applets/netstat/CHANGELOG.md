# `netstat` changelog

## 0.1.0 — unreleased

- Socket tables of net-tools 2.10's `netstat`: the `Active Internet connections` table with
  `-t -u -a -l -n -e -p -o -W -v -4 -6 -A`, the family words `--inet --inet6 --unix --tcp
  --udp --raw`, the counted `-e`, netstat's own usage text, the address-family list of
  `aftrans_opt`, `--version`, and the `usage(E_OPTERR)` exit 3 of two mode flags together.
- Not printed yet, and why: the `Active UNIX domain sockets` table (`CONTRACT_REQUEST.md` §1),
  `-r`, `-i`, `-s`, `-M`, `-g` (`NOTES.md` §2).
