//! GNU text rendering: the report's `TextFormatter` plus the byte builders for the
//! text-only modes (`-f`, `-s`, `-d`, `-D`, `-p`, `-m`), which stay `Schema::text()` and
//! whose bytes the run writes itself.
//!
//! Every format string is procps 4.0.4's, verbatim (`src/vmstat.c:243-341`, `347-351`,
//! `556-607`, `611-676`, `683-684`, `733-747`, `776-796`, `877-903`); the widths are
//! *minimums*, so a wider number pushes the rest right exactly as C's printf does.
//! The header repeats every 21 rows (`winhi()` fails on a pipe ⇒ 24 rows ⇒ `24 - 3`,
//! vmstat.c:1063-1065); gvnix reproduces that unconditionally — there is no
//! terminal-height query here (NOTES.md).

use gvnix_applet_api::gnu::{Tz, format_gnu_time};
use gvnix_applet_api::prelude::*;

use crate::procfs::{DiskEntry, MemInfo, SlabEntry, Stat, VmCounters};
use crate::report::{Report, unit_convert};

/// The timestamp header column, ` -----timestamp-----` (20 chars); the zone name goes
/// right-aligned in its last 19.
const TS_HEADER: &str = " -----timestamp-----";

/// C's `%<width>u`/`%<width>lu`/`%<width>lld` on a number: right-aligned, never cut.
fn num(out: &mut String, v: u64, width: usize) {
    let s = v.to_string();
    out.push_str(&" ".repeat(width.saturating_sub(s.len())));
    out.push_str(&s);
}

/// C's `%<width>s`: right-aligned, never cut.
fn rstr(out: &mut String, s: &str, width: usize) {
    out.push_str(&" ".repeat(width.saturating_sub(s.len())));
    out.push_str(s);
}

/// C's `%-<width>.<max>s`: left-aligned in `width`, cut at `max` bytes (slab names).
fn lstr(out: &mut String, s: &str, width: usize, max: Option<usize>) {
    let bytes = s.as_bytes();
    let end = max.map_or(bytes.len(), |m| m.min(bytes.len()));
    out.push_str(&String::from_utf8_lossy(&bytes[..end]));
    out.push_str(&" ".repeat(width.saturating_sub(end)));
}

/// The zone name the header's timestamp column shows (vmstat.c's `strftime "%Z"`).
fn zone_abbrev(tz: &Tz) -> String {
    tz.abbreviation().to_string()
}

/// The data row's timestamp cell (`strftime "%Y-%m-%d %H:%M:%S"`), vmstat.c:474-481.
fn stamp(time_ns: i64, tz: &Tz) -> String {
    format_gnu_time("%Y-%m-%d %H:%M:%S", time_ns, *tz)
}

/// The one report row (vmstat.c:502-531's `printf`), in GNU's exact column widths.
pub fn report_line(r: &Report, wide: bool, timestamp: bool, tz: &Tz) -> String {
    let (w1, wmem, wswap, wio, wsys, wcpu) = if wide {
        (4, 12, 4, 5, 4, 3)
    } else {
        (2, 6, 4, 5, 4, 2)
    };
    let mut out = String::new();
    num(&mut out, r.procs_running, w1);
    out.push(' ');
    num(&mut out, r.procs_blocked, w1);
    out.push(' ');
    for (i, v) in [r.mem.swpd, r.mem.free, r.mem.col4, r.mem.col5]
        .into_iter()
        .enumerate()
    {
        if i > 0 {
            out.push(' ');
        }
        num(&mut out, v, wmem);
    }
    out.push(' ');
    num(&mut out, r.si, wswap);
    out.push(' ');
    num(&mut out, r.so, wswap);
    out.push(' ');
    num(&mut out, r.bi, wio);
    out.push(' ');
    num(&mut out, r.bo, wio);
    out.push(' ');
    num(&mut out, r.interrupts, wsys);
    out.push(' ');
    num(&mut out, r.context_switches, wsys);
    out.push(' ');
    for (i, v) in [r.us, r.sy, r.id, r.wa, r.st, r.gu].into_iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        num(&mut out, v, wcpu);
    }
    if timestamp {
        out.push(' ');
        out.push_str(&stamp(r.time_ns, tz));
    }
    out
}

