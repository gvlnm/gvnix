# 02 — Architecture

This is the complete design. Code blocks are **normative sketches**: names and semantics are binding, and exact signatures may be refined by Claude in M0–M1. The binding signatures for applet authors live in [04-linkage-contract.md](04-linkage-contract.md).

---

## 1. Big picture

```
            ┌──────────────────────────── gvnix (one static binary) ───────────────────────────┐
argv ──▶ dispatcher ──▶ arg splitter ──▶ auth hook ──▶ planner ──▶ runner ──▶ stage threads ──▶ ports
          (argv[0] /    (GNU args vs     (authn,       (describe,  (spawn,    (applet.run)     (file/fd/
           gvnix <x>)     gvnix options)    actions,      plan, SQL,  wire        │               null/…)
                                          policy,       route,      InProc      ▼
                                          audit)        pushdown)   queues)   Frames: Batch | Bytes | Err | Eos
            └──────────────────────────────────────────────────────────────────────────────────┘
```

Within one process, a pipeline is a DAG of **stages**. Each stage is an applet instance running on its own thread. Stages are connected by **ports**, and data moves as **frames**.

---

## 2. Data model

### 2.1 Value

```rust
pub enum Value {
    Absent,                 // not computed (args/pushdown did not request it)
    Null,                   // computed, no value
    Bool(bool),
    I64(i64), U64(u64), F64(f64),
    Str(Arc<str>),
    Bytes(Arc<[u8]>),       // non-UTF-8 data, e.g. raw filenames on Unix
    Time(i64),              // ns since Unix epoch, UTC
    Dur(i64),               // ns
    List(Vec<Value>),
    Map(Vec<(FieldId, Value)>),
}
```

- `Absent` and `Null` are different, and the difference is deliberate. In SQL comparisons, both behave like SQL `NULL`: the result is false, and the row falls through to the default port.
- The variant set is **closed**. Exotic types (paths, decimals, IP addresses) are `Str`/`Bytes` plus a `LogicalType` in the schema.
- Filenames are `Bytes` when they are not valid UTF-8, and `Str` otherwise. Never lossy-convert them.

### 2.2 Schema

```rust
pub struct SchemaId { pub applet: &'static str, pub version: &'static str, pub build_id: [u8; 16] }

pub struct FieldDef {
    pub path: Arc<str>,            // "owner.name" (dotted for nested)
    pub ty: LogicalType,           // U64, Str, Time, Path, Mode, …
    pub doc: &'static str,
    pub platforms: PlatformSet,    // where this field can ever be present
    pub cost: FieldCost,           // Free | Stat | Lookup | Expensive, guides pushdown
}

pub struct Schema {
    pub id: SchemaId,
    pub fields: Vec<FieldDef>,     // FULL list for applet@version, stable, append-only
    pub present: BitSet,           // activated by args + pushdown for this invocation
}
```

- **Full schema per `applet@version`.** Field IDs are append-only within a major version. Adding a field is a minor version bump; renaming or retyping a field is a major bump.
- The **presence mask** depends on the arguments and on pushdown. Arguments never change the field list itself.
- Rows store values in schema order. Absent fields hold `Value::Absent` (the pilot stores rows densely; sparse storage is an optimization for later).
- **Text schema** for plain-text streams: `gvnix.text@1 = { line: Str|Bytes, lineno: U64 }`.
- **Error schema**: `gvnix.err@1 = { applet, path, errno, code, message, lineno }`.

### 2.3 Messages, envelopes, frames

Stages exchange **messages**. Each message is a small **envelope** (header) plus a **frame** (body). The envelope says which logical stream the message belongs to and which schema it refers to, so one channel can carry several streams. This is what makes multiple inputs and outputs, IPC, and network transports work with the same protocol.

```rust
pub struct SchemaRef { pub id: SchemaId, pub hash: [u8; 16] }   // compact key, never the full schema

pub struct Envelope {
    pub port: PortRef,        // logical stream: named/indexed input or output port of the sending stage
    pub schema: SchemaRef,    // which announced schema the body uses
    pub seq: u64,             // per-port sequence number (ordering, replay, gap detection)
    pub flags: u16,           // FIRST | LAST | SCHEMA_CHANGE | …
}

pub struct Message { pub env: Envelope, pub body: Frame }

pub struct Batch { pub schema: Arc<Schema>, pub rows: Vec<Vec<Value>>, pub sel: Option<Arc<[u32]>> }

pub enum Frame {
    SchemaAnnounce(Arc<Schema>), // sent once per (port, schema) before the first batch that uses it
    Batch(Batch),                // structured rows (target ~1024 rows or ~64 KiB per batch)
    Bytes(bytes::Bytes),         // legacy text/binary chunk (target ~64 KiB)
    Err(ErrRecord),              // structured error → :err port
    Eos(Status),                 // end of this port's stream; carries the exit status
}
```

- **The schema is sent once, then referenced by key.** It's the same principle as the pipe handshake and the schema cache (§12): the header carries a `SchemaRef`, and the receiver resolves it from the announced schemas or the cache.
- In-process (`InProc`), each edge is its own channel and `Batch` still holds an `Arc<Schema>`, so envelopes cost almost nothing. Over IPC/network (F3), the codec serializes `Envelope` + `Frame` and sends `SchemaAnnounce` as the schema message.
- **Applets never see envelopes.** `StageIo` (04 §4) builds and strips them. Applets read and write by port name.
- Never send one frame per line. Always batch.
- A schema change mid-stream means `SchemaAnnounce`, then batches with the new `SchemaRef`.
- `sel` is a selection vector, so routing can fan a batch out to several ports without copying rows.

### 2.4 Multiple inputs and outputs, graphs

- Every stage has **named input ports** and **named output ports**. Defaults: input `in` (port 0, stdin), outputs `out` (stdout) and `err` (stderr). Multi-input applets declare names in `AppletMeta` (e.g. `join`: `left`, `right`; `paste`/`comm`: `in0…inN`).
- Internally, a pipeline is always a **graph** (DAG) of stages. The plain Unix chain `a | b | c` is just the linear special case, and **it stays the default syntax for M1–M8**. Graph syntax (named ports such as `|:Logs`, `<:L <:S`) is future track F9; adding it is only a parser change, because the runner already wires graphs.
- **Deadlock on fan-out then fan-in.** Bounded queues can deadlock on shapes like `tee → A`, `tee → B`, then `join(A, B)`: if `join` drains A first, B's queue fills, `tee` blocks, and A never finishes. Rules:
  1. The planner detects every fan-out that later joins up again (a *diamond*) and inserts a **spill buffer** on the blocking edges: an in-memory queue that overflows to `ctx.tmp_dir()`. (Built in C4.8.) Exactly: every input edge of a multi-input stage that lies on a cycle of the graph's undirected shape is a spill edge (`gvnix_plan::Graph::edge_kinds`); a wait cycle must enter some stage through two of its inputs, one waiting for data and one full, and a spill edge is never full. This also covers cycles with no single fan-out stage (two sources that both feed the same two joins). All other edges stay bounded (backpressure). A spill edge (`gvnix_ports::spill_pair`) keeps 4 MiB in memory, then appends encoded frames to an unnamed temporary file (`O_TMPFILE`-style: nothing left behind) under `$TMPDIR` (else `/tmp`), read back in order; the file is truncated each time the reader catches up. A full disk fails the sending stage with the I/O error. Edges to child processes are OS pipes and cannot spill; graph syntax (F9) must put an in-process relay stage on such an edge.
  2. Multi-input applets read with the `lockstep` or `select` helpers (04 §4), never "drain one input fully, then the next", unless their spec card says so (`sort -m` is fine because its inputs are separate files).
  3. G7 has a diamond test for every multi-input applet: `testing::run_diamond` (04 §4) feeds the same data to each input port through spill edges, and through bounded edges to prove the applet reads its inputs in turn.

---

## 3. Applet model

