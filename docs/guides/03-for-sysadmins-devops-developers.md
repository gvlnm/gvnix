# 03. What it changes for sysadmins, DevOps and developers

> gvnix 0.1.0 · [all guides](README.md) · each recipe links to the guide where it is run for real

The same binary, three jobs. Here is what each one does differently with it.

## Sysadmins: answers, not output to read

**"What is eating the disk?"**: by type, by directory, and what grew since yesterday
([06](06-du-and-df.md), [11](11-snapshots.md)):

```sh
gvnix find /var -xdev -type f --sql "SELECT ext(path) AS type, round(sum(size) * 1.0 / 1G, 1) AS gb GROUP BY type ORDER BY gb DESC LIMIT 10"
gvnix du -s /var/log/* --snapshot logs                                     # yesterday
gvnix du -s /var/log/* --diff logs --sql "WHERE field = 'size' ORDER BY delta DESC LIMIT 5"
```

**"Which programs use the memory, and since when?"** ([08](08-ps.md)):

```sh
gvnix ps -e --sql "SELECT comm, count(*) AS n, round(sum(rss) * 1.0 / 1M) AS mb GROUP BY comm ORDER BY mb DESC LIMIT 10"
```

**"What changed in /etc, and which new port is listening?"** ([11](11-snapshots.md)):

```sh
sudo gvnix find /etc -xdev --diff s:etc --diff-ignore atime,ctime --fail-on-change
sudo gvnix ss -tln --diff s:listeners --sql "WHERE change = 'added'"
```

**Guard rails** ([07](07-rm.md), [16](16-policies.md)): a root-owned policy that refuses deletes under
`/srv/backups` even for root's mistyped `rm -r`, keeps `ps`/`kill` for root, and writes one JSON line
per decision to an audit log you can query with the same `--sql`.

## DevOps and SRE: events instead of scrapers

**Health that reports** ([18](18-health-checks-on-alpine.md)): `gvnix retry --every 10s` as a watcher
with Kubernetes-style thresholds, one row per **state change**, the latest state per host in a NATS
key-value bucket, unhealthy rows to a JetStream alarm stream, and a heartbeat so silence becomes
"unknown".

**Any command as a check, anything as a sink** ([13](13-ports.md), [14](14-triage.md)):

```sh
gvnix df --sql "SELECT hostname() AS host, target, use_pct WHERE use_pct > 90" \
  --port 'out=nats://nats.example.net/alarms.{host}.disk?js=true&cred=nats'
gvnix find /data/exports -mmin -60 --emit jsonl --port 'out=s3://reports/exports/latest.jsonl?cred=s3'
```

**Images** ([19](19-gvnix-image-for-apps.md)): put your static binary on the FROM-scratch gvnix
image: 35 MB with a shell, `ps`, `ss`, `curl` for `kubectl exec`, an exec-form `HEALTHCHECK`, and a
policy that makes "no downloads, no metadata credentials, no new programs" true for everything
that can run there besides your app.

**Secrets** ([15](15-secrets.md)): `GVNIX_CRED_NATS__PASSWORD` from your secret store into the
container; commands say `cred=nats`; a password in a command line is refused before it reaches
`ps` or a CI log.

**SSRF** ([17](17-curl-and-network-policy.md)): `{ "net": ["link-local"] }` and no gvnix command
reaches `169.254.169.254`, however the address is spelled or whatever name or redirect leads there.

## Developers: the data is already structured

**Repository questions** ([05](05-find.md), [12](12-text-pipelines.md)):

```sh
gvnix grep -rn TODO src --sql "SELECT dirname(file) AS dir, count(*) AS todos GROUP BY dir ORDER BY todos DESC"
gvnix find . -name '*.rs' -newermt '7 days ago' --select path,size --emit csv > changed.csv
```

**Logs to rows once, then queries** ([12](12-text-pipelines.md)): turn a text log into JSON lines
with one `--sql`, then ask anything with `gvnix from jsonl`; if your app already logs JSON, skip
the first step.

**Build checks in CI** ([11](11-snapshots.md)): `gvnix sha256sum dist/* --snapshot release` on one
build, `--diff release --fail-on-change` on the next: reproducibility in two lines.

**Scripts that do not parse**: `--emit jsonl` and named fields instead of `awk '{print $5}'`;
`gvnix help ps --schema` lists the fields and their types; a misspelled field is an error that lists
the right names, not an empty column.

**A page for the team** ([20](20-playground-and-team-snippets.md)): the runbook commands as
read-only snippets in `gvnix serve`, checked in CI with `gvnix serve --check --run`.

## Pick your first guide

| If you … | start with |
|---|---|
| clean up disks | [06 du and df](06-du-and-df.md), [04 ls](04-ls.md) |
| chase processes | [08 ps](08-ps.md), [09 pgrep and pkill](09-pgrep-pkill.md) |
| investigate changes | [11 snapshots](11-snapshots.md) |
| build images | [19 the gvnix image](19-gvnix-image-for-apps.md), [18 Alpine](18-health-checks-on-alpine.md) |
| wire up alerts | [13 ports](13-ports.md), [14 triage](14-triage.md) |
| harden | [16 policies](16-policies.md), [17 curl](17-curl-and-network-policy.md), [15 secrets](15-secrets.md) |
