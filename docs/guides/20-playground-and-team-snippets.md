# 20. The playground: your team's runbook commands as forms in a browser

> gvnix 0.1.0 · [all guides](README.md) · how to start it and keep it safe:
> [docs/PLAYGROUND.md](../PLAYGROUND.md) · snippet runs below on the
> [demo tree](README.md#follow-along)

`gvnix serve` opens a page with ready-made, **read-only** tasks: biggest files, programs using
the most memory, free space, listening ports, recent changes. Pick one, fill in a small form, and
the answer comes back as a table you can sort, filter and download (Excel, CSV, TSV, JSON, Markdown,
a web page).

![The playground page](../img/playground.png)

```sh
gvnix serve --open                                  # Linux, WSL or macOS
ssh -t -L 8090:127.0.0.1:8090 you@server gvnix serve # a server, through SSH; open the printed address
```

Each task is a **snippet**: one gvnix command line with `{placeholders}` and a form for them.
More than a hundred come built in, also for log files, projects and code, and security checks. This guide is
about writing your own, so the commands your team runs by hand from a wiki page become forms that anyone on call can run without typing them.

## 1. A snippet

`~/.gvnix/snippets/big-logs.snippet.yml`:

```yaml
version: 1
id: team.big-logs
title: Log files over a size
category: files
help: Log files under a folder that are bigger than a size, biggest first.
command: find {path} -type f -name '*.log' --sql "WHERE size > {min} ORDER BY size DESC" --select path,size,mtime
params:
  - name: path
    label: Folder
    type: path
    default: "~/project/logs"
  - name: min
    label: Bigger than
    type: size
    default: 100K
output: rows
```

`~/.gvnix/snippets/errors-by-day.snippet.yml`:

```yaml
version: 1
id: team.errors-by-day
title: Errors per day in a log
category: text
help: Counts ERROR lines per day.
command: grep ERROR {file} --sql "SELECT substr(line, 1, 10) AS day, count(*) AS errors GROUP BY day ORDER BY day"
params:
  - name: file
    label: Log file
    type: path
    default: "~/project/logs/app.log"
output: rows
```

The page shows them in its tree under *Files & folders* and *Text processing* (the categories
are `disk`, `files`, `processes`, `changes`, `text`, `locate`, `network`, `logs`, `code`, `security`, `system`, `other`). In the page,
**Save as my snippet** keeps a command you edited there, and **Save as a file** then writes it as such a file.
Snippets from files are marked "from a file": the page does not change them.

A parameter of `type: snapshot` is a list of the snapshots saved for the same command:

```yaml
command: du {path} --diff={since} --sql "WHERE field = 'size' ORDER BY delta DESC" --select path,delta,size
params:
  - {name: path, label: Folder, type: path, default: "~/project"}
  - {name: since, label: Compare with, type: snapshot, required: true}
```

## 2. Check them, and run each with its defaults

```
$ gvnix serve --check
…
OK user:team.big-logs: find /home/you/project/logs -type f -name *.log --sql "WHERE size > 100K ORDER BY size DESC" --select path,size,mtime
OK user:team.errors-by-day: grep ERROR /home/you/project/logs/app.log --sql "SELECT substr(line, 1, 10) AS day, count(*) AS errors GROUP BY day ORDER BY day"

$ gvnix serve --check --run | grep team
OK user:team.big-logs: code 0 rows 1 1 ms
OK user:team.errors-by-day: code 0 rows 10 1 ms
```

Put `gvnix serve --check --run` in the CI of the repository that holds your team's snippets: a
renamed field or a typo fails the build, not the on-call engineer.

## 3. What a snippet cannot do

The playground runs only commands that read. A snippet that would change something is refused
when it loads:

```yaml
command: rm -r {path}
```
```
PROBLEM /home/you/.gvnix/snippets/cleanup.snippet.yml: team.cleanup: rm changes things (an Effect applet): the playground runs read-only commands
```

And a snippet is one command, not a shell line, so a form value can never become a second command:

```yaml
command: grep {word} ~/project/logs/app.log | wc -l
```
```
PROBLEM /home/you/.gvnix/snippets/inject.snippet.yml: command: '|': one command only (no pipes, ;, &, redirections or $…); quote it if it is text
```

The values are typed. A `path` or `text` value is always one whole word. Inside an SQL condition
only typed values go in: `int`, `size` (`100K`), `duration` (`30d`), `choice`, or `{name:sql}`,
which is quoted as an SQL string. Whatever someone types in the form, the command keeps its shape.

## 4. Sharing them

- **One machine, several people:** put the files in each user's `~/.gvnix/snippets/`, or in the
  service account's home and run `gvnix serve --require-password` as that account (everyone
  signs in, even on the machine itself).
- **A team:** keep them in a Git repository, check them in CI (above), and let a configuration tool
  copy them to `~/.gvnix/snippets/` on the servers. People reach each server's page through SSH
  (`ssh -t -L 8090:127.0.0.1:8090 …`): nothing new listens on the network.
- **A lab or a closed network:** `gvnix serve --set-password`, then `--address 0.0.0.0:8090`
  (HTTPS with a certificate gvnix makes, or yours): [PLAYGROUND.md](../PLAYGROUND.md).

## What it does not do (yet)

- Read-only commands only; writes come with per-user grants after 0.1.
- One command per snippet; pipelines (`script:`) come after 0.1.
- Categories are a fixed list; the snippet's `id` (`team.…`) is yours to choose.
- One server per machine page; a console for many hosts is a later design.
- Full list: [LIMITATIONS.md](../LIMITATIONS.md) §12.
