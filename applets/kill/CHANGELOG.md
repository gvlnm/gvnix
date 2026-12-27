# `kill` changelog

## 0.1.2 — Windows (api-0.159)

- **`kill` runs on Windows.** It has no signals: `HUP`, `INT`, `QUIT`, `ABRT`, `KILL`, `ALRM` and `TERM` all end the
  process at once, with the status 128 + the signal; `-0` only asks. Processes that Windows cannot run
  without are refused.
- Nothing changes on Linux.

## 0.1.1 — unreleased

- `--select pid,comm` filled an empty column: `comm` was declared in `proc.kill@1` but
  never activated (job 326, release sweep 323). A run whose query names `comm` now
  activates it and reads the pinned process's name from its `/proc` entry, as `ps` and
  `pgrep` do; the column stays empty for a pid that is gone. A run no query touches
  learns no name, as §4 always had it.

## 0.1.0 — unreleased

- Initial implementation.