Every applet implements four things (exact trait in [04 §2](04-linkage-contract.md#2-the-applet-trait)):

| Method | Purity | Purpose |
|---|---|---|
| `manifest()` | static | Every action the applet can ever emit (used to seed the policy database and for docs) |
| `actions(&ParsedArgs)` | pure | The actions *this invocation* performs (e.g. `date -s` → `date.set_clock`) |
| `describe(&ParsedArgs, &[Arc<Schema>])` | pure, no I/O | The output schema given the arguments and upstream schemas, plus the plan fragment |
| `run(RunCtx, ins, outs)` | effectful | Does the work |

### 3.1 Two output modes, one implementation

- **Structured mode**: the applet emits `Frame::Batch`. This is the canonical mode.
- **Text mode**: when the consumer is a terminal, a file, a non-gvnix program, or a native stage that reads text, the producer's `TextFormatter` renders its rows, which reproduces GNU output byte for byte. Only a stage that reads rows receives the rows themselves.
- An applet writes **one** emitting path, its batches, plus **one** formatter. It never writes two separate code paths.
- Exception: pure byte transformers (`cat` without flags, `base64`, `tr`) may emit `Frame::Bytes` directly when their input is `Bytes`, which is the fast path.

### 3.2 Native vs legacy applets

| Kind | Runs as | Use |
|---|---|---|
| Native | A thread in the pipeline | Every applet in this plan |
| Legacy | A child process (`current_exe()` with a legacy flag) | A temporary fallback for any GNU command not yet ported, so scripts never break |

Legacy mode re-executes **only** `std::env::current_exe()`, never a path found via `PATH`.

Commands that are not gvnix applets at all are a different case. Inside `gvnix run` (and later the brush fork, 07 §1 goal 2) they run as ordinary child processes found on `PATH`, connected to their native neighbours by OS pipes, so `gvnix run 'seq 1 5 | cat -n | sort -r'` works before `seq` and `sort` are native. Each one is an `Exec` action (`gvnix.exec`, resource = the command name) checked by the policy with the rest of the pipeline.

### 3.3 Pipelines as command-line words (owner, 2026-11-23)

`gvnix --batch FILE|-` (01 N6) runs one such pipeline per line in one process, so a script of
many small commands pays the start-up once; a line ended by SIGINT stops the batch.

`gvnix run '…'` takes the pipeline as **one** string and splits it itself, so its words are
quoted twice: once for the shell, once for gvnix. The second form needs no string:

```sh
gvnix cat log __p__ grep ERROR __p__ cut -d' ' -f1 __p__ sort __p__ uniq -c > out.txt
```

- Every word equal to the separator ends a stage. The separator is `__p__`, which no shell
  (sh, bash, zsh, PowerShell, cmd) treats specially, so each of them starts one gvnix
  process. Its stages run as threads, as in `gvnix run`, while every one is a gvnix applet;
  a line with a command that is not one runs every stage as its own process (§3.4).
- The words reach the stages as the shell left them; nothing is re-parsed, so `|`, `<`,
  quotes and `$` inside a word are plain characters.
- The shell's own redirections apply to the one process: `< f` feeds the first stage, `> f`
  and `2> f` take the last stage's output and every stage's diagnostics.
- It works after `gvnix`, after `gvnix run` and `gvnix explain` (with `--pipefail`), and through
  a link named after an applet (`cat f __p__ sort`). `GVNIX_PIPEFAIL` applies as for
  `gvnix run`.
- An empty stage (the word first, last, or twice in a row) is a usage error, exit 2.
- **No escape.** `GVNIX_PIPE=<word>` replaces the separator (unset or empty: `__p__`), and that
  is how a command passes `__p__` itself as an argument.

#### 3.3.1 Environment values in words, `__ls__` (owner 2026-12-07; designed, built after 0.1)

Words reach gvnix as the shell left them, so `sed -e 's/x/$V/g'` in single quotes, and every
word of Docker's exec form (no shell at all), cannot use an environment value. gvnix does it
itself, in two parts.

**Expansion once, at start: `{@env:NAME}`, `{@env:NAME:-default}`** (the family of
`{@cred:NAME.FIELD}`, §10):

```sh
gvnix cat f __p__ sed -e 's/"xyz"/{@env:env1}/g'
gvnix cat f __p__ sed -e 's/"xyz"/{@env:env1:-none}/g'
```

- **Order:** the command line is first split into pipelines and stages at the structure words
  (`__p__`, `__ls__`), then each word is expanded. An inserted value stays inside its word and
  is never split again, so a value holding `__p__`, `__ls__` or a quote cannot add a stage or a
  command (no injection).
- **Unset, no default:** the text `UNDEF` is inserted (owner). `GVNIX_ENV_UNDEF=<text>` changes
  that text; `GVNIX_ENV_STRICT=1` makes it a usage error instead (exit 2).
- **Escape:** `{@@env:…}` is the literal text `{@env:…}`.
- **Where:** `gvnix X …`, `__p__` lines, `gvnix run '…'`, `--batch` lines, retry's command
  (§14.1). Not through a link named after an applet unless `GVNIX_EXPAND=1` (a drop-in `sed`
  must stay GNU's sed).
- **Audit and explain** show the word before expansion. Secrets stay `@cred`: an environment
  value in an argument is visible in `ps`.

**`__ls__`**, a structure word like `__p__`: ends a pipeline; the next one runs after it, as
`;` (whatever the first one's status, as `;`). `GVNIX_LS` renames it as `GVNIX_PIPE` renames
`__p__`. With it an exec-form command list holds several pipelines.

**Lookup per record, with a key from the data** (the owner's `__gE__`): the key is known only
when a line is processed (`sed -E 's/^(xyz.*)/{@env:\1:-defVal}/'`: the variable named by
the matched text), so it cannot be expanded at start; the applet evaluates it at each use.
- Inside an applet's own expression language, each applet opting in: sed's replacement (a
  back-reference inside `{@env:…}`), awk's `ENVIRON` (already per use), and for every
  structured stage the SQL function `env(key[, default])` in `--sql`/`--where`.
- The same UNDEF/strict rules.
- **Data chooses the key, so data could ask for any variable** (a crafted input line
  `AWS_SECRET_ACCESS_KEY`). A per-record lookup therefore reads only allowed variables (owner
  2026-12-07); the allowed set is the union of:
  - `GVNIX_ENV_ALLOW_PREFIX=APP_,CFG_` — comma-separated prefixes;
  - `GVNIX_ENV_ALLOW=HOME,REGION` — comma-separated names;
  - `GVNIX_ENV_ALLOW_FILE=PATH` — one name or `PREFIX*` per line, `#` comments (read once at
    start, authorized as a Read like any file);
  - the policy's `env.read` action (Resource::Env(name)), which can also deny.
  Nothing set: no variable is allowed. Any other key is UNDEF (strict: an error naming the
  key, never a value).

---

### 3.4 Threads or processes (owner, 2026-12-01)

A stage thread costs a start-up (G10 measures sub-millisecond commands), so threads are
used only where stages share one process for a reason:

| Command line | Runs as |
|---|---|
| One command (`gvnix ls -l`, `ls -l` through a link) | the main thread; no stage thread |
| `gvnix run 'a \| b \| …'`, all gvnix applets | one process, threads (rows pass typed, §3.1) |
| `a __p__ b __p__ …` (§3.3), all gvnix applets | one process, threads (in any shell: one `gvnix` gets every stage) |
| `a __p__ b __p__ …` with a command that is not a gvnix applet | the Unix way, as `--batch` below: every stage its own process, so no applet thread shares the process with an external command's pipes |
| `--batch`, a line of gvnix applets only | one process, threads |
| `--batch`, a line with a command that is not a gvnix applet | the Unix way: every stage its own process (gvnix applets as `current_exe()` children), text between them |
| A shell's pipeline, `gvnix ls \| cmd1 \| cmd2` | the shell's processes. `GVNIX_THREADED=1` asks for threads when every stage is a gvnix applet; only a shell gvnix runs itself (brush, 07) can honour it, since bash or zsh start each `gvnix` alone |

`gvnix run '…'` with a stage that is not a gvnix applet keeps §3.2's mix (native threads, the
command a child process) until the owner decides otherwise. The rule is `RunOpts::
processes_if_mixed` (set for `__p__` words and `--batch` lines): every applet stage of such a
line runs as `current_exe() --gvnix-legacy`, as a `legacy:` applet does.

### 3.5 Names on the system: next to GNU, links and completions (owner 2026-12-10, option A)

gvnix must install on a host that keeps its GNU tools, without taking over `ls` or `cp`
for anyone who did not ask. The layout follows the one Homebrew uses for GNU coreutils on
macOS (`g`-prefixed names on `PATH`, unprefixed names in an opt-in `gnubin` folder). The
prefix cannot be `g`: GNU's own and other packages' commands already use it (`gawk`,
`gdate` on macOS, `gpg`…). **0.1 ships §3.5.1 and §3.5.2; §3.5.3 follows in a later release.**

#### 3.5.1 Two sets of links

| Set | Example | Where (system / one user) | On `PATH`? |
|---|---|---|---|
| **Prefixed** `gv-NAME` | `gv-ls`, `gv-find`, `gv-sort` | `/usr/local/bin` / `~/.local/bin` | yes: never clashes |
| **Plain** `NAME` | `ls`, `find`, `sort` | `/usr/local/lib/gvnix/bin` / `~/.local/lib/gvnix/bin` | only if the user puts it first: `export PATH=$HOME/.local/lib/gvnix/bin:$PATH` |

- Every link points to the one `gvnix` binary. The dispatcher (`gvnix-cli` `lib.rs`) runs an
  applet when `argv[0]`'s basename is the applet's name (today) **or `gv-` followed by it**.
  `gv-NAME` is exactly `NAME` through a link: same options, same output, the `__p__` words
  (§3.3), `GVNIX_EXPAND` (§3.3.1) as for any link named after an applet. `gv-` followed by a
  name that is no applet: `gvnix: gv-foo: no such applet (see 'gvnix --list')` (exit 127, as a shell's "not found").
- Messages and `--help` name the **applet** (`ls: cannot access 'x'`, `Usage: ls …`), as
  `gvnix ls` does today. GNU prints `argv[0]` (Homebrew's `gls` says `gls:`); we keep one
  text per applet so goldens, docs and examples hold whichever name started it.
- The process keeps the name it was started by (`gv-ls` in `ps`, `pgrep -x gv-ls`): the
  dispatcher sets the thread name from `argv[0]` as it does for plain links.
- Not a bare `gv`: that name belongs to the old PostScript viewer (`gv`, Debian package `gv`).
- Left out of each set, on purpose: the plain set has **no `sh`** unless `--with-sh` (a
  `sh` first on `PATH` changes every `sh -c` a program runs; the gvnix-distro image, which
  has no other shell, keeps its own `/bin/sh` link). The prefixed set has `gv-sh` (=
  `gvnix sh`) and no `gv-[` (use `gv-test`).
- In `gvnix sh` a stage is native when its command word is an applet name (ADR 0007);
  `gv-NAME` counts too, so a script written with the prefix runs the same under bash and
  under `gvnix sh`.

#### 3.5.2 `gvnix install-links`

```
gvnix install-links --prefixed DIR [--dry-run]          # DIR/gv-ls -> /abs/path/gvnix, …
gvnix install-links --plain DIR [--with-sh] [--dry-run] # DIR/ls    -> /abs/path/gvnix, …
gvnix install-links --remove DIR [--dry-run]            # only links that point to a gvnix binary
```

- `DIR` is always given: gvnix never guesses where to write. A missing `DIR` is created
  (mode 0755); the target of every link is the absolute, canonical path of the running binary
  (`current_exe()`), so moving the binary means running it again.
- Symbolic links, one per applet of **this build** (the registry: a minimal build links fewer).
- On Windows (API 0.157) the links are hard ones named `NAME.exe`, because a symbolic link needs an
  administrator there, and only for the applets that declare Windows. They must be on the binary's
  drive. A hard link does not say where it leads: it is ours when it is the running binary's file
  or when the file holds gvnix's own usage text. The advice on `PATH` is a PowerShell line for the
  user's own `PATH`, which comes after the computer's; the names of Windows' own programs that are
  found first are listed.
- **Never replaces anything that is not ours.** A name that already exists in `DIR` and is
  not a link to a gvnix binary is skipped and listed (`skip /abs/DIR/ls (exists, not gvnix)`, the path made absolute),
  and the run exits 1 at the end. A link to a gvnix binary (an older install, another path)
  is replaced. There is no `--force`.
- `--dry-run` prints the same list (`create`, `replace`, `skip`, `remove`) and changes nothing.
- After `--plain` it prints the `export PATH=…` line to add when `DIR` is not on `PATH`
  already, and says when a `gv-`/plain name is shadowed by an earlier `PATH` entry.
- Policy (§9): one action `gvnix.install_links` (resource = `DIR`), checked before any
  link is written; the restricted sample policy denies it.
- Installing the binary by hand (docs/TRY.md) is these commands: `gvnix install-links
  --prefixed ~/.local/bin`, and only for users who want gvnix first, `--plain
  ~/.local/lib/gvnix/bin`. A release tarball's install script, when there is one, runs the
  same. The container images keep plain names in `/usr/bin` (they have no GNU tools to
  clash with).

#### 3.5.3 Completions from the schemas

One source for every shell: the registry. It knows each applet's option table (short and
long names, which take a value, `--opt=` forms, abbreviation rules), the core options
(`--sql`, `--select`, `--emit`, `--out_*=`, `--err_*=`, `--port`, `--in`), and through
`describe()` (pure, no I/O, §3) the fields of the rows an applet would emit given the words
typed so far. Completion never runs an applet.

- **`gvnix sh`: built in, no setup.** brush's completion hook asks the registry directly for
  applet names (and `gv-` names), options, option values that are enums (`--sort=`,
  `--format=`, `--emit=`), field names after `--sql`/`--select`/`--out_FIELD=`, port names and
  URI schemes after `--port`, profile names under `~/.gvnix/ports/`. Files and directories
  fall back to brush's own path completion.
- **bash (4 or newer), zsh, fish: `gvnix completion bash|zsh|fish [--plain]`** prints a small
  script that registers the names and calls back `gvnix __complete SHELL LINE` with the line up
  to the cursor. gvnix reads the line itself, so an open quote (`--sql "WHERE si`), `=` and `:`
  mean the same in every shell. The script stays valid across upgrades because the answers come
  from the installed binary.
- The answer: a first line `:files`, `:dirs` or `:none` (what the shell adds itself), with
  ` open` when no space follows; then the words, with a tab and their help for zsh and fish.
- An option that the applet knows only to say "not supported by gvnix yet" is not offered.
- Names the script registers: `gvnix` and every `gv-NAME`. Plain names (`ls`, `cp`) **only
  with `--plain`**, because registering them replaces bash-completion's completions for the
  GNU tools of a user who did not switch. `gvnix install-links --plain` mentions it.
- Install: one line in the shell's start file (`source <(gvnix completion bash)`); no files or
  links per name.
- The shells' own habits stay: bash and fish close the quote after a single match, and fish adds
  a space after a field of `--select`.
- Tests: every kind of word; every option of every applet; every value is one that the applet's
  parser takes; the reading of lines.

## 4. Logical plan

```rust
pub enum LogicalPlan {
    Scan     { applet: AppletRef, args: ParsedArgs, schema: Arc<Schema> },
    Filter   { input: Box<LogicalPlan>, pred: Expr },
    Project  { input: Box<LogicalPlan>, cols: Vec<ProjItem> },
    Sort     { input: Box<LogicalPlan>, keys: Vec<SortKey>, stable: bool },
    Limit    { input: Box<LogicalPlan>, n: u64, offset: u64 },
    Aggregate{ input: Box<LogicalPlan>, group: Vec<Expr>, aggs: Vec<AggExpr> },
    Route    { input: Box<LogicalPlan>, mode: RouteMode, rules: Vec<RouteRule>,
               default_out: PortName, default_err: PortName },
    Applet   { input: Vec<LogicalPlan>, applet: AppletRef, args: ParsedArgs }, // opaque transform
}
```

- **GNU arguments are a front end to the plan.** Examples: `head -n 10` → `Limit 10`, `cut -f1,3` → `Project`, `sort -k2 -n` → `Sort`, `grep x` → `Filter(line REGEXP 'x')`, `uniq -c` → `Aggregate`, `wc -l` → `Aggregate(count)`.
- **Order of application** (normative): GNU arguments → each `--sql` in command-line order → `--select` → routing. Fields a route condition needs are kept internally even when `--select` drops them from the output.
- The plan is `serde`-serializable from day one (needed for F6 distribution).
- **Planning flows forward**: `describe` is called on stage 1, its output schema is passed to stage 2, and so on. **Pushdown flows backward**: the fields and predicates later stages need are pushed upstream. The field need is folded from the end of the whole pipeline (api-0.74): each stage's lowering says what it reads given what its own consumer reads, and a stage's own `--sql`/`--select` is a consumer too, so `ls -lR | sort -k size --select name` asks `ls` for `name, size` only, and a field a later stage sorts on reaches the producer through every stage in between.
- **Projection pushdown**: an applet computes only fields in `present`. Example: `ls -l | cut -f name,size` never calls `getpwuid`.
- **Predicate pushdown** (api-0.28): an applet that declares `FilterSupport::Fields` (the fields it knows before its expensive work) receives the first fragment's top-level `AND` terms on those fields and may skip a row they reject without doing the work or reporting an error about it: `wc *.txt --sql "WHERE file LIKE 'a%'"` opens only the `a*` files, and `ls -l --sql "WHERE name LIKE '%.log'"` stats only the `.log` entries. The query stage still applies the whole `WHERE`, so pushdown only ever saves work. Rows computed from other rows (a total) must not change (04 §2.2). Later: `find` skips descending into directories.

---

### 4.1 `explain`, `--dry-run`, `--stats` (C4.5, built 2026-11-14)

- `gvnix explain 'PIPELINE'`, or `--explain` on any stage of a command, prints the plan and runs nothing (no authorization either, so it works under any policy): per stage as written, how it runs (in process, a legacy child, an external program, or nothing for `--help`/usage errors), whether its input edge carries rows or bytes, its output fields after pushdown, its lowering, any pushed `WHERE` terms (early filter), its `--err_*` routes; then the core's stages after it (`+ query` with the plan chain, output fields and format, `--out_*` routes with their ports; `+ decode` for `from`/`--in`) — an input-side decode (`--in` without `at=output`) is printed as `+ decode first` under its applet — and finally every action the command needs.
- `--dry-run` plans and authorizes like a real run (a refused command exits 126 the same way), prints the plan and `authorization: allowed`, and runs nothing. `--stats` (only with `--dry-run`) adds what is known before running: the regular files the command reads and their total size (paths that do not exist are counted apart). Run statistics proper are F13.
- Port URIs are shown as resolved; a `Secret` resource is shown as "a secret", never its value (port profiles and credentials, C4.9/C6.5, rely on this).

## 5. SQL (`--sql`)

- Every applet's output is an **implicit `FROM`**. A fragment may contain any of `SELECT`, `WHERE`, `GROUP BY`, `ORDER BY`, `LIMIT`/`OFFSET`. A leading `where` keyword is optional in conditions.
- `--sql` may repeat; each one applies to the previous result. `--sql @file.sql` reads the fragment from a file.
- Parser: the `sqlparser` crate (dialect: generic with DuckDB-like functions). Evaluator: our own row evaluator over `Value` (the pilot). DataFusion is reserved for F5.
- Extensions:
  - Size literals: `1K`/`1M`/`1G`/`1T` = powers of 1024 (GNU convention); `1KB`/`1MB`/`1GB` = powers of 1000
  - Duration literals: `500ms`, `30s`, `15m`, `12h`, `7d`, `2w`
  - Durations: `90m`, `1h`, `7d` or `INTERVAL '1 hour 30 minutes'` (api-0.121); `now() - 1h` is a time. Default text rows show times as UTC text and durations as literals; machine formats keep nanoseconds (`CAST(t AS TEXT)` for text).
  - Functions: `now()`, `hostname()` (api-0.140, `uname -n`), `octal(mode)` and `has_mode(mode, '4000'|'u+s'|'/6000')` (api-0.142, `find -perm` bits), `within_last(ts, dur)`, `basename(p)`, `dirname(p)`, `ext(p)`, `lower`, `upper`, `length`, `json_get(v, '$.a.b')`, `regexp_extract`, `regexp_like(s, re [, flags])` (≡ `s REGEXP re`; flags `i`, `m`, `s`, `x`), `coalesce`
  - Operators: `LIKE`, `ILIKE`, `REGEXP`, `IN`, `BETWEEN`, `IS NULL`, `IS ABSENT`
  - Nested fields: `owner.name`, `tags[0]`
  - Plugin functions: `plugin.fn(x)` from loaded `map` plugins (M6)
- **`--select` is shorthand for the most common case** (no SQL quoting needed): `--select name,size,mtime` ≡ `SELECT name, size, mtime`. It accepts `AS` renames (`--select path,owner.name AS owner`) but no computed expressions; use `--sql` for those. The name is `--select`, not `--fields`, because GNU `cut` already has `--fields`. Field positions are resolved once at plan time, so each output row costs O(k) for k selected fields with row storage, and O(k) per *batch* with columnar Arrow (F5). Most of the saving comes from projection pushdown, because upstream applets skip computing unselected fields.
- **Function registry.** Every SQL function comes from one `FunctionRegistry` with three traits: `ScalarFn`, `AggFn`, and `TableFn`. Built-ins, `map` plugin functions (`plugin.fn(x)`), and the table functions of the `sql` applet (`ls(…)`, `from(…)`) all register there. Future function libraries (string, time, JSON, geo, hashing) and user-defined SQL functions (F10) are more registrations, not new mechanisms.
- **Reusable filters.** `--sql @name` looks up `name.sql` on the filter search path (`./.gvnix/filters`, `$GVNIX_HOME/filters`, `/etc/gvnix/filters`) when the name has no `/` or `.sql` suffix; otherwise it is a file path. Parameterized filter macros (`DEFINE FILTER recent(d) AS mtime >= now() - d`, then `--sql "WHERE recent(7d)"`) are F10.
- **Type errors are reported at plan time**, with the field and position. A field that exists in the schema but is `Absent` on this platform (per `platforms`) is a plan-time error naming the platform.

### 5.1 Pattern expressions (M4)

Combining regexes in plain SQL is correct but long (`regexp_like(name,'p1') OR (NOT regexp_like(name,'p2') AND regexp_like(name,'p3'))`), and combining them inside one regex is unreadable. A pattern expression keeps the logic outside the regexes:

```
gvnix ls --sql "WHERE regexp_expr(name, '/\.log$/ or (not /^tmp/i and /2026/)')"
```

- **Atoms** are regexes between slashes, `/…/`, with optional flags after the closing slash (`i`, `m`, `s`, `x`, as `regexp_like`); `\/` is a literal slash. The slashes are needed because `|`, `(` and `)` already mean something inside a regex.
- **Operators:** `not`, `and`, `or` (also `!`, `&`, `|`) and parentheses to any depth. Precedence `not` > `and` > `or`, so `p1 or not p2 and p3` is `p1 or ((not p2) and p3)`.
- **Never merged into one regex.** AND and NOT have no general single-regex form in the `regex` crate (no lookaround), and lookaround engines backtrack. The expression stays a boolean tree whose leaves are compiled regexes: each atom runs in linear time (no backtracking, no runaway CPU on complex combinations), `and`/`or` short-circuit, and the code stays a small parser plus a tree walk. A `RegexSet` pass (all atoms in one scan) is an optional optimization for wide `or` lists, chosen only if a benchmark shows it wins.
- **What it cannot express:** a relation between two atoms ("p1 before p2"); that is a single atom (`/p1.*p2/`).
- **Errors at plan time** with the column: a bad atom, an unknown flag, an unbalanced parenthesis, a missing operand. The pattern expression must be a constant text.
- Lives in `gvnix-sql` (parser and evaluator, registered through the `FunctionRegistry`); no applet API change. The same parser can back a grep-like `--match '/a/ and not /b/'` flag outside SQL later.
- **As built (M4, 2026-11-14).** `gvnix_sql::pattern::parse` (keywords any case; `&&`/`||` accepted too; nesting limit 200) and `regexp_expr(s, expr)` in the registry, bound to a tree of `REGEXP` tests on `s` joined by SQL's three-valued `AND`/`OR`/`NOT` (a NULL or absent `s` gives NULL, so the row does not match). Works wherever an expression does: `--sql`, `--select`, `--out_*`/`--err_*` conditions. Errors name the column inside the pattern expression: `regexp_expr(): pattern column 8: missing operand at the end`.

### 5.2 Generated rows and random values (M4)

`LIMIT` only removes rows, and every `--sql` runs on an applet's output, so a query cannot make rows by itself. Table functions do:

```
gvnix sql "SELECT random_int(1, 16000) AS r FROM range(0, 100)"
gvnix sql "SELECT value, value * value FROM range(0, 100) WHERE value % 7 = 0"
```

- **`range(start, stop[, step])`** is a `TableFn` yielding rows `{value: i64}`, stop exclusive (DuckDB's `range`); **`generate_series(start, stop[, step])`** is the same with `stop` inclusive (Postgres/SQLite). Integer arguments, constant at plan time; `step` 0 is a plan-time error; a negative step counts down. It streams, so `range(0, 1e12) … LIMIT 5` stops after five rows.
- **`gvnix sql`, minimal form (M4):** `FROM <table function>` with the usual `SELECT`/`WHERE`/`GROUP BY`/`ORDER BY`/`LIMIT`. The applet is a source like `seq`: its output has the query's schema and pipes on (`gvnix sql "…" | sort -n`). `FROM ls(…)` and `JOIN` come with the full applet in M6; until then they are refused with a message naming M6.
- **Random scalars:** `random()` (f64 in [0, 1)) and `random_int(lo, hi)` (i64, both ends included, `lo > hi` an error). They are marked **volatile** in the `FunctionRegistry`: evaluated once per row, never constant-folded, never pushed into an upstream applet, never deduplicated between two calls in one query. Volatility is a property every registration declares (default: pure), so later functions (`now()` per statement is *stable*, not volatile) use the same flag.
- **Seed:** `--seed N` (core option) or `GVNIX_SEED`; without one, the seed comes from the OS. One generator per query, rows evaluated in input order, so a seeded run prints the same values every time. That is what the goldens use; the generator is a small fixed algorithm in `gvnix-sql` (not a dependency's default RNG, whose output may change between versions).
- **Not cryptographic.** Docs say so; a `random_bytes()` from the OS is F10 if wanted.
- GNU's answer to "random numbers from a range" is `shuf -i LO-HI -n N` (M5, Qwen); with rows it feeds `--sql` like any applet.
- **As built (M4, 2026-11-14).** `gvnix sql` is the core's: while no applet is named `sql`, the runner splits the query (`gvnix_sql::split_table_source`): the `FROM f(args)` becomes a source stage streaming the function's rows (`{value}`), and the rest of the query (the `FROM` blanked out, so columns in messages stay right) becomes the stage's first `--sql`. So `--emit`, routes, more `--sql`, pipes (`gvnix run 'sql "…" | head'`) and `LIMIT`'s early stop work as for any applet. Arguments are constant expressions (`1e12`, `2 * 3`), checked before anything runs. The generator is SplitMix64, one per stage (its `--sql` and its routes share it); `--seed N` / `GVNIX_SEED` (decimal u64, else exit 2). `ScalarFn::volatile()` marks `random`/`random_int`: never folded, never pushed down as an early filter. `random_int(lo, hi)` with `lo > hi` is NULL per row (arguments may come from fields).

---

## 6. Routing (`--out_*`, `--err_*`)

```bash
du -a /data \
  --out_MaxFiles='size > 1M AND btime >= now() - 7d' \
  --out_Logs='name LIKE "%.log"' \
  --err_Perm='errno = "EACCES"' \
  --port MaxFiles=fd:3 --port Logs=file:logs.txt --port Perm=file:perm.txt  3>big.txt
```

| Rule | Behaviour |
|---|---|
| Order | Conditions are evaluated in command-line order |
| Mode | `RouteMode::First`: the first match wins and routing stops for that row |
| No match | Data rows go to `out` (stdout by default); error records go to `err` (stderr by default) |
| `--err_*` | Matches error records (`gvnix.err@1` schema) |
| Absent/Null field | The condition is false, so the row falls through |
| Unknown field | Plan-time error |
| A port with a condition but no `--port` binding | Plan-time error (rows are never dropped silently) |
| Pushdown | Fields named in route conditions are added to `present` |

- **As built (M4, 2026-11-14).** Rules run after the stage's `--sql`/`--select`, on its rows (a `--select` that drops a field a condition reads is a plan-time error); the fields `--out_*` conditions read are pushed down (computed even if the applet's text does not show them). A port writes what the stage writes: the applet's text (its own formatter instance per port), the `--emit` format, or the port's `?format=`. Side rows (`ls`'s groups) reach every port, so per-group widths and totals stay right. `--err_*` rules test each error record as a `gvnix.err@1` row (`applet`, `path`, `errno`, `code`, `message`, `lineno`): a plain rule takes it off stderr, a copy rule leaves it there too, and the stage's exit status still reports the error. Applets fill `errno` with `ErrRecord::new(…).io(&e)` (api-0.32); `soft_error` always did. Every rule's port must be bound, every bound port used, and a port takes rows or error records, not both: all plan-time errors (exit 2), before anything opens. `--port out=URI` (last stage only, not with `>`) and `--port err=URI` (not with `2>`) rebind the defaults: they are a last catch-all rule, so the rows no rule took, or every error record not routed elsewhere, go to that port with its format, `append=` and `on_error=` (warnings that are not records stay on stderr).
- **`--routes @NAME` / `--routes FILE` (M4).** Rules and bindings in YAML: `version: 1` (optional), `rules:` a list of `{out: P | err: P, when: COND, copy: BOOL}` in order, `ports:` a map `P: URI` (URIs or `@scheme/name` profiles). Unknown keys are errors. `@NAME` (no `/`, no `.yml`/`.yaml`) is `routes/NAME.yml` (or `.yaml`) on the search path (§10.1); anything else is a path. The file's rules come before the command line's (first match wins, so the command line adds to a file, it cannot pre-empt it); a command-line `--port P=` replaces the file's `P`. Reading the file is a `gvnix.routes.read` action.
- Internally, routing is the `Route` plan node with a `PredicateMatcher`. The standalone `triage` applet (named `route` until 2026-12-08) uses the same node.
- `Matcher` is a trait. In the pilot only `PredicateMatcher` and `CompositeMatcher` exist; `RadixMatcher`, `AhoCorasickMatcher`, `RegexSetMatcher`, and `HashMatcher` are F8. The planner may later swap in a faster matcher automatically, with no syntax change.
- **Copy rules (`+=`, M4; owner's decision 2026-11-14, moved up from F8).** `--out_X+='cond'` copies each matching row to port X *and* lets it go on: to the later rules, then to `out` (stdout or the next stage), as `tee` does. `--out_All+='TRUE'` copies everything. A plain `--out_X='cond'` stays first-match-wins (`RouteMode::First`): a row it takes goes nowhere else. Copy and plain rules mix in command-line order (a row may be copied several times and then taken by one plain rule). Copies see the rows after `--sql`, the same rows that go on. `--err_X+=` copies error records the same way.
- `Goto` (jump to a later rule) is F8.
- An applet whose own CLI uses one of the exact reserved names lists it in `CLAIMED_OPTIONS` (04 §8, owner's decision 2026-11-14): the splitter leaves it to the applet, and the gvnix meaning follows the `--gvnix` marker.
- The argument splitter claims the reserved prefixes `--out_`, `--err_`, `--port`, `--sql`, `--select`, `--emit`, `--in`, `--profile`, `--routes`, `--seed`, `--schema`, `--dry-run`, `--stats`, and `--explain`. A CI check rejects any applet flag that collides with them, unless the applet claims it (above).

---

## 7. Ports and URIs

```bash
--port Logs=big.txt                          # bare path → file:
--port Logs=file:///var/out/logs.jsonl?format=jsonl
--port Big=fd:3
--port Drop=null:
--port Out=stdout:   --port Err=stderr:
# F4: unix://, tcp://, https://, mqtt://host/t/{field}, nats://, kafka://…?key=f&ack=all, sqlite://, postgres://@profile_entry
```

```rust
pub trait SinkFactory: Send + Sync {
    fn scheme(&self) -> &'static str;
    fn actions(&self, uri: &Url) -> Vec<Action>;          // e.g. port.write on Path / Host
    fn open(&self, uri: &Url, schema: &Arc<Schema>, ctx: &PortCtx) -> Result<Box<dyn OutPort>>;
}
pub trait SourceFactory: Send + Sync { /* same shape, returns InPort */ }
```

- Common query parameters: `format`, `batch`, `compress`, `key`, `cred`, `on_error`. Built in M4: the local schemes (`file:`, `file:///`, a bare path, `fd:N`, `null:`, `stdout:`, `stderr:`; a bare word with a colon is a scheme, so write `file:a:b` for such a path), `format=`, `append=true`, `on_error=fail|drop|port:NAME`, and `compress=auto|none|gzip|bzip2|xz|zstd` (F47, 2027-01-02: `auto` packs by the ending of the name, unless the data is packed already, and unpacks an S3 input by its first bytes, except for the checksum applets and those with `InputKind::Bytes` other than `from` and `tr`; not on error records or message ports; an interrupted packed file is ended properly, an object is abandoned). `in=` may be given several times (S3, `file:`; `port.read` on the path) and takes `on_error=fail|skip`, `order=input|any`, `*` and `**` in the key or `*` in the path (`s3.get` is authorized and audited for each object found) and `parallel=N` (4; a thread per input reads, unpacks and decodes, blocks of rows go over a bounded channel): text applets get the inputs joined, `from FORMAT` and `--in FORMAT` decode each with its own fields, merged by name over the fields the query reads (`gvnix-runner/src/{inputs,decode}.rs`). An archive is refused among several inputs. As the only one it is the input of `tar` or `unzip`, as bytes: `tar` reads it as it comes; a zip has its index at the end, so `unzip -` stores it first, 8 MiB in memory and then in a temporary file without a name, up to `--max-input` (8 GiB), whether it comes from S3, http or a pipe; a file is opened by its name instead (`unzip a.zip`). `fail` (the default) stops the stage at the failed write with `<applet>: --port X: write error: …` (exit 1); `drop` discards the port's rows from then on; `port:Y` sends them to port Y of the same stage, and a port so backed writes through so the failing row itself reaches Y. File ports are `port.write` actions on their path, authorized with the rest of the plan.
- `on_error=fail|drop|retry:N|port:Name` (dead-letter port).
- **Unbounded sources** (Kafka, NATS, and so on, F4) never send `Eos`. The planner rejects `ORDER BY`, `uniq`, `wc`, and other whole-input operators on them until windowing exists.
- Network schemes run their async client on a shared runtime thread behind a bounded channel, so `send` still blocks and backpressure is preserved.
- **Exec profiles (F14, placeholder).** Thread and I/O settings for a run (workers per splittable stage, ordered or unordered merge, batch size, queue depth, async runtime threads and network concurrency, memory budget, per-stage overrides, `stats: true` for F13) live in `$GVNIX_HOME/exec/<name>.yml` (YAML or JSON) and are selected by an environment variable set before the command, placeholder `GVNIX_EXEC=@<name>`; the variable's name and the file's keys are decided when F14 is scheduled. They are never command-line options, so they cannot collide with applet options. Until then nothing reads the variable; designs must not take the name for anything else.

### 7.1 Port profiles (reusable named ports)

Ad-hoc URIs stay for one-off use. For anything reused across commands, define a **port profile** once and refer to it as `@<scheme>/<name>`:

```
$GVNIX_HOME/ports/            # GVNIX_HOME defaults to ~/.gvnix
  pg/analytics.yml           # base definition
  pg/analytics.prod.yml      # overlay, picked by --profile prod / GVNIX_PROFILE=prod
  mqtt/sensors.yml
  file/daily-logs.yml
  tcp/collector.yml
  sqlite/local.yml
  fd/three.yml
  udp/metrics.yml
```

```yaml
# ~/.gvnix/ports/pg/analytics.yml
kind: postgres            # must match the directory name
version: 1                # profile format version
host: pg-dev.lan
port: 5432
database: metrics
table: big_files
user: dev
password: "…"             # inline allowed in the initial release (file must be 0600, owned by the user)
# password_ref: "@cred:pg_analytics"   # preferred later: resolved by the secrets chain (§10)
options: { batch: 500, format: msgpack, on_error: "port:Dead" }
```

```bash
--port Big=@pg/analytics                    # reuse
--port Big=@pg/analytics?table=other        # override parameters for this run
--port Big=postgres://pg1/metrics?…         # ad-hoc, unchanged
```

| Rule | Behaviour |
|---|---|
| Resolution order | command-line query parameters > overlay `<name>.<profile>.yml` > base `<name>.yml` |
| Search path | `./.gvnix/ports` (project) → `$GVNIX_HOME/ports` → `/etc/gvnix/ports` (system / read-only container mount); first match wins |
| Validation | Each scheme defines a config schema (serde, `deny_unknown_fields`); a typo like `pasword:` is an error |
| Secrets | Each scheme lists its secret keys (`password`, `token`, `sasl_password`, `key`, …). They load as `SecretString` even when inline, and are masked in `explain`, audit, errors, and `ports show` |
| Permissions | A profile with an inline secret must be 0600 and owned by the user, or it is refused |
| Auth | Reading a profile is an action (`port.profile.read`, Resource::Secret if it holds secrets). The port's own actions come from the resolved spec. Policy can allow `@pg/analytics` while denying ad-hoc `postgres://` URIs |
| Result | A profile and an ad-hoc URI both resolve to the same internal `PortSpec`, so factories, routing, and applets can't tell them apart |

**As built (M4, 2026-11-14, C4.9).** Profiles exist for the local schemes: `file` (`path`), `fd` (`fd`), `null`, `stdout`, `stderr`; each also takes `kind`, `version: 1` and `options: { format, append, on_error, batch }` (`batch` is for F4). The overlay `<name>.<profile>.yml` sits next to the base and is laid over it key by key; a profile with no overlay file is the base. Names are letters, digits, `_ . -` (no path tricks). The 0600 rule is checked per file that holds a secret key; the local schemes have none, F4's network schemes declare theirs (`password`, `token`, …). Reading a profile is `port.profile.read` on each file read, plus one on `Resource::Secret("<scheme>/<name>")` when it holds a secret. Every error is a plan-time error (exit 2) naming the file.

**`gvnix ports` as built (C4.10):** `list` (search order; overlays; a profile hidden by an earlier directory is marked shadowed), `show SCHEME/NAME [--profile P]` (the files read, the merged settings with secret values as `***`, and the URI it resolves to), `check` (every profile and every overlay; exit 1 on a problem), `test SCHEME/NAME` (opens and closes without writing: an existing file opens for appending, a new one is not created and its directory must exist, an `fd:` must be open), `new SCHEME/NAME [--here]` (a template under `$GVNIX_HOME/ports`, or `./.gvnix/ports`, mode 0600, never overwriting). `GVNIX_PROFILE` applies as on the command line. Messages name keys, never values: a canary test checks that a value never appears in any of their output.

CLI: `gvnix ports list`, `gvnix ports show <scheme>/<name>` (secrets masked), `gvnix ports check` (validate all files), `gvnix ports test <scheme>/<name>` (open and close the connection only), `gvnix ports new <scheme>/<name>` (writes a template with 0600).

**`s3` ports (designed 2026-12-06; owner, same day: a preview in release 0.1).** One S3 object per
port, for input and output: any applet reading a port reads it, any output port writes one,
and `from`/`to` get it for free. Formats are the existing ones (`?format=`; for `to`,
`--compress`).

```yaml
# ~/.gvnix/ports/s3/archive.yml        (no secret inside: no 0600 rule for this file)
kind: s3
version: 1
bucket: logs-archive
region: eu-central-1
endpoint: https://s3.eu-central-1.amazonaws.com   # or MinIO/Ceph: http://minio.lan:9000
path_style: false                                 # true for most S3-compatible servers
credential: "@cred:archive-s3"                    # fields access_key_id, secret_access_key[, session_token]
options: { format: jsonl }
```

```bash
--port In=s3://logs-archive/2026/12/06.csv?format=csv&cred=archive-s3
--port Out=@s3/archive?key=daily/2026-12-06.jsonl.zst
```

- **Credentials:** `@cred:NAME` from the secrets chain (§10): the 0600 secrets file or
  `GVNIX_CRED_*` env, bound to the endpoint's host (`hosts:`), never inline in a profile or URI
  (refused). Encrypted secrets: §10.
- **Read:** a streamed GET (ranged retries after a dropped connection; the object's ETag pinned
  so a changed object is an error, not a mixed read). **Write:** a multipart upload streamed from
  the stage (part size grows with the stream), completed at end of stream, **aborted** on error
  or cancellation: never a half-written object; a plain PUT when the stream fits one part.
- **Actions:** `s3.get` / `s3.put` on `Resource::Net` (`s3://bucket/key`), plus `net.connect` on
  each resolved address (api-0.118), plus `secret.read` of the credential; all audited.
- **Client:** decided when it is built. tokio is acceptable (owner, 2026-12-06: a gateway of ours
  moves into the gvnix ecosystem later, so axum/tokio come anyway; `gvnix sh` already runs on tokio),
  which makes Apache Arrow's `object_store` (S3, GCS, Azure) a candidate next to a small own
  SigV4 client; either must connect through `net_connect` so policy and audit apply.
- **Not in the first step:** prefixes and listings (`s3://bucket/logs/2026-12-*`, an `s3 ls`),
  presigned URLs, server-side encryption options beyond the bucket's default.
- **Tests:** an in-process fake S3 in CI (SigV4 checked, multipart, abort, a dropped
  connection); a real S3 server in rootless podman for a manual end-to-end run
  (`tools/s3/manual-check.sh`: RustFS by default, SeaweedFS with `S3_SERVER=seaweedfs`, both
  pinned by digest, data under /1/s3; MinIO no longer publishes images).

**As built (preview, api-0.125, 2026-12-06).** Client: an own synchronous one (`gvnix-s3`):
SigV4 (pinned to AWS's examples and to botocore), HTTP/1.1, one connection per request made
by the runner's connector, so every connection is the stage's `net.connect` (policy, audit,
`GVNIX_TEST_RESOLVE`). TLS by rustls + ring with the system's roots, **Linux only** in 0.1
(ring needs a C compiler for the target; elsewhere an `https` endpoint is refused, `http`
works). Binding: `--port out=URI` (the last stage's output, as for files) and `--port in=URI`
(the first stage's input instead of stdin; not with `<`); alone, without a
query, a format or another rule, `out=` on a file, a descriptor or an S3 object gets a text
command's own bytes, as `> FILE` would (so `gzip --port out=s3://…` writes a whole file); routed ports (`--out_X`) take S3
too; `--err_X` ports do not (refused). Defaults: region `us-east-1`; AWS's endpoint
virtual-hosted, any other endpoint path style (also forced for dotted bucket names over
https). An output is a single PUT up to 8 MiB, else a multipart upload in 8 MiB parts;
committed at the end of the stream when no write failed and the status is below 128 (a stage
that exits 1, like `grep` without a match, still writes its object, as `> file` keeps it);
cancelled, killed or failed: aborted (a process killed by SIGKILL leaves an incomplete
upload; a bucket lifecycle rule removes those). Actions `s3.get`/`s3.put` on
`Resource::Host("s3://bucket/key")`. A private CA per endpoint (api-0.126): `ca=PATH` / profile `ca:` replaces the
system's roots for that endpoint only (`s3.ca.read` on the file). Not yet: `gvnix ports test`
reaching S3, anonymous (public) reads, a configurable part size.

#### 7.1.2 MQTT out-ports (preview in release 0.1)

Owner 2026-12-06: alarms. Background scans (`df`/`ps`/`tail -F` with `--sql`) in a `gvnix sh`
loop or a systemd timer publish the rows that match to an MQTT broker. Output only.

```bash
gvnix df --sql "SELECT hostname() AS host, * WHERE use_pct > 90" --port 'out=mqtt://broker.lan/alarms/{host}/disk?cred=mq'
gvnix tail -F /var/log/auth.log --sql "SELECT line WHERE line LIKE '%Failed password%'" \
     --port 'out=@mqtt/alarms?topic=auth/failed'
```

```yaml
# ~/.gvnix/ports/mqtt/alarms.yml
kind: mqtt
version: 1
broker: mqtts://mqtt.example.net:8883   # mqtt:// (1883) or mqtts:// (8883, TLS)
topic: alarms/{host}                      # a template: {field} as in fmt:
qos: 1                                    # 0 or 1
retain: false
credential: "@cred:mq"                    # fields username, password; none: anonymous
# will: '{"state":"unknown"}'             # api-0.135: published if the connection is lost
# keepalive: 60                           # seconds; default 60 with a will, else 0 (off)
ca: ~/.config/ubox-mqtt/ca.pem            # a private CA for this broker only
options: { format: jsonl }
```

- **One line or one row, one message.** A topic that names no field gets what a file port
  would (the applet's text, `--emit`, `format=`), one message per line (`seq 3` → `1`, `2`,
  `3`; `tail -F` → each log line). A topic with `{field}`s (the `fmt:` syntax; the fields are
  pushed down like route fields) needs the row: each row is encoded on its own, jsonl by
  default (without the newline), or `format=csv|tsv|msgpack|cbor|bson|fmt:TEMPLATE`
  (`format=text` is refused there). A rendered topic that is empty, has `+`, `#` or NUL, or is
  over 65535 bytes fails the stage, naming it; the batch is checked before any of it is sent:
  a row never publishes to a wildcard. `format=` is taken as written (as for files); the
  scheme's own values (`topic=`, `cred=`, …) are %-decoded.
- **Delivery.** MQTT 3.1.1. QoS 1 (default): every message is acknowledged (PUBACK) before
  the stage's next batch; QoS 0: fire and forget. `retain=true` keeps the last message per
  topic on the broker. A connection found dropped is opened again once and the
  unacknowledged messages are sent again with DUP (at-least-once). A second failure fails
  the stage. At the end: DISCONNECT.
- **Will and keepalive (api-0.135, F34, `retry` watching a service):**
  - `will=TEXT`: what the broker publishes to the port's topic, with the port's QoS and
    retain flag, when the connection is lost without a DISCONNECT (a crash, a dead node or
    network). It needs a topic without `{field}`s. Example:
    `will={"state":"unknown"}` with `retain=true` and `format=jsonl`.
  - `keepalive=S` (seconds): a pinger thread pings a connection idle for S/2, so the broker
    notices a dead client within 1.5 × S. An answer that takes longer than S means a dead
    connection. The default is 60 with a will, else 0 (off: a `tail -F` may be idle for
    hours).
  - **After a reconnect** by the pinger (1 s, doubling, up to S, between tries), the last
    retained message of each topic (up to 256 topics) is sent again, so a will the broker
    published meanwhile is replaced by the current state.
  - **A polite end** (the applet finished, or caught SIGINT/SIGTERM with
    `ctx.catch_stop_signals()`) sends DISCONNECT, so the broker discards the will. SIGKILL,
    a crash or a dead node leaves the will.
- **Client:** own, synchronous (`gvnix-mqtt`), publish only, through the runner's connector
  (`net.connect` per resolved address, as S3); TLS as S3's (rustls, Linux only in 0.1; `ca=`).
  Client id `gvnix-<host>-<pid>` unless `client_id=`; clean session.
- **Actions:** `mqtt.publish` (Write) on `Resource::Host("mqtt://broker/topic-template")`,
  `net.connect`, `secret.read` of the credential, `mqtt.ca.read` for `ca=`.
- **As built (api-0.127, 2026-12-06):** as above. Errors read `<applet>: --port out: write
  error: mqtt://broker: …` and exit 1 (a refused login: `the broker refused the connection: bad
  user name or password`; the password is never shown). Rows are batched (up to 1024, or
  when the applet flushes, as `tail -F` does while it waits), so a quiet stream publishes at
  once. A cancelled run waits up to 30 s for acknowledgements in flight.
- **Not in the preview:** subscribing (an in-port), QoS 2, MQTT 5 properties, a will on a
  topic with `{field}`s, a persistent session or an outbox that survives the process.
- **Tests:** an in-process fake broker in CI (CONNECT auth, PUBACK, a dropped connection);
  mosquitto in rootless podman for the manual end-to-end run (`tools/mqtt/manual-check.sh`).

#### 7.1.3 NATS ports (preview in release 0.1)

Owner 2026-12-09: MQTT is mostly homes and IoT; service back ends run NATS (or Kafka, heavier).
So F34's second broker comes into 0.1 as a preview: out-ports (core publish, JetStream with
acknowledgements, key-value puts with a heartbeat) and a subscribe in-port. Kafka stays F4.

```bash
gvnix df --sql "SELECT hostname() AS host, * WHERE use_pct > 90" --port 'out=nats://nats.lan/alarms.{host}.disk?cred=nats'
gvnix tail -F /var/log/auth.log --sql "SELECT line WHERE line LIKE '%Failed password%'" \
     --port 'out=nats://nats.lan/auth.failed?js=true&cred=nats'          # stored by a stream
gvnix retry --every 30s --sql "SELECT hostname() AS host, *" \
     --port 'out=nats://nats.lan/{host}.web?kv=health&heartbeat=30&cred=nats' \
     'curl -fsS http://localhost:8080/health'                                    # latest state
gvnix cat --port 'in=nats://nats.lan/alarms.>?max=100&cred=nats' --in jsonl \
     --sql "SELECT host, use_pct WHERE use_pct > 95"
```

```yaml
# ~/.gvnix/ports/nats/alarms.yml
kind: nats
version: 1
server: nats://nats.example.net:4222   # nats:// only; TLS as below
subject: alarms.{host}                   # a template: {field} as in fmt:
credential: "@cred:nats"                 # fields username, password; or token; none: anonymous
ca: ~/.config/ubox-nats/ca.pem           # a private CA for this server only
# tls: true                              # see "TLS"
# js: true                               # JetStream: wait for the stream's acknowledgement
# kv: health                             # or a key-value bucket: the subject is the key
# heartbeat: 30                          # with kv: put the last value again every 30 s
options: { format: jsonl }
```

- **URI.** `nats://HOST[:PORT]/SUBJECT` (port 4222), or `subject=` (%-decoded). Parameters:
  `cred=`, `ca=`, `tls=`, `name=` (the connection's name, default `gvnix-<host>-<pid>`),
  `js=true`, `expect_stream=NAME`, `kv=BUCKET`, `heartbeat=S`, `timeout=S` (default 30) and,
  on an in-port, `queue=`, `max=`, `idle=`, `for=`. `format=` and `on_error=` as for any port.
- **TLS.** NATS starts in clear text and the client switches to TLS after the server's INFO.
  gvnix switches when the server requires it, or when `tls=true` or `ca=` is given. **With a
  credential TLS is required** (a server that does not offer it is refused, so a password is
  never sent in clear by a server's say-so), unless `tls=false` is written. TLS as S3's
  (rustls, Linux only in 0.1, `ca=`); the certificate must name the host. Not in the preview:
  the server's `handshake_first` mode, client certificates.
- **Subjects.** Out-ports: like MQTT topics, a subject that names no field gets the applet's
  text, one message per line; one with `{field}`s gets one message per row (jsonl unless
  `format=`). A rendered subject that is empty, has an empty token (`a..b`, a leading or
  trailing dot), a wildcard character (`*`, `>`), white space or a control character, or is
  over 4000 bytes fails the stage, naming it; a message over the server's `max_payload` (from
  INFO) too. The batch is checked before any of it is sent. A field value with dots becomes
  several tokens (a host `web1.lan` in `alarms.{host}` is `alarms.web1.lan`). A template
  names fields of the row: `hostname()` (api-0.140) makes a `host` field, `SELECT hostname()
  AS host, *`.
- **Delivery, core (default).** `PUB` per message; after each batch a `PING`, and the stage
  goes on at the `PONG`: the server has taken every message before it, and an `-ERR` it sent
  meanwhile (a permission violation, a payload too big) fails the stage with the server's
  words. Core NATS delivers to the subscribers there are at that moment, at most once. A
  connection found dropped is opened again once and the batch since the last `PONG` is sent
  again (so a subscriber may see a message twice); a second failure fails the stage.
- **Delivery, JetStream (`js=true`).** Each message is `HPUB` with a reply inbox and a
  `Nats-Msg-Id` header (`<name>-<start time>-<n>`); the stage waits for every acknowledgement
  of the batch (`{"stream":…,"seq":…}`). An error answer (`expect_stream` mismatch, a full
  stream) fails the stage with the server's description; no stream on the subject fails it as
  `no JetStream stream stores SUBJECT`. After a reconnect the unacknowledged messages are sent
  again with the same ids, so the stream drops the copies it already has (within its
  duplicate window, 2 min by default): stored once.
- **Key-value (`kv=BUCKET`).** The subject template is the key (`{host}.web`); a put is a
  JetStream publish to `$KV.BUCKET.KEY`, acknowledged as above. Keys: `[-/_=.a-zA-Z0-9]`, no
  leading or trailing dot, not `_kv…`; the bucket `[a-zA-Z0-9_-]`. A consumer watches the
  bucket and sees the latest state per key (F34; MQTT's retained message).
  - `heartbeat=S` (kv only): a thread puts the last value of each key (up to 256 keys) again
    when S seconds passed since its last put. With a bucket created with a TTL of about
    3 × S (`nats kv add health --ttl 90s`, and on NATS 2.11+ `--marker-ttl` so watchers are
    told), a key whose writer died disappears: silence becomes "unknown", as MQTT's last will.
  - A polite end leaves the last value (`retry`'s stopped row says so).
- **In-port (subscribe).** `--port in=nats://HOST/SUBJECT` (wildcards allowed: `alarms.*.disk`,
  `alarms.>`; `queue=GROUP` shares the messages among the group's members): the first stage
  reads the messages instead of stdin, each payload followed by a newline unless it ends in
  one (a payload with newlines inside is several lines; send jsonl). It ends after `max=N`
  messages, `idle=S` seconds without one or `for=S` seconds, or when the run is stopped
  (SIGINT, as `tail -F`); with none of the three it never ends, so the stage is unbounded (02 §13.2: `ORDER BY`,
  `GROUP BY` and aggregates are refused before anything runs; `WHERE`, `SELECT`, `DISTINCT`
  and `LIMIT` stream). A dropped connection is opened again (1 s, doubling, up to 30 s) and
  the subscription made again; core NATS keeps nothing for a client that is away, so what was
  published meanwhile is lost. Durable JetStream consumers and KV watches are planned, below.
- **Planned for a later release** (owner 2026-12-23: "can't we have last retrieved event, just like
  last-known-offset in kafka"). Names may still change until built.
  - `in=nats://HOST/SUBJECT?durable=NAME`: a durable pull consumer. The **server** keeps the
    last confirmed event under NAME, so a reader that comes back, on this host or another,
    continues after it. `from=new` (default) or `from=all` says where a NAME starts the first
    time. The subject needs a stream; none is an error, not a silent core subscription.
  - An event is confirmed only after the stages after it have taken it, so a reader that is
    killed sees it again: at least once, never lost. Rows therefore carry the stream sequence.
  - A stream deletes old events (age, size). When the next event is not the one after the last
    confirmed, the reader says how many are gone, on stderr, and goes on.
  - `in=nats://HOST/KEY?kv=BUCKET`: the key's latest value, then the end; `watch=true`: the
    latest value, then each change. `KEY` may have wildcards. A deleted or expired key is a
    row that says so: this is how a missing heartbeat is noticed.
  - A reader sends its own PING after 30 s of silence and reconnects when no PONG comes: 0.1.0
    waits for ever on a connection that died while the machine slept (found 2026-12-23).
  - `subject=true`: each jsonl message gains the field `_subject`.
  - Policy: the same `nats.subscribe` action; the consumer's name is part of what is audited.
- **Client:** own, synchronous (`gvnix-nats`): INFO, CONNECT (`verbose` off, `headers` and
  `no_responders` on), PUB, HPUB, SUB, UNSUB, PING/PONG both ways (the server's pings are
  answered while the stage is idle, so a quiet `tail -F` keeps its connection), MSG, HMSG,
  `-ERR`. Connections through the runner's connector (`net.connect` per resolved address, as
  S3 and MQTT). Only the named server is used: the cluster addresses INFO advertises
  (`connect_urls`) are ignored, so policy sees every host gvnix talks to.
- **Actions:** `nats.publish` (Write) on `Resource::Host("nats://host/subject-template")`
  (`nats://host/$KV.BUCKET.key-template` for kv), `nats.subscribe` (Read) on
  `Resource::Host("nats://host/subject")`, `net.connect`, `secret.read` of the credential,
  `nats.ca.read` for `ca=`.
- **Not in the preview:** NKEY seeds and JWT `.creds` files (Synadia Cloud, decentralised
  auth), JetStream consumers, KV reads and watches, request-reply, the JetStream domain or API
  prefix, WebSocket. They come with the official client in gvnix-gw (F37) or after 0.1.
- **Tests:** an in-process fake server in CI (INFO, CONNECT auth, PUB/PING/PONG, `-ERR`,
  JetStream acknowledgements and duplicates, MSG for subscriptions, a dropped connection);
  nats-server in rootless podman (JetStream, TLS from the local CA) for the manual end-to-end
  run (`tools/nats/manual-check.sh`).

---

#### 7.1.4 Telegram ports (since 0.1.6)

Owner 2026-12-31: messages to developers, DevOps and system administrators of critical systems, with only the
bot's token among our secrets. An out-port; gvnix takes no commands from a chat.

```yaml
# ~/.gvnix/ports/telegram/ops.yml
kind: telegram
version: 1
chats: [-1001234567890, 55501234]     # a group and a person; or one
credential: "@cred:ops-bot"           # field token
options: { format: "fmt:{host}: {target} is {use_pct}% full" }
```

- **URI.** `telegram://CHAT[,CHAT]`: a number, or the `@name` of a public group or channel. Parameters:
  `cred=`, `chat=`, `silent=`, `each=`, `max=` (10), `timeout=` (60 s), `thread=` (a topic of a group) and
  `api=` (one's own Bot API server; https, or http on this computer).
- **One message for what comes at one time**, cut at line ends at 4096 UTF-16 units; `each=true` for one a
  line. Nothing or only white space sends nothing. Plain text without link previews: names and log lines come
  from others, and must not become formatting or a hidden link.
- **At most `max` messages a run**, then "… and N more lines, not sent". In a command that keeps running the
  count begins again after an hour: a watcher must not fall silent for good.
- **Delivery.** At most one message a second to a chat. 429 is waited out as long as Telegram says, no answer
  and 5xx are tried again, all within `timeout`. A message whose answer was lost may arrive twice. A chat
  that fails does not keep the message from the others; the stage then exits 1. A group that got a new number
  (it grew into a supergroup) is followed, with a note.
- **The token** is part of each request's path, so no message shows a path. Its form is checked before use.
- **Actions.** `telegram.send` on each `telegram://CHAT`, `net.connect`, `secret.read`; `telegram.read` for
  `gvnix ports test` (the bot's name) and `gvnix ports chats` (numbers of the chats that wrote to the bot in
  the last day; the messages are left where they are).
- **Tests:** a fake Bot API server (`crates/gvnix-cli/tests/telegram.rs`).

#### Schemas of an input (since 0.1.9)

`schema: "@NAME"` in the profile of a `file`, `s3`, `http` or `nats` port, or (not for `nats`) a list `schemas:` of `{schema, from, key, has}`,
of which each input takes the first that fits: `from` is the earliest date in its name (`2027-01-03`, `2027/01/03`, `20270103`,
`year=2027/month=01/day=03`), `key` a pattern for its key or path, `has` fields in its first 100 records. Precedence: `?schema=@NAME|FILE|none`,
`--schema`, the profile. One schema for all inputs is the same as `--schema`, checked before the command runs. With several, the fields are known
when the inputs are open, and are put together by name as those of any inputs; declared text stays text. `--schema-required`: an input that no
schema is for is an error (`on_error=skip` passes it over). Every schema file named is read at plan time (`gvnix.schema.read`).

`select: LIST` (profile, an entry of `schemas:`, or `?select=`; not for `nats`) is a select list that runs on each record of one input before the
merge. Expressions row by row only: no aggregates, `WHERE` or `LIMIT`. Unlike in `--sql`, `*` leaves out the names that the list makes, and a field that the
input lacks is NULL even in double quotes (never the text). Only what the query reads is computed; only that has to agree between inputs.
Precedence: `?select=`, the entry's, the profile's.

**On top of the data.** A line of JSON lines whose only member is `$gvnix_schema` is no record: it holds `{"fields":[…]}` as a schema file does (at most 64 KiB and 1000
fields). `--emit jsonl+schema` (also `?format=`) writes it first. It counts after what the reader declares (`?schema=`, `--schema`, the profile) and before the first records.
The same line again is passed over (files after each other); a different one, or one after records, is an error. As an input may bring it, `--schema-required`
refuses JSON lines when they are opened (status 1), other formats at plan time (status 2).

#### 7.1.5 Web inputs (since 0.1.9)

`--port in=https://HOST/PATH?QUERY#cred=NAME&ca=PATH&on_error=skip` (or `http://`), and profiles of kind `http` (`url:`, `credential:`,
`ca:`). Input only.

- **The `#`.** A query is the server's, and a signed address must arrive unchanged. What follows a `#` is never sent to a server, so our
  parameters are there. One of ours in the query (`?cred=`) is refused with that explanation.
- **Logins.** `username` and `password` (Basic) or `token` (Bearer), bound to the host, sent only to the same scheme, host and port: not
  after a redirect elsewhere. Over http only to this computer. `user:password@` in the address is refused.
- **Redirects:** at most 10, never from https to http. Each is an action `http.get`, each connection a `net.connect` on its address.
- **The query is not shown:** messages, `source`, `explain`, actions and the audited command line have `?…` or `?***`.
- **Lost connections.** Taken up again with `Range` and `If-Range` (a strong `ETag`, else `Last-Modified`); without these, or when the
  file changed, an error. 429 and 5xx are tried three times. 30 s without data is an error.
- Actions: `http.get`, `http.ca.read`, `net.connect`, `secret.read`.

## 8. Transport

```rust
pub trait InPort: Send  { fn schema(&self) -> Option<Arc<Schema>>; fn recv(&mut self) -> Result<Option<Message>>; }
pub trait OutPort: Send { fn send(&mut self, m: Message) -> Result<(), SendError>; fn close(&mut self, st: Status); }
// Multiplexed transports (F3) carry several logical ports over one connection, demultiplexed by Envelope.port.
pub enum SendError { Closed, Io(io::Error) }      // Closed replaces SIGPIPE
pub trait Transport: Send + Sync { fn open(&self, spec: &ChannelSpec) -> Result<(Box<dyn OutPort>, Box<dyn InPort>)>; }
pub enum PortAddr { Local, Unix(PathBuf), Shm(String), Remote(Url) }
```

| Transport | Phase | Mechanism | Serialization |
|---|---|---|---|
| `InProc` | Pilot | Bounded `crossbeam_channel` | None (`Arc` handoff) |
| `Ipc` | F3 | Unix socket / memfd ring; named pipes on Windows | Arrow IPC or msgpack via `Codec` |
| `Net` | F3 | QUIC (gvgw) | Arrow IPC with length-prefixed framing |

Rules: `send` blocks when the channel is full. `Closed` means the downstream reader is gone; the applet must stop promptly and return success. This is the `head` case: `yes | head -1` must terminate. `Eos` carries the status so `pipefail` works. Applets are synchronous; async exists only inside transport implementations.

### 8.1 Control bus (out-of-band signals; designed now, built with F4/F14)

Cancellation is one case of a wider need: signals that concern a whole pipeline or tree, or one stage of it, and are not tied to a position in the data. Examples are pausing and resuming when a disk or network sink struggles, reloading tunables at runtime, draining an unbounded source, and asking for a stats snapshot. They travel on a **control bus**, never as ad-hoc shared state between applets.

```
RunCtx ── Arc<ControlBus>                           (today: Arc<AtomicBool>, private)
  doorbell: AtomicU64 = [ seq: u32 | pending: u32 ]
     seq      id of the latest event: unique, increasing, wrap-safe comparison
     pending  OR of the kinds raised and not cleared: CANCEL, DRAIN, PAUSE, RELOAD, SNAPSHOT, …
  log:  append-only ring of Event { seq, kind, target: all | stage | port, origin, payload }
```

- **Compatibility (normative).** `RunCtx::cancelled() -> bool` stays, with the same meaning and cost: `doorbell.load(Relaxed) & CANCEL != 0`, one load. `ctx.sleep` keeps returning `Flow::Stop` on cancel. Existing applets compile and behave unchanged. The field is private, so the swap is not a contract change. New calls are additions: `ctx.stop_reason()` (cancel vs drain), `ctx.events_since(&mut cursor)` (read only when `seq` moved), `ctx.tunable(key)`.
- **Publishing.** The event is written to the log first, then `seq` and `pending` change in one `Release` store. Readers load with `Acquire` before reading the log, so a reader never sees a `seq` whose event is missing. Several events never overwrite each other: each reader keeps a cursor into the log, and the id doubles as a generation number, so a slot is reused only after every cursor has passed it.
- **The core does most of it, so applets need no code.**
  - `PAUSE`/`RESUME`: applet I/O goes through the core (`Input`, `Output`, ports), so a paused stage blocks inside the core's next read or send. Every applet gets pause for free, and backpressure behaves as usual.
  - `RELOAD`: the core owns batch size, queue depth, worker count (F14), async concurrency (F4) and memory budget. A reloaded exec profile is validated first and applied at the next batch boundary; an invalid one is rejected with an event and the old values stay. Applet-specific tunables are opt-in through `ctx.tunable(key)` and `RELOAD` events.
  - `CANCEL` (hard stop) and `DRAIN` (finish the current batch, flush, send `Eos`) are raised by the runner, from signals, deadlines, a failed stage (`origin` says which), or a source asked to stop.
- **Across processes.** The doorbell and log exist inside one process. Applets use only `ctx.…` calls, never the raw word. Where stages are separate processes or machines (M7 handshake, F3, F6), the runner bridges bus events into a control frame on the transport, so applets see the same events either way.
- **What stays in the data stream.** Anything that marks a position in the data (end of window, checkpoint barrier, schema change) is a frame on the data port, never a bus event: only the data stream says which rows it comes before or after.
- **Scope.** Not built in M2–M8: nothing there needs more than cancel. Built with its first consumer: `DRAIN`/`PAUSE` with F4 sinks and sources, `RELOAD` with F14 exec profiles, `SNAPSHOT` with F13. Until then the `AtomicBool` stays, and no design may add another cross-stage side channel.

### 8.2 Progress and the control socket (opt-in; designed now, built with F13)

A running chain can be asked for live progress (what Linux `progress`, `pv` and `dd status=progress` show) and sent control commands from another terminal, knowing only its pid. **All of it is off by default.** Normal commands create nothing, start no thread, and update no counters.

#### Enabling it

| Setting | Meaning |
|---|---|
| `GVNIX_CONTROL` unset, `0`, `off` | Off (default). No socket, no listener thread, no counters. |
| `GVNIX_CONTROL=1` / `on` | On, with the socket bound after the chain has run 250 ms. |
| `GVNIX_CONTROL=delay=<ms>` | On, bound after `<ms>` (0 = at start). |
| `GVNIX_CONTROL_DIR=<dir>` | Override the socket directory (still checked, below). |
| exec profile (§7, F14) `control: on \| off \| {delay: <ms>, dir: <dir>}` | The same, per profile; the env var wins. |

- The names are placeholders, like `GVNIX_EXEC`, and final when F13 is built. Nothing reads them before that.
- The delay means a global `export GVNIX_CONTROL=1` in a shell rc costs short commands nothing: a chain that ends before the delay never binds a socket. Counters run from the start when enabled, so the first reply already has totals.
- **Silent by design.** If the socket can't be created (no usable directory, a check fails), control is disabled for that run and nothing is printed: stdout, stderr and the exit status stay exactly GNU's. `gvnix ctl doctor` shows which directory would be used, and why each candidate was rejected.

#### Cost

- Off: the flag is read once when a stage is wired. After that it is one predictable branch per batch, never per row.
- On: relaxed atomic adds per batch, for the counters below. One listener thread exists only once the socket is bound. The runner's supervisor loop (`exec.rs`) arms the delay timer, so no thread starts before then.

#### Socket location, and the NFS problem

A Unix socket is a local kernel object. Its file on disk is only a name.

| Problem | Where | Effect |
|---|---|---|
| Sockets on NFS / CIFS / SMB / some FUSE homes | `~/.gvnix` on a network home | `bind` fails on some servers and succeeds on others. Even when it succeeds, only processes on the **same host** can connect. Clients on other hosts that mount the same home get `ECONNREFUSED`. |
| Shared home across hosts | `~/.gvnix/runtime/` | Host B's `gvnix ps` sees host A's sockets. Pids collide across hosts, so a stale-socket sweep on B could delete A's live socket. |
| Root-squash / odd permissions | NFS exports | `bind` or `chmod` fail, or ownership isn't what we set. |
| Path length | any | `sun_path` is 108 bytes; a deep home exceeds it. |
| Stale files | any directory | After `kill -9` or a power loss the socket file remains, and the pid is later reused. |
| `/tmp` attacks | `/tmp` | Another user pre-creates the directory or a symlink to capture or redirect the socket. |

**Fixes (normative):**

1. **Directory resolution.** The first candidate that passes every check is used:
   1. `GVNIX_CONTROL_DIR`, if set;
   2. `$XDG_RUNTIME_DIR/gvnix/`. `/run/user/<uid>` is a per-user tmpfs, mode 0700, wiped at logout, always local;
   3. Linux only, the **abstract namespace**: `\0gvnix/<uid>/<host>/<pid>-<start>`. There is no file, so it can't go stale, and the kernel drops it at exit. It is listed via `/proc/net/unix` and is per network namespace, so containers stay isolated;
   4. `/tmp/gvnix-<uid>/`, for macOS and others without `XDG_RUNTIME_DIR`;
   5. `$GVNIX_HOME/runtime/<host>/`, i.e. `~/.gvnix/runtime/<host>/`, **only when that file system is local**.
2. **Local-file-system check.** Every file-system candidate is rejected if `statfs` reports a network or remote type: NFS (`0x6969`), CIFS (`0xFF534D42`), SMB2 (`0xFE534D42`), AFS, Lustre, Ceph, GlusterFS, 9p/virtiofs, or FUSE with a network backend (`fuse.sshfs` and the like, from `/proc/self/mountinfo`). This goes through `gvnix-sys` (`Sys::fs_is_local(path)`); macOS uses `MNT_LOCAL`, and platforms without an answer count as not local. A user who knows better sets `GVNIX_CONTROL_DIR` explicitly; it gets the same check, plus a test bind.
3. **The host is in every name**, `<host>/<pid>-<start>`, even on local paths. Sharing never lets one host see or sweep another's sockets.
4. **Directory checks.** Create with mode 0700. Then `lstat`: it must be a real directory (not a symlink), owned by our uid, mode exactly 0700. Otherwise reject it and try the next candidate. Never `chmod` or `chown` an existing directory we didn't create.
5. **Path length.** If the full path exceeds `sun_path`, try the next candidate (the abstract name is always short).
6. **Socket name** `<pid>-<start>.sock`. `<start>` is the process start time (`/proc/<pid>/stat` field 22 on Linux, `kinfo_proc` on macOS), so a reused pid never matches an old name. Mode 0600.
7. **Stale sweep**, at bind and in `gvnix ps`, only within our own `<host>` directory. Delete a socket only if (a) no process with that pid and start time exists, or (b) `connect` returns `ECONNREFUSED`. Never touch other hosts' directories or files we don't own.
8. **Clean exit.** Unlink on normal exit, `RunError`, panic (via `catch_unwind` in the runner), SIGINT and SIGTERM. Anything left behind is handled by 6–7.

#### Protocol: `gvnix-control/1`

`SOCK_STREAM`, JSONL: one request per line, one or more reply lines. Limits: 8 concurrent clients, 64 KiB per request, 5 s idle timeout. Above that the server closes the connection. A slow client can never block the chain. Every `accept` checks the peer uid (`SO_PEERCRED` on Linux, `getpeereid` on macOS), which is mandatory for the abstract namespace. Control operations are also checked as action `gvnix.control` (§9; allowed for the same uid in the pilot, policy-checked in F1).

| Request | Reply |
|---|---|
| `{"op":"hello"}` | `{"proto":"gvnix-control/1","pid","start","host","pgid","session","argv" (secrets redacted),"started_ns","stages":[{"id","applet"}],"peers":[{"pid","start","side":"up"\|"down"}]}` |
| `{"op":"progress","stage":N?}` | one object per stage (below) |
| `{"op":"watch","interval_ms":500,"stage":N?}` | a progress object every interval, until the client closes or the run ends; ends with `{"done":true,"status":n}` |
| `{"op":"ctl","cmd":"pause"\|"resume"\|"drain"\|"cancel"\|"snapshot","stage":N?}` | `{"ok":true,"seq":n}`: the bus event id (§8.1) |
| `{"op":"ctl","cmd":"reload","profile":"@name"}` | `{"ok":true,"seq":n}` or `{"error":"…"}`. The profile is validated before any event is raised. |
| anything else | `{"error":"unknown op"}` |

The progress object per stage is `{"stage","applet","state":"running"|"paused"|"draining"|"done", "elapsed_ns", "in":[{"port","rows","bytes","frames"}], "out":[…], "file":{"name","pos","size"}?, "rate_bps", "eta_ns"?, "applet_progress":{"done","total"?,"phase"?}?, "errors":n, "status":n?}`. `file.pos`/`size` come from the core's `Input` for operand files and a seekable stdin. ETA is reported only when a size is known. `applet_progress` comes from the opt-in `ctx.progress(done, total, phase)`, a store-only call that does nothing when control is off. It is for work the core can't see, such as `sort`'s merge pass or `find`'s directory count.

Queries are served from the counters, without touching stages. Commands become control-bus events (§8.1), which reach stages through the core's I/O.

#### Finding a chain

- **`gvnix run` / brush (threads):** the whole chain is one process. Its pid is the chain.
- **Plain bash (`gvnix a | gvnix b`, M7 handshake):** each process has its own socket. `hello.peers` comes from the pipe-inode handshake, so `gvnix progress <pid>` follows peers both ways and reports the whole chain. `gvnix progress --pgid <id>` groups by process group, which bash gives all members of a pipeline.
- **Commands:** `gvnix ps [--all-hosts-local]`, `gvnix progress <pid> [--stage N] [--watch]`, `gvnix ctl <pid> pause|resume|drain|cancel|snapshot [--stage N]`, `gvnix ctl <pid> reload @profile`, `gvnix ctl doctor`.
- **Signals, when control is on:** SIGUSR1 (SIGINFO on BSD/macOS) prints one progress line per stage to stderr, as `dd` does. When control is off, those signals keep their default meaning.

#### Relation to F13 stats

The same counters feed F13's records. `snapshot` writes one immediately. Stats (`stats: true`) and control (`GVNIX_CONTROL`) are enabled independently. Either one switches the counters on.

---

## 9. Auth, actions, policy

### 9.1 Pipeline of checks (dispatcher, never inside applets)

```
authenticate(credential) → Principal
for each stage: actions(args) + port factory actions(uri) + secret.read actions
PolicyStore::check(all actions)  → Allow | Deny | AllowWith(Constraints)
AuditSink::record(...)
run (only if every check passed; a pipeline is never refused halfway through)
```

### 9.2 Actions

```rust
pub enum ActionClass { Read, Write, Delete, Exec, Net, Admin }
pub enum Resource { Path(PathBuf), Pid(u32), Host(String), Clock, User(String), Secret(String), None }
pub struct Action { pub name: &'static str, pub class: ActionClass, pub resources: Vec<Resource>, pub attrs: Map }
```

Examples: `date` → `date.read`; `date -s …` → `date.set_clock` (Admin, Clock); `rm -rf x` → `rm.delete` (Delete, Path(x), {recursive, force}).

Paths discovered at runtime (`find`, `ls -R`, `cp -r`, `rm -r`) go through `ctx.authorize_path(p, class)`.

### 9.3 Components

| Trait | Pilot | F1 | F2 |
|---|---|---|---|
| `Authenticator` | `NoAuth` | `ApiKeyAuth` (key from a tmpfs file/fd) | `OAuth2Auth` (JWT/JWKS) |
| `PolicyStore` | `AllowAll` | `SqlitePolicy` (read-only mount) | `PostgresPolicy` (cached) |
| `AuditSink` | `Noop` | JSONL file | central / TRAILS |
| `Confinement` | `Noop` | Landlock + seccomp + `no_new_privs` (Linux) | macOS sandbox / AppLocker |

`mode = off | audit | enforce`. In the pilot, `off` still computes actions.

### 9.4 Policy schema (F1, designed now)

```sql
CREATE TABLE principal      (id TEXT PRIMARY KEY, kind TEXT, attrs JSON);
CREATE TABLE role           (id TEXT PRIMARY KEY);
CREATE TABLE principal_role (principal_id TEXT, role_id TEXT);
CREATE TABLE target         (id TEXT PRIMARY KEY, os TEXT, image TEXT, host_tag TEXT);
CREATE TABLE grant_rule (
  role_id TEXT, action_pattern TEXT, class TEXT,
  effect TEXT CHECK (effect IN ('ALLOW','DENY')),
  resource_glob TEXT, conditions JSON, target_id TEXT, priority INT
);
```

Evaluation: DENY overrides ALLOW, the most specific rule wins, and anything unmatched is denied. `AllowWith(Constraints { path_scope, column_mask, row_filter })` is injected into the logical plan.

### 9.4a What 0.1 ships: an opt-in audit log and network deny rules (owner 2026-12-07, option B)

Before F1's policy store, `config.yml` (§10.1) takes two keys; without them nothing changes
(allow-all, no log).

```yaml
audit:
  file: /var/log/gvnix/audit.jsonl     # absolute, or relative to the config file
policy:
  deny_net: [private, link-local, cgnat] # address classes of §4 in docs/13-curl.md
```

- **`audit.file`**: every check `Hooks` makes that is audited (a stage's declared actions,
  each `net.connect`, each `secret.read`) appends one JSON line, written with one `write`
  to a file opened `O_APPEND`, created `0600`: `ts_ms`, `pid`, `ppid` (api-0.134: the
  parent, so a `retry` attempt or a `gvnix sh` command links to the line that started it),
  `uid`, `principal`,
  `command` (secrets redacted: a password after `user:` in a URL or in `-u`/`--user`/
  `--proxy-user`, the value of an `Authorization`, `Proxy-Authorization` or `Cookie`
  header, a literal `--oauth2-bearer`; a `@cred:` reference stays as written), `actions`
  (`name`, `class`, `resources`), `decision` (`allow`/`deny`) and the `reason` of a
  denial. Path and pid checks found while running (`find`, `kill`) are not logged in 0.1.
  If the file cannot be opened, every command is refused (fail closed, exit 126).
- **`policy.deny_net`**: `net.connect` to an address of a listed class is refused (exit
  126 for a stage, curl's 7 for curl), checked on each resolved address, so a name that
  resolves to an internal address is stopped whatever the name was. An unknown class is a
  config error. With `auth: {mode: audit}` a denial is logged but not enforced (try rules
  before turning them on); otherwise the rules are enforced.

**System policy files** (owner 2026-12-07): every `/etc/gvnix/policies/*.policy.json` (in
name order) is loaded on every run, whatever `config.yml` is found, and only *adds*
refusals. The shipped `default.policy.json` denies nothing (allow-all); a sample restricted
policy, `restricted.policy.json`, is installed beside the docs (`/usr/share/gvnix/examples/`
in the image) for an administrator to copy in. A user may add their own refusals in
`$GVNIX_HOME/policies/` (they can only restrict themselves). The same `deny_net` of
`config.yml` is one more source of refusals. **`GVNIX_RESTRICT_POLICY`** (2026-12-12) holds one
more policy's JSON in the environment: restrict-only like the files, so honouring it from the
environment cannot allow anything; it is enforced whatever `config.yml`'s mode, may not name an
audit file, and a policy that does not parse refuses everything. `gvnix serve` runs every
command of its page with a read-only one (deny classes `write`, `delete`, `exec`, `admin`). A run
that saves a snapshot, whose command and name the server builds itself, has the same one with
`"except_actions": ["gvnix.snapshot.write"]` for class `write`. Files that a person selects in a
result are deleted by the server itself, not by a command: it asks the same policies about the action
`gvnix.serve.delete` (class `delete`) for each file, and the audit log has it.

```json
{ "version": 1,
  "audit": { "file": "/var/log/gvnix/audit.jsonl" },
  "deny": [
    { "applets": ["ps", "ss", "netstat", "pgrep", "pkill"], "except_uid": [0] },
    { "actions": ["*.delete"], "paths": ["/etc/**"] },
    { "paths": ["/proc/**"], "class": "read", "except_uid": [0] },
    { "net": ["link-local", "private"] } ] }
```

- A rule refuses an action when every field it has matches: `applets` (the action name before
  the first `.`), `actions` (globs on the whole name), `class` (`read`, `write`, `delete`,
  `exec`, `net`, `admin`), `paths` (globs, `**` crosses `/`, on the absolute path with `.`
  and `..` resolved and symbolic links followed when the path exists), `net` (address
  classes of `net.connect`); `except_actions` (globs, api-0.163)
  leaves actions alone; `except_uid` exempts users (the effective uid). Paths found
  while running (`find`, `ls -R`, `cp -r`) are checked by every rule with `paths` too, as the
  applet's planned action of that class (`rm.delete` for a file `rm -r` finds; else
  `APPLET.CLASS`), so `applets` and `actions` apply below the operands (api-0.148; 0.1.0 used
  only `class` and `paths` there).
- One place decides every path: applets reach files only through `ctx.fs()` (the lint
  forbids `std::fs`), and the two other readers ask the same policy. `gvnix sh` (brush
  patch 5) authorizes each file it opens itself as its own action, `sh.read` or `sh.write`
  on the absolute path (`<`, `>`, `>>`, `<>`, `.`, a script), logged like an applet's; a
  glob does not list a directory the path rules refuse (the word stays as written). The
  core's process and `/proc` readers (`ps`, `pgrep`, `ss -p`, `free`, …) check
  `/proc/<what they read>` (`/proc` for a listing, `/proc/PID`), so `/proc/**` covers them.
- A system file or its directory that is not owned by root, or is writable by group or
  others, an unknown key, or a parse error refuses every command (exit 126) and names the
  file: a policy that cannot be read must not become no policy. User files must be owned by
  the user.
- `audit.file` in a system policy is always used (a user's `config.yml` cannot turn it
  off); `config.yml`'s own `audit.file` writes a second log. `{uid}` in the name is the
  effective uid: a log written by several users must be one file per user
  (`/var/log/gvnix/audit-{uid}.jsonl` in a root-owned `1733` directory), since the first
  user's `0600` file cannot be appended to by the next.
- **What a policy promises (owner 2026-12-08).** A policy governs the commands gvnix runs:
  its applets, `gvnix sh`, and the files the shell opens itself. It governs a container as a
  whole only when all of these hold:
  1. **gvnix is the only executable in the image**, besides the application itself.
  2. **Nothing else can become executable**: the root filesystem is read-only and every
     writable mount (`/tmp`, volumes) is `noexec`, so no program can be copied in and
     started. Docker: `--read-only --tmpfs /tmp:rw,noexec,nosuid`. Kubernetes:
     `readOnlyRootFilesystem: true`; it cannot mount an `emptyDir` `noexec`, so a pod with a
     writable volume needs a seccomp or AppArmor profile that refuses starting files from it.
  3. **No interpreter is present**: no Python, Perl, Node.js, Ruby, Java or second shell.
     Each of them runs whatever code it is given, outside gvnix.
  4. **The application starts no program but gvnix.** What the application itself does
     (its own opens, connects, system calls) is not a gvnix command and is not governed.
  5. **The policy files cannot be changed**: root-owned in `/etc/gvnix/policies`, and the
     container runs as a non-root user or with the read-only root of 2 (root in a writable
     container can replace them).

  Under 1-5, `docker exec` and `kubectl exec` can start only gvnix or the application, so
  every command anyone runs in the container is a governed and audited gvnix command. If
  any of 1-5 fails, gvnix governs gvnix alone: `kubectl exec pod -- /usr/bin/python3`, a
  copied binary, or a program the application starts runs outside the policy and the audit
  log, whatever the policy says. Access to the container runtime or the host (`docker cp`,
  a privileged exec, `nsenter`) is outside any policy in the container.
- **External programs started from gvnix** (api-0.133, owner 2026-12-08). `gvnix sh` and
  the applets that run programs (`env`, `find -exec`/`-execdir`) check each one just before
  it starts as a `gvnix.exec` action (class `exec`, audited) on the file that runs: found as
  the start finds it (the `PATH` the program gets, the directory it starts in), as an
  absolute path and with its symbolic links resolved. So `{"deny": [{"class": "exec"}]}` or
  `{"actions": ["gvnix.exec"]}` refuses every external program, and `{"class": "exec",
  "paths": ["/usr/bin/python*"]}` refuses `python3`, `/bin/python3` and a link to it from
  all three. A session that can only reach gvnix (an agent's tool, a login shell set to
  `gvnix sh`) can then start nothing else, or nothing named. A deny rule cannot cover a
  *copy* of a program at another path (or another build, a pyenv shim): where other
  programs exist, condition 2 above or an allow-list (after 0.1) is what stops them. A
  script's `#!` interpreter is started by the kernel and is not checked. Beside other
  programs, pair gvnix with seccomp, AppArmor, SELinux or Landlock.
- The audit file is written by the user's own process, so that user could also edit it; a
  log the user cannot touch needs the host daemon (F15).

F1 replaces both with the policy store of §9.4 and keeps the record format.

### 9.5 Container hardening (F1)

Read-only root, `noexec` on every writable mount, seccomp, Landlock, `no_new_privs`, only `/gvnix` plus symlinks executable. API keys are passed via a tmpfs file or a file descriptor, **never** `docker exec -e`.

---

## 10. Secrets

### 10.1 Where gvnix keeps its files

Everything lives under **`$GVNIX_HOME`** (default `~/.gvnix`; containers and CI set `GVNIX_HOME` explicitly). All files are YAML.

```
$GVNIX_HOME/
  config.yml          # main config: auth mode, secret providers, search paths, defaults
  ports/<scheme>/<name>[.<profile>].yml   # port profiles (§7.1)
  creds/<name>[.<profile>].yml            # standalone credentials, referenced as @cred:<name>
  filters/<name>.sql                      # reusable --sql fragments (§5)
  routes/<name>.yml                       # --routes @name: rules and port bindings (§6)
  templates/<name>.tmpl                   # output templates (F10, §13.1)
  cache/schema.db                         # schema cache (§12)
  keys/*.pub                              # public keys you trust, for snippets and packages
  pkg/<version>/<name>/                   # your packages (§13.3); db/gvnix_pkg.db is their record
```

The same layout is searched in `./.gvnix/` (per project, first) and `/etc/gvnix/` (system or read-only container mount, last).

### 10.2 References and providers

```bash
--port Db=@pg/analytics --profile prod                           # port profile; secrets inside or via password_ref
--port K=kafka://k1:9092/logs?cred=@cred:kafka_ingest            # ad-hoc URI + credential reference
```

```rust
pub struct SecretRef { pub profile: String, pub name: String }
pub struct Secret { pub fields: HashMap<String, SecretString>, pub expires: Option<SystemTime> }
pub trait SecretProvider: Send + Sync {
    fn scheme(&self) -> &'static str;                         // env | file | vault | k8s | …
    fn get(&self, who: &Principal, r: &SecretRef) -> Result<Option<Secret>>;
}
```

**Release 0.1 (owner, 2026-12-02: C6.5 minimal; `crates/gvnix-secrets`).** The trait above
(`SecretProvider`), the chain env → file (fixed order), `SecretRef` (`@cred:NAME` or `NAME`,
with `--profile`/`GVNIX_PROFILE`), `secret.read` authorized before any read
(`gvnix_runner::read_secret`), values as `secrecy::SecretString` (`Debug` prints no value),
the inline-URI refusal with the password redacted from every message, and `gvnix secret list` /
`gvnix secret check NAME` (names and field names, never values). The environment form is
`GVNIX_CRED_<NAME>__<FIELD>` and `GVNIX_CRED_<PROFILE>__<NAME>__<FIELD>` (double underscores:
names may hold single ones; names compare case-insensitively, and a `-` in a name is `_` here), taken out of the environment
first thing in `main` (`gvnix_sys::take_env_prefix`). Files: `$GVNIX_HOME/creds/` must be 0700,
each `<name>.yml` and `<name>.<profile>.yml` 0600, both yours and regular (a link is refused);
fields are a flat YAML map. Values may also be encrypted (below), or be another secret's field, `@cred:NAME.FIELD` (since 0.1.7: one step, both
`secret.read` authorized, both `hosts:` count). Windows: instead of modes, the owner and the access list (`gvnix_sys::who_may`). Later (with F4, the first user): `config.yml`'s provider list,
`password_file`, `password_ref` in port profiles, then stronger stores (F2) as more providers.

**Encrypted values (since 0.1.6).** `enc:v1:` and the base64 of nonce, ciphertext and tag: AES-256-GCM
under a per-user master key, with `FILE/FIELD` authenticated, so a value moved elsewhere does not open.
Two crates:

- `gvnix-seal`: the value format, `MasterKey`, the stored text of a sealed key, and the trait `KeyKeeper`
  (`kind`, `seal`, `unseal`). No operating system code: for servers, desktops, phones and TVs alike. A
  platform adds a keeper (Windows' key store, Secure Enclave, Android Keystore: later).
- `gvnix-secrets`: the files, and the first keeper, `tpm2-v1`: the `tpm2-tools` programs by absolute path,
  with an empty environment. Key and PIN go to them in memory files (memfd), not as arguments. The
  sealed key is `creds/.master`. The parent key is derived in the TPM each time, nothing stays in it.
  Parent and PIN-less keys are `noda`, so they work while the TPM is locked by wrong PINs.

The TPM is asked once per process, and the PIN too, on `/dev/tty`; a failure is not tried again.
`gvnix secret init` and `set` are the actions `secret.init` and `secret.write`.

**Vault and OpenBao (since 0.1.6; `crates/gvnix-vault`).** `$GVNIX_HOME/vault.yml` names the server, the
login and the secrets that come from it. The order is environment, files, then this server, and only for
names in that file: a typing error never leaves the computer. `gvnix_applet_api::cred::find` is the one
place that does it.

- Logins: AppRole, a token (from a secret or a file), or an agent on this computer. The login secret comes
  from the environment or the files, so the TPM can seal it. Its reading is `secret.read`, the connection
  is `net.connect`; both are authorized and audited as the command that needs the secret.
- Reading only; KV versions 1 and 2. A value is asked for each time and never stored on the disk; a login is
  kept in memory for 4/5 of its time.
- `https` only, except to this computer. No redirects are followed. The server has `timeout:` (5 s). No
  answer is an error, never an older value.
- `vault.yml` must be the user's (or root's) and writable by nobody else: it says where the login goes.

- Providers are a chain, configured in `config.yml` (`secrets: { providers: [env, file] }`). The first hit wins.
- **Env**: `GVNIX_CRED_<PROFILE>_<NAME>_<FIELD>`. These are read at the very start of `main` and removed before any thread starts.
- **File**: `$GVNIX_HOME/creds/<name>.yml` (+ `<name>.<profile>.yml` overlay), and inline secret keys inside port profiles (§7.1). Every such file must be mode 0600 and owned by the user, otherwise gvnix refuses to read it. Fields: `kind`, connection details if any, and `password`/`token`/… or `password_file` (Docker/Kubernetes secret mounts).
- Port profiles may hold secrets inline in the initial release; the preferred form is `password_ref: "@cred:<name>"`, so a later move to Vault changes one line per profile and no commands.
- Inline URI secrets (`user:pass@host`) are refused unless `--allow-inline-secrets` is given (development only), or `secrets: {allow_inline: true}` is in the user's `config.yml` (api-0.119, docs/13-curl.md decision 4). Either way the value is never printed.
- Applets take secrets by reference (api-0.119): `@cred:NAME` (`RunCtx::cred`) or `{@cred:NAME.FIELD}` inside a value (`RunCtx::expand_creds`). Each read is `secret.read`, authorized and audited; a secret with `hosts: [..]` is sent only to those hosts (`*.suffix` for names below one).
- Reading a secret is an action, `secret.read` (Resource::Secret("prod/pg_analytics")).
- Values use `secrecy::SecretString` and are zeroized on drop. They never appear in arguments, URIs, logs, errors, `explain` output, caches, or child environments.
- F2: Vault also via JWT/OIDC sign-in exchanged from the OAuth token, with dynamic database credentials and lease renewal through `expires`.

---

## 11. Platform layer

- Only `crates/gvnix-sys` and each applet's `src/platform/` may contain `#[cfg]` or `std::os::*`.
- Applet layout: `platform/{mod.rs, linux.rs, unix.rs, windows.rs, unsupported.rs}` with an identical `cfg_if!` in `mod.rs` (see [04 §6](04-linkage-contract.md#6-platform-convention)).
- The full schema is the same on every OS. Fields unavailable on a platform are `Absent`, and `describe` reports per-platform availability.
- Windows notes (F7): no `fork` (the legacy fallback already uses `current_exe()`); paths are `OsStr`/`PathBuf` only, including `\\?\` and UNC paths; CRLF handling via `--crlf auto|keep|strip`; console output is UTF-16, while pipes stay bytes; `ln -s` needs privileges; `chmod`/`chown` are partial.
- Linux-only applets (`df`, and later `ps`) build with `unsupported.rs` elsewhere, and the registry reports "not available on this platform".

### 11.1 Locale and collation (owner's decision 2026-11-14, C4.11)

Every applet whose GNU counterpart orders text by `strcoll` (`ls`, `sort`, `comm`, `join`, later `uniq -i`-style comparisons where GNU collates) uses **one** core collator, so that `sort | comm` and `sort | join` agree, on every OS.

- **Which locale.** The first non-empty of `LC_ALL`, `LC_COLLATE`, `LANG` (read through the run context, never the process environment directly). Unset, `C`, `POSIX`, or `C.<codeset>` → **byte order** (`C.UTF-8` is byte order too, as in glibc). Anything else, e.g. `en_US.UTF-8` or `de_DE.utf8` → the language/region part becomes a Unicode locale (`en-US`, `de-DE`); an unknown one falls back to the CLDR root order. A name that is not shaped like a locale at all (`not-a-locale`; rule `Collation::is_locale_name`, api-0.64) → byte order, as GNU's failed `setlocale`; `sort`, `comm` and `ls` share the rule.
- **What order.** Our own collator, not the system's `strcoll`: ICU4X (`icu_collator`, compiled data) at tertiary strength, `alternate = shifted`, `max_variable = symbol` (space, punctuation and symbols are ignored at the first three levels, currency and digits are not), and a final glibc-style tie-break: an ignored character sorts before a real one, two ignored characters by code point, then plain bytes so the order is total. Measured on the reference host against GNU `ls` in `en_US.UTF-8` over 12 403 real names: 1 out of place (`z3.h`/`z3++.h`). Bytes that are not UTF-8 are skipped for the comparison (as glibc does), then plain bytes decide.
- **Why not `strcoll`.** The release binary is static glibc: locale data would have to be loaded from the host at run time, and Windows/macOS order differently. One collator gives the same answer everywhere, and close to GNU on Linux.
- **What does not change.** Tests and `gnu-diff` run with `LC_ALL=C.UTF-8` (06), so every existing golden keeps byte order. SQL `ORDER BY`, `min`/`max` and comparisons stay code-point order: a query is not locale-dependent (a later `COLLATE` clause can opt in). So `ls` (collated by name) and `ls --sql "ORDER BY name"` may order differently in a non-C locale; that is documented, not a bug.
- **Character set (api-0.71).** Quoting follows `LC_CTYPE`'s codeset, chosen the same way, by the locale's name (first non-empty of `LC_ALL`, `LC_CTYPE`, `LANG`): `…UTF-8`/`…utf8` → UTF-8; `C`, `POSIX`, a name without a codeset (`en_US`) or with another one → single-byte, where every byte above 0x7f is escaped and `quote()` uses `'…'` (gnulib `gettext_quote`). Known difference: GNU in a UTF-8 locale the host has not installed falls back to C; gvnix quotes it as UTF-8 (one answer everywhere, as for collation).
- **Cost.** ICU4X adds ~1.5 MB to the binary (inside §15's `core` budget) and sorting 41 000 names takes ~50 ms with data loading (GNU `sort` in `en_US`: ~30 ms). `sort` may cache sort keys.

---

## 12. Schema cache and inter-process schema handoff

### 12.1 Cache

```sql
CREATE TABLE schema    (applet TEXT, version TEXT, build_id TEXT, schema_json TEXT, arg_effects JSON,
                        PRIMARY KEY (applet, version, build_id));
CREATE TABLE user_view (principal TEXT, applet TEXT, version TEXT, hidden_fields JSON, row_filter TEXT,
                        policy_rev INTEGER, PRIMARY KEY (principal, applet, version));
```

- **Never cache argument combinations.** Cache the full schema per `(applet, version, build_id)`. `arg_effects` maps flags to the fields they activate, so the presence mask can be computed without the binary.
- Generate with `gvnix schema --dump-all`. Location: `$GVNIX_HOME/cache/schema.db`; in containers, embedded in the binary or mounted read-only.
- Used for completions, editor and Python tooling, distribution plan validation, and version diffing.

### 12.2 Handoff cases

| Case | Mechanism |
|---|---|
| `gvnix run 'p1 \| p2'` or the brush fork | The planner sees every command's arguments; no header is needed |
| Plain bash, `gvnix p1 \| gvnix p2` | **Pipe-inode handshake**: p1 registers a compact schema key for its stdout pipe inode in `$XDG_RUNTIME_DIR/gvnix/pipes/<ino>` **before its first write**; p2 checks its stdin inode **after its first data arrives**. If an entry exists, both switch to the structured msgpack frame protocol; otherwise text |
| One side is a legacy/GNU program | Text both ways (`gvnix.text@1` schema on input) |
| Files, sockets, network ports | Schema in-band: an Arrow IPC schema message, or a first JSONL schema line (marked with the length-prefixed JSONL framing) |

---

## 13. Formats

| `--in` / `--emit` / `format=` | Pilot | Notes |
|---|---|---|
| `text` | ✓ | GNU rendering via `TextFormatter` |
| `jsonl` | ✓ | One object per row; `Absent` fields omitted, `Null` → `null` |
| `ljsonl` | ✓ | Length-prefixed JSONL (`{"l":N,…}` first member), splittable |
| `csv` / `tsv` | ✓ | Header row; nested values as JSON strings |
| `msgpack` | ✓ | Stream of maps; also the pipe handshake wire format |
| `arrow` (IPC) | feature `arrow` | |
| `parquet` | feature `arrow` | Sink only in the pilot |

**Value mapping (C4.4, `gvnix-formats`).** Only the fields the stage computes are written (its presence mask; after a projecting `--sql`, the projection's), in schema order. `Absent` is omitted (JSON, msgpack) or an empty cell (CSV/TSV); `Null` is `null` or an empty cell. `Time` and `Dur` are integer nanoseconds, as in text; msgpack writes `Time` as its timestamp extension (type −1). `Bytes` that are not UTF-8 are `{"$bytes":"<base64>"}` in JSON and `bin` in msgpack; a non-finite `F64` is `null` in JSON. CSV quotes a cell holding `,` `"` CR or LF; TSV never quotes and escapes `\` `\t` `\n` `\r`; lists are their JSON text in both. `ljsonl` is JSONL whose first member `"l"` is the byte length of the whole line, `\n` included. A result of no rows writes nothing, not even a CSV header. Side rows (`ls`'s directory groups) are not data and are not written.

**`--emit` between stages.** `--emit FMT` is the stage's output *format*, wherever that output goes: `cat a.txt --emit jsonl | wc -l` counts JSON lines, exactly as `gvnix cat --emit jsonl | gvnix wc -l` would across a real pipe. Between gvnix stages, rows already travel structured without it (`seq 3 | cut -f n`); a consumer reads encoded bytes as structure only with `--in FMT`.

### 13.1 Encoder registry and output templates

- `--emit <name>` looks up an **`Encoder`** in a registry. `text` (GNU rendering via the applet's `TextFormatter`), `jsonl`, `csv`, `msgpack`, and the rest are all encoders. The applet's `TextFormatter` is simply the built-in `gnu` template.
- With no change to applets:
  - (F10) `--emit template:@ls-report` renders rows with a Jinja-like engine (e.g. `minijinja`), using templates from the `templates/` search path.
  - (M4, §13.2) `--emit 'fmt:{name:<30} {size|human}'` is a compact inline format with built-in filters (`human`, `iso`, `quote`, `lower`, …), which reuse the `FunctionRegistry`.
- Don't reserve `--format`: GNU already uses it (`stat --format`, `ls --format`). Templates always go through `--emit`.

### 13.2 Decoders and structured logs (M4, M6)

**`--in FMT[,at=input|output]` and `from` (built 2026-11-14, owner's decisions).** Line tools stay line tools: `cat`, `head`, `tail`, `tee` know nothing of formats. Without `--in`, input is plain text lines.

- **`from FORMAT [FILE…]`** (M4 minimal; full card M6) is the neutral streamer for the formats gvnix adds: `from jsonl app.jsonl --sql "WHERE level = 'ERROR'"`, `tail -f app.jsonl | from jsonl --out_Err="level = 'ERROR'" --port Err=errors.jsonl`. It copies its input and declares `output_format` (04 §8), so the core decodes its output: `--sql`/`--select` run on the decoded fields, `--out_*` routes them, and the result is written in `--emit`'s format, by default the input's (JSONL in, JSONL out; `--emit text` gives tab-separated fields).
- **`--in FMT`** on any other applet decodes its *input*: an applet that reads rows gets them, any other reads each record's text (a `{line[, lineno]}` record is its line, others their fields separated by tabs).
- **`--in FMT,at=output`** is the explicit override for anyone who wants an applet's output lines decoded (`cat f --in jsonl,at=output`); nothing chooses it automatically.
- **Fields** are those of the first 100 records, in the order they first appear, typed by their first non-null value (an integer field that also holds a fraction is `F64`); records that are `{line[, lineno]}` give `gvnix.text@1`. A key a record lacks is `NULL` (rows have no per-row absence, §2.1), so it is written back as `null`. Without a schema file, an unknown field in `--sql` is reported when the first records have been read, not before the command runs.
- **Bad input stops the command.** A record that does not decode, a field that first appears after the first 100 records, a value that does not fit its field's type: the stage reports the decoder's error with the record's line number and exits 1. Nothing is skipped silently. (`on_error=drop|port:X` for followed logs is a later, opt-in choice.)
- **Data is never code.** Decoded values and field names are only ever data: gvnix has no `eval`, never builds a shell command line from data (a later `find -exec`/`xargs` passes argv, never `sh -c`), and a field name holding a control character is refused, so nothing in a file can inject commands or terminal escape sequences through gvnix. Messages escape what they quote.
- **Clashes.** `--in` is a reserved name; an applet whose own CLI has `--in` claims it (04 §8), and the gvnix one follows the marker: `tool --in x.db --gvnix --in jsonl`.
- M4 decodes `jsonl`, `ljsonl`, `csv`, `tsv`, `msgpack`, `cbor`, `bson`. After a line-selecting applet only line formats make sense (`jsonl`, `ljsonl`; CSV loses its header to `tail`); msgpack and frame-safe following come with `tail -f` (M5).


Use case (owner, 2026-11-12): logging frameworks write JSON, msgpack, BSON, protobuf or flatbuffers; with a decoder and the log's schema, `tail` shows developers readable text, filtered with SQL and pattern expressions (§5.1):

```
tail -F app.log.msgpack --in msgpack,at=output --schema @app-log \
  --sql "WHERE level IN ('ERROR','WARN') AND regexp_expr(msg, '/timeout/i or (/db/ and not /retry/)')" \
  --emit 'fmt:{ts} {level:5} {service}: {msg}'
```

- **`Decoder` registry**, the mirror of the `Encoder` registry: `--in <name>` looks one up; each format is one registration.
  - Self-describing (M4): `jsonl`, `msgpack`, CBOR, BSON. Field names come with the data; a schema is optional and only fixes types (and turns a type mismatch into an error record).
  - Schema-compiled (M6): protobuf, flatbuffers, Avro. The schema comes from the `.proto`/`.fbs`/`.avsc` file or a gvnix schema file.
- **Schema files**: `--schema @name` resolves `name` on a search path (`./.gvnix/schemas`, `$GVNIX_HOME/schemas`, `/etc/gvnix/schemas`), like `--sql @name`; otherwise a file path. The decoded rows then have a normal `Schema`, so `describe`, type checking at plan time, pushdown and `--select` work as for any applet.
- **Framing** is part of the format: `jsonl` by newline, msgpack/CBOR/BSON self-delimiting, protobuf/flatbuffers need a declared length prefix (`--in protobuf:len32`, `:varint`).
- **Following a file** (`tail -f`/`-F`, M5; built in api-0.38): `tail -F app.log.msgpack --in msgpack,at=output …` (records are decoded after `tail`; plain `--in` decodes a stage's *input*). A half-written record at EOF is not decoded until it is complete (the decoder waits for more bytes). When `tail` reopens a rotated file or finds it truncated it marks a stream boundary (`Output::boundary()`); the decoder drops a record cut short there, with an error record, and starts afresh, so CSV reads the new file's header. Because the stage is `unbounded`, the fields come from the first record (or `--schema`), and a record that does not decode or fit is an error record on `:err`, never the end of the tail: a line format goes on with the next line, a binary one skips to the next boundary. (`on_error=drop|port:X` stays a later, opt-in choice; error routing with `--err_X` works today.) `tail -F … | from msgpack` does not see boundaries yet: `from` forwards them in its M6 round.
- **Unbounded input**: row-at-a-time operations (WHERE, pattern expressions, `--select`, routing) work on a followed file; `ORDER BY`, aggregates and other whole-input operators are plan-time errors there (§7), until windowing exists.
- **Text for people**: `--emit 'fmt:…'` (§13.1, M4) renders each row with field placeholders, widths and filters (`{ts|iso}`, `{size|human}`, `{level:5}`); routing can split the stream at the same time (`--out_Errors='level = "ERROR"' --port Errors=file:errors.txt`).
- **As built (M4, 2026-11-14).**
  - Decoders and encoders `cbor` (RFC 8949 sequences of maps: definite and indefinite lengths, half/single/double floats, tag 1 and tag 1001 times, other tags read through; `Time` written as tag 1, or tag 1001 when it has a fraction, exact) and `bson` (concatenated documents as `mongodump` writes them; ObjectId as 24 hex digits, datetime as milliseconds, regex as `/p/f` text; decimal128 and code refused; a document at most 64 MiB; `U64` above `i64::MAX` written as its decimal text). Every binary decoder (msgpack too, fixed here) reads only the bytes the input really has (a declared 4 GiB length costs nothing until the bytes arrive) and refuses nesting deeper than 128.
  - `--schema @NAME|FILE` (a reserved name): `schemas/NAME.yml` on the search path, `version: 1`, `fields:` a list of `{name, type, unit}` (types `bool`, `i64`, `u64`, `f64`, `str`, `bytes`, `time`, `dur`, `list`; `unit` `s`/`ms`/`us`/`ns` for numbers in `time`/`dur` fields, default ns; text in a `time` field is read as RFC 3339). Only with `--in FMT` or `from` (else exit 2). The decode stage uses it instead of inference; `--sql`, `--select`, `--out_*` and `--emit 'fmt:…'` are checked against it before anything runs; a record key it lacks stops the stage. Reading it is a `gvnix.schema.read` action.
  - `--emit 'fmt:TEMPLATE'` (`gvnix_formats::TemplateEncoder`): `{field}`, `{{`/`}}`, filters `human`, `si`, `iso`, `json`, `quote` and any one-argument SQL function, specs `:5`, `:<30`, `:>8`, `:^9`, `:05`, `:.2`. NULL prints as nothing; a time as `YYYY-MM-DD HH:MM:SS[.f]` unless `iso`. The fields a template prints are pushed down like route fields. Unknown fields, filters and bad specs exit 2 at plan time.
  - An input-side `--in` decode stage's failure now fails the stage (it was exit 0 when the applet itself succeeded).

### 13.3 Packages: commands and data that are not built in (api-0.173)

`gvnix pkg list|install|update|remove|verify` handles packages: commands that are too large, or under another licence, to be
built in, and data. They are separate programs, never libraries. Crates: `gvnix-pkg` (all of it), `gvnix-sign` (Ed25519 and
its key and signature files, also for the Public snippets). The guide is [22](guides/22-packages.md).

**A package** is `gvnix-pkg-NAME-VERSION-PLATFORM.tgz` (`linux-x86_64`, …; `any` for data) with one folder in it, `gvnix-pkg-NAME-VERSION/`:

| File | |
|---|---|
| `package.yml` | form, name, version, kind (`command`, `data`), platform, license, about, needs; for a command its options, operands and fields |
| `SHA256SUMS` | the sum of every other file, as `sha256sum -c` reads it |
| `SHA256SUMS.sig` | the Ed25519 signature of it: `gvnix-pkg-sig v1 KEYID HEX` |
| `LICENSE`, `README` | |
| `bin/gvnix-NAME`, `data/…` | the program; the data |

A release has one list of its packages, `gvnix-packages-VERSION.json` with its `.sig`: name, platform, size, SHA-256, needs, about and license. A
package's version is the version of gvnix. Another one is not installed, and after an update of gvnix not run: the message is
the line to type, `gvnix pkg update`. `needs` are names of the same release, without versions.

**Where from**: the files of gvnix's own release tag, at fixed addresses. `packages: {from: ADDRESS}` in `config.yml`, or `--from`,
names another address or a folder (`{version}` is gvnix's version), for networks without the internet. A package from the list is
checked against the list before it is unpacked. `gvnix pkg install ./FILE.tgz` needs no list.

**Where to**: root's packages are for all users, in `/var/lib/gvnix/pkg/VERSION/NAME`; everyone else's own are in
`$GVNIX_HOME/pkg/VERSION/NAME`. `--system` and `--user` choose. `packages: {dir: FOLDER}` moves them, for a `/var/lib` that is mounted
`noexec`; for the system's only the file in `/etc/gvnix` counts. The system's come first: a user's package cannot hide one, also not
when the system's is broken. `db/gvnix_pkg.db` is a record of when and from where. It proves nothing; `verify --rebuild` makes it again from the
signed files.

**What is trusted**: the keys built in (`BUILT_IN_KEYS`), `/etc/gvnix/keys/*.pub`, and for a user's own packages
`$GVNIX_HOME/keys/*.pub`. A key file names its purpose, so a key for snippets signs no packages. There is no option to go without.

**Rules**
- An archive may have only files and folders with plain names below its own folder: no links, no `..`, nothing hidden, nothing at the top that is not in the
  table. Number and sizes are limited while unpacking. Owners, times and rights in it do not count: programs get 755, all else 644.
- Every file is in `SHA256SUMS`, and there is no other. Nothing in a package is run when it is installed or removed.
- No package takes the name of a built-in command or of a word of `gvnix` (`serve`, `run`, …), and a built-in command always wins.
- Folders that someone else owns or can write to are not used.
- A package is made ready beside the others and renamed into its place together with the change of the record. After a command that
  was killed, the next one puts the old package back or removes what is left.
- The signature, `package.yml`, the program and the data of what it needs are checked at every run, the other files by `verify`.
- Nothing is fetched unless `install`, `update` or `list --available` is typed. The last list is kept with its signature in `db/gvnix_pkg.list`, and read, with the signature
  checked, only when a command is unknown: to say that a package has it. Not in the page of `gvnix serve` either: `pkg` is an `Effect`.

**Policy and audit**: `pkg.list`, `pkg.verify`, `pkg.install` (update too), `pkg.remove`, `pkg.rebuild`; `net.connect` for each address. A command of a package
asks for `pkg.run` with its program as the resource, whose path has the package and its version, for `NAME.read` with the files it is given, and, as every program that is
started, for `gvnix.exec`. So `{"applets": ["pkg"], "actions": ["pkg.install"]}` refuses installing, and `{"actions": ["pkg.run"]}` all commands of packages.
What the program does by itself is not checked ([LIMITATIONS](LIMITATIONS.md) §17).

**Running a command (contract A).** gvnix knows options, operands and fields from `package.yml`, so `--help`, `--schema`, `describe`, Tab and errors in the
options never start the program. To run it, gvnix writes one MessagePack map to its stdin:

| Key | |
|---|---|
| `request` | 1, the form of this map |
| `version` | the package's |
| `options` | name → `true`, a text, a number, or a list of them with `repeat: true` |
| `operands` | as typed; text, or `bin` when not UTF-8 |
| `fields` | the fields that will be read; others may be left out, which saves their work |
| `filters` | `WHERE` terms on the fields named in `filters:`, as SQL. To save work only: gvnix applies them too |
| `folder` | the package's folder |
| `needs` | package → folder, for each that it needs |

With `input: true` the bytes of the command's input follow the map; with `input: on-request` only when `-` is an operand or the value of an
option with `file: true`, so that a command in a `while read` loop does not eat the loop's input. Such options are files for the policy, as operands with `files: true` are. The program writes its rows to stdout, a MessagePack map for each (§13); gvnix does
the rest: `--sql`, `--emit`, ports, routes. A field that `package.yml` does not have, or a value of another type, ends the command with an error. Messages go
to stderr as they are, and the exit status is the program's. The text form is the template `text:` (as `--emit 'fmt:…'`). A program that
has text of its own puts it into a field marked `extra: true`, and `text: "{line}"` prints it.

`gvnix_applet_api::find` asks the packages for a name only after the built-in commands, so those start as fast as before.

**Making packages**: `cargo xtask packages keygen ID --out DIR`, then `cargo xtask packages make --key FILE|- --id ID --out DIR FOLDER…` packs folders and writes the signed
list. The same files give the same bytes. All packages of a release, for all platforms, go into one call. Without folders, `make` builds gvnix's own packages first, for
linux x86_64 and aarch64 (`packages build --out DIR` only builds their folders): static programs without paths of the computer they were built on, and a `LICENSE` with
the text of every crate in the program. It needs zig and cargo-zigbuild.

**In Rust**, `gvnix-program` is the program's side of contract A: it reads the request and writes rows. It uses nothing but the standard library.

### 13.4 `file` and its rules

`packages/file` is the program `gvnix-file`; `packages/file-rules` makes the data `data/magic.db`. They are two packages, so that new rules need no new program. Neither
is part of the binary `gvnix`, and no crate of `gvnix` depends on them.

**The rules** are libmagic's, as the crate `magic-db` has them. The generator mends a few that are wrong or too loose and adds some of ours (`rules/`: the first
lines of scripts, Typst, FORTRAN). Each change names the rule it is for, and the build fails when that is not there any more, so an update of `magic-db` cannot drop
one silently.

**The engine** is `pure-magic`, in Rust, at one exact version: an update means the review and the comparison again. Read for 0.5.2: no writes, no network, no C. But
a rule can call others and search megabytes, so a made file can take exponential time; some arithmetic can panic; and its test for JSON builds the whole tree in memory. So
`gvnix-file` does not rely on it:

| For each file | Limit |
|---|---|
| one look of a rule at the file | 1 MiB |
| all looks together | 2 GiB of work, each look counted as 4 KiB at least |
| time | 10 s |
| a panic in a rule | caught; the row has an `error`, the next file follows |
| JSON | checked before the rules, without a tree, up to 7 MiB |
| description | 4 KiB, control characters as `\ooo` |
| standard input | 1 MiB |

Encoding, line ends, ELF programs, the use of ZIP files (jar, Office, apk) and everything about links, FIFOs and devices are our own code. A file is looked at with `lstat`, opened without waiting,
and looked at again through the handle: only a regular file is read.

Tested with 858,000 broken files (none held it up or ended it; 35 MiB of memory at most), and compared with `file` 5.45 on 11,000 files
([LIMITATIONS](LIMITATIONS.md) §17).

---

## 14. Plugins (`map`)

- The contract is bytes in, bytes out: a msgpack-encoded map goes in, and a msgpack-encoded map (or a list of maps, or nothing) comes out.
- Native: a `cdylib` exporting `extern "C" fn gvnix_map(ptr,len,*out_len)->*mut u8` and `gvnix_free(ptr,len)`, with `catch_unwind` inside. Native plugins are **not sandboxed**.
- WebAssembly: `wasmtime` with a WIT world `plugin { export call: func(input: list<u8>) -> list<u8>; }`. Sandboxed, with memory and fuel limits.
- A plugin can declare named functions that become callable from SQL as `plugin.fn(x)`.
- Loading a plugin is an `Exec` action.

---

### 14.1 Sort and partition stages (pluggable, F16–F18)

Every sort, group or partition step (`sort`, `uniq`, the query stage's `ORDER BY`/`GROUP BY`/
`DISTINCT`, later `join` and network map-reduce) is built from four small interfaces. A
backend is one implementation, chosen by configuration (`GVNIX_STORE`, an F14 exec profile,
or a size threshold) in one `pick_*` function per interface, so adding one (SQLite shards,
SIMD batch routing, a remote node) touches that function and nothing else. Output is
byte-identical whatever is picked; the gates rerun the goldens per backend.

| Interface | Does | Implementations |
|---|---|---|
| `KeyEncoder` | Turns a record and the parsed key options into its comparison key: the full key, plus an optional fixed-width, order-preserving prefix (big-endian text bytes, sign-flipped integers and times) and a "prefix may tie" flag | GNU text keys (`sort` 0.1.1: computed once per line, not per comparison); typed row fields; later SIMD-built prefixes |
| `RunStore` | Holds records and gives them back in key order | memory; spill (sorted runs + k-way merge, M5); SQLite shards (F16) |
| `SortedRun` | A sorted stream of records in the versioned run format | spill file; another thread; a port from another node (F17) |
| `Partitioner` | Maps a batch of encoded keys to shard numbers | one shard (M5); key-range by sampled split points (scalar); SIMD batch routing (F18); hash (GROUP BY); node owners (F17) |

The comparator is built from the parsed arguments alone (no reference into the input), so a
worker thread or another node rebuilds the same order from the same arguments.

## 14.1 `retry`: run any command on a schedule (designed 2026-12-06; minimal subset in 0.1)

**Built for 0.1 (owner 2026-12-08: "A, build minimal retry for 0.1"):**
- **Success** is the command's exit status 0.
- **Schedules:** `--policy fixed|exponential`, `--tries`, `--max-time`, `--attempt-timeout`,
  and watch mode (`--every`, `--fail-after`, `--recover-after`, `--every-attempt`).
- **Output:** the `gvnix.retry@1` rows without `out.*`, `-v`, `--plan`.
- **The command:** one operand is a pipeline; two or more are a program and its arguments,
  with options stopping at the first operand, so no `--` is needed.
- **Each attempt is a child process** (api-0.134): `gvnix run PIPELINE` or `gvnix APPLET …`
  through `RunCtx::spawn_gvnix`, which plans and audits itself, or an external program
  through `RunCtx::spawn_external_quiet`, checked as `gvnix.exec` (api-0.133).
- **Exit statuses:** usage errors exit 125, as `env` and `timeout` do, so they are not
  confused with the command's own 1 or 2.
- **Text:** in watch mode one line per state change on stdout
  (`2026-12-08T03:41:55Z attempt 2: unhealthy (exit 7)`).

**0.2.0, F34 step 1:**
- watch defaults as Kubernetes probes and Docker: `--fail-after 3`, and an attempt may take
  at most the `--every` period;
- `--start-period D` (Docker's rule) and `--jitter D` (seeded by the core's `--seed`);
- a last row, state `stopped`, when a watch reaches `--tries` or `--max-time` and when a
  caught SIGTERM or SIGINT stops either mode (`RunCtx::catch_stop_signals`, api-0.135):
  `retry` then exits 143 or 130 itself, and its ports close politely.

**After 0.1:** `--until`/`--until-all` and the `out.*` fields, `--policy decorrelated`,
`--jitter`/`--seed`, `--start-period`, and running a gvnix pipeline's attempts inside the
`retry` process. Card: docs/applets/retry.md. The text below is the full design.

Owner 2026-12-06: the health checks and start-up waits of the Docker/Kubernetes world are shell
snippets today (`until curl -fsS URL; do sleep 2; done`). `retry` replaces them, and leaves the
content to gvnix: the command can be **anything** (a gvnix pipeline, or an external program), its
output is decoded, tested and routed by the applets that already do that (`from json`, `--in`,
`--sql`, `--until`, ports).

```bash
# start-up wait (compose/k8s init): until the service answers, at most 2 minutes
gvnix retry --policy exponential --min-sleep 1s --max-sleep 15s --max-time 2m -- \
     'curl -fsS http://db:8080/health'

# a check whose success is a condition on decoded output
gvnix retry --tries 5 --until "status = 'ok' AND queue_depth < 1000" -- \
     'curl -s http://localhost:8188/health | from json'

# watch forever: one alarm when it turns unhealthy (3 failures), one when it recovers
gvnix retry --every 30s --fail-after 3 --recover-after 1 --until "code = 200" -- \
     'curl -s -o /dev/null -w "{\"code\":%{http_code}}" http://localhost:8188/health | from json' \
     --port out=@mqtt/alarms

# not HTTP at all: a disk, a process, a log
gvnix retry --every 1m --until "use_pct < 90" -- 'df /data' --port out=@mqtt/alarms
gvnix retry --every 10s --until "count > 0" -- 'pgrep -c nginx | from csv --header count'
```

- **The command** is one argument (a pipeline as `gvnix run` takes it, run by the core with
  the same policy and audit; external programs are `Exec` actions) or `-- PROGRAM ARGS…`.
  **No shell anywhere** (owner 2026-12-06): the one argument is read by gvnix's own pipeline
  parser, so Docker's exec form and Kubernetes' `command:` lists work without `sh -c`. The
  pipeline words of §3.3 split the *outer* command line before `retry` sees it, so `__p__`
  outside the argument pipes `retry`'s own rows on, and the attempt's pipeline stays inside it:
  `["/gvnix", "retry", "--every", "30s", "--until", "code = 200", "curl -s URL | from json",
  "__p__", "to", "jsonl", "--port", "out=@mqtt/alarms"]`.
  Each attempt runs it afresh with its own timeout (`--attempt-timeout`).
- **Success:** the command's exit status 0 by default. `--until SQL` instead tests the rows
  of the command's output (a gvnix pipeline's rows, or what a trailing `from …` decoded):
  success when some row matches (`--until-all`: every row). A command that ends with no
  rows has not succeeded.
- **Schedule:** `--policy fixed|exponential|decorrelated` (decorrelated jitter, as AWS
  recommends), `--min-sleep`, `--max-sleep` (the cap), `--factor` (2), `--jitter`,
  `--tries N` (total attempts, not "retries": no off-by-one), `--max-time D` (a budget for
  the whole), `--start-period D` (failures before it do not count, Docker's start-period).
  Durations as `sleep` takes them (`500ms`, `30s`, `2m`). Jitter's randomness follows
  `--seed`/`GVNIX_SEED`.
- **Modes.** *Wait* (default): stop at the first success, exit 0; out of tries or time:
  exit 1 (the last attempt's status is in its row). *Watch* (`--every D`): never stops by
  itself; a state machine as Kubernetes probes: `--fail-after N` failures in a row make it
  `unhealthy`, `--recover-after M` successes make it `healthy` again.
- **Output rows** (`gvnix.retry@1`), one per attempt: `attempt`, `started`, `elapsed_ms`,
  `slept_ms`, `status` (exit), `ok`, `state` (`starting|healthy|unhealthy|gave_up`),
  `changed` (the state flipped on this attempt), `error`, and the matching (or last) row of
  the command's output under `out.*` (`out.code`, `out.status`, …). In watch mode only the
  rows where the state changed are emitted by default (owner 2026-12-06: one alarm per
  outage, one per recovery; `--every-attempt` emits all), so `--port out=@mqtt/alarms` is
  the whole alarm. `--sql` and routes work on these rows as on any stage's.
- **Text:** a wait is silent (as a health check is); a watch prints one line per state
  change. With `-v`, one line per attempt on stderr
  (`retry: attempt 3/8 failed (exit 7), next in 4s`).
- **Signals:** Ctrl-C/SIGTERM during an attempt cancels it, during a sleep ends at once;
  exit 130/143.
- **`--plan`** prints the delays the schedule would use without running anything (tests,
  and to see what `--policy exponential --max-sleep 30s` means before relying on it).
- **Docker/Kubernetes:** `HEALTHCHECK CMD ["/gvnix", "run", "curl -fsS http://localhost/health"]`
  needs no `retry` (Docker loops); `retry` is for start-up waits (an init container, compose
  `command: gvnix retry … -- 'nc -z db 5432' && exec app`) and for watchers that raise
  alarms. In the FROM-scratch gvnix image (27 MiB) it needs no shell, curl or jq once the
  `curl` applet exists (after the release); until then external programs work.
- **Core work it needs:** an applet that runs a nested pipeline per attempt and receives
  its rows (`env` runs one but passes its output through), with a per-attempt timeout and
  cancellation; the state machine and schedule are the applet's.
- **Prior art:** Docker `HEALTHCHECK` (interval, timeout, start-period, retries), Kubernetes
  probes (`failureThreshold`, `successThreshold`), CrashLoopBackOff and systemd
  `RestartSteps`/`RestartMaxDelaySec` (capped exponential), `curl --retry`/`--retry-max-time`,
  `wait-for-it.sh`/`dockerize -wait`, `wait4x` (expectations on status/body),
  Debian `retry` and `joshdk/retry` (`--until`, jitter, consecutive successes).

## 15. Build features and size

| Feature set | Contents | Target size (static musl, stripped) |
|---|---|---|
| `core` | 51 applets, runner, SQL evaluator, file/fd ports, env/file secrets | ~6–10 MB |
| `full` | `core` + `arrow` + `parquet` + `wasm` | ~30–60 MB (measured in M8) |
| per-scheme | `port-http`, `port-mqtt`, `port-nats`, `port-kafka`, `port-postgres` (F4) | — |
| per-auth | `auth-apikey`, `auth-oauth2`, `policy-sqlite`, `policy-postgres` (F1/F2) | — |

Release profile: `opt-level = "z"` for `core` (`3` for `full`), `lto = "fat"`, `codegen-units = 1`, `strip = true`, and **never** `panic = "abort"`.

---

## 16. Prior art and positioning

| | Nushell | PowerShell | gvnix |
|---|---|---|---|
| Existing bash scripts | New language | New language | Unchanged |
| Filter language | Nu language | Script blocks | SQL everywhere |
| Outputs | 1 stream | 6 fixed streams | Any number of named ports with conditions |
| Pre-run planning | Partial type checks | Runtime | `describe`, pushdown |
| Parallelism | Mostly sequential, `par-each` | Sequential, `-Parallel` | Thread per stage, backpressure |
| Fine-grained permissions | — | JEA (Just Enough Administration) | Actions + policy (F1) |

Plain `a | b | c` stays the default syntax; graph syntax (F9) is opt-in for multi-input/multi-output topologies.

Known gaps to keep in view: nested-data ergonomics (`UNNEST`/`flatten`, `json_get`), inline per-record logic (a possible Rhai/Lua expression engine later), interactive UX (tables, completions, error messages), and a `from`/`to` that reads common formats without flags.
