# `curl` changelog

## 0.1.1 — Windows (api-0.159)

- `curl` is declared for macOS and Windows too, where it already worked (on Windows `http:` only).
- Nothing changes on Linux.

## 0.1.0 — unreleased

- The 0.1 preview (docs/13-curl.md §8 step 1a): HTTP/1.1 and HTTPS through
  `RunCtx::net_connect` and `gvnix-http`; the options of the card's §2; credentials by
  `@cred` only, bound to their hosts and dropped on a redirect to another host; curl's exit
  codes and messages for the cases it has.
