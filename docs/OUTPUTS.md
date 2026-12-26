# Many outputs from one command: ports instead of stdout + stderr

A Unix program has one input and two outputs: stdin in, data to stdout, everything else
(errors, warnings, progress) to stderr. That is enough while a job has one kind of result.
It stops being enough when one pass should produce several: the errors of a log in one
file, the warnings in another and the rest on; the files a `find` could not read apart from
the ones it found; an alarm when a health check turns red. Then the shell has to build the
split out of extra processes, extra passes and text matching.

In gvnix every command has **named outputs (ports)** besides stdout and stderr, and a row
goes to a port by a condition on its fields:

```
                    ┌──────────────► Err   (err.txt)      line LIKE 'ERROR%'
stdin ─► command ───┼──────────────► Warn  (warn.txt)     line LIKE 'WARN%'
                    ├──────────────► stdout / the next command   (no rule matched)
                    └── error records ► Perm (perm.jsonl)  errno = 'EACCES'   (others: stderr)
```

`--out_<P>=COND` sends the rows for which `COND` holds to port `P`; the first rule that holds
takes the row, and the rows no rule took go on to stdout (or to the next command of a
pipeline). `--err_<P>=COND` does the same with error records. `--port P=URI` says where a
port writes: a file, an inherited descriptor (`fd:3`), `null:`, or a profile (`@mqtt/alarms`,
`@s3/…`). Every command has these options; `triage` is the command that does nothing else
(it passes its input through, so the routing can sit anywhere in a pipeline). The reference
is [applets/USAGE.md §5–§6](../applets/USAGE.md#5-routing---out_-and---err_); this page is
the why.

## 1. One stream, three files

The job: a log arrives on a pipe (`journalctl -f`, `kubectl logs`, a socket); errors to one
file, warnings to another, the rest on.

**With the shell.** A pipe can be read once, so `grep ERROR app.log > err.txt; grep WARN
app.log > warn.txt; …` (one pass per output) is out. The one-pass form copies the stream to
every branch:

```sh
producer | tee >(grep '^ERROR' > err.txt) >(grep '^WARN' > warn.txt) \
         | grep -v -e '^ERROR' -e '^WARN' > rest.txt
```

It works, in bash (not in `sh`), with four processes besides the producer, each reading every
line. The last `grep` has to be the negation of all the others, kept in step by hand: add a
`FATAL` branch and forget the `-v`, and FATAL lines land in two files. Bash does not wait for
`>(…)` processes: when the command returns, `err.txt` may still be incomplete (in our test
the files were read after a `sleep 0.2`), and their exit statuses are not part of the
command's status.

**With gvnix:**

```sh
producer | gvnix triage --out_Err="line LIKE 'ERROR%'" --port Err=err.txt \
                        --out_Warn="line LIKE 'WARN%'" --port Warn=warn.txt > rest.txt
```

One process, one pass, each line tested once. "The rest" is whatever no rule took: no
negation to keep in step, and a line goes to exactly one place (`--out_X+=` copies instead,
as `tee` does). When the command returns, every port is written and closed, and its status
is the command's. Measured on the same five lines, both put `ERROR db down` and `ERROR db
down again` in `err.txt`, `WARN slow disk` in `warn.txt`, and `INFO start` and `INFO retry
ERROR count=0` in `rest.txt`.

A rule whose port is not bound is refused before anything runs, so a typo cannot drop rows:

```
$ gvnix cat app.log --out_Err="line LIKE 'ERROR%'"
cat: --out_Err: no --port Err=URI binding (rows are never dropped silently)
$ echo $?
2
```

## 2. Conditions on fields, not on text

When the input has fields, the rules use them. The same split of a JSON log:

```sh
gvnix from jsonl app.jsonl --out_Err="level = 'ERROR'" --port Err=err.jsonl \
                           --out_Warn="level = 'WARN'" --port Warn=warn.jsonl \
                           --emit jsonl > rest.jsonl
```

```
err.jsonl   {"ts":"10:00:03","level":"ERROR","msg":"db down"}
            {"ts":"10:00:05","level":"ERROR","msg":"db down again"}
warn.jsonl  {"ts":"10:00:02","level":"WARN","msg":"slow disk"}
rest.jsonl  {"ts":"10:00:01","level":"INFO","msg":"start"}
            {"ts":"10:00:04","level":"INFO","msg":"retry"}
```

The shell's version is `jq` once per output, or a `jq` program with its own file handling.
gvnix's conditions are the same SQL expressions as `--sql` (`size > 1M AND mtime >= now() -
7d`, `name LIKE '%.log'`), on any command's rows: `ls`, `find`, `ps`, `ss`, `from csv`, `curl`.

## 3. Errors are records, not text

`stderr` is text, worded by each program and translated into the user's language. To keep
the files `find` could not read apart from its other errors, the shell matches that text:

```
$ /usr/bin/find etc -name '*.conf' 2>err.txt
etc/a/one.conf
$ cat err.txt
/usr/bin/find: ‘etc/locked’: Permission denied
```

`grep 'Permission denied' err.txt` works until the message changes, another `find` words it
differently, or `LANG` translates it.

In gvnix an error is a record with fields (`applet`, `path`, `errno`, `code`, `message`,
`lineno`), and `--err_<P>` routes it by them:

```
$ gvnix find etc -name '*.conf' --err_Perm="errno = 'EACCES'" --port 'Perm=file:perm.jsonl?format=jsonl'
etc/a/one.conf
$ cat perm.jsonl
{"applet":"find","path":"etc/locked","errno":"EACCES","code":13,"message":"‘etc/locked’: Permission denied","lineno":null}
```

The results stay on stdout, the permission errors go to their file, and any other error still
reaches stderr. The exit status is `find`'s (1 here, as GNU's).

## 4. In the middle of a pipeline

A port takes its rows out at the stage that routes them; the rest go on:

```
$ gvnix run "cat app.log | triage --out_Err=\"line LIKE 'ERROR%'\" --port Err=err.txt | wc -l"
3
$ cat err.txt
ERROR db down
ERROR db down again
```

In the shell, a branch in the middle of a pipeline is `tee >(…)`, with the same copy, wait
and status issues as in §1.

## 5. Ports beyond files: alarms

A port can be a profile: an MQTT topic, an S3 bucket (`gvnix ports`, USAGE §6). With
`retry` watching a service, the transitions to `unhealthy` become an alarm and nothing else
does:

```sh
gvnix retry --every 5s --fail-after 3 \
      --out_Down="state = 'unhealthy'" --port Down=@mqtt/alarms \
      'curl -fsS http://localhost/health'
```

The shell's version is a loop that remembers the last state in a variable and calls
`mosquitto_pub` when it changes.

## 6. Side by side

| Need | Shell | gvnix |
|---|---|---|
| split one stream several ways | `tee >(…) >(…)`, bash only, a process per branch, every branch reads everything | `--out_<P>=COND --port P=…` on any command, one pass |
| "everything else" | the negation of every other pattern, by hand | the rows no rule took |
| a row in two places | by accident (patterns overlap) | only when asked (`--out_X+=`) |
| finished when the command returns | not for `>(…)`, whose statuses are not counted | every port closed; one status |
| a rule writing nowhere | silently nothing | refused before the run (exit 2) |
| match on fields | `awk -F`, `jq` | the same SQL as `--sql` |
| errors by kind | `grep` on the message text (wording, language) | `--err_<P>="errno = 'EACCES'"` on error records |
| send to MQTT/NATS/S3 | another program per destination | a port profile (`@mqtt/…`, `@nats/…`, `@s3/…`) |

## 7. What it is not, and what comes later

- Not a message bus: the command writes its ports itself, in order, while it runs; a port
  that fails to write follows its `on_error` (`fail`, `drop`, or another port; USAGE §6).
- One stage routes its own rows; rows do not come back into the pipeline from a port.
- In 0.1 the first rule that holds takes the row (`--mode=first`). Every matching rule
  (`--mode=all`), jumps between rule sets (`--mode=goto`) and the fast matchers for many
  rules (`--matcher=radix|aho|regexset|hash`) come later (F8).
- No performance claim is made here: the routing has not been measured against `tee` and
  `grep` yet (docs/COMPARISON.md, full measurements in a later release).
