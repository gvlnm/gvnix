//! The report loop's computation: one `Report` per printed line. The formulas are
//! procps 4.0.4's `vmstat.c:340-546`, including its quirks:
//!
//! - the first report divides the since-boot totals by the uptime — a `0.0` uptime
//!   becomes 1.0 — and prints `cs` divided by `Div` (the CPU sum), not by the uptime;
//! - later reports use `(new - old + sleep/2) / sleep` with *integer* division (`sleep_half`
//!   is an `unsigned int`), the swap counters' subtraction wrapping like C's `unsigned long`;
//! - CPU: `Div = use+sys+idl+iow+sto` (0 ⇒ `Div = 1`, `idl = 1`); `use` includes nice,
//!   `sys` includes irq+softirq; guest totals are subtracted from `use` (floored at 0);
//!   the idle "debt" of a backwards-running idle counter is carried between reports;
//!   each percentage is `(100*x + Div/2) / Div`, and the printed value wraps like C's
//!   `(unsigned)` casts of the signed result.
//!
//! `si`/`so` multiply the paged-swap counters by KiB per page — 4 on the 4 KiB-page hosts
//! gvnix targets (there is no portable page-size query; see NOTES.md).

use crate::procfs::{MemInfo, Stat, VmCounters};

/// The four memory values of one report row, in display units.
#[derive(Clone, Copy, Debug)]
pub struct MemRow {
    pub swpd: u64,
    pub free: u64,
    /// `buff` without `-a`, `inact` with it.
    pub col4: u64,
    /// `cache` without `-a`, `active` with it.
    pub col5: u64,
}

/// One printed report line's values.
#[derive(Clone, Copy, Debug)]
pub struct Report {
    pub procs_running: u64,
    pub procs_blocked: u64,
    pub mem: MemRow,
    pub si: u64,
    pub so: u64,
    pub bi: u64,
    pub bo: u64,
    pub interrupts: u64,
    pub context_switches: u64,
    pub us: u64,
    pub sy: u64,
    pub id: u64,
    pub wa: u64,
    pub st: u64,
    pub gu: u64,
    /// The report time, ns since the epoch (`-t` prints it).
    pub time_ns: i64,
}

/// C's `unitConvert`: `(double)size / dataUnit * 1024`, truncated (vmstat.c:334-338).
pub fn unit_convert(size: u64, data_unit: u64) -> u64 {
    (size as f64 / data_unit as f64 * 1024.0) as u64
}

/// The CPU percentages: `Div`, `divo2`, the guest subtraction and the rounding, in the
/// signed arithmetic the reference uses, so a negative result wraps like its `(unsigned)`
/// cast. Returns (us, sy, id, wa, st, gu).
fn cpu_pcts(
    use_: i64,
    sys: i64,
    idl: i64,
    iow: i64,
    sto: i64,
    gue: i64,
) -> (u64, u64, u64, u64, u64, u64) {
    let mut div = use_ + sys + idl + iow + sto;
    let mut idl = idl;
    if div == 0 {
        div = 1;
        idl = 1;
    }
    let divo2 = div / 2;
    let use_ = if use_ >= gue { use_ - gue } else { 0 };
    let p = |x: i64| ((100 * x + divo2) / div) as u64;
    (p(use_), p(sys), p(idl), p(iow), p(sto), p(gue))
}

/// The state between reports: the previous `/proc/stat` + counters, the `tog` toggle's
/// other half, and the idle `debt`.
#[derive(Clone, Debug, Default)]
pub struct DeltaState {
    prev: Option<(Stat, VmCounters)>,
    debt: i32,
}

impl DeltaState {
    /// The first (since-boot) report: totals over the uptime (vmstat.c:390-449).
    pub fn first(
        &self,
        stat: &Stat,
        mem: &MemInfo,
        counters: &VmCounters,
        uptime: f64,
        data_unit: u64,
        active: bool,
    ) -> Report {
        let up = if uptime == 0.0 { 1.0 } else { uptime };
        let use_ = stat.cpu.user as i64 + stat.cpu.nice as i64;
        let sys = stat.cpu.system as i64 + stat.cpu.irq as i64 + stat.cpu.softirq as i64;
        let idl = stat.cpu.idle as i64;
        let iow = stat.cpu.iowait as i64;
        let sto = stat.cpu.steal as i64;
        let gue = stat.cpu.guest as i64 + stat.cpu.guest_nice as i64;
        let div = use_ + sys + idl + iow + sto;
        // `cs` is divided by `Div`, not by the uptime (the reference's quirk, kept).
        let cs = if div > 0 { stat.ctxt / div as u64 } else { 0 };
        let (us, sy, id, wa, st, gu) = cpu_pcts(use_, sys, idl, iow, sto, gue);
        Report {
            // procps excludes itself from `r` (vmstat.c:401, 476: `procs_running - 1`,
            // never below 0 — review round 1 #1).
            procs_running: stat.procs_running.saturating_sub(1),
            procs_blocked: stat.procs_blocked,
            mem: mem_row(mem, data_unit, active),
            si: (unit_convert(counters.pswpin.wrapping_mul(4), data_unit) as f64 / up) as u64,
            so: (unit_convert(counters.pswpout.wrapping_mul(4), data_unit) as f64 / up) as u64,
            bi: (counters.pgpgin as f64 / up) as u64,
            bo: (counters.pgpgout as f64 / up) as u64,
            interrupts: (stat.intr as f64 / up) as u64,
            context_switches: cs,
            us,
            sy,
            id,
            wa,
            st,
            gu,
            time_ns: 0,
        }
    }

