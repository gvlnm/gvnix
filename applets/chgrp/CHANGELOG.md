# `chgrp` changelog

## 0.1.0 — unreleased

- Initial implementation.
- Fast round 2 (G12 review of tip `32c1dc16`, card §7 pitfall 4 corrected 2026-12-06):
  a GROUP made of digits is looked up as a name first (`getgrnam`, GNU `chgrp.c:83-93`);
  only a group no database is named after goes to `chown(2)` as a number, and `+N`
  always is the number. Failure messages name GROUP as typed (`… to +4`,
  `… to 0001000`), not the parsed number.
