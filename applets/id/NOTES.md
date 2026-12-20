# `id` notes

Reference: GNU coreutils 9.4 in the pinned container `gvnix-gnu-ref:02f2fcaa4b95`
(`cargo xtask gnu-run id -- …`, `cargo xtask gvnix-run id -- …`, `cargo xtask gnu-diff id`,
`cargo xtask golden id --record-from-gnu`), and the unpacked `coreutils-9.4.tar.xz` sources,
cited by file and line throughout — `src/id.c` (460 lines), `src/group-list.c` (129),
`lib/userspec.c` (335), `lib/mgetgroups.c` (197), `lib/xgetgroups.c`, `lib/getugroups.c`,
`lib/xstrtol.c`. Every line quoted here was read in that tree
(the reference GNU 9.4 tree); anything not quoted is **measured**, and the command
is given. Upstream reuse (what came from uutils 0.12.0, what did not, and why) is in
`UPSTREAM.md`; `CONTRACT_REQUEST.md` records three things the API did not give — all three
were answered while this branch was under review: api-0.57 and api-0.58 for the first two,
and api-0.60 for the third (§3), which is the case the answer to §2 exposed under a projection.

## How it works

`id` reads no input. It is a source stage: one row per **subject**, where the subject is this
process when there is no USER operand and each USER operand that resolves otherwise
(`id.c:222-262`). Everything it prints comes from the core's identity services of api-0.46 —
`RunCtx::process_ids`, `passwd_by_uid`/`passwd_by_name`, `group_by_gid`/`group_by_name`,
`user_groups` — and never from `ctx.sys()` directly, because those are the services the stage
test hooks reach (`GVNIX_TEST_IDS`, `GVNIX_TEST_PASSWD`, `GVNIX_TEST_GROUP`), which is what makes
a case recorded in the container replay byte for byte on any host (docs/04 §0 row 0.46, card
§7 pitfall 2).

* `src/args.rs` — `command()` starts from upstream's `uu_app()` (`id.rs:349-435`) with the
  option set corrected to GNU's (`id.c:73-85, 137`), then `parse()` runs GNU's three
  post-option checks in GNU's order (`id.c:191-205`). `-Z`/`--context` is declared so it can
  be refused with the core's unsupported-flag message (card §3); `-a` is accepted and ignored
  (`id.c:141-143`).
* `src/upstream/userspec.rs` — a USER operand, per `lib/userspec.c` and `lib/xstrtol.c`: the
  name look-up, then the numeric form under `strtoul`'s rules. This is the only part of `id`
  that is real parsing; it is adapted from upstream's `Passwd::locate` because that is not
  GNU's parser (UPSTREAM.md, "Upstream bugs found" 4-6).
* `src/upstream/id.rs` — the two group-list orders, `mget_groups` (gnulib's
  `mgetgroups`: prepend the id asked for, then drop elements equal to the first or to the one
  just kept — `lib/mgetgroups.c:158-196`) and `sort_real_gid_first` (`-G`'s head,
  `src/group-list.c:49-83`). Both are pure and unit-tested; upstream's own equivalents were
  rejected for the reasons in UPSTREAM.md.
* `src/run.rs` — the subject loop, the look-ups, every diagnostic in the order GNU makes it,
  and the row. Which id goes into which field is decided once, in `Mode` +
  `schema.rs`'s table; a field the settled mask does not ask for is never looked up
  (`id -u` asks no name question, as `print_user` does not).
* `src/text.rs` — the formatter for the same rows. `id`'s text is a whole-record format
  (uid=/gid=/euid=/egid=/groups=), so the formatter is where GNU's printing rules live:
  `euid` only when it differs (`id.c:368`), the separators, `-z`'s NULs and the double-NUL
  record end for `-Gz` with several users (`id.c:448-455`), and `-n`'s name-or-number
  (`print_user`, `print_group`).

## Where the difficulty is, and how it is pinned

**1. Which id a field carries is not in the mask.** The card's §4.1 says which *fields* are
present; it cannot say which *value* is in them, and GNU's answer differs by format: the
default format prints the real ids under `uid=`/`gid=` (`id.c:358, 363`) while `-u`/`-g` print
the **effective** ones and `-r` switches them back (`id.c:431, 439`). So `uid` is
"the id these arguments report", and `-r` is a value rule, never a mask rule. This is a
measured difference: with a setuid+setgid copy of the reference's own `id`, run as
1000:100 with supplementary groups 27,4,