    /// One later report (vmstat.c:451-546): `sleep_time` is the delay operand, whole
    /// seconds; `prev` must be set (the first report fills it).
    pub fn delta(
        &mut self,
        stat: &Stat,
        mem: &MemInfo,
        counters: &VmCounters,
        sleep_time: u32,
        data_unit: u64,
        active: bool,
    ) -> Report {
        let (old_stat, old_counters) = self.prev.unwrap_or_default();
        let half = sleep_time / 2; // `unsigned int sleep_half = sleep_time / 2`
        let div = |new: u64, old: u64| (new.wrapping_sub(old) + half as u64) / sleep_time as u64;
        let si = unit_convert(
            counters
                .pswpin
                .wrapping_sub(old_counters.pswpin)
                .wrapping_mul(4),
            data_unit,
        );
        let so = unit_convert(
            counters
                .pswpout
                .wrapping_sub(old_counters.pswpout)
                .wrapping_mul(4),
            data_unit,
        );
        let (si, so) = (
            (si + half as u64) / sleep_time as u64,
            (so + half as u64) / sleep_time as u64,
        );
        let (bi, bo) = (
            div(counters.pgpgin, old_counters.pgpgin),
            div(counters.pgpgout, old_counters.pgpgout),
        );
        let (intr, cs) = (div(stat.intr, old_stat.intr), div(stat.ctxt, old_stat.ctxt));

        let d = |a: u64, b: u64| a as i64 - b as i64;
        let use_ = d(stat.cpu.user, old_stat.cpu.user) + d(stat.cpu.nice, old_stat.cpu.nice);
        let sys = d(stat.cpu.system, old_stat.cpu.system)
            + d(stat.cpu.irq, old_stat.cpu.irq)
            + d(stat.cpu.softirq, old_stat.cpu.softirq);
        let mut idl = d(stat.cpu.idle, old_stat.cpu.idle);
        let iow = d(stat.cpu.iowait, old_stat.cpu.iowait);
        let sto = d(stat.cpu.steal, old_stat.cpu.steal);
        // stat_GST/stat_GNI are delta items too (review round 1 #2): the reference
        // computes `cpu_gue = d(guest) + d(guest_nice)` (vmstat.c:466).
        let gue =
            d(stat.cpu.guest, old_stat.cpu.guest) + d(stat.cpu.guest_nice, old_stat.cpu.guest_nice);

        // idle can run backwards for a moment — kernel "feature" (vmstat.c:483-491).
        if self.debt != 0 {
            idl += self.debt as i64;
            self.debt = 0;
        }
        if (idl as i32) < 0 {
            self.debt = idl as i32;
            idl = 0;
        }

        let (us, sy, id, wa, st, gu) = cpu_pcts(use_, sys, idl, iow, sto, gue);
        self.prev = Some((*stat, *counters));
        Report {
            // The same `procs_running - 1` in the delta reports (vmstat.c:476).
            procs_running: stat.procs_running.saturating_sub(1),
            procs_blocked: stat.procs_blocked,
            mem: mem_row(mem, data_unit, active),
            si,
            so,
            bi,
            bo,
            interrupts: intr,
            context_switches: cs,
            us,
            sy,
            id,
            wa,
            st,
            gu,
            time_ns: 0,
        }
    }

    /// Records the snapshot after the first report, and flips `tog` (vmstat.c:455: `tog = !tog`; the pswp snapshot at 387-388, 468-469).
    pub fn record(&mut self, stat: Stat, counters: VmCounters) {
        self.prev = Some((stat, counters));
    }
}

