use crate::args::{Display, FreeArgs};
use gvnix_applet_api::prelude::*;
use std::time::Duration;

/// `free`: one report per iteration of procps's do-loop (free.c:374-476): `/proc/meminfo`
/// read once per report through [`RunCtx::proc_read`] (never `std::fs`; under
/// `GVNIX_TEST_PROC` this is the fixture tree), derived with procps-ng 4.0.4's formulas,
/// and emitted as `gvnix.free@1` rows — the text is `text::FreeText`'s.
pub fn run(a: &FreeArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if let Some(d) = &a.display {
        // free.c:356-360: `--help` → `usage(stdout)` and exit 0; `-V`/`--version` →
        // the version text (the core's, 08 §2; procps's `printf(PROCPS_NG_VERSION)`) and exit 0.
        let text = match d {
            Display::Help => std::borrow::Cow::Borrowed(crate::args::USAGE_TAIL),
            Display::Version => std::borrow::Cow::Owned(crate::args::version_text()),
        };
        let _ = io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }

    let s = crate::schema::FREE::schema();
    let present: Vec<String> = io
        .out()
        .schema()
        .present_names()
        .iter()
        .map(|p| p.to_string())
        .collect();
    let fields: Vec<(FieldId, String)> = s
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| present.iter().any(|p| p == f.path.as_ref()))
        .map(|(k, f)| (k as FieldId, f.path.to_string()))
        .collect();

    let repeating = a.count.is_some() || a.interval_us.is_some();
    let limit = a.count.unwrap_or(0).max(0) as u64;
    let interval = Duration::from_micros(u64::from(a.interval_us.unwrap_or(1_000_000)));
    let mut done = 0u64;
    loop {
        // meminfo.c:665-668: the whole file is read in one go; free.c's loop re-reads it
        // every report, so a `-s` report sees fresh numbers (and goldens keep them fixed).
        // The two failures keep procps's own messages (free.c:369-373).
        let text = match ctx.proc_read("meminfo") {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(RunError::Other(
                    "Memory information file /proc/meminfo does not exist".into(),
                ));
            }
            Err(_) => return Err(RunError::Other("Unable to create meminfo structure".into())),
        };
        if text.is_empty() {
            // meminfo.c:665-668: a zero-length read is a read failure, not an empty
            // table (measured: an empty file gives this message, exit 1).
            return Err(RunError::Other("Unable to create meminfo structure".into()));
        }
        let mi = MemInfo::parse(&text);
        for (kind, row) in rows(a, &mi) {
            let mut out = io.out().row();
            for (id, name) in &fields {
                let v = match (name.as_str(), kind) {
                    ("kind", _) => Value::Str(row.kind.into()),
                    ("total", _) => Value::U64(row.total),
                    // used and free are the schema's I64 columns (review round 1 #2):
                    // procps works in signed `long long`, so both can print a minus.
                    ("used", _) => Value::I64(row.used),
                    ("free", _) => Value::I64(row.free),
                    ("shared", "Mem") => Value::U64(row.shared),
                    ("buff_cache", "Mem") => Value::U64(row.buff_cache),
                    ("buffers", "Mem") => Value::U64(row.buffers),
                    ("cache", "Mem") => Value::U64(row.cache),
                    ("available", "Mem") => Value::U64(row.available),
                    // not this row's field (the mask makes it present for the Mem row)
                    _ => Value::Null,
                };
                out = out.set(*id, v);
            }
            if out.emit() == Flow::Stop {
                return Ok(Status::OK);
            }
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
        }
        done += 1;
        if !repeating || (limit > 0 && done >= limit) {
            break;
        }
        // Review round 1 #1: flush each report before the `usleep(args.repeat_interval)`
        // (free.c:469-470) — without it a redirected `free -s 0.5 -c 6 > f` stays empty
        // until exit and SIGTERM leaves nothing. The blank line between reports is the
        // formatter's, written ahead of the next report (review round 2 #6: procps prints
        // it unflushed after the flush, so killed output ends at the report); the
        // `--seconds` sleep itself is cancellable, and `-c`'s count was checked above.
        let _ = io.out().flush();
        if ctx.sleep(interval) == Flow::Stop {
            return Ok(Status::cancelled());
        }
    }
    Ok(io.status())
}