```
$ id -u ; id -ur
0            # effective
1000         # real
```

(pinned by the edge cases `id-edge-u-real-differs`, `id-edge-ur-differs`, and by the
`gvnix id`/`id -u` rows of `tests/gnu-diff.yaml` for a run where they are equal).

**2. The default format needs two names for the same kind of id.** When real and effective
differ, GNU prints `uid=1000(ubuntu) gid=100(users) euid=0(root) egid=0(root)`
(`id.c:358-382`) — a *name* after each. One `user` field cannot hold both, so this schema
carries `euid_user`/`egid_group` as well (measured with the same setuid copy; the bytes above
are what the reference printed, and they are the expectation of
`id-edge-effective-ids-differ`). Why the fields are appended rather than the card's first
seven re-read: field order is append-only (04 §3). Accepted in review round 1 — see "The
review's answers".

**3. There are two group lists, and they come from two different syscalls.** The default
format's `groups=` is `xgetgroups(username, primary)` (`id.c:393`, `lib/xgetgroups.c`):
`getgrouplist` when a USER was named (`lib/mgetgroups.c:73-96`) and this process's
`getgroups()` with the effective gid put first when it was not (`lib/mgetgroups.c:158-160`).
`-G` is a different function: it prints the **real** gid, then the effective one if it
differs, then the same `xgetgroups` answer without those two (`src/group-list.c:49-83`). Both
orders are implemented in `src/upstream/id.rs` and pinned apart: `id-G`, `id-default`,
`id-edge-G-different-effective-gid` (`-G` = `100 0 4 27` where the default format's list is
`0,4,27,100`).

The fork that the first implementation got wrong: `id.c:252-253` fills `pw_name` from the
entry a **numeric** operand resolved to, so `id 1000` takes the `getgrouplist` path like
`id ubuntu`, and only the bare `id` reads this process's supplementary list. Measured on the
host, where the two orders genuinely differ:

```
$ id | grep -o 'groups=.*'
groups=1000(alice),4(adm),…,113(docker),988(ollama),993(render)
$ id 1000 | grep -o 'groups=.*'
groups=1000(alice),4(adm),…,993(render),101(lxd),113(docker),988(ollama)
```

and in the container, where a numeric operand also proves the name is the resolved one:
`id 1000` prints ubuntu's groups, while `id` (the container's uid 1000 with no supplementary
groups) prints one group. Pinned by `id-user-numeric`, `id-user-G-numeric` (compared in the
same case against `id-user-Gn`, the same list by name).

**4. A USER operand is not a uid.** GNU parses it with `parse_user_spec`
(`lib/userspec.c:113-192`), whose numeric branch is `xstrtoul`/`strtoul` — not Rust's
`from_str`. Measured in the container, and implemented in `src/upstream/userspec.rs`:

| operand | the reference | why |
|---|---|---|
| `+0` | root's ids | a leading `+` skips the name look-up and `strtoul` takes the sign (`userspec.c:156`) |
| `" 1000"` | ubuntu's ids | `strtoul` skips leading blanks (`xstrtol.c:102`) |
| `"1000 "` | `‘1000 ’: no such user` | a character after the digits with `valid_suffixes == ""` (`xstrtol.c:129-139`) |
| `4294967295` | `no such user` | `(uid_t) tmp != (uid_t) -1` (`userspec.c:171`) |
| `18446744073709551616` | `no such user: Numerical result out of range` | `LONGINT_OVERFLOW` from `xstrtol.c:113-117`, and `id.c:247` prints `errno` |
| `root.wheel`, `root:wheel` | `no such user` | `id` passes no `gid` pointer, so no separator is ever looked for (`userspec.c:261, 266`) |

The last two rows are also the difference from `chown`, which does pass a group; the same
parser is deliberately **not** shared, and `a_dot_or_a_colon_is_part_of_the_name` in the unit
tests says so.

