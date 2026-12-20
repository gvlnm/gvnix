# `groups` notes

## Platform notes (spec card §6)

- Windows: not supported. The applet is UNIX-only (`AppletMeta::platforms =
  PlatformSet::UNIX`, and both schema fields carry `platforms = UNIX`), so on a Windows
  build the core refuses to run it with its own message and exit 1 before `run` ever
  starts; nothing in `src/platform/windows.rs` claims a behaviour (the file is the
  mandatory-but-empty scaffold, 04 §6).

## Known differences from GNU

None. `cargo xtask gnu-diff groups` is 47 cases, all identical, including every operand
form GNU's `groups` takes and every refusal glibc's empty optstring produces. The two places
the implementation could plausibly have differed were measured and match:

* **A number is a name here.** `id` parses numeric and `+`-prefixed operands
  (`lib/userspec.c`); `groups` does not — `groups.c:113` is `getpwnam (argv[optind])`, the
  operand as typed. `groups 1000` looks for a user *named* `1000` and, on the reference,
  says `groups: ‘1000’: no such user` even though uid 1000 exists. Pinned by the golden
  cases `groups-number-operand`, `groups-plus-operand`, `groups-space-operand` (errors) and
  by the gnu-diff rows `["1000"]`, `["0"]`, `["+0"]`, `[" 1000"]`, `["0x10"]`,
  `["4294967295"]`, `["18446744073709551616"]`.
* **A bad option after an operand is still a bad option.** glibc's `getopt_long` permutes
  argv (`groups.c:87`, optstring `""`), so `groups root -x` prints
  `groups: invalid option -- 'x'` and exits 1 without printing the operand's line. Pinned by
  `groups-err-usage-after-operand` (errors) and the gnu-diff rows `["root", "-x"]`,
  `["-x", "root"]`, `["root", "--", "ubuntu"]`.

## Deliberate deviations (approved by Claude)

None. One thing the card asked for could not be done as written, and is done the closest way
the card's own constraints allow:

* **Card §7 pitfall 5** asks for a unit test comparing `groups` with `id -Gn [USER]`
  through the hooks. Card §11 admits no dependency beyond `gvnix-applet-api`, so the test
  cannot link the `id` crate. Instead: `src/run.rs`'s unit tests pin, for the same hook
  values, the exact outputs `id -Gn` gives for them — the ones `applets/id`'s own goldens
  record from GNU (`id-user-Gn`: `ubuntu adm dialout cdrom floppy sudo audio dip video
  plugdev`, and `id-Gn`: `ubuntu` for the container's process) — and `cargo xtask gnu-diff
  groups` pins `groups` against GNU for the same arguments in the same container. The two
  commands share GNU's `print_group_list` (`src/group-list.c:31-81`), so the agreement is
  structural, not incidental.

Two measured positions GNU cannot be put in by the container's own process, and which are
therefore hand-written goldens with the measurement quoted on the case:

* `groups-nameless-gid` (text): `setpriv --reuid 1000 --regid 0 --groups=27,997
  /usr/bin/groups` → `root sudo 997`, `cannot find name for group ID 997`, exit 1.
* `groups-edge-supp-list` (edge): `setpriv --reuid 1000 --regid 1000 --groups=4,27
  /usr/bin/groups` → `ubuntu adm sudo`, exit 0.

## Open questions for review

* The `groups` element's map keys are named by `FieldDef::keys` (`src/schema.rs`), the
  api-0.60 mechanism the card's §4 table ("list of {gid, name}") implies but does not name.
  If the owner would rather the keys stayed numbers (the pre-api-0.60 shape), the change is
  the `key_defs`/`row_schema` pair in `src/schema.rs` alone — the rows, the text and every
  golden already read the positions as constants (`MAP_GID`, `MAP_NAME`).