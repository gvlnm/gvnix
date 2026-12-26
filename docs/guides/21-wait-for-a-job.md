# 21. Wait for a build, a deployment or a migration: `retry` that knows "not yet" from "failed"

> gvnix 0.1.2 · [all guides](README.md) · the scripts are in
> [examples/wait-for-a-job](examples/wait-for-a-job/)

Release scripts are full of loops like this one:

```sh
until ./check-build; do sleep 10; done
```

It has two bugs that cost real time. When the build **fails**, the loop goes on asking for ever,
because "failed" and "still running" look the same to it. And when it stops, nothing says how long
it took or what the last answer was.

A wait has three ends, and `gvnix retry` gives each its own exit status:

| What happened | Exit status |
|---|---|
| It worked | 0 |
| It failed for good; asking again is useless | the check's own status |
| Still running when the time ran out | 124 |

Every example below is run by gvnix's tests, and its output compared with what you see here.

## 1. A check that says "not yet"

All you need is a command that looks once and answers with its exit status. For this guide there
is one to practise with, `pretend-job NAME N RESULT`: a job that is still running the first N times
you ask.

```console
$ cd examples/wait-for-a-job
$ ./pretend-job build 1 ok; echo "exit $?"
build: running, step 1 of 1
exit 3
$ ./pretend-job build 1 ok; echo "exit $?"
build: done
exit 0
```

3 is its "still running". Any number will do, as long as it means only that.

## 2. The three ends

`--retry-on 3` says: only 3 is worth asking again. `-v` shows the progress.

```console
$ gvnix retry -v --retry-on 3 --min-sleep 0.2s -- ./pretend-job build 2 ok; echo "exit $?"
retry: attempt 1 failed (exit 3), next in 200ms
retry: attempt 2 failed (exit 3), next in 200ms
retry: attempt 3 succeeded
exit 0
```

A migration that breaks ends the wait at once, with its own message and status:

```console
$ gvnix retry -v --retry-on 3 --min-sleep 0.2s -- ./pretend-job migration 1 failed; echo "exit $?"
retry: attempt 1 failed (exit 3), next in 200ms
migration: step 1 failed: disk full
retry: attempt 2 failed (exit 2)
exit 2
```

And a deployment that never gets there ends with the time you allow it:

```console
$ gvnix retry --retry-on 3 --min-sleep 0.2s --max-time 1s -- ./pretend-job deploy 99 ok; echo "exit $?"
exit 124
```

So a release script can act on each. This one is complete:

```sh
gvnix retry --retry-on 3 --min-sleep 10s --max-time 30m -- ./check-build
case $? in
0)   ./deploy ;;
124) echo "the build is still running after 30 minutes" >&2; exit 1 ;;
*)   echo "the build failed" >&2; exit 1 ;;
esac
```

Is it easier to name the final answers? `--stop-on 2` ends the wait on 2 and asks again after any
other failure. That suits a check that also fails when the network does.

## 3. Ask less often as time goes by

A build that is not ready after a minute will not be ready a second later. `--plan` shows when each
attempt would start, and runs nothing:

```console
$ gvnix retry --plan --policy exponential --min-sleep 5s --max-sleep 1m --tries 6 -- ./check-build
attempt 1: at once
attempt 2: after 5s
attempt 3: after 10s
attempt 4: after 20s
attempt 5: after 40s
attempt 6: after 1m
```

`--attempt-timeout 20s` stops a check that hangs and asks again: it gave no answer.

## 4. Keep the answers

`--capture` puts what each attempt wrote in its row, and `--emit jsonl` writes the rows. Times are
nanoseconds since 1970:

```console
$ gvnix retry --retry-on 3 --min-sleep 0.2s --capture --emit jsonl -- ./pretend-job migration 1 failed
{"attempt":1,"started":1798194437399218325,"elapsed_ms":1,"slept_ms":0,"status":3,"ok":false,"state":"starting","changed":false,"error":null,"ended":1798194437400667534,"stdout":"migration: running, step 1 of 1\n","stderr":"","truncated":false}
{"attempt":2,"started":1798194437601331858,"elapsed_ms":3,"slept_ms":200,"status":2,"ok":false,"state":"failed","changed":true,"error":null,"ended":1798194437605060906,"stdout":"","stderr":"migration: step 1 failed: disk full\n","truncated":false}
```