**5. Names that do not exist are handled three different ways.** The default format looks a
name up and prints the number with no word (`id.c:359-366`); `-u -n` complains once, before
its own value (`print_user`, `id.c:335-347`); `-g -n` likewise (`print_group`,
`src/group-list.c:107-124`) but the *default* `-g` does not look at all; `-G -n` complains for
**each** group in the list that has no name, in list order
(`src/group-list.c:81` → `print_group`). The status is 1 in each complaining case, because
GNU's `ok` flag is cleared (`id.c:342`, `group-list.c:122`), and the records stay in order.
Pinned by `id-edge-Gn-no-names`, `id-edge-un-no-name`, `id-edge-default-no-names` (a
supplementary list in an order no kernel returns, which is what pins "the list is kept in the
order it was given"), and byte-for-byte by `id-edge-Gn-no-names-sorted`, measured against the
reference with the same two databases mounted.

**6. One failure ends the run, another only loses part of a record.** `geteuid`/`getuid`/
`getegid`/`getgid` failing is `error (EXIT_FAILURE, errno, _("cannot get … UID"))` — nothing
is printed — and *which* of the four GNU reaches first depends on the flags
(`id.c:270-299`): `-u -r` says "real UID", `-g` says "effective GID", `-G` says "real UID"
and never asks for the effective one. A group-list failure is a warning, not an exit: the
default format prints what it has and drops the `groups=` part (`id.c:394-403`), `-G` keeps
the head it already printed (`src/group-list.c:49-75`). The core makes the first case
reachable in tests: a malformed `GVNIX_TEST_IDS` is an error rather than the real system, and
`an_unanswerable_process_has_no_ids` walks the five flag shapes; the second is the pair
`id-edge-group-database-missing` / `id-edge-group-database-missing-G`. What the reference does
with a group database it cannot read is *not* that failure: measured, `/etc/group` at mode 000
makes `getgrgid` answer null but leaves `getgrouplist` working, and `id ubuntu` prints
`uid=1000(ubuntu) gid=100 groups=100` and exits 0 (`-G ubuntu` → `100`, `-gn` → the complaint
and `100`, exit 1). Those bytes are replayed by `id-edge-group-file-empty`,
`-G` and `-gn`, so the applet does not turn "no group names" into an error it never got. Every
one of these records is built with `.io(&e)` so `code` carries the errno (04 §8); since
api-0.58 the record carries its *name* too (`"errno":"ERANGE"`), and `id-err-route` routes on
that.

**7. `id`'s usage errors exit 1, not 2.** GNU's `default:` case calls
`usage (EXIT_FAILURE)` (`id.c:180-181`), so `id -x`, `id --g`, and the three post-option
combination errors all exit 1, and the combination errors come from
`error (EXIT_FAILURE, 0, …)` — which prints **no** `Try 'id --help'` line
(`id.c:191-205`). The core's `Applet::USAGE_EXIT` default is already 1
(`crates/gvnix-applet-api/src/applet.rs:77`), so `id` does not override it; the three
combination messages are `UsageError::fatal(msg, 1)` with GNU's exact words. Measured, and
pinned by `id-err-two-only-flags`, `id-err-names-real-default`, `id-err-zero-default`, and
the `-x`/`--g`/`--s`/`--gr` rows of the differential matrix.

**8. Quoting is the locale's.** `id.c:247` quotes the operand with gnulib's `quote()`: in the
reference container's `C.UTF-8` that is `‘…’`, and `quote_name(…, QuoteStyle::Locale)` gives
the same. In a plain `C` locale the reference uses ASCII `'…'` — which is why the ported
upstream tests, whose reference is the host's GNU under `gvnix_test`'s `LC_ALL=C`, re-ask it in
`C.UTF-8` instead of rewriting its message (see the helper in `tests/uutils.rs`).

## Known differences from GNU

One, and it is not reachable without GNU's own start-up side effects:

* `id ''` (an empty operand). The reference prints
  `id: ‘’: no such user: No such file or directory`: `id.c:240` refuses an empty spec, so no
  look-up runs, and `id.c:247` prints `errno` — the `ENOENT` its own SELinux probe left
  behind (`is_selinux_enabled()` at `id.c:126-127`). We have made no failing call, so the
  message has no errno suffix; the words, the quoting and the status 1 are the same. Measured
  with `cargo xtask gnu-run id -- ""` and `cargo xtask gvnix-run id -- ""`; pinned as
  `id-edge-empty-operand` (`skip_gnu`) and excluded from the differential matrix with the same
  reason. An applet that reproduced it would be inventing an errno it never got.

## Deliberate deviations from the card, and where the card is not followed

1. **Two schema fields beyond §4's table**: `euid_user`, `egid_group`, appended after the
   card's seven in append-only order. Necessary to print the default format at all when real
   and effective differ (card §7 pitfall 1 is exactly this case). Proof: the setuid
   measurement in "Where the difficulty is" 2. Accepted in review round 1.
2. **A `groups` element is a map keyed by this schema's own `gid`/`group` field ids**
   (`ID::GID`, `ID::GROUP`) — the card's "list of {gid, name}" as far as the value model goes
   (`crates/gvnix-core/src/value.rs:25`, `crates/gvnix-core/src/schema.rs:22-23`). api-0.57
   spells such a key as the field's name in the text formats, so `--emit jsonl` writes
   `{"gid":1000,"group":"alice"}`; the shape and the code are unchanged, and so are the keys
   under a projection: the field records its producer's list (`FieldDef::keys`,
   crates/gvnix-core/src/schema.rs:94-100) and a projection copies it with the field
   (crates/gvnix-plan/src/query.rs:465-478), which is how api-0.60 answered CONTRACT_REQUEST.md
   §3. A column computed by an expression has no producer, and its nested keys are numbers.
