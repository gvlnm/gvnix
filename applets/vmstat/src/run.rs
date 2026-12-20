//! The run: `-h`/`-V` write their text and stop; each mode then reads its `/proc` files
//! through [`RunCtx::proc_read`] (fixtures answer under `GVNIX_TEST_PROC`) and prints
//! procps 4.0.4's shapes — the report loop's rows for the formatter, the other modes'
//! bytes themselves.
//!
//! Loop shapes are the reference's, per mode: the report sleeps *before* each report and
//! repeats its header every 21 rows (its formatter counts rows); `-d`/`-p`/`-m` sleep
//! *after* each report but the last and print their first header only under `-n`
//! (`if (!moreheaders) header`, vmstat.c:690, 771-772, 705-708). `-f`, `-s` and `-D` are
//! single blocks that ignore delay and count.

use gvnix_applet_api::prelude::*;

use crate::args::{Display, Mode, VmstatArgs};
use crate::procfs;
use crate::report::DeltaState;
use crate::text;

pub fn run(a: &VmstatArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        // procps prints these from inside its option loop and exits 0 there (vmstat.c's
        // `usage`/`-V` arms): nothing else runs.
        let t = match d {
            Display::Help => crate::args::USAGE_TEXT.to_string(),
            Display::Version => crate::args::version_text(),
        };
        let _ = io.out().bytes(t.as_bytes());
        return Ok(io.status());
    }
    let sleep = |ctx: &RunCtx, a: &VmstatArgs| -> Flow {
        ctx.sleep(std::time::Duration::from_secs(a.sleep_time as u64))
    };
    match a.mode {
        Mode::Forks => {
            let stat = procfs::read_stat(ctx)?;
            let _ = io.out().bytes(text::forks_text(&stat).as_bytes());
        }
        Mode::Stats => {
            let stat = procfs::read_stat(ctx)?;
            let counters = procfs::read_vmstat_counters(ctx)?;
            let mem = procfs::read_meminfo(ctx)?;
            let _ = io
                .out()
                .bytes(text::stats_text(&mem, &stat, &counters, a.unit.div, a.unit.ch).as_bytes());
        }
        Mode::Disk => {
            let tz = ctx.tz();
            // vmstat.c:689-729: `if (!moreheaders) diskheader()`, then
            // `for (i = 0; infinite || i < num_updates; i++)` re-reading each pass; per
            // row, partitions are skipped first and the header repeats on `moreheaders
            // && j % height == 0` — so with no disks at all, no header appears.
            let moreheaders = !a.one_header;
            if !moreheaders {
                let _ = io
                    .out()
                    .bytes(text::disk_header(a.wide, a.timestamp, &tz).as_bytes());
            }
            let bound = report_bound(a, a.num_updates, ctx);
            let mut i = 0u64;
            while i < bound {
                if ctx.cancelled() {
                    return Ok(Status::cancelled());
                }
                let entries = procfs::read_diskstats(ctx)?;
                let ts = ctx.wall_clock();
                for (j, e) in entries.iter().enumerate() {
                    if !e.is_disk {
                        continue; // `not a disk` (vmstat.c:706-707)
                    }
                    if moreheaders && j % a.header_height == 0 {
                        let _ = io
                            .out()
                            .bytes(text::disk_header(a.wide, a.timestamp, &tz).as_bytes());
                    }
                    let _ = io
                        .out()
                        .bytes(text::disk_line(e, a.wide, a.timestamp, &tz, ts).as_bytes());
                }
                if i + 1 >= bound {
                    break;
                }
                // procps line-buffers stdout (setlinebuf, vmstat.c:1067), so every
                // report reaches a pipe or a file as it prints; flush before the sleep
                // (review round 2 #1).
                let _ = io.out().flush();
                if sleep(ctx, a) == Flow::Stop {
                    return Ok(Status::OK);
                }
                i = i.wrapping_add(1);
            }
        }
        Mode::DiskSum => {
            let entries = procfs::read_diskstats(ctx)?;
            let _ = io.out().bytes(text::disksum_text(&entries).as_bytes());
        }
        Mode::Partition(ref name) => {
            // vmstat.c:574-607: the existence check (`procps_diskstats_get`) precedes the
            // header, then one row per report, sleeping between all but the last.
            let mut entries = procfs::read_diskstats(ctx)?;
            if !entries.iter().any(|e| e.name == *name) {
                return Err(procfs::fail(&format!("Disk/Partition {name} not found")));
            }
            let _ = io.out().bytes(text::partition_header(name).as_bytes());
            let bound = report_bound(a, a.num_updates, ctx);
            let mut i = 0u64;
            while i < bound {
                if ctx.cancelled() {
                    return Ok(Status::cancelled());
                }
                // The device is re-read every pass (review round 1 #4: the reference
                // re-reads /proc/diskstats per report, as `-d` does here); the pre-check
                // above the header keeps the first error's shape.
                entries = procfs::read_diskstats(ctx)?;
                let Some(e) = entries.iter().find(|e| e.name == *name) else {
                    return Err(procfs::fail(&format!("Disk/Partition {name} not found")));
                };
                let _ = io.out().bytes(text::partition_line(e).as_bytes());
                if i + 1 >= bound {
                    break;
                }
                let _ = io.out().flush(); // review round 2 #1: flush before the sleep
                if sleep(ctx, a) == Flow::Stop {
                    return Ok(Status::OK);
                }
                i = i.wrapping_add(1);
            }
        }
        Mode::Slabs => {
            // vmstat.c:769-796: the same shape as `-d` (`if (!moreheaders) slabheader()`,
            // the repeat on `moreheaders && j % height == 0`); the caches come name-sorted.
            // The slabinfo file is re-read every pass (review round 1 #4).
            let moreheaders = !a.one_header;
            if !moreheaders {
                let _ = io.out().bytes(text::slab_header().as_bytes());
            }
            let bound = report_bound(a, a.num_updates, ctx);
            let mut i = 0u64;
            while i < bound {
                if ctx.cancelled() {
                    return Ok(Status::cancelled());
                }
                let slabs = procfs::read_slabinfo(ctx)?;
                for (j, e) in slabs.iter().enumerate() {
                    if moreheaders && j % a.header_height == 0 {
                        let _ = io.out().bytes(text::slab_header().as_bytes());
                    }
                    let _ = io.out().bytes(text::slab_line(e).as_bytes());
                }
                if i + 1 >= bound {
                    break;
                }
                let _ = io.out().flush(); // review round 2 #1: flush before the sleep
                if sleep(ctx, a) == Flow::Stop {
                    return Ok(Status::OK);
                }
                i = i.wrapping_add(1);
            }
        }
        Mode::Report => {
            // new_format()'s read order (vmstat.c:372-382): vmstat, stat, meminfo, uptime.
            let counters = procfs::read_vmstat_counters(ctx)?;
            let stat = procfs::read_stat(ctx)?;
            let mem = procfs::read_meminfo(ctx)?;
            let uptime = procfs::read_uptime(ctx)?;
            let mut ds = DeltaState::default();
            let mut num_updates = a.num_updates;
            if a.no_first {
                // `else num_updates++` (vmstat.c:448): the first report is skipped and the
                // loop runs once more. procps still records the baseline snapshot before
                // the loop (vmstat.c:387-388, 468-469), so the report is a real delta over
                // the delay — not the totals (review round 1 #3, measured).
                num_updates = num_updates.wrapping_add(1);
                ds.record(stat, counters);
            }
            let bound = report_bound(a, num_updates, ctx);
            if !a.no_first {
                let mut rep = ds.first(&stat, &mem, &counters, uptime, a.unit.div, a.active);
                rep.time_ns = ctx.wall_clock(); // `-t` stamps every report (vmstat.c:502-531)
                if !emit_row(io, &rep)? {
                    return Ok(Status::OK);
                }
                ds.record(stat, counters);
            }
            // vmstat.c:451-546: `for (i = 1; infinite || i < num_updates; i++)`, the
            // sleep first, the repeated header left to the formatter's row count.
            let mut i = 1u64;
            while i < bound {
                if ctx.cancelled() {
                    return Ok(Status::cancelled());
                }
                // Same as `-d`: `-d` even flushes explicitly (vmstat.c:725); the report
                // loop's rows must be visible on a pipe or a file before the sleep
                // (review round 2 #1).
                let _ = io.out().flush();
                if sleep(ctx, a) == Flow::Stop {
                    return Ok(Status::OK);
                }
                let stat = procfs::read_stat(ctx)?;
                let counters = procfs::read_vmstat_counters(ctx)?;
                let mem = procfs::read_meminfo(ctx)?;
                let mut rep = ds.delta(&stat, &mem, &counters, a.sleep_time, a.unit.div, a.active);
                rep.time_ns = ctx.wall_clock();
                if !emit_row(io, &rep)? {
                    return Ok(Status::OK);
                }
                i = i.wrapping_add(1);
            }
        }
    }
    Ok(io.status())
}

