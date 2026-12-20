# `curl` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M6-lite, release 0.1 preview (owner 2026-12-07: minimal curl in 0.1) |
| Kind | Source |
| Input | request body (`-d @-`) from stdin, optional |
| Output | bytes (the response body) |
| Compatible with (`gnu_ref`) | n/a in the reference image: curl 8.5.0 (Ubuntu 24.04, the host's), compared by hand |
| Upstream (`upstream`) | fresh |
| Platforms | Linux (https needs the Linux TLS stack in 0.1; http everywhere) |
| `bounded_memory` | true (streamed) |
| Input ports (`AppletMeta.inputs`) | `in` (only `-d @-` reads it) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Transfer a URL over HTTP/1.1 or HTTPS, curl-compatible for the options below. Every connection is `RunCtx::net_connect` (each resolved address authorized as `net.connect`, docs/13-curl.md §3); TLS is `gvnix_http::tls_over` (rustls; the system's roots, `--cacert`, or `-k`). Credentials only by reference (`-u @cred:NAME`, `--oauth2-bearer @cred:NAME`, `{@cred:NAME.FIELD}` in `-H`), resolved for the request's host at the last moment, never printed (`-v` shows `***`), dropped on a redirect to another host; a literal password or token is refused unless `--allow-inline-secrets` (docs/13-curl.md §5). The response body is written as bytes to stdout or `-o FILE` (through `ctx.fs()`), so `gvnix curl -s URL | from jsonl | to csv` works. Built by Claude (core), as a preview: docs/13-curl.md §8 step 1a lists what is not in 0.1.

## 1.1 Upstream reuse (08 §1.1)

None: written fresh on the core's HTTP client. `vendor/urlx` (liburlx, pinned) is the later full curl (docs/13-curl.md §8 step 2). Behaviour is checked against the host's curl 8.5.0 with a local test server; the cases that need a server are the applet's integration tests (`tests/server.rs`), since goldens cannot start one.

## 2. Flags — in scope

Implement **all** of these exactly as the reference does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `URL…` | http:// and https:// (a URL without a scheme is http://, as curl); several URLs are fetched in order |
| `-X, --request METHOD` |  |
| `-H, --header 'Name: value'` | repeatable; `Name:` removes a default header; `{@cred:…}` expanded |
| `-d, --data`, `--data-ascii`, `--data-binary`, `--data-raw` | `@FILE`, `@-`; `-d` strips CR/LF from a file, `--data-binary` does not; several are joined with `&`; POST with `application/x-www-form-urlencoded` |
| `--json DATA` | as `--data-binary` with `Content-Type: application/json` and `Accept: application/json` |
| `-G, --get` | the data goes into the query string |
| `-I, --head` |  |
| `-i, --include` | the response head before the body |
| `-o, --output FILE` | one per URL, in order |
| `-O, --remote-name` | the URL's last path segment |
| `-f, --fail` | exit 22 on a status ≥ 400, no body |
| `--fail-with-body` | exit 22, the body written |
| `-s, --silent`, `-S, --show-error` |  |
| `-L, --location`, `--max-redirs N` | default 50; a 301/302/303 POST becomes GET |
| `-k, --insecure` |  |
| `--cacert FILE` |  |
| `-w, --write-out FORMAT` | `%{http_code}` `%{response_code}` `%{size_download}` `%{time_total}` `%{url_effective}` `%{content_type}` `%{num_redirects}` `%{exitcode}` `%{method}`, `\n` `\t` `%%`; `@FILE` |
| `-m, --max-time SECS` | fractions allowed |
| `--connect-timeout SECS` |  |
| `--retry N`, `--retry-delay SECS`, `--retry-max-time SECS` | transient errors: timeouts, connect failures, 408 429 500 502 503 504 |
| `-A, --user-agent` | default `gvnix-curl/0.1.0` |
| `-e, --referer` |  |
| `-u, --user @cred:NAME` | Basic with the secret's `user` and `password` |
| `--oauth2-bearer @cred:NAME` | the secret's `token` |
| `-v, --verbose` | `> ` request and `< ` response heads on stderr, secrets as `***` |
| `--allow-inline-secrets` | gvnix: accept a literal `-u user:pass` or token |
| `--help`, `-V, --version` |  |

## 3. Flags — out of scope (pilot)

Everything docs/13-curl.md §8 step 1a leaves out (other protocols, HTTP/2, proxies, cookies, `-F`, `-C`, `-K`, `.netrc`, `--compressed`, `--resolve`): an unknown option is curl's usage error (exit 2); an unsupported scheme is curl's `(1) Protocol "X" not supported`. A structured row per transfer (`gvnix.curl@1`) comes after 0.1; `-w` covers it now.

## 4. Schema

Bytes (`OutputKind::Bytes`): the response body, unchanged. No rows in 0.1.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | (bytes) |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `curl.connect` | Net | each resolved address, by the core's `net.connect` (not at plan time: names resolve at run time) |
| `-o`, `-O` | `curl.write` | Write | Path(each output file) |
| `-d @FILE`, `--cacert`, `-w @FILE` | `curl.read` | Read | Path(each file) |
| `-u`, `--oauth2-bearer`, `{@cred:…}` | `curl.secret` | Read | the secret, by the core's `secret.read` |

## 6. Platform notes

TLS is Linux-only in 0.1 (the core's `Unsupported` elsewhere: `curl: (1) https is not supported on this platform in gvnix 0.1`).

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (behaviours to match; measured with curl 8.5.0 (Ubuntu 24.04; the host's, not in the reference image) in the reference image, 2026-12-07)

1. `-sS http://nosuch.invalid/`: `curl: (6) Could not resolve host: nosuch.invalid`, exit 6. `-s` alone: no message, same exit.
2. Refused: `curl: (7) Failed to connect to 127.0.0.1 port 1 after 0 ms: Couldn't connect to server`, exit 7 (the milliseconds are the real time). Denied by gvnix policy: exit 7 with gvnix's reason.
3. `http://exa mple/`: `curl: (3) URL rejected: Malformed input to a URL function`; `http://`: `curl: (3) URL rejected: No host part in the URL`; `ftp2://x/`: `curl: (1) Protocol "ftp2" not supported or disabled in libcurl` (gvnix: `… not supported in gvnix 0.1`).
4. A 404 without `-f`: the body, exit 0. With `-f`: nothing on stdout, `curl: (22) The requested URL returned error: 404` with `-S`, exit 22.
5. A redirect without `-L`: the 302's body (often empty), exit 0. `--max-redirs 1` and a longer chain: `curl: (47) Maximum (1) redirects followed`, exit 47.
6. `-w '%{http_code} %{size_download} %{num_redirects} %{url_effective} %{content_type}\n' -L` → `200 6 1 http://…/hello text/plain`, after the body.
7. `-i`: the status line and headers as received, a blank line, the body. `-I`: HEAD, the head only.
8. `-d a=1 -d b=2`: body `a=1&b=2`, `Content-Type: application/x-www-form-urlencoded`. `-X PUT -d z`: method PUT. `-G -d q=1 -d r=2`: `GET /echo?q=1&r=2`, no body.
9. No URL: `curl: try 'curl --help' or 'curl --manual' for more information`, exit 2. A bad number: `curl: option --max-redirs: expected a proper numerical parameter` + that line, exit 2.
10. `-m 0.001` on an address that does not answer: `curl: (28) Connection timed out after 1 milliseconds`, exit 28.
11. `-u user:pass` (literal) without `--allow-inline-secrets`: refused before connecting, exit 2, the message names `@cred:NAME`; the value never appears in any output.

When in doubt: the host's `curl` 8.5.0 against the test server. Its output wins, except where docs/13-curl.md says gvnix differs (secrets, policy, user agent).

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). All are `skip_gnu` (no curl in the reference image); expected output from the host's curl 8.5.0.

| Case id | What it covers | Suite |
|---|---|---|
| `curl-no-url` | pitfall 9 | errors |
| `curl-bad-number` | pitfall 9 | errors |
| `curl-bad-url` | pitfall 3 | errors |
| `curl-unsupported-scheme` | pitfall 3 | errors |
| `curl-unresolved` | pitfall 1 (`GVNIX_TEST_RESOLVE` answers nothing else) | errors |
| `curl-refused` | pitfall 2 (127.0.0.1 port 1) | errors |
| `curl-inline-secret` | pitfall 11 | errors |
| `curl-policy-denied` | `GVNIX_TEST_POLICY=deny-net:loopback` | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff curl` runs the golden set.

The reference is not in the image: goldens are `skip_gnu` and were written from curl 8.5.0's output on the host (2026-12-07).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× the reference (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× the reference + 8 MiB.

- `curl -s -o /dev/null` of a 256 MiB body from a local server: throughput ≥ 0.8× curl 8.5's (measured by hand in 0.1; NOTES.md).

## 11. Allowed extra dependencies

`gvnix-http` (the core's HTTP/1.1 + TLS client, shared with the S3 and MQTT ports), `base64` (already in the workspace, for Basic auth).

## 12. Gate checklist

Copy this into the PR. Every box must be checked (or marked n/a/waived exactly as stated here).

| Gate | Applies | Status |
|---|---|---|
| G0 Spec ready | required | [ ] |
| G1 Build (Linux + check Win/macOS) | required | [ ] |
| G2 Lint & conventions | required | [ ] |
| G3 Unit tests + ≥85% coverage | required | [ ] |
| G4 Golden text | required | [ ] |
| G5 GNU & uutils compatibility (all upstream tests ported or excluded) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