Usually only the end matters. SQL keeps that row, and a port sends it somewhere: a file here,
[MQTT, NATS or S3](13-ports.md) just as well.

```console
$ gvnix retry --retry-on 3 --min-sleep 0.2s --capture --emit jsonl --sql "SELECT state, status, stderr WHERE state <> 'starting'" --port out=result.jsonl -- ./pretend-job migration 2 failed
$ cat result.jsonl
{"state":"failed","status":2,"stderr":"migration: step 2 failed: disk full\n"}
```

Only the last 64 KiB of each stream are kept (`--capture-max`). What a job prints can hold passwords
and tokens: think of that before you send it anywhere.

## 5. Real jobs

Three small scripts turn the usual tools into such a check. They answer 0 (worked), 2 (failed),
3 (not yet) and 4 (no answer: network, sign-in, a wrong name). Copy and change them.

**A GitHub Actions build**, with [`check-github-run`](examples/wait-for-a-job/check-github-run) and
GitHub's `gh`:

<!-- answers: in_progress | in_progress | completed failure -->
```console
$ gvnix retry --retry-on 3 --min-sleep 0.2s --capture --emit jsonl --select attempt,state,stdout -- ./check-github-run 4711 example/shop; echo "exit $?"
{"attempt":1,"state":"starting","stdout":"run 4711: in_progress\n"}
{"attempt":2,"state":"starting","stdout":"run 4711: in_progress\n"}
{"attempt":3,"state":"failed","stdout":"run 4711: completed failure\n"}
exit 2
```

**A Kubernetes deployment**, with [`check-rollout`](examples/wait-for-a-job/check-rollout). Here an
unreachable API server is worth another try too, so 4 is in the list:

<!-- answers: Waiting for deployment "web" rollout to finish: 1 of 2 updated replicas are available... | !Unable to connect to the server: dial tcp: i/o timeout | deployment "web" successfully rolled out -->
```console
$ gvnix retry --retry-on 3,4 --min-sleep 0.2s --max-time 10m --capture --emit jsonl --select attempt,state,stdout -- ./check-rollout web; echo "exit $?"
{"attempt":1,"state":"starting","stdout":"Waiting for deployment \"web\" rollout to finish: 1 of 2 updated replicas are available...\n"}
{"attempt":2,"state":"starting","stdout":"Unable to connect to the server: dial tcp: i/o timeout\n"}
{"attempt":3,"state":"healthy","stdout":"deployment \"web\" successfully rolled out\n"}
exit 0
```

**A database migration that runs as a Kubernetes Job**, with
[`check-k8s-job`](examples/wait-for-a-job/check-k8s-job). `kubectl wait
--for=condition=complete` sleeps through a failure. This does not:

<!-- answers: | Failed -->
```console
$ gvnix retry --retry-on 3,4 --min-sleep 0.2s --max-time 15m -v -- ./check-k8s-job migrate-42; echo "exit $?"
retry: attempt 1 failed (exit 3), next in 200ms
retry: attempt 2 failed (exit 2)
exit 2
```

In real use write `--min-sleep 10s`. With 4 in the list a mistyped name of a job is asked for until
the time is up, so give `--max-time` as well. In these three examples the answers of `gh` and
`kubectl` come from [stand-ins](examples/wait-for-a-job/stand-ins/); `check-github-run` was also
tried on real builds, the two Kubernetes scripts not yet on a real cluster.

## What it does not do (yet)

- A condition on the command's *output* (`--until SQL`): for now the check's exit status decides.
- Running steps in parallel or in an order, as a CI system or a workflow engine does. This is one
  wait, made reliable.
- For a service that should stay up, use `--every`: [guide 18](18-health-checks-on-alpine.md).
