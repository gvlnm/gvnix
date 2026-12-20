# `sed` notes

## Known differences from GNU

1. Back-references inside a regex pattern (`/\(a\)\1/`, `s/\(.\)\1/x/`) are refused
   ("back-references are not supported by gvnix", exit 1): the regex engines behind
   `gnu::posix_regex` have none. `\1`…`\9` in the replacement work.
2. Case conversion (`\U`, `\L`, `\u`, `\l`) follows Unicode's one-to-one mappings
   (`é` → `É`, as glibc's `towupper` in a UTF-8 locale); a character whose mapping is
   several characters (`ß`) is left as it is.

## Deliberate deviations (approved by Claude)

- Out of scope (spec card §3), refused with exit 1: the `e` command and `s///e` (they run
  commands), `--sandbox`, `--follow-symlinks`, `--debug` (its trace format is GNU's own;
  not in this build).
- A usage error prints GNU's usage text without GNU's project lines ("GNU sed home
  page: …", "General help using GNU software: …"): gvnix is not that project. The golden
  and gnu-diff tooling drops those two lines from GNU's side.

## Open questions for review

None. (Back-references, known difference 1: the owner decided on 2026-11-15 to keep them
refused for now.)
