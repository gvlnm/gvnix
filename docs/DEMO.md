# gvnix in action

Short recordings of gvnix 0.1.0, each a real run: typed commands and their unedited output,
in the Docker image, on a demo copy of this repository (sources, build objects and images).

## Same output as GNU, until you ask for more

`gvnix ls -l` prints what GNU `ls -l` prints. Add `--sql` and the same listing is filtered and
sorted.

```sh
gvnix ls -l ubox-demo/docs --sql "WHERE size > 10K ORDER BY size DESC"
```

![ls -l, then ls -l --sql](demo/01-sql-order.gif)

## Space by file type

`GROUP BY` on a directory tree, with sizes in MB.

```sh
gvnix find ubox-demo -type f --sql "SELECT ext(name) AS ext, count(*) AS files, round(sum(size) * 1.0 / 1M, 1) AS mb GROUP BY ext(name) ORDER BY sum(size) DESC LIMIT 8"
```

![space per file extension](demo/03-space-by-type.gif)

## What changed since Monday?

Take a snapshot, work, then ask for the difference.

```sh
gvnix find notes -type f --snapshot monday
gvnix find notes -type f --diff monday
```

![a snapshot, three changes, then the diff](demo/04-changed-since-monday.gif)

## Rows, not text

The same rows as JSON lines or CSV, for scripts.

```sh
gvnix find ubox-demo/docs -maxdepth 1 -type f --emit jsonl --select path,size
gvnix find ubox-demo/docs -maxdepth 1 -type f --emit csv --select path,size
```

![JSON lines, then CSV](demo/05-rows-not-text.gif)

## Processes

```sh
gvnix ps -e --sql "ORDER BY rss DESC" --select pid,comm,rss
```

![processes by memory](demo/06-processes.gif)

## Examples for every command

Every command has commented examples: `--examples`, or `--examples=WORD` for the ones that
match.

```sh
gvnix grep --examples
```

![grep --examples](demo/07-examples.gif)

Prefer a browser? See [the playground page](PLAYGROUND.md).
