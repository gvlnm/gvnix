# `hostname` changelog

## 0.1.0 — unreleased

- Initial implementation: every in-scope flag of hostname 3.23 (spec card §2) — the name,
  `-s/--short`, `-f/--fqdn/--long`, `-d/--domain`, `-i/--ip-address`, `-I/--all-ip-addresses`,
  `-A/--all-fqdns`, `-a/--alias`, `-V/--version`, `-h/--help` — byte-faithful to the reference
  (gnu-diff 16/16 identical, netdiff 7/7 identical).
- The reference's `getopt_long` loop (hostname.c:437-508) is reimplemented in `args::scan()`:
  glibc's first fault (invalid option, requires an argument, doesn't allow an argument,
  unrecognized option, ambiguous long) is answered with glibc's own wording, the usage text
  on stdout and exit 255 (`case '?'`, hostname.c:503-505).
- §3 (out of scope, pilot): the set paths answer the reference's non-root message
  (`you must be root to change the host name`, exit 1) and, as root,
  `setting the host name is not supported yet`; `-y/--yp/--nis` answer
  `NIS is not supported` (NOTES.md).