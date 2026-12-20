# `curl` usage

`gvnix curl` transfers a URL over HTTP/1.1 or HTTPS, with curl's options, messages and exit
codes (the subset in docs/applets/curl.md §2). It is a preview in gvnix 0.1. What every
applet shares (`--sql`, `--select`, `--out`, policies) is in the [shared guide](../USAGE.md).

    gvnix curl -sS https://api.example/v1/items -o items.json      # GET, the body saved to items.json
    gvnix curl -sSf -L --retry 3 https://example.org/              # -f fails on HTTP errors, -L follows redirects, --retry 3 retries
    gvnix curl -sS --json '{"name":"x"}' https://api.example/v1/items   # POST that JSON body
    gvnix run 'curl -s https://api.example/v1/items.jsonl | from jsonl | to csv'   # a gvnix pipeline: JSONL to CSV

## Credentials

A password or token is never written on the command line: store it once and name it.

    # ~/.gvnix/creds/api.yml (mode 0600): token: …, hosts: [api.example]
    gvnix curl -sS --oauth2-bearer @cred:api https://api.example/v1/me   # the token comes from the cred file
    gvnix curl -sS -u @cred:svc https://svc.example/            # user (or username) + password
    gvnix curl -sS -H 'X-Key: {@cred:api.token}' https://api.example/   # the token inside one header

The secret is read for the request's host when the request is made (a credential bound to
other `hosts` is refused), sent only there (not after a redirect to another host), and shown
as `***` by `-v`. `-u user:pass` and the like are refused unless `--allow-inline-secrets`.

## Existing curl scripts

A script that writes the secret itself (`curl -u "$USER:$PASS"`, `-H "Authorization: Bearer
$TOKEN"`, `https://user:pass@host/`) is refused with exit 2, because the value is on the command
line, where `ps` and shell history can see it. Three ways forward:

1. Best: store the secret once (`~/.gvnix/creds/NAME.yml`, mode 0600, or
   `GVNIX_CRED_NAME__TOKEN` in the environment) and write `-u @cred:NAME`,
   `--oauth2-bearer @cred:NAME` or `-H 'Authorization: Bearer {@cred:NAME.token}'`.
2. One command as it is: add `--allow-inline-secrets`.
3. All commands as they are: put `secrets: {allow_inline: true}` in `~/.gvnix/config.yml`.

With 2 and 3 the value is still never shown by `-v` or in errors. Note that
secret files are plain text in 0.1 (docs/LIMITATIONS.md §8). curl's `--variable` /
`--expand-header` and `.netrc` are planned after 0.1.

## Connections

Every resolved address is the action `net.connect`, which a policy can refuse (0.1 ships
the allow-all policy; `gvnix explain` lists the actions). `--cacert FILE` trusts
that CA; `-k` trusts any certificate; otherwise the system's roots.

## Rows and routes

Every response line is a row of `gvnix.text`: `lineno`, then `line`.

    gvnix help curl --schema curl x                      # the two fields of every response line
    gvnix curl -sS https://api.example/ --select lineno,line   # the lines, numbered, tab-separated
    gvnix curl -sS https://api.example/ --emit jsonl             # the same lines as JSON objects
    gvnix curl -sS https://api.example/ --out_Big='lineno > 5' --port Big=file:tail.txt   # lines after the fifth to tail.txt
