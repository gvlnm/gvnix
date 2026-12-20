//! Reading and parsing the `/proc` files vmstat reports (procps 4.0.4's readers:
//! `library/stat.c`, `library/meminfo.c`, `library/vmstat.c`, `library/diskstats.c`,
//! `library/slabinfo.c`). Every `/proc` file goes through [`RunCtx::proc_read`], so a
//! fixture tree answers them under `GVNIX_TEST_PROC`.
//!
//! Parse quirks kept from the reference:
//! - `/proc/stat`'s cpu line gives ten jiffy counts (procps `sscanf "cpu %llu …%llu"`);
//!   `intr`, `ctxt`, `btime`, `processes`, `procs_running`, `procs_blocked` are found by
//!   scanning for the word (stat.c's `strstr` + first number).
//! - `/proc/meminfo` values are the decimal after the colon (kB, as the kernel prints).
//! - `/proc/diskstats` needs 14 fields per line; a short line ends the parse (stat.c…
//!   diskstats.c's `break` on a failed `sscanf`).
//! - Whole-disk vs partition follows diskstats.c's `node_classify`: a device is a disk when
//!   `/sys/block` lists it; if `/sys/block` cannot be read, every device is a disk. `ss`
//!   reads `/sys/fs/cgroup` with `std::fs` the same way; the card's `proc_read` rule is
//!   about `/proc`.

use std::collections::HashMap;

use gvnix_applet_api::prelude::*;

/// The reference's error text for a `/proc` file it cannot read or parse (vmstat.c's
/// `xerrx` messages; `-m`'s carries the errno like `xerr`, see `crate::run`).
pub fn fail(what: &str) -> RunError {
    RunError::Other(what.to_string())
}

/// The `cpu` line's jiffy counts, in /proc/stat's order (stat.c:755).
#[derive(Clone, Copy, Debug, Default)]
pub struct Cpu {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
    pub guest: u64,
    pub guest_nice: u64,
}

/// The pieces of /proc/stat vmstat uses.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stat {
    pub cpu: Cpu,
    pub intr: u64,
    pub ctxt: u64,
    pub btime: u64,
    pub processes: u64,
    pub procs_running: u64,
    pub procs_blocked: u64,
}

/// The meminfo fields vmstat reads (meminfo.c's `mHr` table), kB as the kernel prints.
#[derive(Clone, Copy, Debug, Default)]
pub struct MemInfo {
    pub total: u64,
    pub free: u64,
    pub available: u64,
    pub buffers: u64,
    pub cached: u64,
    pub sreclaimable: u64,
    pub active: u64,
    pub inactive: u64,
    pub swap_total: u64,
    pub swap_free: u64,
}

impl MemInfo {
    /// `derived_mem_cached` (meminfo.c:695): Cached + SReclaimable — the report's `cache`
    /// column and the `-s` "swap cache" line (the reference's label bug, kept).
    pub fn cached_all(&self) -> u64 {
        self.cached + self.sreclaimable
    }

    /// `derived_mem_used` (meminfo.c:697-705): MemTotal - MemAvailable, with the reference's
    /// clamps: a missing MemAvailable is MemFree, an available larger than total is MemFree,
    /// and a negative difference falls back to MemTotal - MemFree.
    pub fn used(&self) -> u64 {
        let mut avail = self.available;
        if avail == 0 {
            avail = self.free;
        }
        if avail > self.total {
            avail = self.free;
        }
        let used = self.total as i64 - avail as i64;
        if used < 0 {
            (self.total as i64 - self.free as i64) as u64
        } else {
            used as u64
        }
    }

    /// `derived_swap_used` (meminfo.c:717-718): SwapTotal - SwapFree when positive, else 0.
    pub fn swap_used(&self) -> u64 {
        self.swap_total.saturating_sub(self.swap_free)
    }
}

/// The four /proc/vmstat counters (vmstat.c's VMSTAT_GET items).
#[derive(Clone, Copy, Debug, Default)]
pub struct VmCounters {
    pub pswpin: u64,
    pub pswpout: u64,
    pub pgpgin: u64,
    pub pgpgout: u64,
}

/// One /proc/diskstats line, plus the classification `node_classify` gives it.
#[derive(Clone, Debug)]
pub struct DiskEntry {
    pub name: String,
    pub reads: u64,
    pub reads_merged: u64,
    pub read_sectors: u64,
    pub read_time: u64,
    pub writes: u64,
    pub writes_merged: u64,
    pub write_sectors: u64,
    pub write_time: u64,
    pub io_inprog: u64,
    pub io_time: u64,
    pub weighted_time: u64,
    pub is_disk: bool,
}

