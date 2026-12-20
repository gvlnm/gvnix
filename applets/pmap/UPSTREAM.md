# `pmap` upstream reuse record (08 §1.1)

Upstream: uutils/procps `src/uu/pmap` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c`
(`vendor/uutils-procps/src/uu/pmap`, vendored 2026-12-07).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `command` (the option table) | `pmap.rs::uu_app` | adapted | the flags and their conflicts are upstream's, minus the four rc-file options' behaviour (card §3 puts `-c`, `-C`, `-n`, `-N` out of scope: they are declared so `-h` lists them and `parse` refuses them with the card's message); `-X` stays a `Count` because glibc's getopt hands two `X` results out of the one token `-XX` and the reference counts them, and there is no `--XX` long form because procps-ng 4.0.4 has none (measured: `cargo xtask gnu-run pmap -- --XX 1` says `unrecognized option`) |
| `parse_range`, `parse_address` | `pmap.rs::parse_range` (inline in `uumain`) | adapted | the reference's own parse, not upstream's: glibc's `strtoul(…, 16)` semantics (pmap.c 766, job 293 item 6) — leading blanks skipped, `+`/`-` (a minus negates), `0x`/`0X`, an overflow saturating at `ULONG_MAX` instead of failing; only a value with a character strtoul cannot consume fails, with procps's `failed to parse argument: '<value>'` text the GNU matrix pins |
| `run` | `pmap.rs::uumain` (the pid loop) + pmap.c `one_proc` | adapted | the reference's operand grammar (pmap.c 1168-1185: `/proc/` prefix, `strtoul` base 0, the 1..0x7fffffff bound, the usage text; job 293 item 1) and exit codes (the OR of 1 and 42, item 2); the header line is the reference's (`{tgid}:   {escaped cmdline}`, tgid from `/proc/<pid>/status`, `[comm]`/`[comm] <defunct>`, control characters `?`, item 3 — the upstream `read_cmdline` is not followed); an unreadable `/proc/<pid>/cmdline` prints nothing at all and sets 42, the next pid still runs; the reads go through `RunCtx::proc_read` (card §1) instead of `std::fs` |
| `emit_default` | `pmap.rs::output_default_format` | adapted | the same columns, widths and the ` total  NNNNK` trailer; the rows are also emitted as the card's schema rows (`gvnix.pmap@1`), and the text line is the side row |
| `emit_extended` | `pmap.rs::output_extended_format` | adapted | the same read-first-then-print shape (a failure prints nothing at all, not even the column header), the same Dirty = shared_dirty + private_dirty and the `total kB` footer; `rss` and `dirty` join the schema rows (card §4.1) |
| `emit_device` | `pmap.rs::output_device_format` | adapted | the same Offset/Device columns and the `mapped: … writeable/private: … shared: …` footer, with the same writeable-and-not-shared test for the private total; the maps are read and parsed before the column header prints (the reference's `fopen` precedes it, job 293 item 5) |
| `emit_custom`, `read_smaps` | `pmap.rs::output_custom_format`, `get_smap_table` + pmap.c `print_extended_maps` | adapted | the same field list, `set_more_extended`/`set_most_extended`, the KSM/ProtectionKey disable on missing fields, the quiet mutation that keeps the footer alive, and the `KB ` footer; an empty smaps prints nothing after the pid's line (job 293 item 4b); the column widths are the values' own, grown by the headers and the totals' digits only when the header prints (pmap.c 412-432, item 4a — upstream seeds them at the field-name lengths instead); the data rows keep the schema's default fields because the smaps fields are not in the schema (NOTES.md) |
| `parse_map_line`, `Address`, `Perms`, `Device`, `MapLine` | `maps_format_parser.rs` | verbatim (adapted imports) | the vendored parser; `pmap_field_name` rides along with it |
| `parse_smaps`, `SmapTable`, `SmapEntry` | `smaps_format_parser.rs` | verbatim (adapted imports; one addition) | the vendored smaps parser, totals included; added for job 293 item 4a: the widths start at 0 and grow by the values, and `finalize_widths` extends them by the headers and the totals' digits (procps pmap.c 412-432) |
| `PmapConfig` | `pmap_config.rs` | verbatim | the vendored config: the field list, widths and the `-X`/`-XX` field sets |
| `describe`, `manifest`, `actions`, `plan`, `schema`, `text` | none | fresh (gvnix-native) | the typed half: `gvnix.pmap@1`, `pmap.read`, the `--emit`/`--sql`/`--port` surface and the text formatter over the side rows |

## Excluded upstream tests

`cargo xtask upstream pmap --tests` finds 21 tests in
`vendor/uutils-procps/tests/by-util/test_pmap.rs`; 15 are ported into `tests/uutils.rs`
under their upstream names (the ported `test_most_extended` and `_test_multiple_formats`
drive `-XX` only: upstream also tries `--XX`, which the reference rejects —
`pmap: unrecognized option '--XX'`, measured `cargo xtask gnu-run pmap -- --XX 1` — and
the reference wins). One more porting change: every command reads the fixture `/proc`
(`tests/fixtures/pmap/proc`, pid 1) through `GVNIX_TEST_PROC` instead of the machine's
own. The format assertions are procps's own regexes, and a machine's mappings are
whatever that machine has — the live-`/proc` version of this file was red on CI (a
kernel whose mappings match no regex) while green locally; the fixture holds every
shape the regexes were written for (named binary, library, `[ stack ]`, `[ anon ]`, a
vvar/vdso rendered `[ anon ]`, procps's own rendering). The six excluded:

| Test | Reason |
|---|---|
| `test_default_rc` | the rc-file options (`-c`, `-C`, `-n`, `-N`) are out of scope (card §3): gvnix declares them and refuses every use with `config files are not supported`, exit 1 — golden `pmap-rc-refused`; there is no rc file to read or create |
| `test_create_rc_to` | same as `test_default_rc`: it drives `-N`, which card §3 puts out of scope |
| `test_read_rc_from` | same as `test_default_rc`: it drives `-C`, which card §3 puts out of scope |
| `test_permission_denied` | its premise is a `/proc/1` the test user cannot read (uutils' CI sandbox); on an ordinary Linux `/proc/<pid>/cmdline` and `maps` are world-readable and the pid-1 owner varies with the machine, so the premise cannot be constructed portably. The read-failure paths are pinned by golden `pmap-missing` (an unreadable cmdline prints nothing, exit 42) and `pmap-structured-x`'s read path |
| `test_extended_permission_denied` | same premise as `test_permission_denied`, for `-x` |
| `test_device_permission_denied` | same premise as `test_permission_denied`, for `-d` |

## Upstream bugs found

None. One deliberate difference from uutils: `--XX` is not a long option here because
procps-ng 4.0.4 does not have it (uutils accepts it; measured with `gnu-run`, the
reference wins).