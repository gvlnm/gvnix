# gvnix usage: what every command can do

Every gvnix command behaves like its GNU counterpart: same options, same text, same exit
codes. On top of that, every command produces **rows with typed fields**, and a set of gvnix
options works on those rows the same way everywhere. This page explains those shared
options once. Each command's own page (`applets/<name>/USAGE.md`) lists its fields and
shows them in use.

```sh
gvnix ls -l                      # GNU ls -l, byte for byte
gvnix ls -l --sql "WHERE size > 1M ORDER BY size DESC LIMIT 5"
ls -l …                         # the same, when gvnix is installed as `ls` (a link)
```

Contents: [fields](#1-fields) · [--sql / --select](#2---sql-and---select) ·
[--emit](#3---emit-output-formats) · [--in, from, --schema](#4---in-from-and---schema-reading-formats) ·
[routing](#5-routing---out_-and---err_) · [ports](#6-ports-and-profiles) ·
[pipelines](#7-pipelines) · [explain and dry runs](#8-explain---dry-run---stats) ·
[gvnix sql](#9-gvnix-sql-generated-rows-and-random-values) · [option clashes](#10-when-a-gvnix-option-name-clashes) ·
[safety](#11-safety-rules)

---

## 1. Fields

`gvnix help <command> --schema [ARGS…]` lists a command's fields, their types, what they
cost, and which are computed with these arguments:

```sh
$ gvnix help ls --schema -l
coreutils.ls@1
  name   Path  Free  …  entry name as listed
  size   U64   Stat  …  size in bytes
  mtime  Time  Stat  …  modification time
  …
```

- Types: text (`Str`, `Path`), integers (`I64`, `U64`), `F64`, `Bool`, `Time` (UTC
  nanoseconds), `Dur` (nanoseconds), `Bytes` (file names that are not UTF-8 stay bytes).
- A field the arguments do not compute is **absent**. You never have to ask for it: when
  `--sql`, `--select`, a route or a `fmt:` template names a field, the command computes it
  (`ls --sql "WHERE size > 1M"` works without `-l`). This is *pushdown*.
- Text commands (`cat`, `head`, `tail`, `tr`, …) have the fields `line` and `lineno`.

## 2. `--sql` and `--select`

`--sql` takes a SQL fragment; the `FROM` is always the command's own output.

```sh
gvnix ls -l --sql "WHERE size > 1M"                       # filter (WHERE is optional: "size > 1M")
gvnix ls -l --sql "ORDER BY mtime DESC LIMIT 3"           # sort, limit
gvnix ls -R --sql "SELECT ext(name) AS ext, count(*) AS n, sum(size) AS bytes
                  WHERE kind = 'file' GROUP BY ext(name) ORDER BY bytes DESC"
gvnix cat app.log --sql "WHERE line LIKE '%ERROR%'"
gvnix ls -l --select name,size                            # projection shorthand
gvnix ls --sql "WHERE kind = 'file'" --select name,size   # both: --sql first, then --select
gvnix ls -l --sql @big                                    # a saved filter (below)
```

- **When the result keeps the command's fields** (a `WHERE`, `ORDER BY`, `LIMIT`), it is
  printed in the command's own format: `ls -l --sql "WHERE size > 1M"` is still `ls -l`
  text. A projection or aggregate prints its columns separated by tabs.
- `--sql` may repeat; each one runs on the previous result.
- Literals: sizes `1K` `10M` `2G` (powers of 1024; `1MB` is 1 000 000), durations `30s`
  `15m` `7d`, times as text (`mtime > '2026-01-01'`, `'2026-01-01T12:00:00Z'`), `now()`.
  Sizes are numbers: `size/1M` is whole MiB (integer `/` drops the fraction),
  `size/1.0/1M` keeps it; `(now() - mtime) / 1d` is an age in days.
- Unknown values: `IS NULL`, and `IS ABSENT` for "not computed".
- Patterns: `LIKE` (case-sensitive), `ILIKE`, `REGEXP` / `regexp_like(s, re, 'i')`, and
  **pattern expressions**:
  ```sh
  gvnix ls --sql "WHERE regexp_expr(name, '/\.log$/ or (not /^tmp/i and /2026/)')"
  ```
  Regexes between slashes (`/…/imsx`), combined with `not` `and` `or` (or `!` `&` `|`) and
  parentheses; each regex is compiled alone, so nothing backtracks.
- **The whole SQL reference: `gvnix help sql`** (clauses, operators, units, types, every
  function, examples; also [docs/SQL.md](../docs/SQL.md)).
- Functions: `gvnix help functions` (`lower`, `upper`, `length`, `substr`, `replace`,
  `trim`, `basename`, `dirname`, `ext`, `json_get`, `regexp_extract`, `coalesce`, `round`,
  `abs`, `within_last(t, 7d)`, `now()`, `hostname()`, `octal(mode)`, `has_mode(mode, 'u+s')`,
  `random()`, `random_int(lo, hi)`, the aggregates
  `count`, `sum`, `avg`, `min`, `max`).
- **Saved filters:** `--sql @name` reads `filters/name.sql` from `./.gvnix`, then
  `$GVNIX_HOME` (default `~/.gvnix`), then `/etc/gvnix`; `--sql @path/file.sql` reads a file.
- Mistakes are found before anything runs, with the column: `ls: --sql 'WHERE sise > 1':
  column 7: unknown field 'sise'` (exit 1).

## 3. `--emit`: output formats

```sh
gvnix ls -l --emit jsonl          # {"name":"a.txt","size":12,…} per line
gvnix ls -l --emit ljsonl         # JSONL with a leading "l": line length (resync anywhere)
gvnix ls -l --emit csv            # header line + rows   (tsv: tab-separated)
gvnix ls -l --emit msgpack        # binary: msgpack, cbor or bson
gvnix ls -l --emit text           # the command's own text (the default)
gvnix ls -R --emit 'fmt:{size|human:>6}  {path}' --sql "WHERE kind = 'file' ORDER BY size DESC"
```

**Templates** (`fmt:`) print one line per row:

| Piece | Meaning |
|---|---|
| `{field}` | the value; NULL prints nothing; a time prints `YYYY-MM-DD HH:MM:SS[.f]` |
| `{{` `}}` | literal braces |
| `{size\|human}` `{size\|si}` | `1.5M` like `ls -lh` / `ls --si` |
| `{ts\|iso}` | RFC 3339: `2026-01-01T00:00:00Z` |
| `{msg\|json}` `{msg\|quote}` | JSON value / JSON-quoted text (control characters escaped) |
| `{name\|upper}`, `{path\|basename}` … | any one-argument SQL function; filters chain left to right |
| `{level:5}` `{name:<30}` `{n:>8}` `{x:^9}` | width and alignment (numbers default to the right) |
| `{n:05}` `{x:.2}` `{msg:.40}` | zero padding, decimals, cut text to 40 characters |

Values in JSON: times and durations are integer nanoseconds; text that is not UTF-8 is
`{"$bytes": "<base64>"}`. CBOR writes times as tag 1 / 1001, BSON as milliseconds.

## 4. `--in`, `from` and `--schema`: reading formats

Line tools stay line tools. To read records, use `from`, or `--in` on any command:

```sh
gvnix from jsonl app.jsonl --sql "WHERE level = 'ERROR'" --select service,msg
gvnix from csv users.csv --emit jsonl                 # convert
gvnix seq 3 --emit cbor | gvnix from cbor --emit jsonl
gvnix wc -l --in jsonl < app.jsonl                    # wc counts the records
gvnix cat app.jsonl --in jsonl,at=output --sql "WHERE level = 'ERROR'"
```

- Formats: `jsonl`, `ljsonl`, `csv`, `tsv`, `msgpack`, `cbor`, `bson`.
- `--in` decodes **standard input** (and `< file`). FILE operands are still read as text, and a
  command that reads only operands leaves standard input alone; to decode files, use
  `from FMT FILE…`.
- Without a schema, fields are those of the first 100 records, typed by their first value;
  a missing key is NULL. A record that does not decode stops the command with its line or
  record number (exit 1).
- **`--schema @name`** fixes the fields and types (`schemas/name.yml` on the search path,
  or a file path), so mistakes in `--sql` are found before the command runs:
  ```yaml
  # .gvnix/schemas/app-log.yml
  version: 1
  fields:
    - {name: ts, type: time, unit: s}    # epoch seconds; text is read as RFC 3339
    - {name: level, type: str}
    - {name: service, type: str}
    - {name: msg, type: str}
  ```
  ```sh
  gvnix from jsonl app.jsonl --schema @app-log \
    --sql "WHERE level IN ('ERROR','WARN') AND regexp_expr(msg, '/timeout/i or (/db/ and not /retry/)')" \
    --emit 'fmt:{ts|iso} {level:5} {service}: {msg}'
  # 2026-01-01T00:00:00Z ERROR db: timeout after 3s
  ```
  Types: `bool`, `i64`, `u64`, `f64`, `str`, `bytes`, `time`, `dur`, `list`; `unit`
  (`s`, `ms`, `us`, `ns`) for numbers in `time`/`dur` fields.

## 5. Routing: `--out_*` and `--err_*`

Send rows to named ports by condition, in one pass. Why this beats `tee >(grep …)` and
matching stderr text, with measured examples: [docs/OUTPUTS.md](../docs/OUTPUTS.md).

```sh
gvnix ls -R --sql "WHERE kind = 'file' AND size > 1M AND mtime >= now() - 7d" \
  --emit 'fmt:{path}' \
  --out_Logs='name LIKE "%.log"' --port Logs=file:logs.txt \
  --err_Perm='errno = "EACCES"'  --port Perm=file:perm.txt > big.txt
```

| Rule | Meaning |
|---|---|
| `--out_X='cond'` | a row matching `cond` goes to port X; **first match wins**, in command-line order |
| `--out_X+='cond'` | a *copy* goes to X and the row goes on (like `tee`); `--out_All+=TRUE` copies everything |
| no match | stdout (or the next command in a pipeline) |
| `--err_X='cond'` | error records (`applet`, `path`, `errno`, `code`, `message`, `lineno`) to X instead of stderr; `+=` copies |
| `--port out=URI` | the rows no rule took go to URI instead of stdout (last command only) |
| `--port err=URI` | error records go to URI instead of stderr |
| `--routes @name` | rules and ports from `routes/name.yml` (below); its rules come before the command line's |

```sh
gvnix seq 10 --out_Big='n > 7' --port Big=big.txt --out_Even='n % 2 = 0' --port Even=even.txt
# stdout 1 3 5 7 · big.txt 8 9 10 · even.txt 2 4 6
gvnix cat nope README.md --err_Missing="errno = 'ENOENT'" --port Missing=missing.txt
```

```yaml
# .gvnix/routes/split.yml  →  --routes @split
version: 1
rules:
  - {out: Big, when: size > 1M}
  - {out: Logs, when: "name LIKE '%.log'", copy: true}
  - {err: Perm, when: "errno = 'EACCES'"}
ports:
  Big: big.txt
  Logs: file:logs.txt?append=true
  Perm: perm.txt
```

Rows are never dropped silently: a rule without a `--port`, or a `--port` no rule uses, is
an error before anything runs (exit 2). Conditions run after `--sql`, on its rows.

## 6. Ports and profiles

| URI | Where |
|---|---|
| `file:path`, or a bare `path` | a file (created or truncated) |
| `fd:3` | an inherited descriptor (`3>out.txt` in the shell) |
| `null:` | discard |
| `stdout:`, `stderr:` | the process's own streams |
| `s3://bucket/key?endpoint=URL` | an S3 object, read or written (preview in 0.1) |
| `mqtt://host/topic`, `mqtts://…` | MQTT messages, out only (preview) |
| `nats://host/subject` | NATS messages, out and in (preview) |
| `@scheme/name` | a **profile** (below) |

Parameters: `?format=jsonl` (any `--emit` format, default: the command's), `?append=true`,
`?on_error=fail|drop|port:Y` (what a failed write does: stop, drop the row, or send it to
port Y; `in=`, which can be given several times: `fail` or `skip` that input; `?order=any` is faster, `?parallel=N`), `?compress=auto|none|gzip|bzip2|xz|zstd` (default `auto`: a file or object whose name ends in `.gz`, `.bz2`,
`.xz` or `.zst` is packed, and a packed S3 input is unpacked).

```sh
gvnix ls -R --out_Big='size > 1M' --port Big=fd:3 3>big.txt
gvnix from jsonl app.jsonl --out_Err="level='ERROR'" --port 'Err=file:errors.jsonl?format=jsonl&append=true'
```

**Profiles** keep port settings in files (`ports/<scheme>/<name>.yml` in `./.gvnix`,
`$GVNIX_HOME`, `/etc/gvnix`), with overlays `<name>.<profile>.yml` chosen by `--profile P`
or `GVNIX_PROFILE`:

```sh
gvnix ports new file/daily            # writes a 0600 template; never overwrites
gvnix ports list                      # every profile, in search order
gvnix ports show file/daily --profile prod   # merged settings (secrets as ***), the URI it resolves to
gvnix ports check                     # validate every profile and overlay (exit 1 on a problem)
gvnix ports test file/daily           # open it without writing anything
gvnix ls -l --out_Big='size > 1M' --port Big=@file/daily
```

### Network ports: S3, MQTT, NATS (previews in 0.1)

A password or key is never written in the URI: `cred=NAME` names `~/.gvnix/creds/NAME.yml`
(mode 0600), and `ca=PATH` trusts a private CA for that server only. A topic or subject is a
template of the row's fields (`{host}`); `hostname()` in `--sql` gives each machine's name.
Details: docs/02 §7.1.

```sh
gvnix du -a logs --emit jsonl --port 'out=s3://backup/du.jsonl?endpoint=https://s3.lan&cred=s3'   # write an object
gvnix from jsonl --port 'in=s3://backup/du.jsonl?endpoint=https://s3.lan&cred=s3' --sql "ORDER BY size DESC LIMIT 5"   # read it back
gvnix df --sql "SELECT hostname() AS host, * WHERE use_pct > 90" --port 'out=mqtts://broker.lan/alarms/{host}/disk?cred=mq'   # an MQTT alarm per host
gvnix df --sql "SELECT hostname() AS host, * WHERE use_pct > 90" --port 'out=nats://nats.lan/alarms.{host}.disk?cred=nats'   # the same over NATS
gvnix df --sql "SELECT hostname() AS host, * WHERE use_pct > 90" --port 'out=nats://nats.lan/alarms.{host}.disk?js=true&cred=nats'   # JetStream: stored, acknowledged
gvnix from jsonl --port 'in=nats://nats.lan/alarms.>?max=100&cred=nats' --select host,target,use_pct   # subscribe: the next 100 alarms
```

### Health checks with `retry`

```sh
gvnix retry --tries 5 --policy exponential -- curl -fsS https://api.lan/health   # until it works: sleeps 1s, 2s, 4s, ...
gvnix retry --tries 5 --policy exponential --min-sleep 100ms --plan false         # when each attempt would start; runs nothing
gvnix retry --tries 3 --emit jsonl -- test -e /run/app.ready                      # a row per attempt
gvnix retry --every 30s --fail-after 3 --sql "SELECT hostname() AS host, *" \
     --port 'out=mqtts://broker.lan/health/{host}/web?cred=mq&retain=true' 'curl -fsS http://localhost/health'   # state changes, retained
gvnix retry --every 30s --sql "SELECT hostname() AS host, *" \
     --port 'out=nats://nats.lan/{host}.web?kv=health&heartbeat=30&cred=nats' 'curl -fsS http://localhost/health'   # latest state in a key-value bucket
```

`gvnix retry --examples` has more (`--start-period`, `--jitter`, the rows).

## 7. Pipelines

In a shell pipeline each command runs separately and the pipe carries text. Inside
`gvnix run '…'` the stages run in one process and pass rows, so the next stage sees fields:

```sh
gvnix run 'ls -l | cut -f name,size'            # cut reads fields by name from ls's rows
gvnix run 'seq 100 | wc -l'
gvnix run 'ls -l --sql "WHERE size > 1M" | head -n 3 > top.txt'
```

The `gvnix run` syntax is `|`, quotes, and `< f`, `> f`, `>> f`, `2> f`, `2>> f`; no
variables or globs (it is a pipeline, not a shell). `GVNIX_PIPEFAIL=1` or `--pipefail`
reports the rightmost failure.

The same pipeline can be written as plain words, with `__p__` where the `|` would be. The
shell starts one `gvnix`, and the stages still run as threads in it, from any shell
(sh, bash, zsh, PowerShell, cmd):

```sh
gvnix ls -l __p__ cut -f name,size
gvnix seq 100 __p__ wc -l
gvnix sort __p__ uniq -c __p__ sort -rn < words.txt > counts.txt   # the shell's redirections
```

Nothing in a word is read again, so `|` or quotes inside an argument stay plain
characters. `gvnix run` and `gvnix explain` accept the words too (`gvnix run --pipefail cat
f __p__ sort`). To pass `__p__` itself as an argument, choose another separator with
`GVNIX_PIPE`: `GVNIX_PIPE=:: gvnix grep __p__ notes.txt :: wc -l`.

### Many commands in one process: `gvnix --batch`

A script of many small commands pays gvnix's start-up once with `--batch`: one pipeline per
line, each run as `gvnix run 'LINE'` would, blank lines and `#` comments skipped.

```sh
gvnix --batch jobs.txt            # the status is the last failing line's
gvnix --batch --batch-stop jobs.txt   # stop at the first failure
generate-commands | gvnix --batch -   # from stdin (read whole first: the commands see no stdin)
```

Measured on a 6-core x86-64 Linux host: 200 `cat /etc/hostname` as separate gvnix processes 260 ms, in one
`--batch` 11 ms (coreutils `cat` as processes: 113 ms).

## 8. `explain`, `--dry-run`, `--stats`

```sh
gvnix explain 'ls -l --sql "WHERE size > 1M" | wc -l'   # the plan; nothing runs, nothing is authorized
gvnix ls -l --sql "WHERE size > 1M" --explain           # the same for one command
gvnix ls -R --dry-run --stats                            # planned and authorized, not run; size estimate
```

The plan shows how each stage runs, whether rows or bytes flow, the fields after pushdown,
the pushed-down `WHERE` terms, routes and their ports, and every action the command needs.

### Examples: `--examples`

Every command prints the examples of its page (this file's examples for `gvnix` itself),
grouped by the page's sections, each with what it does. They are in the binary: no files
needed.

```sh
gvnix sort --examples            # every example on sort's page
gvnix sort --examples=sql        # those that mention sql (or whose section does)
gvnix --examples=port            # this page's, about ports
gvnix echo --gvnix --examples    # echo and printf take every word: use the marker
```

### Versions

```sh
gvnix ls --version          # ls (gvnix, GNU coreutils compatible) 9.4: what it is tested against
gvnix ls --gvnix-version    # ls 0.1.10 (gvnix 0.1.0, applet API 0.137; tested against GNU coreutils 9.4)
gvnix pidof --gvnix-version # every command has it, even one whose reference has no --version
```

`--version` (and `-V` where the reference tool has it) speaks in the reference's terms, so a
script that reads `ls --version` sees 9.4, the GNU version it is compatible with. The command's
own version is `--gvnix-version`: quote it in bug reports.

## 9. `gvnix sql`: generated rows and random values

```sh
gvnix sql "SELECT value, value * value AS sq FROM range(0, 20) WHERE value % 7 = 0"
gvnix sql "SELECT * FROM generate_series(1, 5)"          # stop included (range: excluded)
gvnix sql "SELECT random_int(1, 16000) AS r FROM range(0, 100)" --seed 42   # same values every run
GVNIX_SEED=42 gvnix sql "SELECT random() FROM range(0, 3)"
gvnix sql "SELECT value FROM range(0, 1e12) LIMIT 3"     # streams: stops after 3 rows
gvnix run 'sql "SELECT value FROM range(0, 10) ORDER BY value DESC" | head -n 3'
```

`range(start, stop[, step])` makes rows `{value}`; a negative step counts down. Random
values are not cryptographic. `FROM` a command, aliases and `JOIN` come with the full `sql`
command (M6).

## 10. When a gvnix option name clashes

The gvnix options are `--sql`, `--select`, `--emit`, `--in`, `--schema`, `--port`,
`--profile`, `--routes`, `--seed`, `--explain`, `--dry-run`, `--stats`, `--examples`, and anything
starting `--out_`, `--err_`, `--gvnix-` (`--gvnix-version`, below). They are matched exactly, so GNU's `--output` (or
its abbreviation `--out`) stays the command's. A command whose own options use one of these
names keeps it; the gvnix meaning then follows the marker `--gvnix`:

```sh
tool --in x.db --gvnix --in jsonl
gvnix echo a b --gvnix --emit jsonl     # echo and printf take everything literally: use the marker
```

## 11. Safety rules

- **Data is never code.** Field values and names are only data: gvnix never builds a shell
  command from them, and a field name with a control character is refused. Messages escape
  what they quote.
- **Plan first.** Every mistake that can be found before running (unknown fields, bad
  patterns, unbound ports, bad formats) is, and nothing is opened or written.
- **Authorization.** Every command declares its actions (`gvnix actions ls -l /x`); the
  whole pipeline is authorized before it starts.
- **Secrets** in port profiles live in 0600 files and are shown as `***`.

## 12. Policies and the audit log

Every command says what it will do before it runs: `gvnix explain 'rm -r old'` lists its
actions (`rm.delete` on `old`, …). By default every action is allowed and nothing is logged.

- **Policy files** refuse actions: `/etc/gvnix/policies/*.policy.json`, root's, apply to every
  user and every run; your own `~/.gvnix/policies/` can only add refusals for yourself. A
  rule names applets, actions, a class (`read`, `write`, `delete`, `exec`, `net`, `admin`),
  paths (globs, `/proc/**`) or network address classes (`private`, `link-local`, …), and may
  exempt uids. A refused command exits 126 and names the file and the rule's action.
- **The audit log** (`"audit": {"file": "/var/log/gvnix/audit-{uid}.jsonl"}` in a policy, or
  `audit: {file: …}` in `config.yml`) gets one JSON line per check: time, pid, uid, command
  (secrets replaced by `***`), actions, decision.
- A policy gvnix cannot trust (not root's, writable by others, a typo) or an audit file it
  cannot open stops every command rather than run without them.

`docs/examples/policies/` has the allow-all default and a restricted sample.

**What a policy covers.** gvnix's own commands: the applets, `gvnix sh` and what the shell
opens. It covers everything run in a container only when gvnix is the only executable there
besides your application, nothing else can become executable (read-only root, writable
mounts `noexec`), no interpreter (Python, Perl, Node.js, …) is installed, your application
starts no other program, and the policy files cannot be changed. Otherwise another program
(`kubectl exec pod -- python3`, a copied binary) runs outside the policy and the log. Programs
started from `gvnix sh`, `env` or `find -exec` are checked as `gvnix.exec` on the file that
runs (found through `PATH`, links resolved): `{"deny": [{"class": "exec"}]}` refuses them
all, and `{"class": "exec", "paths": ["/usr/bin/python*"]}` refuses `python3` however it is
named. A deny rule cannot cover a copy of a program elsewhere. Details: 02 §9.4a.

## 13. Snapshots: what changed since last time

`--snapshot NAME` stores a command's rows; later `--diff NAME` prints what changed instead of
the rows: one row per key added or removed, one per field that changed (`change`, `key`,
`field`, `old`, `new`, `delta`), with `--sql`, `--select`, `--emit` and ports over them.
Rows are matched by their key: the path for `find`, `ls`, `stat`, `du` and the checksum
commands, the mount for `df`, pid, parent pid and start time for `ps`, address and port for `ss` and
`netstat`, the interface, address or route for `ip`. A command without a key (`seq`) refuses.
A query may also name the row's own fields (`path`, `size`, `comm`, …), for added and removed
rows too: `gvnix ps -e --diff procs --select change,pid,comm,args`.

```sh
gvnix ls -l /etc --snapshot etc                        # store today's rows as "etc"
gvnix ls -l /etc --diff etc --diff-ignore atime         # later: added, removed, changed field by field
gvnix ls -l /etc --diff etc --fail-on-change > /dev/null   # exit 1 when anything changed: for cron or CI
gvnix ls -l /etc --diff etc --sql "WHERE change = 'added'" --select key   # only the new names
gvnix snapshot list                                     # every stored snapshot and the command that made it
gvnix snapshot show ls/etc                              # where it is and what made it
gvnix snapshot diff ls/etc-monday ls/etc                # two snapshots against each other
gvnix snapshot rows ls/etc --select path,size           # its rows; --sql and --emit too, also for diff
gvnix snapshot rm ls/etc-monday                         # delete one (a bare name is yours)
```

Snapshots are compressed and indexed: a `--sql` filter on stored fields reads only the
matching rows, even of millions of files.

### Names and places: `u:` and `s:`

A snapshot is one file, `PLACE/snapshots/APPLET/NAME.sqlite` (plain sqlite: `sqlite3 FILE
'SELECT * FROM rows'` reads it). The name is yours, as written: gvnix adds nothing to it, so
a cron job's `--diff NAME` finds it. Each applet has its own names (`du --snapshot pip` and
`find --snapshot pip` are two files), and so does each place:

| Written as | Place | File |
|---|---|---|
| `NAME` or `u:NAME` | yours: `$GVNIX_HOME`, else `~/.gvnix` | `~/.gvnix/snapshots/du/NAME.sqlite` |
| `s:NAME` | the system's (root writes it; `GVNIX_SYSTEM_DIR` moves it) | `/var/lib/gvnix/snapshots/du/NAME.sqlite` |

`--diff NAME` (bare) reads the system's NAME when there is one, else yours; `u:` and `s:` pick
one. Under `sudo`, "yours" is **root's** home (`/root/.gvnix`): write `s:NAME` for a baseline
the whole system checks against. On a terminal, `--snapshot` says where it wrote, on stderr
(the rows still go to stdout). A name is never replaced by accident: `--snapshot NAME` refuses
when NAME exists (exit 1, naming the command that took it, when, and the file);
`--snapshot-force NAME` replaces it.

```sh
gvnix du -m ~/.pip --snapshot pip                  # yours: ~/.gvnix/snapshots/du/pip.sqlite (stderr says so)
gvnix du -m ~/xyz/pip --snapshot pip               # refused, exit 1: pip exists (du -m /home/me/.pip, its date, its file)
gvnix du -m ~/xyz/pip --snapshot xyz-pip           # another name: both kept
gvnix du -m ~/.pip --snapshot-force pip            # a new baseline: replaces pip
sudo gvnix df --snapshot s:mounts                  # the system's: /var/lib/gvnix/snapshots/df/mounts.sqlite
sudo gvnix df --snapshot mounts                    # root's own: /root/.gvnix/snapshots/df/mounts.sqlite
gvnix df --diff mounts                             # bare: the system's mounts first, else yours
gvnix df --diff u:mounts                           # only yours
gvnix snapshot list du                             # du's names, places (u:/s:) and the commands that took them
gvnix snapshot show u:du/pip                       # its file, command, key and rows
gvnix snapshot rm u:du/xyz-pip                     # delete one
```

### Security checks: set-uid files, changed binaries, new listeners

`mode` is a number in rows; `octal(mode)` writes it as `4755`, and `has_mode(mode, BITS)` tests
bits as `find -perm` does: `'4000'` or `'u+s'` (set-uid), `'g+s'`, `'o+w'` (world-writable),
`'+t'`, and `'/6000'` for any of them (set-uid or set-gid). A diff row's `old` and `new` are
octal text, and `has_mode` reads them too. Root takes the baselines once, in the system's
place; a cron job or timer checks against them (as root: an unreadable directory also makes
`find` exit 1).

```sh
sudo gvnix find / -xdev -type f --sql "SELECT path, owner, octal(mode) AS mode WHERE has_mode(mode, '/6000')"   # every set-uid/set-gid program and its bits
sudo gvnix find / -xdev ! -type l --sql "WHERE has_mode(mode, 'o+w') AND NOT has_mode(mode, '+t')" --select path,owner   # writable by anyone, no sticky bit
sudo gvnix find /usr /etc -xdev --snapshot s:system           # every file's mode, owner, size, mtime: the baseline
sudo gvnix find /usr /etc -xdev --diff s:system --sql "WHERE field = 'mode' AND has_mode(new, '/6000') AND NOT has_mode(old, '/6000')"   # a file that GAINED set-uid or set-gid
sudo gvnix find / -xdev -type f -perm /6000 --snapshot s:suid   # the set-uid/set-gid files today
sudo gvnix find / -xdev -type f -perm /6000 --snapshot-force s:suid   # after an upgrade you checked: the new baseline
sudo gvnix find / -xdev -type f -perm /6000 --diff s:suid --fail-on-change   # a new one, or one that changed: exit 1
sudo gvnix find / -xdev -type f -perm /6000 -print0 | xargs -0 gvnix sha256sum --snapshot s:suid-sums   # their digests
sudo gvnix find / -xdev -type f -perm /6000 -print0 | xargs -0 gvnix sha256sum --diff s:suid-sums --fail-on-change   # a replaced binary: changed hash
sudo gvnix find /etc /usr -xdev -perm -o+w ! -type l --snapshot s:world-writable   # files anyone may write
gvnix ss -tln --diff s:listeners --sql "WHERE change = 'added'"     # a port that started listening
gvnix ps -U root --diff s:root-procs --sql "WHERE change = 'added'"  # processes root started since
gvnix find / -xdev -type f -perm /6000 --diff s:suid --sql "SELECT hostname() AS host, *" \
     --port 'out=nats://nats.lan/security.{host}.suid?cred=nats'   # each change as an alarm, per host
```

A file that gains set-uid is `added` among the `-perm /6000` rows; one that is replaced keeps
its path but changes `size`, `mtime`, `inode` or (with `sha256sum`) `hash`.