/// The report's two header lines (vmstat.c:243-341).
pub fn report_header(wide: bool, active: bool, timestamp: bool, tz: &Tz) -> String {
    let head = if wide {
        "--procs-- -----------------------memory---------------------- ---swap-- -----io---- -system-- ----------cpu----------"
    } else {
        "procs -----------memory---------- ---swap-- -----io---- -system-- -------cpu-------"
    };
    let mut out = String::new();
    out.push_str(head);
    if timestamp {
        out.push_str(TS_HEADER);
    }
    out.push('\n');
    let (w1, wmem, wcpu) = if wide { (4, 12, 3) } else { (2, 6, 2) };
    let names4 = if active { "inact" } else { "buff" };
    let names5 = if active { "active" } else { "cache" };
    let cells: [&str; 18] = [
        "r", "b", "swpd", "free", names4, names5, "si", "so", "bi", "bo", "in", "cs", "us", "sy",
        "id", "wa", "st", "gu",
    ];
    let widths = [
        w1, w1, wmem, wmem, wmem, wmem, 4, 4, 5, 5, 4, 4, wcpu, wcpu, wcpu, wcpu, wcpu, wcpu,
    ];
    for (i, name) in cells.into_iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        rstr(&mut out, name, widths[i]);
    }
    if timestamp {
        out.push(' ');
        rstr(&mut out, &zone_abbrev(tz), TS_HEADER.len() - 1);
    }
    out.push('\n');
    out
}

/// The report row formatter (the run emits rows; this renders them).
pub struct VmstatText {
    pub wide: bool,
    pub active: bool,
    pub timestamp: bool,
    pub one_header: bool,
    pub first_skipped: bool,
    pub tz: Tz,
    pub rows: usize,
    /// Rows between repeated headers (the terminal's `winhi() - 3`, 21 on a pipe).
    pub header_height: usize,
}

impl VmstatText {
    pub fn new(a: &crate::args::VmstatArgs, tz: Tz) -> VmstatText {
        VmstatText {
            wide: a.wide,
            active: a.active,
            timestamp: a.timestamp,
            one_header: a.one_header,
            first_skipped: a.no_first,
            tz,
            rows: 0,
            header_height: a.header_height,
        }
    }
}

impl TextFormatter for VmstatText {
    fn header(&mut self, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        w.write_all(report_header(self.wide, self.active, self.timestamp, &self.tz).as_bytes())
    }

    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        self.rows += 1;
        // new_header() before loop index i when i % height == 0 (vmstat.c:453-455): the
        // first report sits outside the loop, so without -y it is overall row 1.
        let i = if self.first_skipped {
            self.rows
        } else {
            self.rows.saturating_sub(1)
        };
        if !self.one_header && i > 0 && i % self.header_height == 0 {
            w.write_all(
                report_header(self.wide, self.active, self.timestamp, &self.tz).as_bytes(),
            )?;
        }
        let get = |name: &str| match r.get_named(name) {
            Some(Value::U64(v)) => *v,
            _ => 0,
        };
        let rep = Report {
            procs_running: get("r"),
            procs_blocked: get("b"),
            mem: crate::report::MemRow {
                swpd: get("swpd"),
                free: get("free"),
                col4: if self.active {
                    get("inact")
                } else {
                    get("buff")
                },
                col5: if self.active {
                    get("active")
                } else {
                    get("cache")
                },
            },
            si: get("si"),
            so: get("so"),
            bi: get("bi"),
            bo: get("bo"),
            interrupts: get("in"),
            context_switches: get("cs"),
            us: get("us"),
            sy: get("sy"),
            id: get("id"),
            wa: get("wa"),
            st: get("st"),
            gu: get("gu"),
            time_ns: match r.get_named("time") {
                Some(Value::Time(t)) => *t,
                _ => 0,
            },
        };
        let line = report_line(&rep, self.wide, self.timestamp, &self.tz);
        w.write_all(line.as_bytes())?;
        w.write_all(b"\n")
    }
}

