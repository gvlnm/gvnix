# `sed` changelog

## 0.1.2 — 2026-12-10

- A usage error (`sed --bogus`, `sed -Q`, `sed` with no script) now ends with GNU's footer:
  a blank line, `GNU sed home page: <https://www.gnu.org/software/sed/>.` and
  `General help using GNU software: <https://www.gnu.org/gethelp/>.`, so the text is byte
  for byte GNU's (exit codes already matched). Release sweep 324/331 (job 337).

## 0.1.1 — 2026-11-16

- `-i`: the temporary file's name comes from the OS CSPRNG (`RunCtx::secure_u64`, api-0.49)
  instead of the seeded stage generator, so others in the directory cannot predict it.

## 0.1.0 — 2026-11-15

- GNU sed 4.9: every command of spec card §2 but `e`, every address form, the `s` flags
  (`g p N i I m M w`), `-n -e -f -E/-r -i[SUFFIX] -s -z -u -l N --posix`, `#n`, GNU's
  error messages and exit statuses (1, 2, 4).
- Regular expressions through the core's `gnu::posix_regex` (api-0.43): BRE/ERE with
  POSIX leftmost-longest matching.
- Output is text (`line`, `lineno` for `--sql`); `sed -n '/re/p'` is a filter on `line`.
- Actions: sed.read (inputs, `-f`, `r`/`R`), sed.write_inplace (`-i`), sed.write (`w`).
