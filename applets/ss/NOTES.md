# `ss` notes

## Known differences from GNU

1. The dump of *every* table. `ss -a` with no kind flag, and `ss -A all`, consult iproute2's
   whole `default_dbs`: they print the `nl` (netlink) rows -- and `packet` ones, given a
   socket -- which the core never hands out. `RunCtx::sockets`/`SockWant` (docs/03 C56.2)
   read TCP, UDP and unix, and `SsArgs::dbs` stops at `db_bits::ALL`, those three. In the
   fixture network that is ten `nl` rows on iproute2's side (`ss -a -n`: 45 lines to our 35);
   the *default* dump (`ss`, no `-a`) matches exactly, because the `SS_CONN` state default
   drops the netlink sockets anyway. Both all-tables forms are therefore not netdiff cases;
   `tests/golden/text.yaml`'s `ss-default` covers the shape over a recording, which has no
   netlink sockets in it either.
2. `-A` names a table this pilot has none of. `ss -A raw` and `ss -A packet` are real table
   ids for iproute2; `-w/--raw` and `-0/--packet` are card §3, so we answer them with ss's own
   `"raw" is illegal socket table id` + usage + exit 255, which is what iproute2 answers for a
   name it does not know (`-A icmp`, `-A UDP`, `-A ''`; all four measured in the container).

## Deliberate deviations (approved by Claude)

None.

## Open questions for review

1. `ss -s`'s `Total:` line counts every socket in the namespace, so it counts the netlink
   socket of the `ss` that ran a moment ago: on its own `gvnix ss -s` and iproute2's agree
   exactly (both 36 in the fixture network), but in a long `netdiff` run the two reads of the
   same container differ by one or two. The five `-s` cases mask the count and compare the
   per-transport table, which is what `-s` reports, exactly.
3. *Answered in review (Claude, 2026-12-01):* `-M` and `-Z`/`-z`/`--context` are refused
   with `UsageError::unsupported`, as card §3 lists them (`args.rs`; measured
   `ss: option '-Z/--context' is not supported by gvnix yet`, 255). The context column
   (`SockOwner::security_context`) and the `-M` line are a later version's.
2. `ss -t -a -n -i` prints `lastsnd:`/`lastrcv:`/`lastack:` for the fixture's idle connection
   in milliseconds since it last sent or received: values that grow with the wall clock and
   start near 1000. netdiff's mask turns digits into `9` but keeps their count, so a read at
   998 ms and one at 1004 ms compare unequal. The case has passed every run so far; it is the
   one case in the matrix whose comparison can land on a digit boundary.
4. Two gvnix-option paths ended in a panic (exit 70, `ss: internal error: …`) and are guards now,
   found while writing `USAGE.md`, not by a case: neither is reachable in-process, and no
   golden or pipeline case pairs a query option with them, so nothing here can cover them.
   (a) `SsText::row()` paired a row with its laid-out line by `inode` and, for a row with no
   `inode`, took index 0 — `remove(0)` out of an empty pool when the run laid out nothing at
   all, which is every `-h`/`-V` run with `--sql`. It now takes a line only when one is left,
   and such a run exits 0 printing **nothing**: the display text went out as bytes and the
   core's query stage replaced the stage's output with its own. `ls` answers the same command
   (`ls --help --sql "WHERE size > 0"`) with its help, because clap prints it before the plan
   exists; ss cannot, because ss's `-h` is iproute2's own text, printed by `run()` (a golden
   of it). Should a byte-only stage's bytes survive a query stage? (b) `--select rmem`/`--sql
   "WHERE timer = 'keepalive'"` names a `details` field without `-e -m -i -o`; the plan makes
   it present, `socket_values` answers `Absent` for it, and the core refuses a present field
   with no value. The row now gets the widened `SockLookups` (`run.rs`, next to the `owners`/
   `users`/`ifnames` presence tests that already do this), so the field carries its value;
   `SockWant` stays the flags' `want()`, so the kernel is not asked for `tcp_info`/`mem` by
   field name and those fields print nothing — which is what `plan.rs`'s `detail_asked` stub
   ("its lookups then come along") reads as if it would do. Worth deciding there, here or in
   the core.
