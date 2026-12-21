# 17. curl: API calls as rows, secrets by name, and a network it cannot leave

> gvnix 0.1.0 · [all guides](README.md) · real runs in Alpine 3.22 with gvnix added, against a
> NATS 2.11 server's HTTP monitoring API on `localhost:8222`

`gvnix curl` is curl's command line (the options scripts use, the same messages and exit codes)
for HTTP and HTTPS, in the same binary as everything else. It adds three things:

1. its output is rows, so a JSON API answer goes straight into `--sql`;
2. passwords and tokens are named (`@cred:NAME`), never written ([guide 15](15-secrets.md));
3. every address it connects to is an action a policy can refuse, by address class.

## 1. The curl you know

```
$ gvnix curl -sS http://localhost:8222/healthz
{"status":"ok"}

$ gvnix curl -sS -o varz.json -w '%{http_code} %{size_download}\n' http://localhost:8222/varz
200 1784

$ gvnix curl -sSf http://localhost:8222/nosuch; echo "exit $?"
curl: (22) The requested URL returned error: 404
exit 22

$ gvnix curl -sS -I http://localhost:8222/healthz
HTTP/1.1 200 OK
Access-Control-Allow-Origin: *
Content-Type: application/json
Date: Mon, 21 Dec 2026 09:25:56 GMT
Content-Length: 15
Connection: close
```

Also: `-L`, `-o`/`-O`, `-H`, `-d`/`--data-*`, `--json`, `-X`, `-u`, `--oauth2-bearer`, `-m`,
`--connect-timeout`, `--retry`, `--cacert`, `-k`, `-v`, `-w`, and more. The exit codes are curl's (6: name not
found, 7: could not connect, 22: HTTP error with `-f`, 28: timeout), so `if curl …` scripts keep
working. The full list of supported options is in
[docs/applets/curl.md](../applets/curl.md) §2.

## 2. JSON APIs as rows

An answer on one line is one JSON-lines row:

```
$ gvnix curl -sS http://localhost:8222/healthz | gvnix from jsonl --sql "SELECT status"
{"status":"ok"}
```

A pretty-printed answer spans many lines. JSON strings cannot contain a raw newline, so deleting
the newlines leaves one valid JSON line:

```
$ gvnix curl -sS http://localhost:8222/varz | gvnix tr -d '\n' | gvnix from jsonl --select server_name,version,connections,mem
{"server_name":"NBP2NLVQ7EKRSDZO7S6N43GCS6XWD3ACQ7IKHINSD7S37DPKF6J4D5ZT","version":"2.11.17","connections":0,"mem":14155776}

$ gvnix curl -sS http://localhost:8222/varz | gvnix tr -d '\n' | gvnix from jsonl --sql "SELECT version, uptime, max_payload, round(mem * 1.0 / 1M, 1) AS mem_mb" --emit jsonl
{"version":"2.11.17","uptime":"21s","max_payload":1048576,"mem_mb":13.5}
```

A field name typo lists the fields that exist, which doubles as API discovery:

```
$ … | gvnix from jsonl --sql "SELECT jetstream_enabled"
from: --sql '…': column 8: unknown field 'jetstream_enabled' (fields: server_id, server_name, version, proto, git_commit, go, host, port, max_connections, …, connections, total_connections, routes, remotes, leafnodes, in_msgs, out_msgs, in_bytes, out_bytes, slow_consumers, subscriptions, …)
```

In one process, with a condition and a port, as a monitoring check:

```sh
gvnix run 'curl -sS http://localhost:8222/jsz | tr -d "\n" | from jsonl --select streams,consumers,messages,bytes'
# {"streams":0,"consumers":0,"messages":0,"bytes":0}

# only when it is busy: a row to a file (or NATS, MQTT, S3: guide 13)
gvnix curl -sS http://localhost:8222/varz | gvnix tr -d '\n' \
  | gvnix from jsonl --sql "SELECT 'nats' AS svc, connections WHERE connections > 500" --port out=busy.jsonl
```

APIs that answer with JSON lines or CSV need no `tr`: `gvnix run 'curl -s URL | from csv | …'`.

## 3. Retrying: `retry`, not loops

curl's `--retry` covers transient HTTP errors. For "wait until it is up" and "watch it", `gvnix retry`
runs any command with a schedule ([guide 18](18-health-checks-on-alpine.md) in full):

```
$ gvnix retry --plan --policy exponential --tries 5 --max-sleep 8s true
attempt 1: at once
attempt 2: after 1s
attempt 3: after 2s
attempt 4: after 4s
attempt 5: after 8s

$ gvnix retry --policy exponential --max-sleep 15s --max-time 2m 'curl -fsS http://localhost:8080/health'
```

## 4. Credentials: by name only

```sh
gvnix curl -sS --oauth2-bearer @cred:api https://api.example.net/v1/me
gvnix curl -sS -H 'Authorization: Bearer {@cred:api.token}' https://api.example.net/v1/items
gvnix curl -sS -u @cred:git https://git.example.net/info
```

`-u user:pass`, a password in the URL and a literal `Authorization` header are refused, with a
message that says how to store it; a credential bound to `hosts:` is not sent anywhere else.
Details and real outputs: [guide 15](15-secrets.md).