/// One report's rows in print order (free.c:375-479): `Mem:` always, `Low:`/`High:` with
/// `-l`, `Swap:` always, `Total:` with `-t`, `Comm:` with `-v`. `-L` prints only the two
/// rows its four values come from (it ignores every other flag).
fn rows(a: &FreeArgs, mi: &MemInfo) -> Vec<(&'static str, Row)> {
    // procps derives in kB and scales each *printed* value by 1024 (`bytes = size * 1024LL`,
    // free.c:117) — review round 2 #4. So every column here is the kB field times 1024, the
    // multiply wrapping like C's: a ≥ 2^54 kB value prints the wrapped bytes procps prints.
    let mem = Row {
        kind: "Mem",
        total: mi.total.wrapping_mul(1024),
        used: (mi.used as i64).wrapping_mul(1024),
        free: (mi.free as i64).wrapping_mul(1024),
        shared: mi.shared.wrapping_mul(1024),
        buff_cache: mi.buffers.wrapping_add(mi.cached_all).wrapping_mul(1024),
        buffers: mi.buffers.wrapping_mul(1024),
        cache: mi.cached_all.wrapping_mul(1024),
        available: mi.available.wrapping_mul(1024),
    };
    let swap = Row {
        kind: "Swap",
        total: mi.swap_total.wrapping_mul(1024),
        used: (mi.swap_used as i64).wrapping_mul(1024),
        free: (mi.swap_free as i64).wrapping_mul(1024),
        ..Row::EMPTY
    };
    let mut out = vec![];
    if a.line {
        out.push((mem.kind, mem));
        out.push((swap.kind, swap));
        return out;
    }
    out.push((mem.kind, mem));
    if a.lohi {
        out.push((
            "Low",
            Row {
                kind: "Low",
                total: mi.low_total.wrapping_mul(1024),
                used: (mi.low_used as i64).wrapping_mul(1024),
                free: (mi.low_free as i64).wrapping_mul(1024),
                ..Row::EMPTY
            },
        ));
        out.push((
            "High",
            Row {
                kind: "High",
                total: mi.high_total.wrapping_mul(1024),
                used: (mi.high_used as i64).wrapping_mul(1024),
                free: (mi.high_free as i64).wrapping_mul(1024),
                ..Row::EMPTY
            },
        ));
    }
    out.push((swap.kind, swap));
    if a.total {
        out.push((
            "Total",
            Row {
                kind: "Total",
                total: mi.total.wrapping_add(mi.swap_total).wrapping_mul(1024),
                used: (mi.used.wrapping_add(mi.swap_used) as i64).wrapping_mul(1024),
                free: (mi.free.wrapping_add(mi.swap_free) as i64).wrapping_mul(1024),
                ..Row::EMPTY
            },
        ));
    }
    if a.committed {
        out.push((
            "Comm",
            Row {
                kind: "Comm",
                total: mi.commit_limit.wrapping_mul(1024),
                used: (mi.committed as i64).wrapping_mul(1024),
                // free.c:461-464: the third Comm column is CommitLimit − Committed_AS,
                // in procps's signed `long long`: overcommit prints it with a minus
                // (review round 1 #2 — CommitLimit 1000000 kB, Committed_AS 3000000 kB
                // is `-2000000` in KiB, not a wrapped 18014398507481984).
                free: (mi.commit_limit.wrapping_sub(mi.committed) as i64).wrapping_mul(1024),
                ..Row::EMPTY
            },
        ));
    }
    out
}

struct Row {
    kind: &'static str,
    total: u64,
    /// Signed (schema I64): `mi.used as i64` and friends — the bits are procps's
    /// `long long`, which prints a minus when negative.
    used: i64,
    free: i64,
    shared: u64,
    buff_cache: u64,
    buffers: u64,
    cache: u64,
    available: u64,
}

impl Row {
    const EMPTY: Row = Row {
        kind: "",
        total: 0,
        used: 0,
        free: 0,
        shared: 0,
        buff_cache: 0,
        buffers: 0,
        cache: 0,
        available: 0,
    };
}