/// One /proc/slabinfo cache (slabinfo.c's `slabs_node`), the five fields `-m` prints.
#[derive(Clone, Debug)]
pub struct SlabEntry {
    pub name: String,
    pub active_objs: u64,
    pub num_objs: u64,
    pub obj_size: u64,
    pub obj_per_slab: u64,
}

/// The first number on a line whose first token is `word`.
fn first_number(line: &str, word: &str) -> Option<u64> {
    let mut toks = line.split_whitespace();
    while let Some(t) = toks.next() {
        if t == word {
            return toks.next().and_then(|v| v.parse().ok());
        }
    }
    None
}

/// stat.c's reader: the `cpu` line's ten counts, then the six looked-up words.
pub fn read_stat(ctx: &RunCtx) -> Result<Stat, RunError> {
    let bytes = ctx
        .proc_read("stat")
        .map_err(|_| fail("Unable to create system stat structure"))?;
    let text = String::from_utf8_lossy(&bytes);
    let mut stat = Stat::default();
    let mut cpu_seen = false;
    for line in text.lines() {
        // stat.c:765-774 sscanf's the summary from line 1 only (`"cpu %llu..."`), and
        // per-cpu lines (`cpu0 ...`) never overwrite it: take the first, and only a line
        // that starts with `cpu ` (a space), so `cpu0` is not the summary.
        if !cpu_seen && let Some(rest) = line.strip_prefix("cpu ") {
            let mut it = rest.split_whitespace();
            let mut v = [0u64; 10];
            for x in v.iter_mut() {
                *x = it.next().and_then(|t| t.parse().ok()).unwrap_or(0);
            }
            stat.cpu = Cpu {
                user: v[0],
                nice: v[1],
                system: v[2],
                idle: v[3],
                iowait: v[4],
                irq: v[5],
                softirq: v[6],
                steal: v[7],
                guest: v[8],
                guest_nice: v[9],
            };
            cpu_seen = true;
        }
        // stat.c finds these with `strstr`, anywhere in the file; the words are unique.
        if !line.starts_with("cpu") {
            if stat.intr == 0 {
                stat.intr = first_number(line, "intr").unwrap_or(0);
            }
            if stat.ctxt == 0 {
                stat.ctxt = first_number(line, "ctxt").unwrap_or(0);
            }
            if stat.btime == 0 {
                stat.btime = first_number(line, "btime").unwrap_or(0);
            }
            if stat.processes == 0 {
                stat.processes = first_number(line, "processes").unwrap_or(0);
            }
            if stat.procs_running == 0 {
                stat.procs_running = first_number(line, "procs_running").unwrap_or(0);
            }
            if stat.procs_blocked == 0 {
                stat.procs_blocked = first_number(line, "procs_blocked").unwrap_or(0);
            }
        }
    }
    if !cpu_seen {
        return Err(fail("Unable to create system stat structure"));
    }
    Ok(stat)
}

/// meminfo.c's reader: `Key:  N kB` lines; only the ten fields vmstat derives from.
pub fn read_meminfo(ctx: &RunCtx) -> Result<MemInfo, RunError> {
    let bytes = ctx
        .proc_read("meminfo")
        .map_err(|_| fail("Unable to create meminfo structure"))?;
    // A zero-byte meminfo is the same refusal as a missing one (review round 1 #9,
    // measured on procps 4.0.4; the kernel never writes an empty one).
    if bytes.is_empty() {
        return Err(fail("Unable to create meminfo structure"));
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut m = MemInfo::default();
    let mut map: HashMap<&str, u64> = HashMap::new();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        if let Some(v) = rest.split_whitespace().next().and_then(|t| t.parse().ok()) {
            map.insert(key.trim(), v);
        }
    }
    let get = |k: &str| map.get(k).copied().unwrap_or(0);
    m.total = get("MemTotal");
    m.free = get("MemFree");
    m.available = get("MemAvailable");
    m.buffers = get("Buffers");
    m.cached = get("Cached");
    m.sreclaimable = get("SReclaimable");
    m.active = get("Active");
    m.inactive = get("Inactive");
    m.swap_total = get("SwapTotal");
    m.swap_free = get("SwapFree");
    Ok(m)
}

