# `cat` notes

## Known differences from GNU

None for in-scope flags.

## Deliberate deviations (approved by Claude)

- Inside a gvnix pipeline, a downstream stage that stops reading (`gvnix run 'cat f | head -1'`) is not an error: `cat` stops and succeeds (02 §8). Writing to the process's own stdout after its reader is gone gives exit status 141, as SIGPIPE does for GNU `cat`.
- Output is flushed after every input chunk (as GNU does), not after every line on a terminal; on a terminal the core's output is unbuffered anyway.

## Open questions for review

None.