/// `/proc/meminfo`, parsed and derived the way procps-ng 4.0.4's `library/meminfo.c`
/// (meminfo_read_failed, meminfo.c:631-720) does: `key: value` lines, the value the first
/// `strtoul` of the text after the colon (0 for anything else), every field in KiB, and the
/// derived fields — note `used = MemTotal − MemAvailable` (spec card §1's formula and the
/// reference's differ; the reference wins, see NOTES.md), `cache = Cached + SReclaimable`,
/// and the lxc guard `MemAvailable > MemTotal ⇒ MemFree`. The fields stay in kB (procps
/// derives in kB and multiplies each printed value by 1024 — review round 2 #4); the rows
/// scale per printed value.
struct MemInfo {
    /// All fields: kB, as `/proc/meminfo` states them (u64, `strtoul`'s saturating ERANGE).
    total: u64,
    free: u64,
    available: u64,
    shared: u64,
    buffers: u64,
    cached_all: u64,
    used: u64,
    swap_total: u64,
    swap_free: u64,
    swap_used: u64,
    high_total: u64,
    high_free: u64,
    high_used: u64,
    low_total: u64,
    low_free: u64,
    low_used: u64,
    commit_limit: u64,
    committed: u64,
}

impl MemInfo {
    fn parse(text: &[u8]) -> MemInfo {
        // Review round 2 #3: procps reads `/proc/meminfo` with one `read(fd, buf,
        // sizeof(buf)-1)` into `char buf[MEMINFO_BUFF]` (meminfo.c:638,657) — at most
        // 8191 bytes — so a file whose real fields start past that (the huge-pad fixture:
        // 700 `PadN:` lines, fields at byte 8990) is read as all zeros. Truncate here.
        let mut text = text.get(..MEMINFO_BUFF - 1).unwrap_or(text);
        // Review round 3: procps makes `buf` a C string (`buf[size] = '\0'`) and every
        // name and line break is a `strchr` on it, so the first NUL byte ends the
        // parse — every field from the NUL on is lost (the nul-name, nul-mid and
        // nul-val fixtures, measured against procps-ng 4.0.4).
        if let Some(z) = text.iter().position(|b| *b == 0) {
            text = &text[..z];
        }
        let mut v: std::collections::HashMap<&[u8], u64> = Default::default();
        // meminfo.c:669-687, the loop verbatim (review round 2 #3): the name is
        // everything up to the next `strchr(head, ':')` — it may span newlines, so a
        // colon-less line joins with the next line's name and matches nothing (that
        // field is lost; measured: nocolon-middle/blank-middle drop Buffers); the value
        // is the `strtoul` right after the colon, which skips whitespace (newlines
        // included) and takes a sign; and the next line starts after the first `\n`
        // after the colon — so a value on its own line is consumed and the field after
        // it is lost (value-next-line: MemTotal is read, MemFree is not).
        let mut head = 0usize;
        loop {
            let Some(rel) = text[head..].iter().position(|b| *b == b':') else {
                break;
            };
            let name = &text[head..head + rel];
            head += rel + 1;
            let val = strtoul(&text[head..]);
            let Some(nl) = text[head..].iter().position(|b| *b == b'\n') else {
                v.insert(name, val);
                break;
            };
            head += nl + 1;
            v.insert(name, val);
        }
        // procps keeps the KiB values and scales at print (`bytes = size * 1024LL`,
        // free.c:117); so do the rows, per printed value (review round 2 #4).
        let get = |k: &[u8]| v.get(k).copied().unwrap_or(0);
        let mut m = MemInfo {
            total: get(b"MemTotal"),
            free: get(b"MemFree"),
            available: get(b"MemAvailable"),
            shared: get(b"Shmem"),
            buffers: get(b"Buffers"),
            cached_all: get(b"Cached").wrapping_add(get(b"SReclaimable")),
            used: 0,
            swap_total: get(b"SwapTotal"),
            swap_free: get(b"SwapFree"),
            swap_used: 0,
            high_total: get(b"HighTotal"),
            high_free: get(b"HighFree"),
            high_used: 0,
            low_total: get(b"LowTotal"),
            low_free: get(b"LowFree"),
            low_used: 0,
            commit_limit: get(b"CommitLimit"),
            committed: get(b"Committed_AS"),
        };
        // meminfo.c:708-719, in order:
        if m.available == 0 {
            m.available = m.free;
        }
        if m.available > m.total {
            m.available = m.free;
        }
        // meminfo.c:697-705, in C's order: the difference is an `unsigned long` that a
        // `signed long` reinterprets — a negative one (avail > total, or a wrapped huge
        // difference) falls back to MemTotal − MemFree, and a still-negative one is cast
        // back to unsigned (wraps). Review round 2 #4: in kB, like procps.
        let mut mem_used = m.total.wrapping_sub(m.available) as i64;
        if mem_used < 0 {
            mem_used = m.total.wrapping_sub(m.free) as i64;
        }
        m.used = mem_used as u64;
        if m.high_free < m.high_total {
            m.high_used = m.high_total - m.high_free;
        }
        if m.low_total == 0 {
            m.low_total = m.total;
            m.low_free = m.free;
        }
        if m.low_free < m.low_total {
            m.low_used = m.low_total - m.low_free;
        }
        if m.swap_free < m.swap_total {
            m.swap_used = m.swap_total - m.swap_free;
        }
        m
    }
}