/// `-f` (vmstat.c:914-925's `fork_format`): the process count, 13-wide.
pub fn forks_text(stat: &Stat) -> String {
    let mut out = String::new();
    num(&mut out, stat.processes, 13);
    out.push_str(" forks\n");
    out
}

/// `-s` (vmstat.c:854-913): the 28 labelled lines. Memory values carry the unit letter;
/// `paged in`/`out` are always KiB with a literal `K` — the reference prints them that
/// way whatever `-S` says (measured; the `-S` unit never reaches them).
pub fn stats_text(
    mem: &MemInfo,
    stat: &Stat,
    counters: &VmCounters,
    data_unit: u64,
    unit_ch: char,
) -> String {
    let u = unit_ch.to_string();
    let mut out = String::new();
    let mem_line = |out: &mut String, label: &str, v: u64| {
        num(out, unit_convert(v, data_unit), 13);
        out.push(' ');
        out.push_str(&u);
        out.push(' ');
        out.push_str(label);
        out.push('\n');
    };
    let raw = |out: &mut String, label: &str, v: u64, unit: Option<&str>| {
        num(out, v, 13);
        out.push(' ');
        if let Some(unit) = unit {
            out.push_str(unit);
            out.push(' ');
        }
        out.push_str(label);
        out.push('\n');
    };
    mem_line(&mut out, "total memory", mem.total);
    mem_line(&mut out, "used memory", mem.used());
    mem_line(&mut out, "active memory", mem.active);
    mem_line(&mut out, "inactive memory", mem.inactive);
    mem_line(&mut out, "free memory", mem.free);
    mem_line(&mut out, "buffer memory", mem.buffers);
    mem_line(&mut out, "swap cache", mem.cached_all());
    mem_line(&mut out, "total swap", mem.swap_total);
    mem_line(&mut out, "used swap", mem.swap_used());
    mem_line(&mut out, "free swap", mem.swap_free);
    raw(&mut out, "non-nice user cpu ticks", stat.cpu.user, None);
    raw(&mut out, "nice user cpu ticks", stat.cpu.nice, None);
    raw(&mut out, "system cpu ticks", stat.cpu.system, None);
    raw(&mut out, "idle cpu ticks", stat.cpu.idle, None);
    raw(&mut out, "IO-wait cpu ticks", stat.cpu.iowait, None);
    raw(&mut out, "IRQ cpu ticks", stat.cpu.irq, None);
    raw(&mut out, "softirq cpu ticks", stat.cpu.softirq, None);
    raw(&mut out, "stolen cpu ticks", stat.cpu.steal, None);
    raw(&mut out, "non-nice guest cpu ticks", stat.cpu.guest, None);
    raw(&mut out, "nice guest cpu ticks", stat.cpu.guest_nice, None);
    raw(&mut out, "paged in", counters.pgpgin, Some("K"));
    raw(&mut out, "paged out", counters.pgpgout, Some("K"));
    raw(&mut out, "pages swapped in", counters.pswpin, None);
    raw(&mut out, "pages swapped out", counters.pswpout, None);
    raw(&mut out, "interrupts", stat.intr, None);
    raw(&mut out, "CPU context switches", stat.ctxt, None);
    raw(&mut out, "boot time", stat.btime, None);
    raw(&mut out, "forks", stat.processes, None);
    out
}