/// vmstat.c's reader: the four counters, as `key value` lines.
pub fn read_vmstat_counters(ctx: &RunCtx) -> Result<VmCounters, RunError> {
    let bytes = ctx
        .proc_read("vmstat")
        .map_err(|_| fail("Unable to create vmstat structure"))?;
    // The same rule for /proc/vmstat (review round 1 #9).
    if bytes.is_empty() {
        return Err(fail("Unable to create vmstat structure"));
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut map: HashMap<&str, u64> = HashMap::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        if let (Some(k), Some(v)) = (it.next(), it.next())
            && let Ok(v) = v.parse()
        {
            map.insert(k, v);
        }
    }
    let get = |k: &str| map.get(k).copied().unwrap_or(0);
    Ok(VmCounters {
        pswpin: get("pswpin"),
        pswpout: get("pswpout"),
        pgpgin: get("pgpgin"),
        pgpgout: get("pgpgout"),
    })
}

/// uptime.c's reader: the first `/proc/uptime` number, in seconds. A failure is
/// `xerr`-shaped; `0.0` stays `0.0` (the caller clamps it to 1.0, vmstat.c:381-382).
pub fn read_uptime(ctx: &RunCtx) -> Result<f64, RunError> {
    let bytes = ctx
        .proc_read("uptime")
        .map_err(|_| fail("Unable to get uptime"))?;
    let text = String::from_utf8_lossy(&bytes);
    text.split_whitespace()
        .next()
        .and_then(|t| t.parse().ok())
        .ok_or_else(|| fail("Unable to get uptime"))
}

/// The whole-disk set: the names `/sys/block` lists. `None` when the directory cannot be
/// read — then diskstats.c:322-345 treats every device as a disk. A
/// `GVNIX_TEST_SYSBLOCK=FILE` hook (one name per line) stands in for the listing, the way
/// `ss`'s `GVNIX_TEST_CGROUP` hook stands in for the `/sys/fs/cgroup` walk, so a golden
/// replays a recording made on another host.
fn sys_block_names(ctx: &RunCtx) -> Option<Vec<String>> {
    if let Some(f) = ctx.env("GVNIX_TEST_SYSBLOCK") {
        let mut h = ctx.fs().open_read(std::path::Path::new(f)).ok()?;
        let mut s = String::new();
        std::io::Read::read_to_string(&mut h, &mut s).ok()?;
        return Some(s.lines().map(str::to_string).collect());
    }
    let handle = ctx
        .fs()
        .open_dir(std::path::Path::new("/sys/block"), true)
        .ok()?;
    let mut names = Vec::new();
    for e in handle.entries().0 {
        if let Some(n) = e.name.to_str() {
            names.push(n.to_string());
        }
    }
    Some(names)
}