3. **`-Z`/`--context` is in `command()` but refused** with the core's unsupported-flag
   message (`UsageError::unsupported`, 04 §2), rather than being absent. Card §3 asks for it
   to be refused with that mechanism; the difference from GNU (which on this kernel says
   `--context (-Z) works only on an SELinux-enabled kernel`, `id.c:145-158`) is intentional and
   shared with every other applet's out-of-scope options.
4. **No `-A`, `-p`, `-P`.** uutils declares them; the reference's optstring is `"agnruzGZ"`
   (`id.c:137`), so `id -p` is `invalid option -- 'p'` there — measured — and our `command()`
   does not offer them either. This is the opposite of the usual direction (upstream has more
   than GNU), and it is why five upstream tests are excluded.
5. **`--help`/`--version` are long-only**, because GNU's optstring has no `h`/`V`
   (`id.c:137`): `id -h` is `invalid option -- 'h'` in the reference (measured, and a matrix
   row). Their text is gvnix's, as everywhere.
6. **`describe` offers projection only.** Card §4.3; there is no filter to push down because
   producing a row *is* asking the kernel. `plan.rs`'s `supports()` says so explicitly.
7. **A query widens the mask, it never narrows the arguments' own fields** (04 §2.2). If
   `--select uid` is asked with `id -G`, both `groups` and `uid` are computed: the text of the
   stage is what the arguments ask for, and the rows must be printable (04 §9.1).
8. **`-G`'s first field on a group-list failure** is the real gid alone, and the *effective*
   gid is included only when it differs (`src/group-list.c:49-57`) — the failure path keeps
   what was already printed. No golden could show this on a healthy system; it is pinned by
   `id-edge-group-database-missing-G`.

## Upstream bugs found

Ten, listed with their measurements in `UPSTREAM.md` ("Upstream bugs found"): three options
that are not GNU's, two group-ordering algorithms that differ from gnulib's, six details of
the user-spec parser (`+1000`, blanks, `4294967295`, …), and two combination-error messages
that are upstream's own words. Nothing in this applet copies an upstream behaviour that the
reference does not have; where upstream's shape was kept (the option ids, the `Mode` choice,
the user loop, `sort_real_gid_first`'s name), the value rules are the reference's.

## Tests, and what each suite is for