/// `-d`'s two header lines (vmstat.c:611-676).
pub fn disk_header(wide: bool, timestamp: bool, tz: &Tz) -> String {
    let head = if wide {
        "disk- -------------------reads------------------- -------------------writes------------------ ------IO-------"
    } else {
        "disk- ------------reads------------ ------------writes----------- -----IO------"
    };
    let mut out = String::new();
    out.push_str(head);
    if timestamp {
        out.push_str(TS_HEADER);
    }
    out.push('\n');
    let widths = if wide {
        [5, 9, 9, 11, 11, 9, 9, 11, 11, 7, 7]
    } else {
        [5, 6, 6, 7, 7, 6, 6, 7, 7, 6, 6]
    };
    let cells = [
        " ", "total", "merged", "sectors", "ms", "total", "merged", "sectors", "ms", "cur", "sec",
    ];
    for (i, name) in cells.into_iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        rstr(&mut out, name, widths[i]);
    }
    if timestamp {
        out.push(' ');
        rstr(&mut out, &zone_abbrev(tz), TS_HEADER.len() - 1);
    }
    out.push('\n');
    out
}

/// One `-d` row per whole disk (vmstat.c:705-727): `cur` and `sec` are the ms fields
/// over 1000, printed signed.
pub fn disk_line(e: &DiskEntry, wide: bool, timestamp: bool, tz: &Tz, time_ns: i64) -> String {
    let mut out = String::new();
    lstr(&mut out, &e.name, 5, None);
    out.push(' ');
    let nums = [
        e.reads,
        e.reads_merged,
        e.read_sectors,
        e.read_time,
        e.writes,
        e.writes_merged,
        e.write_sectors,
        e.write_time,
    ];
    let widths: [usize; 8] = if wide {
        [9, 9, 11, 11, 9, 9, 11, 11]
    } else {
        [6, 6, 7, 7, 6, 6, 7, 7]
    };
    for (i, v) in nums.into_iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        num(&mut out, v, widths[i]);
    }
    out.push(' ');
    num(
        &mut out,
        (e.io_inprog as i64 / 1000) as u64,
        if wide { 7 } else { 6 },
    );
    out.push(' ');
    num(&mut out, e.io_time / 1000, if wide { 7 } else { 6 });
    if timestamp {
        out.push(' ');
        out.push_str(&stamp(time_ns, tz));
    }
    out.push('\n');
    out
}

/// `-D`'s summary (vmstat.c:797-848): 13 lines, the counts signed.
pub fn disksum_text(entries: &[DiskEntry]) -> String {
    let mut reads = 0u64;
    let mut merged_reads = 0u64;
    let mut read_sectors = 0u64;
    let mut milli_reading = 0u64;
    let mut writes = 0u64;
    let mut merged_writes = 0u64;
    let mut written_sectors = 0u64;
    let mut milli_writing = 0u64;
    let mut inprogress = 0u64;
    let mut milli_spent = 0u64;
    let mut weighted = 0u64;
    let mut disks = 0i64;
    let mut parts = 0i64;
    for e in entries {
        if !e.is_disk {
            parts += 1;
            continue;
        }
        disks += 1;
        reads += e.reads;
        merged_reads += e.reads_merged;
        read_sectors += e.read_sectors;
        milli_reading += e.read_time;
        writes += e.writes;
        merged_writes += e.writes_merged;
        written_sectors += e.write_sectors;
        milli_writing += e.write_time;
        inprogress += (e.io_inprog as i64 / 1000) as u64;
        milli_spent += e.io_time / 1000;
        weighted += e.weighted_time / 1000;
    }
    let mut out = String::new();
    let line = |out: &mut String, v: u64, label: &str| {
        num(out, v, 13);
        out.push(' ');
        out.push_str(label);
        out.push('\n');
    };
    line(&mut out, disks as u64, "disks");
    line(&mut out, parts as u64, "partitions");
    line(&mut out, reads, "total reads");
    line(&mut out, merged_reads, "merged reads");
    line(&mut out, read_sectors, "read sectors");
    line(&mut out, milli_reading, "milli reading");
    line(&mut out, writes, "writes");
    line(&mut out, merged_writes, "merged writes");
    line(&mut out, written_sectors, "written sectors");
    line(&mut out, milli_writing, "milli writing");
    line(&mut out, inprogress, "inprogress IO");
    line(&mut out, milli_spent, "milli spent IO");
    line(&mut out, weighted, "milli weighted IO");
    out
}

