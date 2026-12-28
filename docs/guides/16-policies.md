# 16. Policies: say what commands may do, and keep a record of what they did

> gvnix 0.1.0 · [all guides](README.md) · real runs in Alpine 3.22 with gvnix added, as root and
> as a second user `alice` (uid 1001)

Unix permissions answer "may this user touch this file". They do not answer "may this
*command* delete under `/srv/backups`", "may anyone but root list other users' processes", or
"may anything here connect to the cloud metadata address". Every gvnix command declares what it is
about to do as **actions**: `rm.delete` on a path, `ps.read`, `curl.connect` to an address,
`gvnix.exec` of a program. Before it does anything, gvnix checks those actions against **policy
files** and can write each decision to an **audit log**.

## 1. What a command will do: `explain` and `actions`

```
$ gvnix explain 'rm -r /srv/backups'
stage 1: rm -r /srv/backups
  …
actions:
  rm.delete (Delete) /srv/backups
```

`gvnix actions COMMAND …` prints the same as JSON ([guide 15](15-secrets.md) §7 shows curl's).
Every action has a **class** (Read, Write, Delete, Exec, Net, …), so a rule can say "no deletes
under /etc" without listing every command that can delete.

## 2. A site policy

```json
{ "version": 1,
  "audit": { "file": "/var/log/gvnix/audit-{uid}.jsonl" },
  "deny": [
    { "applets": ["ps", "pgrep", "pkill", "kill"], "except_uid": [0] },
    { "paths": ["/proc/**"], "class": "read", "except_uid": [0] },
    { "class": "delete", "paths": ["/etc/**", "/srv/backups/**"] },
    { "class": "exec", "paths": ["/bin/busybox"], "except_uid": [0] },
    { "net": ["link-local", "private"] }
  ] }
```

Saved as `/etc/gvnix/policies/50-site.policy.json`, owned by root, mode 644, in a directory only
root can write. The audit directory is `mkdir -p /var/log/gvnix && chmod 1733 /var/log/gvnix`:
everyone can create their own file in it (`{uid}` in the name), nobody can list it or touch
another user's file.

| Rule | Means |
|---|---|
| `applets` | these commands (`"*"` for all) |
| `actions` | these action names (`rm.delete`, `*.secret`, …) |
| `class` | `read`, `write`, `delete`, `exec`, `net`, … |
| `paths` | glob patterns; `**` is any depth |
| `net` | address classes: `loopback`, `private`, `link-local`, `cgnat`, `multicast`, `reserved`, `public` |
| `except_actions` | these action names are not affected; `"actions": ["gvnix.serve.delete"]` as a rule of its own stops the page of `gvnix serve` from deleting files |
| `except_uid` | these users are not affected |

Everything not denied is allowed: the default, with no policy file, is that gvnix behaves like the
commands it replaces.

## 3. What it does

As `alice`:

```
$ gvnix ps -e; echo "exit $?"
ps: permission denied by policy /etc/gvnix/policies/50-site.policy.json: ps.read
exit 126

$ gvnix rm /srv/backups/db.dump; echo "exit $?"
rm: permission denied by policy /etc/gvnix/policies/50-site.policy.json: rm.delete on /srv/backups/db.dump
exit 126

$ gvnix find /tmp -maxdepth 0 -exec ls -d {} +; echo "exit $?"
find: permission denied by policy /etc/gvnix/policies/50-site.policy.json: gvnix.exec on /bin/ls, /bin/busybox
exit 1

$ gvnix curl -sS -m 3 http://169.254.169.254/; echo "exit $?"
curl: (7) connection refused by policy: http 169.254.169.254 (169.254.169.254:80, link-local): permission denied by policy /etc/gvnix/policies/50-site.policy.json: net.connect on http 169.254.169.254 (169.254.169.254:80, link-local)
exit 7

$ gvnix ls -l /etc/hostname; echo "exit $?"
-rw-r--r-- 1 root root 4 Dec 21 09:12 /etc/hostname
exit 0
```

Notes:

- The process rule applies to `alice`; root (`except_uid: [0]`) still runs `ps -e` normally.
- The delete rule has no `except_uid`, so it protects backups even from root's slips:
  `sudo gvnix rm -r /srv/backups` exits 126 and the files stay.
- `/bin/ls` on Alpine is a link to `/bin/busybox`; the exec rule checks where the link leads, so
  renaming or linking a program does not get around it.
- The network rule is checked on the **resolved address**, so a DNS name that points at the
  metadata service is refused too. curl's exit code 7 is its usual "could not connect".
- Commands that do something else run normally.

## 4. The audit log

```
$ ls -l /var/log/gvnix
-rw-------    1 root     root           489 Dec 21 09:12 audit-0.jsonl
-rw-------    1 alice    alice         2840 Dec 21 09:12 audit-1001.jsonl
```

One JSON line per decision: the command (secrets shown as `***`), its actions and resources, user,
process, time, and the decision. It is rows, so gvnix queries it:

```
$ gvnix from jsonl /var/log/gvnix/audit-1001.jsonl --sql "SELECT decision, command, reason WHERE decision = 'deny'" --emit jsonl
{"decision":"deny","command":"ps -e","reason":"permission denied by policy /etc/gvnix/policies/50-site.policy.json: ps.read"}
{"decision":"deny","command":"rm /srv/backups/db.dump","reason":"permission denied by policy /etc/gvnix/policies/50-site.policy.json: rm.delete on /srv/backups/db.dump"}
{"decision":"deny","command":"ls -d /tmp","reason":"permission denied by policy /etc/gvnix/policies/50-site.policy.json: gvnix.exec on /bin/ls, /bin/busybox"}
{"decision":"deny","command":"curl net.connect","reason":"permission denied by policy /etc/gvnix/policies/50-site.policy.json: net.connect on http 169.254.169.254 (169.254.169.254:80, link-local)"}

$ gvnix from jsonl /var/log/gvnix/audit-1001.jsonl --sql "SELECT decision, count(*) AS n GROUP BY decision"
{"decision":"deny","n":4}
{"decision":"allow","n":6}
```

A whole line looks like this:

```json
{"actions":[{"class":"Net","name":"net.connect","resources":[{"net":{"addr":"169.254.169.254","class":"link-local","host":"169.254.169.254","port":80,"scheme":"http","via_proxy":false}}]}],"command":"curl net.connect","decision":"deny","pid":24,"ppid":1,"principal":"anonymous","reason":"permission denied by policy …","ts_ms":1797844344312,"uid":1001}
```

To ship it: `tail -F` it into a port ([guide 13](13-ports.md)), or let your log agent collect
`/var/log/gvnix/*.jsonl`.

## 5. A policy file that could be changed is not trusted

```
$ chmod 666 /etc/gvnix/policies/50-site.policy.json
$ gvnix ls /tmp; echo "exit $?"           # as alice
ls: policy /etc/gvnix/policies/50-site.policy.json: writable by group or others (mode 666); refusing to trust it
exit 126
```

Every command stops until the file is fixed: a policy anyone could edit is no policy. A typo
stops everything too, rather than being skipped:

```
$ echo '{ "version": 1, "deny": [ { "clas": "delete" } ] }' > /etc/gvnix/policies/60-typo.policy.json
$ gvnix ls /tmp; echo "exit $?"
ls: policy /etc/gvnix/policies/60-typo.policy.json: unknown field `clas`, expected one of `applets`, `actions`, `class`, `paths`, `net`, `except_uid` at line 1 column 34
exit 126
```

Try a new rule with `GVNIX_RESTRICT_POLICY` (below) before installing it.

## 6. Your own rules: users and single commands

Policies can only **add** restrictions. Nothing a user writes can lift a system rule.

**Per user**: `~/.gvnix/policies/*.policy.json` (mode 600). A guard against your own mistakes:

```
$ cat ~/.gvnix/policies/me.policy.json
{"version":1,"deny":[{"class":"delete","paths":["/home/alice/keep/**"]}]}
$ gvnix rm ~/keep/a; echo "exit $?"
rm: permission denied by policy /home/alice/.gvnix/policies/me.policy.json: rm.delete on /home/alice/keep/a
exit 126
```

**Per command or service**: the environment variable `GVNIX_RESTRICT_POLICY` holds a policy as
JSON. A health check that may only reach the local machine:

```sh
GVNIX_RESTRICT_POLICY='{"version":1,"deny":[{"net":["private","link-local","cgnat","public"]}]}' \
  gvnix curl -fsS http://localhost:8080/health
```

The [Alpine health-check guide](18-health-checks-on-alpine.md) and the
[gvnix image guide](19-gvnix-image-for-apps.md) use both forms in a Dockerfile.

## 7. Where this is a boundary, and where it is not

A policy rules what **gvnix commands** do. Anything else on the machine (busybox, Python, a
compiled program) does not ask gvnix, so it is a real boundary only where gvnix is the only way
to act:

- **A container whose only binary is gvnix** ([guide 19](19-gvnix-image-for-apps.md)): no
  interpreters, data volumes mounted `noexec`, and an `exec` rule that denies everything but your
  app. There, "cannot delete under `/data/backups`" holds.
- **A normal server**: policies are guard rails and an audit trail for people and scripts that use
  gvnix. They stop a mistyped `rm -r` and record who did what; they do not stop someone who calls
  `/bin/rm` instead.

## 8. Cheat sheet

| You want | Rule |
|---|---|
| no deletes under a tree | `{ "class": "delete", "paths": ["/srv/backups/**"] }` |
| process tools for root only | `{ "applets": ["ps","pgrep","pkill","kill"], "except_uid": [0] }` |
| no cloud metadata, no LAN | `{ "net": ["link-local", "private"] }` |
| only the local machine | `{ "net": ["private","link-local","cgnat","public"] }` |
| no other programs (gvnix commands and `gvnix run` pipelines still work; `find -exec` and `gvnix sh` cannot start programs) | `{ "class": "exec", "paths": ["/**"], "except_uid": [0] }` |
| no stored secrets except for deploy | `{ "actions": ["*.secret"], "except_uid": [1001] }` |
| a record of everything | `"audit": { "file": "/var/log/gvnix/audit-{uid}.jsonl" }` |
| one command only | `GVNIX_RESTRICT_POLICY='{…}' gvnix …` |

## What it does not do (yet)

- **Use `class` for path rules on walks.** In 0.1.0, a rule written with `actions` or `applets`
  together with `paths` is checked on the paths you name (`rm /srv/backups/x` is refused), but not
  on paths found while walking a tree (`rm -r /srv` or `find /srv -delete` would still delete
  under `/srv/backups`). The `class` form shown above is checked on both. With 0.1.0, write path
  rules with `class`; 0.1.1 fixes this, and then both forms are checked everywhere.
- `net` rules use address classes only; ranges (`10.1.0.0/16`) and host names come later.
- No `allow` lists: rules deny, everything else is allowed.
- A `/proc` read rule also stops `free`, `uptime` and the like, with their own messages
  (`free: Unable to create meminfo structure`), not gvnix's.
- Full list: [LIMITATIONS.md](../LIMITATIONS.md) §10.
