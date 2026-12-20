# `pr` changelog

## 0.1.0 — unreleased

- Initial implementation.
- Refuse a column count or a page width that would grow an allocation before checking it,
  with GNU's own messages: `page width too narrow` (a `-COLUMN` the page cannot hold) and
  `integer overflow` (a page width that does not fit an `int` with the body's line count),
  both exit 1. Job 270: the deep-stage fuzzer's out-of-memory inputs.