/// `-p`'s two lines (vmstat.c:556-607): the header, then one row per report.
pub fn partition_header(name: &str) -> String {
    let mut out = String::new();
    lstr(&mut out, name, 10, None);
    out.push(' ');
    rstr(&mut out, "reads", 10);
    out.push_str("  ");
    rstr(&mut out, "read sectors", 16);
    out.push_str("  ");
    rstr(&mut out, "writes", 10);
    out.push_str("  ");
    rstr(&mut out, "requested writes", 16);
    out.push('\n');
    out
}

pub fn partition_line(e: &DiskEntry) -> String {
    let mut out = String::new();
    num(&mut out, e.reads, 21);
    out.push_str("  ");
    num(&mut out, e.read_sectors, 16);
    out.push_str("  ");
    num(&mut out, e.writes, 10);
    out.push_str("  ");
    num(&mut out, e.write_sectors, 16);
    out.push('\n');
    out
}

/// `-m`'s two lines (vmstat.c:734-750, 752-796): the header, then one row per cache,
/// names cut at 24 bytes.
pub fn slab_header() -> String {
    let mut out = String::new();
    lstr(&mut out, "Cache", 24, None);
    out.push(' ');
    for name in ["Num", "Total", "Size", "Pages"] {
        rstr(&mut out, name, 6);
        out.push(' ');
    }
    out.pop();
    out.push('\n');
    out
}