/// The largest number of reports one run prints, and the loop bound every mode uses.
///
/// The report bound for one mode, and only for the test-capped runs (review round 1 #5):
/// `ctx.sleep_is_capped()` (api-0.144) is true when `GVNIX_TEST_MAX_SLEEP` shortens every
/// sleep — the docs/05 §G9 edge suite (10 s, sleeps at 10 ms) and the fuzz runner
/// (`-timeout=5`). There, an unbounded loop (`vmstat 2147483647`, `vmstat 1 2147483647`)
/// is killed mid-stream instead of ending on EPIPE, and 05 §G9 names clamping one of the
/// approved answers to a huge argument, so both shapes stop after `MAX_UPDATES` reports
/// and a finite count is clamped to it. A production run keeps the reference's behaviour
/// exactly: an infinite run stays infinite and a count is used as given (the reference's
/// `vmstat 5` never stops on its own).
///
/// The bound itself is the sleep budget: the fuzz runner gives libFuzzer `-timeout=5`, so
/// 500 reports × 10 ms was already a "timeout" (deep round 2, fuzz input `4000`). 100
/// reports cost ~1 s of capped sleep, well under both budgets.
const MAX_UPDATES: u64 = 100;

/// The bound given an already-known cap state (the unit tests pin both sides).
fn report_bound_capped(infinite: bool, num_updates: u64, capped: bool) -> u64 {
    if capped {
        if infinite {
            MAX_UPDATES
        } else {
            num_updates.min(MAX_UPDATES)
        }
    } else if infinite {
        u64::MAX
    } else {
        num_updates
    }
}