/// diskstats.c's reader + `node_classify`.
pub fn read_diskstats(ctx: &RunCtx) -> Result<Vec<DiskEntry>, RunError> {
    let bytes = ctx
        .proc_read("diskstats")
        .map_err(|_| fail("Unable to create diskstat structure"))?;
    let text = String::from_utf8_lossy(&bytes);
    let sysblock = sys_block_names(ctx);
    let mut out = Vec::new();
    for line in text.lines() {
        let mut it = line.split_whitespace();
        // sscanf "%d %d %s %lu ×11": fewer than 14 fields ends the parse (the `break`).
        let (_major, _minor, name) = match (it.next(), it.next(), it.next()) {
            (Some(a), Some(b), Some(c)) => (a, b, c),
            _ => break,
        };
        let nums: Option<[u64; 11]> = {
            let mut v = [0u64; 11];
            let mut ok = true;
            for x in v.iter_mut() {
                match it.next().and_then(|t| t.parse().ok()) {
                    Some(n) => *x = n,
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            ok.then_some(v)
        };
        let Some(v) = nums else { break };
        let is_disk = match &sysblock {
            Some(names) => names.iter().any(|n| n == name),
            None => true, // opendir failed: every device is a disk
        };
        out.push(DiskEntry {
            name: name.to_string(),
            reads: v[0],
            reads_merged: v[1],
            read_sectors: v[2],
            read_time: v[3],
            writes: v[4],
            writes_merged: v[5],
            write_sectors: v[6],
            write_time: v[7],
            io_inprog: v[8],
            io_time: v[9],
            weighted_time: v[10],
            is_disk,
        });
    }
    Ok(out)
}

/// slabinfo.c's reader: the `slabinfo - version: 2.x` line, then one line per cache
/// (`name active num size per_slab : tunables … : slabdata …`). A version line it does not
/// understand fails the read, as `slabinfo_read` does (errno ERANGE there; the run turns it
/// into the message below).
pub fn read_slabinfo(ctx: &RunCtx) -> Result<Vec<SlabEntry>, RunError> {
    let bytes = ctx
        .proc_read("slabinfo")
        .map_err(|e| slab_error(&e, true))?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.lines();
    let version = lines.next().unwrap_or("");
    // sscanf "slabinfo - version: %d.%d" with major == 2
    let mut it = version.split_whitespace();
    let ok = it.next() == Some("slabinfo")
        && it.next() == Some("-")
        && it.next() == Some("version:")
        && it.next().is_some_and(|v| {
            v.split_once('.')
                .and_then(|(maj, _)| maj.parse::<u32>().ok())
                .is_some_and(|maj| maj == 2)
        });
    if !ok {
        return Err(slab_errno("Invalid argument"));
    }
    let mut out = Vec::new();
    for line in lines {
        if line.starts_with('#') {
            continue;
        }
        let mut it = line.split_whitespace();
        // sscanf: "%s %u %u %u %u %u : tunables %*u %*u %*u : slabdata %u %u %*u" — the
        // whole suffix must match, or the read fails with ERANGE.
        let name = match it.next() {
            Some(n) => n,
            None => continue,
        };
        let nums: Option<[u64; 5]> = {
            let mut v = [0u64; 5];
            let mut ok = true;
            for x in v.iter_mut() {
                match it.next().and_then(|t| t.parse().ok()) {
                    Some(n) => *x = n,
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            ok.then_some(v)
        };
        let tail: Vec<&str> = it.collect();
        let tail_ok = tail.len() == 10
            && tail[0] == ":"
            && tail[1] == "tunables"
            && tail[2..5].iter().all(|t| t.parse::<u64>().is_ok())
            && tail[5] == ":"
            && tail[6] == "slabdata"
            && tail[7..9].iter().all(|t| t.parse::<u64>().is_ok())
            && tail[9].parse::<u64>().is_ok();
        if nums.is_none() || !tail_ok {
            return Err(slab_errno("Numerical result out of range"));
        }
        // The check above made this unreachable; the typed error keeps it total.
        let v = nums.ok_or_else(|| slab_errno("Numerical result out of range"))?;
        out.push(SlabEntry {
            name: name.to_string(),
            active_objs: v[0],
            num_objs: v[1],
            obj_size: v[2],
            obj_per_slab: v[3],
        });
    }
    // slabinfo.c:206-240: sorted by name, ascending (strcoll; LC_ALL=C ⇒ byte order).
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// The `-m` failure: `xerr (EXIT_FAILURE, "Unable to create slabinfo structure")` appends
/// `strerror(errno)` (vmstat.c:766), and the read failures carry the read's errno; a parse
/// failure of the version line carries ERANGE's text (slabinfo.c:498-501).
fn slab_errno(errno_text: &str) -> RunError {
    RunError::Other(format!("Unable to create slabinfo structure: {errno_text}"))
}

fn slab_error(e: &std::io::Error, _open: bool) -> RunError {
    // xerr's strerror suffix, as `error_text` renders it (the io error kind's C text).
    slab_errno(&gvnix_applet_api::error_text(e).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_derived_follow_meminfo_c() {
        let m = MemInfo {
            total: 1000,
            free: 100,
            available: 200,
            cached: 50,
            sreclaimable: 25,
            swap_total: 300,
            swap_free: 100,
            ..Default::default()
        };
        assert_eq!(m.cached_all(), 75);
        assert_eq!(m.used(), 800);
        assert_eq!(m.swap_used(), 200);
        // A missing MemAvailable is MemFree; a negative difference is Total - Free.
        let m = MemInfo {
            total: 1000,
            free: 100,
            available: 0,
            ..Default::default()
        };
        assert_eq!(m.used(), 900);
        let m = MemInfo {
            total: 100,
            free: 50,
            available: 500,
            ..Default::default()
        };
        assert_eq!(m.used(), 50);
        let m = MemInfo {
            swap_total: 100,
            swap_free: 100,
            ..Default::default()
        };
        assert_eq!(m.swap_used(), 0);
    }
}
