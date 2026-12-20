# `curl` notes

Built by Claude (core) as the 0.1 preview of docs/13-curl.md §8 step 1a. curl is not in the
reference image, so it was compared by hand with curl 8.5.0 on the host (Ubuntu 24.04),
2026-12-07: `-sS`, a 404 with and without `-f`/`--fail-with-body`, redirects with and without
`-L`, `--max-redirs` (47), `-w`, `-d`/`--data-binary`/`--json`/`-X`/`-G`, `-A`/`-e`, `-o`, `-i`,
`-I`, an unresolved name (6), a refused port (7), a bad URL (3), no URL and a bad number (2),
and over HTTPS: `--cacert`, an untrusted certificate (60), `-k`, and a public host on the
system's roots. The goldens (errors) and tests/server.rs hold what can be replayed.

## Known differences from GNU

(Here: from curl 8.5.0, which this applet follows.)

- `User-Agent: gvnix-curl/0.1.0`, not `curl/8.5.0` (`-A` sets it as curl does).
- Every request carries `Connection: close`: one transfer per connection, no reuse.
- `-V` prints gvnix's line, not curl's version, protocols and features.
- `-v` shows the request and response heads with `> `/`< ` as curl does, but not curl's `* `
  lines about the resolve, the connect and TLS (each connection is the action `net.connect`).
- Protocols other than http and https end with `(1) Protocol "X" not supported in gvnix 0.1`.

## Deliberate deviations (approved by Claude)

- A password or token written on the command line (`-u user:pass`, `user:pass@` in the URL,
  a literal `Authorization`/`Proxy-Authorization` header, `--oauth2-bearer TOKEN`) is refused
  with exit 2, unless `--allow-inline-secrets` (docs/13-curl.md §5). The value is not echoed.
- A connection the policy refuses ends with exit 7 and the policy's reason.

## Not in 0.1 (docs/13-curl.md §8 step 1a)

Other protocols, HTTP/2, proxies, cookies, `-F`, `-C`, `-K`, `.netrc`, and the per-transfer
rows `gvnix.curl@1` (the output is the body as bytes, as curl's; the rows come with step 2).

## Open questions for review

None.
