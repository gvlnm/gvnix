# `id` changelog

## 0.1.0 — unreleased

- First implementation (M5), against GNU coreutils 9.4. One row per subject — this process
  when there is no USER operand, each USER operand that resolves otherwise — printed exactly as
  the reference prints it, and typed for `--emit`/`--sql`/`--select`/routing.
- Options: everything on spec card §2 — `-a` (accepted, ignored, `id.c:141-143`),
  `-g/--group`, `-G/--groups`, `-n/--name`, `-r/--real`, `-u/--user`, `-z/--zero`, one or more
  `USER` operands, `--`, and glibc's abbreviation of the long forms (`--use`, `--nam`; an
  ambiguous prefix gets glibc's list in `long_options` order, so `--g` answers
  `possibilities: '--group' '--groups'`). Card §3's `-Z`/`--context` is declared so it can be
  refused with the core's unsupported-flag message. Declared **absent**, because GNU's
  optstring is `"agnruzGZ"` (`id.c:137`): `-A`, `-p`, `-P` (uutils has them, the reference
  answers `invalid option -- 'p'`) and `-h`/`-V`.
- The three combination errors GNU raises after its option loop are GNU's own words, status 1,
  and no `Try 'id --help'` line (`id.c:187-205`): `cannot print "only" of more than one
  choice`, `cannot print only names or real IDs in default format`,
  `option --zero not permitted in default format`. `id`'s `USAGE_EXIT` stays 1, as the
  reference's `usage (EXIT_FAILURE)` gives (`id.c:180-181`).
- Schema `coreutils.id@1`: the card's seven fields in its order, plus `euid_user` and
  `egid_group` appended — the default format writes a *name* after both the real and the
  effective id (`id.c:358-382`), which one `user` field cannot hold. `uid`/`gid` carry the id
  the arguments report (`id.c:431, 439` with `-r`; `id.c:358, 363` in the default format), and
  activation is §4.1 exactly. A `groups` element is a map keyed by this schema's own `gid` and
  `group` fields (CONTRACT_REQUEST.md §2).
- Ids, names and group lists come from the core's identity services of api-0.46 —
  `RunCtx::process_ids`, `passwd_by_uid`/`passwd_by_name`, `group_by_gid`/`group_by_name`,
  `user_groups` — never from `ctx.sys()` directly, so the `GVNIX_TEST_IDS`/`GVNIX_TEST_PASSWD`/
  `GVNIX_TEST_GROUP` fakes reach them and a case recorded in the reference container replays on
  any host.
- The two group lists are the reference's algorithms, not one list reordered: the default
  format's is `xgetgroups` (`id.c:384-417`) — `getgrouplist` for a USER operand,
  `mgetgroups` over `getgroups()` for the process (`lib/mgetgroups.c:158-196`) — and `-G`'s is
  the real gid, then the effective one if different, then that list without those two
  (`src/group-list.c:49-83`). Which of the two sources applies depends on the *resolved* name,
  so `id 1000` behaves like `id ubuntu` (`id.c:252-253`).
- A USER operand is parsed as gnulib parses it (`lib/userspec.c`, `lib/xstrtol.c`), not with
  `str::parse`: `+1000` and a leading blank are numbers, a trailing space is not,
  `4294967295` is refused, digits too wide for `unsigned long` fail with `ERANGE` in the
  record, and `root:wheel`/`root.wheel` are names — `id` passes no group pointer, so no
  separator is looked for.
- `id.read` (Read) is the only action, with `User(each USER)` or no resource (card §5). Every
  diagnostic is an error record in the order GNU makes it, built with `.io(&e)` where the
  reference passes an errno: `no such user`, `failed to get groups for user …`/`for the current
  process`, `cannot find name for user/group ID …`, `cannot get … UID`.
- Review round 1 (still 0.1.0), merged with `origin/main` for **api-0.57 / api-0.58 /
  api-0.59**, which answer both contract asks: `errno_name` knows `ERANGE` (the overflowed
  operand's record carries `"errno":"ERANGE"` and a route can ask for it by name), and the text
  formats spell a nested map's field-id keys as the fields' names, so `--emit jsonl` prints
  `{"gid":1000,"group":"alice"}` — the element shape is unchanged. A bare `user` in `--sql`/
  `--select` is the field now; `group` stays SQL's word and needs quotes. The eight
  hand-written structured expectations that spelled those values were corrected, three cases were
  added (`id-sql-group-quoted`, `id-sql-group-bare`, `id-select-group-with-G`), and
  CONTRACT_REQUEST.md §3 records what the naming does under a narrowing projection.
- Review round 2 (still 0.1.0), merged with `origin/main` again, up to **api-0.71**; the ask
  §3 made is a core defect and **api-0.60** answers it: `define_schema!` builds its schema
  through `Schema::producer`, which records the schema's own field list in `FieldDef::keys` of
  every `List`/`Map` field, and a projection copies the column with it — so `id -G --emit jsonl
  --select 'groups,gid,"group"'` and `--sql 'SELECT groups AS g, uid'` both write
  `{"gid":…,"group":…}`, and a rename keeps the names. No applet code changed for it; the two
  expectations §3 pinned now spell the names, one case is added for the rename
  (`id-sql-rename-keeps-keys`), and every text that said a projection prints numbers or the
  projection's names says what api-0.60 does instead. Only a column computed by an
  expression has no producer, and its nested keys are numbers — `id` computes none.
- `run.rs`: the `group` field is set whenever the row's mask asks for it, including under `-G`,
  whose text prints no standalone group name — a query widens the mask (04 §2.2) and every
  present field must be set (`crates/gvnix-applet-api/src/output.rs:580`), so
  `id -G --select '"group"'` had ended in an internal error (exit 70). The value is the name of
  the id `-g` would report.
- Test hygiene: the in-process cases' fixture databases live in a `DbDir` guard removed on
  `Drop` (the pattern `applets/chmod/src/run.rs:555-587`), named with the pid and the test
  name; before this it left one `/tmp/gvnix-id-*` directory per unit test behind.
- Upstream (uutils 0.12.0 `dc1efd8`): `command()` and the option ids from `uu_app()`,
  `sort_real_gid_first` with GNU's filter rather than upstream's set-dedup, the user-spec
  parser in place of `Passwd::locate`; `-A`/`-p`/`-P` and the SELinux/pretty-print blocks are
  not used. 17 of upstream's 22 tests ported, 5 excluded with reasons — see `UPSTREAM.md`.