pub fn slab_line(e: &SlabEntry) -> String {
    let mut out = String::new();
    lstr(&mut out, &e.name, 24, Some(24));
    out.push(' ');
    for v in [e.active_objs, e.num_objs, e.obj_size, e.obj_per_slab] {
        num(&mut out, v, 6);
        out.push(' ');
    }
    out.pop();
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_matches_procps_widths() {
        let tz = Tz::utc();
        let h = report_header(false, false, false, &tz);
        let lines: Vec<&str> = h.lines().collect();
        assert_eq!(
            lines[0],
            "procs -----------memory---------- ---swap-- -----io---- -system-- -------cpu-------"
        );
        assert_eq!(
            lines[1],
            " r  b   swpd   free   buff  cache   si   so    bi    bo   in   cs us sy id wa st gu"
        );
        let a = report_header(false, true, false, &tz);
        assert!(a.lines().nth(1).unwrap().contains(" inact active"));
        let w = report_header(true, false, false, &tz);
        assert!(w.starts_with("--procs--"));
        let t = report_header(false, false, true, &tz);
        assert!(t.lines().next().unwrap().ends_with(TS_HEADER));
        assert!(t.lines().nth(1).unwrap().ends_with("UTC"));
    }

    #[test]
    fn stats_lines_have_13_wide_numbers() {
        let mem = MemInfo {
            total: 1_000_000,
            free: 100,
            buffers: 1,
            cached: 2,
            sreclaimable: 3,
            active: 4,
            inactive: 5,
            swap_total: 6,
            swap_free: 7,
            ..Default::default()
        };
        let stat = Stat {
            intr: 8,
            ctxt: 9,
            btime: 1_700_000_000,
            processes: 10,
            ..Default::default()
        };
        let counters = VmCounters {
            pswpin: 11,
            pswpout: 12,
            pgpgin: 13,
            pgpgout: 14,
        };
        let s = stats_text(&mem, &stat, &counters, 1024, 'K');
        let lines: Vec<&str> = s.lines().collect();
        assert_eq!(lines.len(), 28);
        assert_eq!(
            lines[0],
            format!("{:>13} K total memory", unit_convert(1_000_000, 1024))
        );
        assert!(lines[20].starts_with(&format!("{:>13} K paged in", 13)));
        assert!(lines[27].ends_with("forks"));
        // The unit letter follows -S on the memory lines only.
        let m = stats_text(&mem, &stat, &counters, 1_048_576, 'M');
        assert!(m.lines().next().unwrap().contains(" M total memory"));
        assert!(m.lines().nth(20).unwrap().contains(" K paged in"));
    }

    #[test]
    fn report_line_wide_and_narrow() {
        let tz = Tz::utc();
        let r = Report {
            procs_running: 1,
            procs_blocked: 2,
            mem: crate::report::MemRow {
                swpd: 0,
                free: 12345,
                col4: 1,
                col5: 2,
            },
            si: 0,
            so: 0,
            bi: 3,
            bo: 4,
            interrupts: 5,
            context_switches: 6,
            us: 7,
            sy: 8,
            id: 90,
            wa: 1,
            st: 0,
            gu: 0,
            time_ns: 0,
        };
        let n = report_line(&r, false, false, &tz);
        assert_eq!(
            n,
            " 1  2      0  12345      1      2    0    0     3     4    5    6  7  8 90  1  0  0"
        );
        let w = report_line(&r, true, false, &tz);
        // wide: r/b width 4, the four memory columns width 12, one space between.
        let head: String = [0u64, 12345, 1, 2]
            .iter()
            .map(|v| format!("{v:>12}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert!(w.starts_with(&format!("{:>4} {:>4} {}", 1, 2, &head)));
        let t = report_line(&r, false, true, &tz);
        assert!(t.contains(&stamp(0, &tz)));
    }

    #[test]
    fn disksum_sums_like_procps() {
        // vmstat.c:797-848: disks and partitions are counted separately, every column is
        // the sum over all entries, and the three in-flight/time columns are divided by
        // 1000 with integer arithmetic (C's `/1000` on the long, before the printf).
        let entry =
            |name: &str, reads: u64, io_inprog: u64, io_time: u64, wtime: u64, is_disk: bool| {
                DiskEntry {
                    name: name.into(),
                    reads,
                    reads_merged: reads / 10,
                    read_sectors: reads * 2,
                    read_time: reads * 3,
                    writes: reads / 2,
                    writes_merged: reads / 20,
                    write_sectors: reads,
                    write_time: reads * 5,
                    io_inprog,
                    io_time,
                    weighted_time: wtime,
                    is_disk,
                }
            };
        let entries = [
            entry("zda", 100, 2500, 3500, 4500, true),
            entry("zda1", 10, 500, 600, 700, false),
        ];
        let out = disksum_text(&entries);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 13);
        // vmstat.c:815-835: partitions are counted (`part_count++`) and then `continue`d
        // past every accumulator, so only the disk entries sum. With one disk (reads 100)
        // and one partition (reads 10): reads 100; merged 10; sectors 200; milli reading
        // 300; writes 50; merged writes 5; written sectors 100; milli writing 500;
        // inprogress 2500/1000 = 2; spent 3500/1000 = 3; weighted 4500/1000 = 4.
        assert_eq!(lines[0].trim(), "1 disks");
        assert_eq!(lines[1].trim(), "1 partitions");
        assert_eq!(lines[2].trim(), "100 total reads");
        assert_eq!(lines[3].trim(), "10 merged reads");
        assert_eq!(lines[4].trim(), "200 read sectors");
        assert_eq!(lines[5].trim(), "300 milli reading");
        assert_eq!(lines[6].trim(), "50 writes");
        assert_eq!(lines[7].trim(), "5 merged writes");
        assert_eq!(lines[8].trim(), "100 written sectors");
        assert_eq!(lines[9].trim(), "500 milli writing");
        assert_eq!(lines[10].trim(), "2 inprogress IO");
        assert_eq!(lines[11].trim(), "3 milli spent IO");
        assert_eq!(lines[12].trim(), "4 milli weighted IO");
        // The count lines are %13d: 13 wide, right-aligned, then the label.
        assert_eq!(lines[0], "            1 disks");
    }
}