/// [`report_bound_capped`] on one run's arguments and context.
fn report_bound(a: &VmstatArgs, num_updates: u64, ctx: &RunCtx) -> u64 {
    report_bound_capped(a.infinite, num_updates, ctx.sleep_is_capped())
}

/// One report row (pidof's row shape): every *present* field set — `RowBuilder::set` on
/// an absent field is a debug-build bug — then `emit`. `false` comes back when the
/// downstream closed.
fn emit_row(io: &mut StageIo, rep: &crate::report::Report) -> Result<bool, RunError> {
    let present: Vec<String> = io
        .out()
        .schema()
        .present_names()
        .iter()
        .map(|p| p.to_string())
        .collect();
    // The ids come out before the row exists: `RowBuilder` borrows the output mutably.
    let mut fields: Vec<(FieldId, Value)> = Vec::new();
    let r = rep;
    // `-a` swaps the meanings, not the field ids: col4 lands in `inact`, col5 in `active`.
    let all: Vec<(&str, Value)> = vec![
        ("r", Value::U64(r.procs_running)),
        ("b", Value::U64(r.procs_blocked)),
        ("swpd", Value::U64(r.mem.swpd)),
        ("free", Value::U64(r.mem.free)),
        ("buff", Value::U64(r.mem.col4)),
        ("cache", Value::U64(r.mem.col5)),
        ("inact", Value::U64(r.mem.col4)),
        ("active", Value::U64(r.mem.col5)),
        ("si", Value::U64(r.si)),
        ("so", Value::U64(r.so)),
        ("bi", Value::U64(r.bi)),
        ("bo", Value::U64(r.bo)),
        ("in", Value::U64(r.interrupts)),
        ("cs", Value::U64(r.context_switches)),
        ("us", Value::U64(r.us)),
        ("sy", Value::U64(r.sy)),
        ("id", Value::U64(r.id)),
        ("wa", Value::U64(r.wa)),
        ("st", Value::U64(r.st)),
        ("gu", Value::U64(r.gu)),
        ("time", Value::Time(r.time_ns)),
    ];
    for (name, v) in all {
        if !present.iter().any(|p| p == name) {
            continue;
        }
        if let Some(id) = io.out().schema().field_id(name) {
            fields.push((id, v));
        }
    }
    let mut row = io.out().row();
    for (id, v) in fields {
        row = row.set(id, v);
    }
    Ok(row.emit() != Flow::Stop)
}

#[cfg(test)]
mod tests {
    use super::{MAX_UPDATES, report_bound_capped};
    use gvnix_applet_api::testing::run_env;