/// procps's fixed read buffer: `#define MEMINFO_BUFF 8192` with one
/// `read(fd, buf, sizeof(buf)-1)` (meminfo.c:39,638,657) — review round 2 #3.
const MEMINFO_BUFF: usize = 8192;

/// `strtoul(head, NULL, 10)` on the text right after a colon: skip leading whitespace
/// (newlines included), one optional sign, then decimal digits — `1000kB` is 1000,
/// `12abc` is 12, `0x1000` is 0. Overflow saturates at u64::MAX (ERANGE stores
/// ULONG_MAX), and a minus wraps the magnitude: `MemFree: -1234567` is
/// u64::MAX − 1234566, which prints as the signed −1234567 (review round 2 #3, the
/// neg fixture); `Shmem: +456789` is 456789. A minus with an overflowing magnitude
/// is not negated: ERANGE returns ULONG_MAX as-is (review round 3, minus-max).
fn strtoul(t: &[u8]) -> u64 {
    let mut i = 0;
    while matches!(t.get(i), Some(b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')) {
        i += 1;
    }
    let neg = matches!(t.get(i), Some(b'-'));
    if matches!(t.get(i), Some(b'+') | Some(b'-')) {
        i += 1;
    }
    let mut acc = 0u64;
    let mut overflow = false;
    while matches!(t.get(i), Some(b) if b.is_ascii_digit()) {
        let Some(next) = acc
            .checked_mul(10)
            .and_then(|x| x.checked_add((t[i] - b'0') as u64))
        else {
            overflow = true;
            acc = u64::MAX;
            i += 1;
            continue;
        };
        acc = next;
        i += 1;
    }
    if overflow {
        // ERANGE: ULONG_MAX whether the sign was there or not — glibc never negates
        // an overflowing magnitude (review round 3: `-99999999999999999999` is
        // ULONG_MAX, printed `-1`, not `1`).
        return u64::MAX;
    }
    if neg { acc.wrapping_neg() } else { acc }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colon_less_line_joins_the_next_name() {
        // Review round 2 #3, recorded from procps (nocolon-middle, blank-middle):
        // the name runs to the next colon across newlines, so the field after a
        // colon-less or blank line is lost — not kept as the round-1 port had it.
        let m = MemInfo::parse(b"MemTotal: 2048 kB\n\ngarbage line\nMemFree: 512 kB\n");
        assert_eq!(m.total, 2048);
        assert_eq!(m.free, 0);
    }

    #[test]
    fn signs_and_value_newlines_follow_strtoul() {
        // Review round 2 #3, recorded from procps (neg, value-next-line): a minus
        // wraps, a plus is plain, and a value on the line after its colon is taken
        // while the field after it is lost.
        let m = MemInfo::parse(b"MemFree: -1234567 kB\nShmem: +456789 kB\n");
        assert_eq!(m.free, (-1234567i64) as u64);
        assert_eq!(m.shared, 456789);
        let m = MemInfo::parse(b"MemTotal:\n 1000000 kB\nMemFree: 1000 kB\n");
        assert_eq!(m.total, 1000000);
        assert_eq!(m.free, 0);
    }

    #[test]
    fn only_the_first_8191_bytes_are_read() {
        // Review round 2 #3 (huge-pad fixture): procps's fixed buffer means fields
        // past byte 8191 are never read, and the report is zeros.
        let mut text = b"MemTotal: 999 kB\n".to_vec();
        while text.len() < 8990 {
            text.extend_from_slice(b"PadN: 0 kB\n");
        }
        text.extend_from_slice(b"MemFree: 123 kB\n");
        let m = MemInfo::parse(&text);
        assert_eq!(m.total, 999);
        assert_eq!(m.free, 0);
    }

    #[test]
    fn a_nul_byte_ends_the_parse() {
        // Review round 3, recorded from procps (nul-name, nul-val fixtures): procps's
        // `buf` is a C string, so the first NUL ends the parse — every field from the
        // NUL on is lost, and `MemAvailable` with it (available falls back to MemFree).
        let m =
            MemInfo::parse(b"MemTotal: 2048 kB\nMemFree: 12\x0034567 kB\nMemAvailable: 1024 kB\n");
        assert_eq!(m.total, 2048);
        assert_eq!(m.free, 12);
        assert_eq!(m.available, 12);
        let m = MemInfo::parse(b"MemTotal: 100 kB\nMem\x00Free: 1 kB\nSwapTotal: 500 kB\n");
        assert_eq!(m.total, 100);
        assert_eq!(m.free, 0);
        assert_eq!(m.swap_total, 0);
    }

    #[test]
    fn an_overflowing_magnitude_is_not_negated() {
        // Review round 3 (minus-max fixture): `strtoul("-99999999999999999999")` sets
        // ERANGE and returns ULONG_MAX without negating, so MemFree prints `-1`, not `1`.
        let m = MemInfo::parse(b"MemFree: -99999999999999999999 kB\n");
        assert_eq!(m.free, u64::MAX);
    }

    #[test]
    fn values_keep_their_leading_number() {
        // `1000kB`, `12abc` and `1:2` keep the leading number (strtoul); `0x1000` is 0.
        let m = MemInfo::parse(b"MemTotal: 1000kB\nMemFree: 12abc\n");
        assert_eq!(m.total, 1000);
        assert_eq!(m.free, 12);
        let m = MemInfo::parse(b"MemTotal: 1000 kB\nMemFree: 1:2 kB\nMemAvailable: 0x1000 kB\n");
        assert_eq!(m.free, 1);
        // `0x1000` parses as 0, and 0 available falls back to MemFree (meminfo.c:708-710).
        assert_eq!(m.available, 1);
    }

    #[test]
    fn huge_values_saturate_and_do_not_panic() {
        // Review round 1 #8: a ≥ 2^64 kB value saturates at u64::MAX as strtoul's ERANGE
        // stores it; review round 2 #4: the values stay in kB, and the ×1024 at print
        // wraps like C's `size * 1024LL` instead of panicking in a debug build.
        let m = MemInfo::parse(b"MemTotal: 18014398509481984 kB\nMemFree: 99999999999999999999999999 kB\nCached: 18446744073709551615 kB\nSReclaimable: 18446744073709551615 kB\n");
        assert_eq!(m.total, 18014398509481984);
        assert_eq!(m.free, u64::MAX); // saturate
        let mem = rows(&parse(&["-w"]), &m).into_iter().next().unwrap().1;
        assert_eq!(mem.total, 18014398509481984u64.wrapping_mul(1024));
        assert_eq!(mem.free, (u64::MAX as i64).wrapping_mul(1024));
        let wrap = u64::MAX.wrapping_mul(1024);
        assert_eq!(mem.buff_cache, wrap.wrapping_add(wrap)); // wrapping add, no panic
    }

    #[test]
    fn derived_in_kib_printed_scaled() {
        // Review round 2 #4, recorded from procps (big-2e54 fixture): used is 1 kB and
        // available stays 2^54−1 kB — the derivation happens in kB and each printed
        // value is scaled by 1024 at print, wrapping.
        let text = std::fs::read("tests/fixtures/proc-big2e54/meminfo").unwrap();
        let m = MemInfo::parse(&text);
        assert_eq!(m.used, 1);
        assert_eq!(m.available, 18014398509481983);
        let mem = rows(&parse(&[]), &m).into_iter().next().unwrap().1;
        assert_eq!(mem.used, 1024);
        assert_eq!(mem.available, 18014398509481983u64.wrapping_mul(1024));
        assert_eq!(mem.total, 0); // 2^54 kB × 1024 wraps to 0
    }

    fn parse(words: &[&str]) -> crate::args::FreeArgs {
        let m = crate::args::command()
            .get_matches_from(std::iter::once("free").chain(words.iter().copied()));
        let c = ParseCtx {
            args: words.iter().map(|w| std::ffi::OsString::from(*w)).collect(),
            ..ParseCtx::default()
        };
        crate::args::parse(&m, &c).expect("parse")
    }
}