fn mem_row(mem: &MemInfo, data_unit: u64, active: bool) -> MemRow {
    MemRow {
        swpd: unit_convert(mem.swap_used(), data_unit),
        free: unit_convert(mem.free, data_unit),
        col4: unit_convert(if active { mem.inactive } else { mem.buffers }, data_unit),
        col5: unit_convert(
            if active { mem.active } else { mem.cached_all() },
            data_unit,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::procfs::Cpu;

    fn stat() -> Stat {
        Stat {
            cpu: Cpu {
                user: 100,
                nice: 10,
                system: 50,
                idle: 800,
                iowait: 5,
                irq: 7,
                softirq: 3,
                steal: 2,
                guest: 4,
                guest_nice: 1,
            },
            intr: 999,
            ctxt: 1234,
            btime: 1_700_000_000,
            processes: 500,
            procs_running: 2,
            procs_blocked: 1,
        }
    }

    #[test]
    fn first_report_matches_procps_formulas() {
        let mem = MemInfo {
            total: 100_000,
            free: 10_000,
            available: 20_000,
            buffers: 1_000,
            cached: 2_000,
            sreclaimable: 500,
            active: 3_000,
            inactive: 4_000,
            swap_total: 8_000,
            swap_free: 6_000,
        };
        let counters = VmCounters {
            pswpin: 1_000,
            pswpout: 2_000,
            pgpgin: 30_000,
            pgpgout: 40_000,
        };
        let st = stat();
        let r = DeltaState::default().first(&st, &mem, &counters, 100.0, 1024, false);
        // si = pswpin*4 KiB / uptime = 4000/100 = 40; so = 8000/100 = 80; bi = 300, bo = 400
        assert_eq!((r.si, r.so, r.bi, r.bo), (40, 80, 300, 400));
        // cs is the totals over Div: 1234 / (110+60+800+5+2) = 1234/977 = 1
        assert_eq!(r.context_switches, 1);
        // us = (100*(110-5) + 488)/977 = 11; sys = 6488/977 = 6; id = 80488/977 = 82
        assert_eq!((r.us, r.sy, r.id), (11, 6, 82));
        assert_eq!(r.mem.swpd, unit_convert(2_000, 1024));
        assert_eq!(r.mem.col4, unit_convert(1_000, 1024)); // buff
        assert_eq!(r.mem.col5, unit_convert(2_500, 1024)); // Cached+SReclaimable
        // `r` excludes vmstat itself: procs_running 2 prints 1 (review round 1 #1).
        assert_eq!((r.procs_running, r.procs_blocked), (1, 1));
    }

    #[test]
    fn delta_report_uses_rounded_rate() {
        let mem = MemInfo::default();
        let counters = VmCounters {
            pswpin: 1_500,
            ..Default::default()
        };
        let mut ds = DeltaState::default();
        let st0 = stat();
        let c0 = VmCounters::default();
        ds.record(st0, c0);
        let mut st = stat();
        st.cpu.idle += 10;
        st.cpu.user += 2;
        st.intr += 30;
        let r = ds.delta(&st, &mem, &counters, 10, 1024, false);
        // si = unit_convert(1500*4 = 6000) = 6000; (6000+5)/10 = 600
        assert_eq!(r.si, 600);
        // intr = (30+5)/10 = 3
        assert_eq!(r.interrupts, 3);
        // us: use delta 2, Div = 2+10 = 12, divo2 = 6 → 206/12 = 17; id = 1006/12 = 83.
        // (The guest total no longer reduces `us` — review round 1 #2: gu is a delta.)
        assert_eq!((r.us, r.id), (17, 83));
        // `r` is procs_running − 1 in the delta reports too, floored at 0 (#1).
        assert_eq!(r.procs_running, 1);
        // A counter running backwards wraps like C's unsigned subtraction.
        let st2 = Stat {
            intr: st.intr.wrapping_sub(100),
            procs_running: 0,
            ..st
        };
        let r2 = ds.delta(&st2, &mem, &VmCounters::default(), 10, 1024, false);
        assert_eq!(r2.procs_running, 0);
        assert!(r2.interrupts > 1_000_000_000_000_000_000);
    }

    #[test]
    fn delta_guest_is_a_delta() {
        // Review round 1 #2: stat_GST/stat_GNI are delta items — with unchanged guest
        // totals a static report's `gu` is 0, not the totals over Div=1 (16000).
        let mem = MemInfo::default();
        let mut ds = DeltaState::default();
        ds.record(stat(), VmCounters::default());
        let mut st = stat();
        st.cpu.user += 2; // a use delta below the old guest total of 5
        let r = ds.delta(&st, &mem, &VmCounters::default(), 10, 1024, false);
        assert_eq!(r.gu, 0);
        // `use` is no longer reduced by the guest total: Div = 2, divo2 = 1 → us = 201/2 = 100.
        assert_eq!(r.us, 100);
    }

    #[test]
    fn zero_cpu_sum_borrows_idle() {
        let (us, sy, id, wa, st, gu) = cpu_pcts(0, 0, 0, 0, 0, 0);
        assert_eq!((us, sy, id, wa, st, gu), (0, 0, 100, 0, 0, 0));
    }
}
