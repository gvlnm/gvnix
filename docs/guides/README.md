# gvnix guides

Short, practical guides for people who live in a terminal: sysadmins, DevOps and SRE engineers,
developers. Each one starts with the GNU command you already know, then shows what the same
command can do with rows, SQL, snapshots, ports and policies. Every output in them is copied from
a real run of gvnix (0.1.0, or the version the guide names).

## Start here

| # | Guide | For |
|---|---|---|
| 01 | [What gvnix is, in five minutes](01-introduction.md) | everyone |
| 02 | [Why another coreutils, and what is extra](02-why-and-what-is-extra.md) | the sceptical |
| 03 | [What it changes for sysadmins, DevOps and developers](03-for-sysadmins-devops-developers.md) | deciding where it fits |

## Everyday commands, plain and advanced

| # | Guide | In one line |
|---|---|---|
| 04 | [`ls`](04-ls.md) | GNU `ls`, then the biggest files, space per type and changes with `--sql` |
| 05 | [`find`](05-find.md) | `find` you know, with SQL conditions, rows and safe `-exec` |
| 06 | [`du` and `df`](06-du-and-df.md) | where the space went, which disk fills up, a disk alarm |
| 07 | [`rm`](07-rm.md) | dry runs, a record of what was deleted, a policy against slips |
| 08 | [`ps`](08-ps.md) | processes as rows: memory per program, oldest, by user |
| 09 | [`pgrep` and `pkill`](09-pgrep-pkill.md) | find and signal processes, see who would be hit first |
| 10 | [`locate` and `updatedb`](10-locate-updatedb.md) | fast file search, per-user databases, what appeared this week |
| 11 | [Snapshots](11-snapshots.md) | "what changed since Monday?" for files, hashes, processes, ports |
| 12 | [`grep`, `sed`, `sort`, `uniq`](12-text-pipelines.md) | classic pipelines, and when SQL is shorter |

## Features

| # | Guide | In one line |
|---|---|---|
| 13 | [Ports](13-ports.md) | any command's rows to a file, S3, MQTT, NATS or Telegram |
| 14 | [Triage](14-triage.md) | one pass, rows sorted into destinations by SQL conditions |
| 15 | [Secrets](15-secrets.md) | commands name secrets, never contain them |
| 16 | [Policies](16-policies.md) | what commands may do, and an audit log of what they did |
| 17 | [curl and the network](17-curl-and-network-policy.md) | JSON APIs as rows, no SSRF to the metadata service |
| 18 | [Health checks on Alpine](18-health-checks-on-alpine.md) | `retry` watchers that publish to NATS, a curl that stays inside |
| 19 | [Your app on the gvnix image](19-gvnix-image-for-apps.md) | FROM scratch, still debuggable, one policy for everything |
| 20 | [The playground and team snippets](20-playground-and-team-snippets.md) | runbook commands as forms in a browser |
| 21 | [Wait for a build, a deployment or a migration](21-wait-for-a-job.md) | `retry` that knows "not yet" from "failed for good" |
| 22 | [Packages](22-packages.md) | more commands and data, signed; make your own |

Complete, tested example folders (Dockerfile, compose file, policy, start script):
[examples/alpine-health](examples/alpine-health/) and
[examples/gvnix-image-app](examples/gvnix-image-app/).
Check scripts for GitHub builds and Kubernetes, to copy:
[examples/wait-for-a-job](examples/wait-for-a-job/).

## Follow along

The command guides (04 to 12) use the same small tree, `project/`: sources, build output, a
2 GB sparse database dump, images, and a log of 2000 lines with fixed dates. Make it and your
output matches the guides'.

**1. Get gvnix**, one of:

```sh
# Linux x86-64 (arm64: gvnix-0.1.8-linux-arm64; macOS: gvnix-0.1.8-macos-universal)
curl -LO https://github.com/gvlnm/gvnix/releases/download/v0.1.8/gvnix-0.1.8-linux-x86_64.tar.gz
tar xzf gvnix-0.1.8-linux-x86_64.tar.gz && export PATH="$PWD/gvnix-0.1.8-linux-x86_64:$PATH"

# or no install: the container image, with the current directory mounted
alias gvnix='docker run --rm -i --user "$(id -u):$(id -g)" -v "$PWD:/w" -w /w docker.io/gssmahadevan/gvnix gvnix'
```

**2. Make the tree** (only gvnix commands inside, so it runs anywhere gvnix does):

```sh
curl -LO https://raw.githubusercontent.com/gvlnm/gvnix/main/docs/guides/demo/make-demo-tree.sh
sh make-demo-tree.sh          # or: gvnix sh make-demo-tree.sh
```

The guides run from the directory that holds `project/`.

The guides ran in containers with `TZ=UTC` and the home directory `/home/you`; file owners show as
`app` or `you`, the container's user. Your user name, host name, dates of new files and process
IDs will differ; sizes, counts and log lines will not.

## Conventions

- The guides write `gvnix ls`, `gvnix find`, … so they work without links.
  `gvnix install-links --prefixed DIR` makes `gv-ls`, `gv-find`, … links next to your GNU tools;
  `--plain DIR` makes `ls`, `find`, … for a directory you put first in `PATH`.
- Each guide ends with **What it does not do (yet)**: the limits that matter for that topic. The
  full list is [LIMITATIONS.md](../LIMITATIONS.md).
- Every command has commented examples built in: `gvnix ls --examples`.