    /// The whole chain in process (parse, describe, run, the text formatter) over the
    /// fixture tree `tests/fixtures/proc`, with the values the golden suites pin.
    /// `GVNIX_TEST_MAX_SLEEP=0` drops the delay of the `1 2` loop; `GVNIX_TEST_SYSBLOCK`
    /// stands in for `/sys/block` so `-D` classifies the fixture devices as partitions
    /// on every host.
    fn vm(args: &[&str]) -> (String, String, u8) {
        let out = run_env::<crate::Vmstat>(
            args,
            b"",
            &[
                (
                    "GVNIX_TEST_PROC",
                    concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/proc"),
                ),
                (
                    "GVNIX_TEST_SYSBLOCK",
                    concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sysblock"),
                ),
                ("GVNIX_TEST_NOW", "2026-01-01T00:00:00Z"),
                ("TZ", "UTC"),
                ("GVNIX_TEST_MAX_SLEEP", "0"),
            ],
        );
        (
            String::from_utf8_lossy(&out.stdout).into_owned(), // lint: allow(lossy) test output
            String::from_utf8_lossy(&out.stderr).into_owned(), // lint: allow(lossy) test output
            out.code,
        )
    }

    /// The same, against a `/proc` tree with no files: every reader's failure message.
    fn vm_empty(args: &[&str]) -> (String, String, u8) {
        let out = run_env::<crate::Vmstat>(
            args,
            b"",
            &[
                (
                    "GVNIX_TEST_PROC",
                    concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/empty"),
                ),
                ("GVNIX_TEST_NOW", "2026-01-01T00:00:00Z"),
                ("TZ", "UTC"),
            ],
        );
        (
            String::from_utf8_lossy(&out.stdout).into_owned(), // lint: allow(lossy) test output
            String::from_utf8_lossy(&out.stderr).into_owned(), // lint: allow(lossy) test output
            out.code,
        )
    }

    #[test]
    fn default_report_is_the_canonical_line() {
        let (out, err, code) = vm(&[]);
        assert_eq!((code, err.as_str()), (0, ""));
        assert!(
            out.starts_with("procs -----------memory----------"),
            "{out}"
        );
        assert!(
            out.contains(
                " 1  1  50000 100000  20000 350000   12   16   100   200   10    5 10  4 79  4  1  2\n"
            ),
            "{out}"
        );
    }