## 5. The network: address classes

Before connecting, gvnix resolves the name and classifies **every** address:

| Class | IPv4 | IPv6 |
|---|---|---|
| `loopback` | 127.0.0.0/8 | ::1 |
| `private` | 10/8, 172.16/12, 192.168/16 | fc00::/7 |
| `link-local` | 169.254/16 (the cloud metadata service is 169.254.169.254) | fe80::/10 |
| `cgnat` | 100.64/10 | |
| `multicast` | 224/4 | ff00::/8 |
| `reserved` | 0/8, 240/4, 255.255.255.255 | ::, documentation ranges |
| `public` | everything else | everything else |

A policy denies classes ([guide 16](16-policies.md)). Three useful shapes:

```sh
# 1. never the metadata service (credentials of the machine's cloud role live there)
{ "net": ["link-local"] }

# 2. internal only: no internet, no metadata
{ "net": ["public", "link-local", "cgnat"] }

# 3. this machine only: for a health check
{ "net": ["private", "link-local", "cgnat", "public"] }
```

What a denial looks like (here from the image in [guide 19](19-gvnix-image-for-apps.md), with shape 2):

```
$ gvnix curl -sS -m 3 http://169.254.169.254/latest/meta-data/
curl: (7) connection refused by policy: http 169.254.169.254 (169.254.169.254:80, link-local): permission denied by policy /etc/gvnix/policies/50-app.policy.json: net.connect on http 169.254.169.254 (169.254.169.254:80, link-local)

$ gvnix curl -sS -m 3 -o /dev/null https://example.com/
curl: (7) connection refused by policy: https example.com (104.20.23.154:443, public): permission denied by policy … (and the same for each of its addresses)
```

Exit code 7 is curl's "could not connect", so scripts treat it as they would a firewall. The check
is on the resolved address, so the usual tricks of server-side request forgery do not get through
either. With `{ "net": ["link-local"] }`:

```
$ gvnix curl -sS -m 3 http://2852039166/                       # 169.254.169.254 as one number
curl: (7) connection refused by policy: http 2852039166 (169.254.169.254:80, link-local): …

$ gvnix curl -sS -m 3 http://0251.0376.0251.0376/              # in octal
curl: (7) connection refused by policy: http 0251.0376.0251.0376 (169.254.169.254:80, link-local): …

$ gvnix curl -sS -m 3 'http://[::ffff:169.254.169.254]/'       # as an IPv4-mapped IPv6 address
curl: (7) connection refused by policy: http ::ffff:169.254.169.254 ([::ffff:169.254.169.254]:80, link-local): …

$ gvnix curl -sS -m 3 http://meta.test/                        # a name that resolves to it
curl: (7) connection refused by policy: http meta.test (169.254.169.254:80, link-local): …

$ gvnix curl -sS -L -m 3 http://localhost:8099/                # a redirect to it
curl: (7) connection refused by policy: http 169.254.169.254 (169.254.169.254:80, link-local): …
```

For one command, without a policy file:

```sh
GVNIX_RESTRICT_POLICY='{"version":1,"deny":[{"net":["private","link-local","cgnat","public"]}]}' \
  gvnix curl -fsS http://localhost:8080/health
```

That is the line to put in a `HEALTHCHECK` when the URL comes from configuration you do not fully
control: whatever the URL says, the check talks to the container itself or to nothing.

## 6. Cheat sheet

| You want | Command |
|---|---|
| fetch, fail on HTTP errors | `gvnix curl -fsS URL` |
| save, print the status | `gvnix curl -sS -o file -w '%{http_code}\n' URL` |
| JSON answer to rows | `gvnix curl -sS URL \| gvnix tr -d '\n' \| gvnix from jsonl --sql "SELECT …"` |
| a token | `--oauth2-bearer @cred:NAME` or `-H 'Authorization: Bearer {@cred:NAME.token}'` |
| wait until up | `gvnix retry --policy exponential --max-time 2m 'curl -fsS URL'` |
| no metadata service | policy `{ "net": ["link-local"] }` |
| local only, one command | `GVNIX_RESTRICT_POLICY='{"version":1,"deny":[{"net":["private","link-local","cgnat","public"]}]}' gvnix curl …` |

## What it does not do (yet)

`gvnix curl` is a **preview** in 0.1:

- HTTP/1.1 and HTTPS only: no HTTP/2 or 3, FTP, SCP, SMTP or other protocols; TLS on Linux only.
- Not yet: proxies, cookies, `-F` (multipart forms), `-C` (resume), `--compressed`, `--resolve`,
  `-K` config files, `.netrc`, `--variable`/`--expand-header`. An unknown option is curl's usage
  error (exit 2), so a script finds out at once.
- Policy `net` rules name address classes; CIDR ranges and host names come later.
- `from jsonl` reads one JSON object per line: pretty-printed JSON needs the `tr -d '\n'` step,
  arrays at the top level are not split into rows, and nested objects are fields you cannot query
  into yet.
- Full list: [docs/applets/curl.md](../applets/curl.md), [LIMITATIONS.md](../LIMITATIONS.md).
