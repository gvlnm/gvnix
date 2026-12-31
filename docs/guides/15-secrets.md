# 15. Secrets: name them in commands, never write them there

> gvnix 0.1.0 · [all guides](README.md) · real runs in Alpine 3.22 with gvnix added; a BusyBox
> `nc` listener shows what was actually sent

Passwords on command lines end up in shell history, in `ps` output that every user can read,
in CI logs, and in screenshots. gvnix takes a different rule: **a command names a secret, it never
contains one**. `@cred:NAME` (or `{@cred:NAME.field}` inside a value) is resolved by gvnix at the
moment of use, straight into the request. The value is never in the arguments, the environment of
child processes, `-v` output, error messages or the audit log.

## 1. Store a credential, check it

A credential is a small YAML file, readable by you only:

```
$ mkdir -p ~/.gvnix/creds && chmod 700 ~/.gvnix/creds
$ printf 'token: s3cr3t-demo-token\nhosts: [localhost]\n' > ~/.gvnix/creds/api.yml
$ chmod 600 ~/.gvnix/creds/api.yml

$ gvnix secret list
file	api
$ gvnix secret check api
api: fields token
```

`secret list` and `secret check` show names and field names, never values. A file with the wrong
permissions is refused, with the fix:

```
$ chmod 644 ~/.gvnix/creds/api.yml; gvnix secret check api
gvnix secret: /home/you/.gvnix/creds/api.yml: holds secrets, so it must be mode 0600 and yours (chmod 600 /home/you/.gvnix/creds/api.yml)
```

## 2. Use it: curl

```
$ gvnix curl -s -H 'Authorization: Bearer {@cred:api.token}' http://localhost:8081/v1/status
```

What the server received:

```
GET /v1/status HTTP/1.1
Authorization: Bearer s3cr3t-demo-token
```

The other forms:

```sh
gvnix curl -u @cred:git https://git.example.net/repo       # fields user, password -> Basic auth
gvnix curl --oauth2-bearer @cred:api https://api.example.net/v1
gvnix curl --proxy-user @cred:corp-proxy -x http://proxy:3128 https://…
```

`-u @cred:git` with `user: deploy` and `password: demo-pass` sent
`Authorization: Basic ZGVwbG95OmRlbW8tcGFzcw==` (`deploy:demo-pass`). The ports
([guide 13](13-ports.md)) take credentials the same way: `?cred=NAME` on an S3, MQTT, NATS or Telegram URI.

## 3. A secret goes only where it belongs: `hosts:`

`hosts: [localhost]` binds the credential. Sending it anywhere else is refused before connecting:

```
$ gvnix curl -sS -H 'Authorization: Bearer {@cred:api.token}' http://example.com/; echo "exit $?"
curl: (2) secret api: bound to localhost; not sent to example.com
exit 2
```

So a typo in a URL, a redirect, or a URL taken from untrusted input cannot leak the token to
another host. `"*.example.net"` binds the names below `example.net`.

## 4. Passwords in commands are refused

```
$ gvnix curl -sS http://admin:hunter2@localhost:8081/; echo "exit $?"
curl: (2) a user name and password in the URL on the command line is refused: store it as a credential and use @cred:NAME (docs/13-curl.md §5); to allow it, add --allow-inline-secrets to this command, or `secrets: {allow_inline: true}` to ~/.gvnix/config.yml for every command
exit 2

$ gvnix curl -sS -u admin:hunter2 http://localhost:8081/; echo "exit $?"
curl: (2) a password on the command line is refused: store it as a credential and use @cred:NAME (docs/13-curl.md §5); …
exit 2
```

The same goes for a literal token in an `Authorization` or `Cookie` header and for
`--oauth2-bearer TOKEN`. `--allow-inline-secrets` is the escape hatch for a quick test; the
message says how. Where the old habit is in a script, moving the value into a credential is a
one-line change.

## 5. Containers and CI: environment variables

`GVNIX_CRED_<NAME>__<FIELD>` (two underscores) is the same credential, from the environment:

```
$ GVNIX_CRED_API__TOKEN=from-env-token gvnix curl -s -H "Authorization: Bearer {@cred:api.token}" http://localhost:8082/
```

The server received `Authorization: Bearer from-env-token`. Environment variables come first;
the file is the fallback. Each gvnix process **removes** these variables from its own environment
as it starts, so programs it runs do not inherit them.

In compose, a Kubernetes `env` with `secretKeyRef`, or a CI secret:

```yaml
environment:
  GVNIX_CRED_NATS__USERNAME: ${NATS_USER}
  GVNIX_CRED_NATS__PASSWORD: ${NATS_PASS}
```

One gotcha: start gvnix commands from a normal shell (`sh`, `bash`), not from inside `gvnix sh`.
The gvnix shell is a gvnix process too, so it takes the variables for itself, and the commands it
starts then report `secret nats: not found`.

## 6. Staging and production: profiles

`NAME.PROFILE.yml` overlays `NAME.yml` when `--profile PROFILE` (or `GVNIX_PROFILE`) is given:

```
$ printf 'token: prod-token\nhosts: [localhost]\n' > ~/.gvnix/creds/api.prod.yml; chmod 600 ~/.gvnix/creds/api.prod.yml
$ gvnix curl -s --profile prod -H 'Authorization: Bearer {@cred:api.token}' http://localhost:8083/
```

The server received `Authorization: Bearer prod-token`. The command is the same in every
environment; only `--profile` (or the environment variable) differs.

## 7. Reading a secret is an action, so policies and the audit log see it