| suite | cases | what it pins |
|---|---|---|
| `tests/golden/text.yaml` | 29, **all recorded from the reference** (`--record-from-gnu`) | every output shape, replayed here through the fakes and the two fixture databases |
| `tests/golden/errors.yaml` | 24 (9 `skip_gnu`) | G8: usage errors, the combination errors, `-Z`, unknown users, the refused and fatal paths, the action manifests |
| `tests/golden/structured.yaml` | 32 (12 `skip_gnu`, every expectation written by hand) | G6: JSONL for each format, real/effective selection, USER rows, null names, the masks, SQL projection/filter/rename including the quoting of `user` and `group`, a field `-G`'s text never prints, the element keys a projection and an `AS` rename keep, port routing, error-record routing by errno name, unknown fields |
| `tests/golden/pipeline.yaml` | 11 (7 `skip_gnu`) | G7: middle and first stage compared live with the shell+GNU, bounded RSS with a 1 GiB unread edge, pipefail, cancellation, panic isolation |
| `tests/golden/edge.yaml` | 18 written + the 46 generated rows = 64 | G9: ids the container cannot give (differing effective ids, ids with no names, an unreadable group database), the empty operand, an operand named `-u`, the huge-operand rows |
| `tests/gnu-diff.yaml` | 135 rows, both sides in the reference container | every in-scope option alone and in combination, the USER-operand forms, the refusals: 135 identical, 0 different |
| `tests/uutils.rs` | 17 ported (of upstream's 22), 5 excluded | the upstream tests, unchanged in name and shape, compared with the host's GNU |

`applets/id/tests/fixtures/id/passwd` and `…/group` are the reference container's own
`/etc/passwd` and `/etc/group`, and every case that prints a name points
`GVNIX_TEST_PASSWD`/`GVNIX_TEST_GROUP` at them. That is what makes a case recorded in the
container mean the same bytes here: the card's pitfall 2 fakes give ids, but GNU cannot see
any fakes, and a *name* in GNU's output comes from the database. With the databases pinned the
same way on both sides, all 29 text cases and all 135 differential rows are recorded from the
reference rather than hand-written; the `GVNIX_TEST_IDS` values that a real process can have are
the ones the container itself reports (uid/gid 1000 = `ubuntu`, no supplementary groups), and
the ones it cannot (differing effective ids, extra groups) are measured with `setpriv` and a
setuid copy, as the edge suite's comments show.

Host-dependent, and therefore compared live rather than recorded: the `pipeline` cases (they
use numeric forms only, because the container runs as the caller's uid — the same number on
both sides, while a name would not be), and the 17 ported upstream tests, which ask the host's
GNU through `expected_result`.

## Timing (card §10 waives G10, and asks for a timing)

`cargo xtask gate id` runs four bench rows (the fourth is the only one doing real work: four
USER operands, so four `getpwnam`/`getgrouplist` rounds plus a name look-up per group). Every
run of them on this machine, oldest first: hyperfine 3 warmups + 10 runs in the reference
container, peak RSS from `/usr/bin/time -f %M`. the host carries other heavy jobs, the hub's CI
and a VS Code server throughout; the load each run ended at is in the heading.

| row | the committed gate (15:24, load 3.4) | the run before it (15:16, load 18.5) |
|---|---|---|
| `id` | 0.77 vs 0.77 ms (x0.99) | 0.96 vs 0.89 ms (x1.08) |
| `id -u` | 0.62 vs 0.67 ms (x0.93) | 0.98 vs 0.77 ms (x1.27) |
| `id -G` | 0.65 vs 0.62 ms (x1.03) | 0.92 vs 0.84 ms (x1.09) |
| `id -Gn root ubuntu daemon lp` | 0.86 vs 0.93 ms (x0.92) | 1.19 vs 1.25 ms (x0.95) |

Peak RSS is identical in every run of a given build: 5632 KiB here against the reference's
1792-2048 KiB, far inside the 2×GNU + 8 MiB limit — it is the static release image of a binary
that links every applet, not anything `id` allocates. For the record, the same four rows at
three other moments: x0.94/x1.04/x1.08/x0.84 (12:56, load 4.0), x0.89/x1.11/x1.07/x0.90
(13:03, load 3.0), x1.01/x1.24/x0.86/x1.08 (15:06, load 16.6), and a standalone
`cargo xtask bench id` at x1.03/x1.02/x1.05/x0.87 (12:46, load 4.8). Six samples at three load
levels: everything within the thresholds (wall ≤ x1.5, RSS ≤ 2×GNU + 8 MiB), the worst single
figure x1.27 at a load average of 18.5, and no trend — the wall time of the first three rows is
process start plus a handful of syscalls, and the fourth (the only one with work of its own)
lands on either side of the reference. G10 never failed, so it was never rerun for that reason;
the gate tool has no "waived" state and an empty `benches/bench.yaml` reports FAIL, which is why
the rows exist at all. `id` holds nothing: a stage that reads no port cannot buffer.

A standalone `cargo xtask bench id` is listed with the runs above. `id` holds nothing: a stage
that reads no port cannot buffer.

Round 2 adds two more runs of the same four rows, both on a clean, committed tree (the review's
item 3 — round 1's table named `c96ed0e14a0d-dirty`, a dirty tree), and both green end to end:
`e8987ce` at 05:49 (load 22.4) x0.93/x1.01/x1.14/x0.97 and `a04c736` at 05:54 (load 16.6)
x1.00/x1.05/x1.15/x1.17. Peak RSS moved with the build, not with `id`: 6144/5888 KiB against
the reference's 1792-2304 KiB, where round 1's build read 5632/1792-2048 — the merged core links
more applets and its own image is larger, which is what the limit (2×GNU + 8 MiB) is for. Eight
samples now, at five load levels up to 22.4: every figure inside the thresholds (wall ≤ x1.5,
RSS ≤ 2×GNU + 8 MiB), the worst single one x1.27 at 18.5 — the two round-2 runs were never
rerun for a failed G10, and G10 did not fail in either.

## Open questions, and the review's answers (round 1)

All five were put up at `556f90a`; the review of that tip answered them. Nothing here is my
interpretation of an answer — the wording in the answers is what the review said, and what
changed in this branch because of it is in PR.md, "Review round 1".

1. **The two appended name fields.** *Asked:* is `euid_user`/`egid_group` the right answer to
   the card's pitfall 1, or is the default format's second name out of the structured
   contract? **Accepted.** The default format prints both names, and the schema is append-only,
   so they go at the end. Nothing changed.
2. **The `groups` element shape.** *Asked:* a map keyed by this schema's own field ids — the
   first `Value::Map` any applet produces. **Kept, and answered by api-0.57** (then, under a
   projection, by api-0.60 in round 2): the element is still keyed by `ID::GID`/`ID::GROUP`, and
   the text formats spell those keys as names, `{"gid":1000,"group":"alice"}`. No schema, run
   or text change; the eight hand-written
   structured expectations that spelled the numbers were corrected to the names, and the two
   under a narrowing `--select` were left as round 1 had them — §3 stayed open then, and api-0.60,
   merged in round 2, answers it: those two cases print the names now.
3. **`-G` on a subject whose real gid is not in `getgroups()`.** *Asked:* follow
   `src/group-list.c:49-83` literally (head `rgid`, then `egid` if different, then the
   `mgetgroups` answer with those two filtered out), which lets a group into `-G` that
   `getgroups()` never returned, where upstream's `sort_real_gid_first` deduplicates instead.
   **Accepted: GNU's rule** (UPSTREAM.md item 3 keeps the difference recorded). Unobservable on
   Linux — measured: `setpriv --groups=4,20,4 --reuid 1000 --regid 1000 id -G` prints
   `1000 4 20`.
4. **Numeric USER operands take the resolved user's group list.** *Asked:* certain per
   `id.c:252-253`, but the card's §4 says only "USER operands". **Accepted. Keep the case and
   its comment** — `id-user-G-numeric`, and the comment in `src/run.rs::xgetgroups` and
   `src/upstream/userspec.rs`.
5. **The container's `/etc/passwd`+`/etc/group` as fixtures.** *Asked:* is that the right way
   to pin names — it buys 29 recorded-from-GNU text cases and the 135-row matrix instead of
   hand-written bytes? **Accepted. They hold no password hashes** (the `x` field is the
   placeholder, not a hash), and the rule stands: every text case that prints a name pins
   `GVNIX_TEST_PASSWD`/`GVNIX_TEST_GROUP` to those two files.

## What this round changed

The review found no defect in the applet. Everything below follows from the core's three
answers, plus one invariant the answer to §2 exposed:

* Eight hand-written structured expectations corrected: the `groups` element keys to
  `"gid"`/`"group"` (`id-jsonl`, `id-jsonl-G`, `id-jsonl-users`, `id-jsonl-no-names`,
  `id-sql-1`, `id-route`), `id-err-route` to `"errno":"ERANGE"` and to routing on the name,
  and `id-select-keyword` to the field a bare `user` now is. Each value was re-derived from the
  case's own `GVNIX_TEST_IDS` and fixtures before being compared with the run, as the review
  asked.
* Three cases added: `id-sql-group-quoted`/`id-sql-group-bare` (a quoted `group` is the field,
  a bare one is the core's parse error at the column) and `id-select-group-with-G`.
* `src/run.rs`: `group` is now set whenever the row's mask asks for it, including with `-G`,
  whose own text prints no standalone group name. A query naming the field widens the mask
  (04 §2.2) and the core requires every present field to be set
  (`crates/gvnix-applet-api/src/output.rs:580`), so `id -G --select '"group"'` had ended in an
  internal error (exit 70). The value is the name of the id `-g` would report — the effective
  gid, or the real one with `-Gr` — and `the_rows_and_the_mask` now pins that row, with the
  golden case above it. Nothing about any output that already worked changed: all 45 unit tests
  and every other suite passed before and after.
* `user` is no longer quoted anywhere in the docs or the suites; `group` still is, with the
  reason said once (SQL's `GROUP BY` word) rather than as a general quoting rule.
* `src/run.rs`'s test fixture helper is now a `DbDir` guard with `Drop` (the `Scratch` pattern
  `applets/chmod/src/run.rs:555-587` established). It had left a `/tmp/gvnix-id-*` directory of
  fixture databases per unit test — 24 of them from the previous round — and because the name is
  stable its mtime never moves, so a `-newer <mark>` hygiene check cannot see them. All removed;
  `cargo test -p applet-id --lib` leaves none (`ls -d /tmp/gvnix-id-* | wc -l` → 0).
* `CONTRACT_REQUEST.md` §1 and §2 marked answered, and §3 added: a narrowing projection
  renumbers the row's schema, so at api-0.59 a nested map's field-id keys named the
  projection's fields — `id -G --emit jsonl --select 'groups,gid,"group"'` printed
  `{"group":100,"3":"users"}`. Not worked around; `src/text.rs` reads the element map by field
  id, so GNU's own output does not depend on it. Round 2's merge answers §3 (api-0.60) and the
  two cases follow, below.

## What this round (2) changed

The review of round 1 (tip `512cdc4`) found no defect in the applet and accepted the `-G "group"`
fix and the `DbDir` guard; its one open ask, CONTRACT_REQUEST.md §3, is a core defect that
api-0.60 fixes, so this round's only functional change is in the expectations that §3 pinned.

* `id-select` and `id-select-widens`: the `groups` element keys are now `"gid"`/`"group"`.
  Every value was re-read against that case's own `GVNIX_TEST_IDS` ("1000 0 100 0 27,4") and its
  written-out fixtures before being compared with the run: the default format's list is the
  effective gid 0 (`root`), then `mgetgroups` over `getgroups()` = 27 (`sudo`), 4 (`adm`) —
  `id.c:388-393`, `lib/mgetgroups.c:158-196` — and the values themselves did not change.
* One case added, `id-sql-rename-keeps-keys`: `--sql 'SELECT groups AS g, uid'`. `AS` renames
  the column; the binding of a bare field is the field's definition, `keys` included, so `g`
  is the same three maps with their names. The core's own test for that
  (`a_nested_map_is_keyed_by_field_names`, `crates/gvnix-formats/src/tests.rs:393`) renumbers
  the row the same way; this is the applet's side of it.
* Nothing in the applet's code: `src/schema.rs`, `src/run.rs`, `src/text.rs` are untouched, as
  the review asked — the shape (`Value::Map` keyed by `ID::GID`/`ID::GROUP`) is what api-0.60
  names, so it stays.
* Every text that said a projection prints numbers, or names from the projection, is gone: the
  structured suite's header and its G6.4 block, `NOTES.md` 2 of "Deliberate deviations" and the
  §3 half of round 1's answer 2, `USAGE.md` §2, `PR.md`, and `CONTRACT_REQUEST.md` §3, which
  now says what api-0.60 does.
* `GATES.md`: regenerated on a clean, committed tree, so the table names a real commit instead
  of `c96ed0e14a0d-dirty`. Gate logs are kept under `target/scratch/` only, never `/tmp`.

## Notes for the reviewer

* Every message in this applet is either recorded from the reference or has a measured command
  beside it. The pairs are: the golden case id (in `tests/golden/*`) ↔ the `src/` comment that
  quotes GNU's line. If a case is `skip_gnu`, its comment names the `docker run …` that
  printed the bytes.
* Ordering of diagnostics is tested against GNU with `2>&1` in the differential harness; note
  that both sides put stderr before a buffered stdout when the output is a pipe, so the
  interleaving matches without anything here trying to reproduce it.
* `git diff --stat origin/main.. -- . ':!applets/id'` is empty: nothing outside
  `applets/id/` was touched, and `Cargo.lock` is not committed.
