# `csplit` changelog

## 0.1.2

- Fix (review round 1 of 0.1.1, job 359): a piece's write failure surfaces at the close,
  and GNU's `cleanup_fatal` (`csplit.c:968-973`) then removes **every** piece made so far
  unless `-k`. gvnix left the earlier pieces behind on that path (the 0.1.1 note below
  claimed the cleanup was the same; it was not — measured GNU 9.4 in the reference
  container: `ln -s /dev/full xx01; printf '1\n2\n' | csplit - 2` leaves the directory
  empty). A failed close now removes every piece, at every site: the regexp and line-count
  splits, the end-of-run close of the last piece, and the `{*}` end-of-input close.
  `-k` keeps everything, as GNU does (measured). The weakened test assertion is restored
  and each measured case has a test now (first/middle/last piece, 5 pieces, `-k`, `-z`,
  `-s`, regexp, `{*}`).

## 0.1.1

- Performance (release sweep 9, job 356): an ordinary split was ~5x GNU because every
  line went to the piece with its own `write(2)`. A piece is now written through a
  buffer that flushes at piece close, as GNU's stdio does on a piece; no output, exit
  code or piece content changed. On the sweep's shape (`csplit -f cs/ f1m 5000`, a
  1.2 MB mixed-lines file) the median of 11 runs went from 0.034 s to 0.005 s; the
  remaining cost is the line buffer, within 1.5x of GNU.
- The piece write-error wording is now GNU's fclose wording (`xx01: No space left on
  device`) where it used to be the write-time wording (`write error for 'xx01'`): with
  the buffer the failure surfaces at the close, as it does on GNU. NOTES difference 1 is
  resolved; the ported upstream tests pass as upstream has them.

## 0.1.0 — unreleased

- Initial implementation.