```
$ gvnix actions curl -H 'Authorization: Bearer {@cred:api.token}' http://localhost:8081/
{
  "actions": [
    { "class": "Net", "name": "curl.connect", "resources": [ { "host": "localhost" } ] },
    { "class": "Read", "name": "curl.secret", "resources": [] }
  ],
  "applet": "curl"
}
```

(Pretty-printed over several lines in the real output.) A policy can refuse it (for example
`{"actions": ["*.secret"], "except_uid": [1001]}`, so only the deploy user may use stored
secrets), and with an audit log each use is one JSON line, with the command (secrets as `***`)
and the decision: [guide 16](16-policies.md).

## 8. Store it encrypted (Linux with a TPM)

Most computers have a TPM, a chip that keeps keys. With it, a copy of your secrets files (a backup, a
stolen disk, a dotfile repository) is of no use on another computer. Once per computer, as root:

```sh
sudo apt-get install tpm2-tools       # Debian and Ubuntu; other systems have the same name
sudo usermod -aG tss "$USER"          # may use the TPM; then log in again
```

Once per user:

```
$ gvnix secret init
/home/you/.gvnix/creds/.master: a new master key, sealed by this computer's TPM
Values that `gvnix secret set` encrypts can be read on this computer only. Keep their originals: if the TPM is cleared or the board replaced, they are lost.
```

Then store a value. It is asked for and not shown, or read from standard input, so it is never in your
shell's history:

```
$ gvnix secret set api token
api token: 
/home/you/.gvnix/creds/api.yml: token is stored encrypted
$ gvnix secret check api
api: fields token (encrypted)
```

Only that field changes in the file; plain and encrypted fields may stand side by side, and every
command uses them as before. With `--profile prod` it goes into `api.prod.yml`.

**A PIN as well:** `gvnix secret init --pin`. gvnix then asks for it on the terminal each time a command
reads an encrypted value. Without the PIN, other programs that run as you could ask the TPM too. Leave it
out for services and timers, where nobody is there to type. After several wrong PINs the TPM accepts
none for a while.

**A new computer, or a cleared TPM:** `gvnix secret init --force`, then set each value again from where
you keep the originals (a password manager).

The TPM is a slow chip: the first encrypted value of a command takes a moment (2 seconds on one AMD computer), the
others nothing. How many wrong PINs it takes shows `tpm2_getcap properties-variable`
(`MAX_AUTH_FAIL`; it can be as few as 3).

## 9. From Vault or OpenBao

One place for all computers: change a password there, and every command uses the new one at its next run.
`~/.gvnix/vault.yml` (`chmod 600`) says where the server is, how to log in, and which secrets come from it:

```yaml
version: 1
address: https://vault.example.net:8200
ca: company-ca.pem                       # only for a CA of your own; beside this file
login: { kind: approle, credential: vault-login }
secrets:
  prod-db: { path: secret/apps/prod-db }
  ops:     { path: secret/alarms/telegram, fields: { token: bot_token } }   # name here: name there
```

The login itself is an ordinary secret of this computer, so the TPM can protect it (section 8):

```sh
gvnix secret set vault-login role_id
gvnix secret set vault-login secret_id
gvnix secret check prod-db              # prod-db: fields password, username (from Vault)
```

Commands do not change: `@cred:prod-db` works as before. The environment and your files come first, so a file
with the same name is a way out in an emergency. Names that are not in `vault.yml` are never sent there. When
the server does not answer within 5 seconds (`timeout:`), the command fails and says so.

- `kv: 1`, for the file or one secret, for a version 1 store; `mount: a/b` when the mount has a `/` in its name.
- `login: { kind: token, credential: NAME }` (field `token`), or `{ kind: token, file: PATH }` for the token
  file of an agent. `{ kind: agent }` with `address: http://127.0.0.1:8100`: an agent that adds the login.
- `prod-db.staging:` in the list is `prod-db` under `--profile staging`.
- `hosts: [db.example.net]` in an entry works as in section 3.

On the server, give each computer its own role that reads only what it needs, with tokens that end soon:

```sh
bao policy write web1 - <<'E'
path "secret/data/apps/*" { capabilities = ["read"] }
E
bao write auth/approle/role/web1 token_policies=web1 token_type=batch token_ttl=5m
```

## 10. Cheat sheet

| You want | How |
|---|---|
| store a token | `~/.gvnix/creds/api.yml` (0600): `token: …`, `hosts: [api.example.net]` |
| use it in a header | `gvnix curl -H 'Authorization: Bearer {@cred:api.token}' URL` |
| basic auth | `gvnix curl -u @cred:git URL` (fields `user`, `password`) |
| in a container | `GVNIX_CRED_API__TOKEN=…` in the environment |
| per environment | `api.prod.yml` + `--profile prod` |
| what exists | `gvnix secret list`, `gvnix secret check NAME` |
| store it encrypted | `gvnix secret init` once, then `gvnix secret set NAME FIELD` |
| ports | `?cred=NAME` on `s3://`, `mqtt(s)://`, `nats://` |

## What it does not do (yet)

- **A field you write by hand is plain text**, and so is the environment. Anyone who can read your files
  as you (root, a backup, a copied home directory) can read it. Encrypt it (section 8), or keep
  `~/.gvnix/creds` out of backups and dotfile repositories.
- No encryption on Windows and macOS yet, and no keyring.
- No `password_file:` field yet (pointing at a mounted Docker or Kubernetes secret file); use the
  environment form.
- Full list: [LIMITATIONS.md](../LIMITATIONS.md) §8.