    #[test]
    fn stats_block_is_28_labelled_lines() {
        let (out, _, code) = vm(&["-s"]);
        assert_eq!(code, 0);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 28, "{out}");
        assert_eq!(lines[0], "      1000000 K total memory");
        assert_eq!(lines[27], "        98765 forks");
    }

    #[test]
    fn forks_block() {
        let (out, _, code) = vm(&["-f"]);
        assert_eq!((code, out.as_str()), (0, "        98765 forks\n"));
    }

    #[test]
    fn active_header_and_wide_timestamp_columns() {
        let (out, _, code) = vm(&["-a"]);
        assert_eq!(code, 0);
        assert!(out.contains("inact active"), "{out}");
        let (out, _, code) = vm(&["-w", "-t"]);
        assert_eq!(code, 0);
        assert!(out.contains("-----timestamp-----"), "{out}");
        assert!(out.contains("2026-01-01 00:00:00"), "{out}");
    }

    #[test]
    fn unit_scaling_and_no_first() {
        let (out, _, code) = vm(&["-S", "b"]);
        assert_eq!(code, 0);
        assert!(out.contains("51200000"), "{out}"); // 50000 KiB in bytes
        let (out, _, code) = vm(&["-y"]);
        // Review round 1 #3: `-y` takes a baseline like any run — on a static fixture
        // the single report is a zero delta with `id = 100`, not the raw totals.
        assert_eq!(code, 0);
        assert!(
            out.contains(
                " 1  1  50000 100000  20000 350000    0    0     0     0    0    0  0  0 100  0  0  0\n"
            ),
            "{out}"
        );
    }

    #[test]
    fn delta_reports_and_the_loop_shapes() {
        let (out, _, code) = vm(&["1", "2"]);
        assert_eq!(code, 0);
        let rows: Vec<&str> = out.lines().skip(2).collect();
        assert_eq!(rows.len(), 2, "{out}");
        // The second report's rates are zero on a static fixture; Div=0 => Div=1 => id=100.
        assert!(rows[1].contains(" 100 "), "{out}");
        // `-d` prints only whole disks (vmstat.c:706-707), and the fixture's devices are
        // partitions under GVNIX_TEST_SYSBLOCK: no disk, no row, no header at all.
        let (out, _, code) = vm(&["-d"]);
        assert_eq!((code, out.as_str()), (0, ""));
        let (out, _, code) = vm(&["-D"]);
        assert_eq!(code, 0);
        assert!(
            out.starts_with("            0 disks\n            3 partitions\n"),
            "{out}"
        );
        let (out, _, code) = vm(&["-p", "zdk0"]);
        assert_eq!(code, 0);
        assert!(out.starts_with("zdk0            reads"), "{out}");
        let (out, _, code) = vm(&["-m"]);
        assert_eq!(code, 0);
        assert!(out.contains("zdslab_a"), "{out}");
    }

    #[test]
    fn refusals_and_display_options() {
        let (_, err, code) = vm(&["-s", "-m"]);
        assert_eq!(code, 1);
        assert!(err.contains("Usage:"), "{err}");
        let (_, err, code) = vm(&["-p", "nosuch"]);
        assert_eq!(code, 1);
        assert!(err.contains("Disk/Partition nosuch not found"), "{err}");
        let (out, _, code) = vm(&["-h"]);
        assert_eq!(code, 0);
        assert!(out.contains("Usage:"), "{out}");
        let (out, _, code) = vm(&["-V"]);
        assert_eq!(code, 0);
        assert!(out.contains("gvnix"), "{out}");
    }

    #[test]
    fn report_bound_uncapped_returns_what_was_given() {
        // Review round 1 #5: the bound exists only for the test-capped runs (docs/05
        // §G9, fuzz). A production run (`ctx.sleep_is_capped()` false) keeps the
        // reference's behaviour: an infinite run stays infinite, a count is used as
        // given — `vmstat 5` must not stop after 100 reports.
        assert_eq!(report_bound_capped(true, 2_147_483_647, false), u64::MAX);
        assert_eq!(report_bound_capped(false, 4000, false), 4000);
        assert_eq!(report_bound_capped(false, 2, false), 2);
    }

    #[test]
    fn report_bound_clamps_huge_and_infinite_shapes() {
        // docs/05 §G9: `vmstat 2147483647` (infinite) and `vmstat 1 2147483647` (huge
        // count) must stop at MAX_UPDATES; the reference hangs on both (NOTES.md). The
        // loop wiring is the out-of-process regression `test_huge_operands_are_clamped`
        // in tests/uutils.rs: it needs GVNIX_TEST_MAX_SLEEP, which ctx reads from the
        // process env — something an in-process run cannot set from its stage env.
        let cases = [
            (true, 1u64, 1u64, MAX_UPDATES),
            (false, 2_147_483_647, 2_147_483_647, MAX_UPDATES),
            // `4000`: the fuzz artifact shape (deep round 2) — clamped like any huge one.
            (false, 4000, 4000, MAX_UPDATES),
            (false, 100, 100, MAX_UPDATES),
            (false, 2, 2, 2),
        ];
        for (infinite, _num_updates, given, want) in cases {
            assert_eq!(report_bound_capped(infinite, given, true), want);
        }
    }

    #[test]
    fn an_empty_proc_file_is_the_same_refusal() {
        // Review round 1 #9: a zero-byte /proc/meminfo or /proc/vmstat (fixtures only —
        // the kernel never writes one) must fail the way a missing file does, not print
        // zeros. Measured on procps 4.0.4 through the review harness.
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
        let files = |dir: &str, args: &[&str]| -> (String, u8) {
            let out = run_env::<crate::Vmstat>(
                args,
                b"",
                &[
                    ("GVNIX_TEST_PROC", &format!("{root}/{dir}")),
                    ("GVNIX_TEST_NOW", "2026-01-01T00:00:00Z"),
                    ("TZ", "UTC"),
                    ("GVNIX_TEST_MAX_SLEEP", "0"),
                ],
            );
            (
                String::from_utf8_lossy(&out.stderr).into_owned(), // lint: allow(lossy) test output
                out.code,
            )
        };
        let (err, code) = files("empty-vmstat", &[]);
        assert_eq!(
            (code, err.trim()),
            (1, "vmstat: Unable to create vmstat structure")
        );
        let (err, code) = files("empty-meminfo", &[]);
        assert_eq!(
            (code, err.trim()),
            (1, "vmstat: Unable to create meminfo structure")
        );
        let (err, code) = files("empty-meminfo", &["-s"]);
        assert_eq!(
            (code, err.trim()),
            (1, "vmstat: Unable to create meminfo structure")
        );
    }

    #[test]
    fn every_report_is_flushed_before_the_sleep() {
        // Review round 2 #1: procps line-buffers stdout (setlinebuf, vmstat.c:1067) and
        // flushes in `-d` too (vmstat.c:725), so `vmstat 1 > f` or `vmstat 1 | grep`
        // shows every report as it prints. Without a flush before each sleep nothing
        // reaches a pipe or a file until exit — and a kill or Ctrl-C loses it all
        // (`timeout 3.5 vmstat 1 > f`: procps 6 lines, gvnix 0). Each loop must have
        // flushed before it slept: with `n` reports the writer has seen at least
        // `n - 1` pre-sleep flushes (plus the finish flush); unfixed, it is 1, and the
        // bytes arrive only at the end.
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
        // A whole-disk listing so `-d` has a row to repeat: the fixture's devices are
        // partitions under GVNIX_TEST_SYSBLOCK, and `-d` prints no disk at all there.
        let sysblock =
            std::env::temp_dir().join(format!("gvnix-vmstat-flush-{}", std::process::id()));
        std::fs::write(&sysblock, b"zdk0\n").expect("scratch sysblock");
        let run = |args: &[&str], reports: usize| -> usize {
            use gvnix_applet_api::{Registration, RunCtx, StageIo};
            use std::collections::BTreeMap;
            use std::ffi::OsString;
            use std::io::Write;
            use std::sync::{Arc, Mutex};
            /// stdout: counts flushes, keeps the bytes.
            #[derive(Clone, Default)]
            struct Counting(Arc<Mutex<(usize, Vec<u8>)>>);
            impl Write for Counting {
                fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                    self.0.lock().expect("sink").1.extend_from_slice(b);
                    Ok(b.len())
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    self.0.lock().expect("sink").0 += 1;
                    Ok(())
                }
            }
            let out = Counting::default();
            let err = Vec::<u8>::new();
            let mut io = StageIo::new(
                Box::new(std::io::Cursor::new(vec![])),
                Box::new(out.clone()),
                Box::new(err),
            );
            let stage_env: BTreeMap<OsString, OsString> = [
                ("GVNIX_TEST_PROC", format!("{root}/proc")),
                ("GVNIX_TEST_SYSBLOCK", sysblock.display().to_string()),
                ("GVNIX_TEST_NOW", "2026-01-01T00:00:00Z".into()),
                ("TZ", "UTC".into()),
            ]
            .into_iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect();
            let mut ctx = RunCtx::new(
                std::env::temp_dir(),
                stage_env,
                1_767_225_600_000_000_000,
                Default::default(),
            );
            let mut argv: Vec<OsString> = vec![OsString::from("vmstat")];
            argv.extend(args.iter().map(OsString::from));
            let code = Registration::new::<crate::Vmstat>()
                .applet()
                .main(argv, &mut ctx, &mut io);
            drop(io);
            let (flushes, bytes) = out.0.lock().expect("sink").clone();
            assert_eq!(code, 0, "{args:?} failed");
            assert!(!bytes.is_empty(), "{args:?} printed nothing");
            assert!(
                flushes >= reports,
                "{args:?}: {reports} reports need {reports} flushes (the pre-sleep \
                 ones plus the finish flush), saw {flushes}"
            );
            flushes
        };
        // `1 3`: two sleeps, so three flushes with the fix (two before the sleeps plus
        // the finish flush); one without it. `-d`, `-p`, `-m` sleep after each report
        // but the last: `1 2` gives one sleep each.
        run(&["1", "3"], 3);
        run(&["-d", "1", "2"], 2);
        run(&["-p", "zdk0", "1", "2"], 2);
        run(&["-m", "1", "2"], 2);
        let _ = std::fs::remove_dir_all(&sysblock);
    }

    #[test]
    fn every_reader_says_its_own_message_on_an_empty_proc() {
        let (_, err, code) = vm_empty(&[]);
        assert_eq!(
            (code, err.trim()),
            (1, "vmstat: Unable to create vmstat structure")
        );
        let (_, err, code) = vm_empty(&["-s"]);
        assert_eq!(code, 1);
        assert!(
            err.contains("Unable to create system stat structure"),
            "{err}"
        );
        let (_, err, code) = vm_empty(&["-m"]);
        assert_eq!(code, 1);
        assert!(err.contains("Unable to create slabinfo structure"), "{err}");
        let (_, err, code) = vm_empty(&["-D"]);
        assert_eq!(code, 1);
        assert!(err.contains("Unable to create diskstat structure"), "{err}");
    }
}
