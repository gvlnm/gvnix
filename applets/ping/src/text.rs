//! ping's text output: the header, one line per reply, the `no answer yet` lines and the
//! summary, exactly as iputils 20240117 prints them (`ping/ping_common.c`
//! `gather_statistics`, `ping/ping.c` `pr_addr` / `ping4_receive`), rendered by the core's
//! [`TextFormatter`] from the rows `run()` emits.
//!
//! The formatter holds only the flags (from the args) and the [`Shared`] run state: the
//! header line and the summary's counters come from there, and the `-D` timestamp is taken
//! when the row reaches the formatter, which is when the reply arrives (`print_timestamp`,
//! ping_common.c:295). `-q` suppresses the reply lines (`rts->opt_quiet` in `main_loop`)
//! but not the header or the summary.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use crate::schema::EVT;
use gvnix_applet_api::prelude::*;

/// iputils' defaults (ping.c `main`): `DEF_SIZE` is `DEFDATALEN` (ping.h:63, `64 - 8`),
/// `DEF_LINGER_MS` is `MAXWAIT` (ping.h:65) in milliseconds.
pub const DEF_SIZE: usize = 56;
pub const DEF_LINGER_MS: u32 = 10_000;

/// What `run()` fills in and the formatter renders: everything a row does not carry.
#[derive(Clone, Debug, Default)]
pub struct RunState {
    /// HOST as given (iputils' `rts->hostname`).
    pub host: String,
    /// The resolved address, as iputils prints it in the header.
    pub addr: String,
    /// The name a reply line carries: the host when it differs from the address
    /// (`localhost (127.0.0.1)`), the bare address otherwise. iputils reverse-resolves
    /// the reply address; the pilot never does (NOTES.md).
    pub from: String,
    /// Whether the target is IPv6 (the header's shape depends on it).
    pub v6: bool,
    /// `-s SIZE`, the data bytes.
    pub size: usize,
    /// `rts->nerrors` (receive-side errors so far).
    pub errors: u64,
    /// `rts->nrepeats`: duplicate replies so far (`, +N duplicates` in the summary).
    pub duplicates: u64,
    /// The summary's `, time {ms}ms`: wall time from the first probe to the last, in ms.
    pub time_ms: u64,
}

/// `run()`'s state, shared with the formatter (ss's pattern, 04 §9: `text_formatter` is
/// given only the invocation).
#[derive(Clone, Default, Debug)]
pub struct Shared(Arc<Mutex<RunState>>);

impl Shared {
    pub fn set(&self, s: RunState) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = s;
    }
    pub fn get(&self) -> RunState {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

pub struct PingText {
    st: Shared,
    quiet: bool,
    timestamps: bool,
    /// The wall clock for `-D`'s stamp: [`RunCtx::wall_clock`] (api-0.117) — live ns
    /// since the epoch, pinned by `GVNIX_TEST_NOW`. The trait hook `text_formatter`
    /// has no `RunCtx`, so it builds the clock-less formatter; `run()` reconfigures
    /// the output with [`PingText::with_clock`] before any row flows.
    clock: Option<Box<dyn Fn() -> Timestamp + Send + Sync>>,
}

impl PingText {
    /// The formatter without a wall clock: `-D` stamps nothing. The trait hook
    /// [`AppletImpl::text_formatter`] builds this (it has no `RunCtx`); `run()`
    /// replaces it with [`PingText::with_clock`] before any row flows.
    pub fn new(a: &crate::args::PingArgs) -> PingText {
        PingText {
            st: a.state.clone(),
            quiet: a.quiet,
            timestamps: a.timestamps,
            clock: None,
        }
    }

    /// The formatter with the run's wall clock (`RunCtx::wall_clock`, api-0.117), for
    /// `-D`'s stamp.
    pub fn with_clock(
        a: &crate::args::PingArgs,
        clock: Box<dyn Fn() -> Timestamp + Send + Sync>,
    ) -> PingText {
        PingText {
            st: a.state.clone(),
            quiet: a.quiet,
            timestamps: a.timestamps,
            clock: Some(clock),
        }
    }
}

fn s(v: Option<&Value>) -> &str {
    match v {
        Some(Value::Str(x)) => x,
        _ => "",
    }
}

fn u(v: Option<&Value>) -> u64 {
    match v {
        Some(Value::U64(n)) => *n,
        _ => 0,
    }
}

fn nanos(v: Option<&Value>) -> u64 {
    match v {
        Some(Value::Dur(n)) => (*n).max(0) as u64,
        _ => 0,
    }
}

fn f(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::F64(x)) => *x,
        _ => 0.0,
    }
}

impl TextFormatter for PingText {
    /// Nothing here: the header is a `net.ping.event` side row that `run()` emits at
    /// start, before the first probe (review round 1, should-fix 9) — iputils' order.
    fn header(&mut self, _w: &mut TextWriter<'_>) -> io::Result<()> {
        Ok(())
    }

    fn row(&mut self, r: &RowRef, w: &mut TextWriter<'_>) -> io::Result<()> {
        // `-D`: the stamp is read when the row reaches the formatter, from the run's
        // wall clock (api-0.117). Without a clock (the trait hook's formatter) nothing
        // is stamped.
        let stamp = match (self.timestamps, &self.clock) {
            (true, Some(clock)) => Some(timestamp(clock())),
            _ => None,
        };
        if r.schema().id == EVT.id {
            // Side rows: the header, and the `-O` `no answer yet` line — which prints
            // under `-q` too (ping_common.c:351-356 checks no quiet flag; should-fix 7).
            let v = r.values();
            match v.first().and_then(Value::as_str) {
                Some("header") => write_header(w, &self.st.get()),
                Some("outstanding") => {
                    if let Some(s) = stamp {
                        write!(w, "{s}")?;
                    }
                    let seq = v.get(1).map_or(0, |v| match v {
                        Value::U64(n) => *n,
                        _ => 0,
                    });
                    writeln!(w, "no answer yet for icmp_seq={seq}")
                }
                _ => Ok(()),
            }
        } else {
            match s(r.get_named("kind")) {
                "summary" => write_summary(w, &summary_fields(r), &self.st.get()),
                "probe" if self.quiet => Ok(()),
                "probe" => {
                    let st = self.st.get();
                    write_probe(w, &probe_fields(r), &st, stamp)
                }
                _ => Ok(()),
            }
        }
    }

    /// No rows, no text: a plan that kept nothing prints nothing (NOTES.md).
    fn header_without_rows(&self) -> bool {
        false
    }
}

/// The header: `PING {host} ({addr}) {s}({s+28}) bytes of data.` for IPv4 (ping.c's
/// `ping4_run`), `PING {host} ({addr}) {s} data bytes` for IPv6 (ping6_common.c:398).
///
/// The rendering functions below take any `Write` and plain field values, not a
/// `RowRef`: the unit tests pin iputils' exact bytes without a run (and without the
/// unprivileged-ICMP socket a run needs, which some hosts refuse).
fn write_header(w: &mut dyn Write, st: &RunState) -> io::Result<()> {
    if st.v6 {
        writeln!(w, "PING {} ({}) {} data bytes", st.host, st.addr, st.size)
    } else {
        writeln!(
            w,
            "PING {} ({}) {}({}) bytes of data.",
            st.host,
            st.addr,
            st.size,
            st.size + 28
        )
    }
}

/// What a probe row carries, read off the row once.
#[derive(Clone, Debug, Default)]
struct ProbeFields {
    status: String,
    seq: u64,
    bytes: u64,
    ttl: Option<u64>,
    rtt_ns: u64,
}

fn probe_fields(r: &RowRef) -> ProbeFields {
    ProbeFields {
        status: s(r.get_named("status")).to_string(),
        seq: u(r.get_named("seq")),
        bytes: u(r.get_named("bytes")),
        ttl: match r.get_named("ttl") {
            Some(Value::U64(t)) => Some(*t),
            _ => None,
        },
        rtt_ns: nanos(r.get_named("rtt")),
    }
}

/// One reply line: `%d bytes from %s:` (ping_common.c:799), ` icmp_seq=%u`, ` ttl=%d`,
/// then the ` time=` tiers only when `timing` (ping.c:1017-1018: `datalen >= sizeof(struct
/// timeval)`), so `-s 0` replies carry no time at all. A duplicate (a second reply for a
/// seq already answered) is the same line with ` (DUP!)` after it (ping_common.c:828);
/// its own trip time is not in the row (the core `Echo` carries no timestamp), so a dup
/// line carries no `time=` tier. The `from` name is the one the header used: the pilot
/// never resolves reverse names, so a name target keeps its name here too (NOTES.md).
fn write_probe(
    w: &mut dyn Write,
    f: &ProbeFields,
    st: &RunState,
    stamp: Option<String>,
) -> io::Result<()> {
    if f.status != "ok" && f.status != "dup" {
        // A timeout prints nothing at all in iputils: the line only ever exists as a
        // row (`status = 'timeout'`, spec card §4). The `no answer yet` line is not a
        // row of this schema: it is a `net.ping.event` side row (review round 1,
        // should-fix 8), rendered by the formatter from the event.
        return Ok(());
    }
    if let Some(s) = stamp {
        write!(w, "{s}")?;
    }
    write!(w, "{} bytes from {}:", f.bytes, st.from)?;
    write!(w, " icmp_seq={}", f.seq)?;
    if let Some(t) = f.ttl {
        write!(w, " ttl={t}")?;
    }
    if st.size >= 16 && f.status != "dup" {
        write!(w, "{}", time_field(f.rtt_ns / 1000))?;
    }
    if f.status == "dup" {
        write!(w, " (DUP!)")?;
    }
    writeln!(w)
}

/// `[%lu.%06lu] ` from ns since the epoch (`print_timestamp`, ping_common.c:295 —
/// `gettimeofday`'s `tv_sec`/`tv_usec`): [`RunCtx::wall_clock`] (api-0.117) hands over
/// the same nanoseconds.
fn timestamp(ns: Timestamp) -> String {
    format!(
        "[{}.{:06}] ",
        ns.div_euclid(1_000_000_000),
        ns.rem_euclid(1_000_000_000) / 1_000
    )
}

/// The ` time=` tiers of ping_common.c:814-825, on whole microseconds.
fn time_field(triptime_us: u64) -> String {
    if triptime_us >= 100_000 - 50 {
        format!(" time={} ms", (triptime_us + 500) / 1000)
    } else if triptime_us >= 10_000 - 5 {
        format!(
            " time={}.{:01} ms",
            (triptime_us + 50) / 1000,
            ((triptime_us + 50) % 1000) / 100
        )
    } else if triptime_us >= 1000 {
        format!(
            " time={}.{:02} ms",
            (triptime_us + 5) / 1000,
            ((triptime_us + 5) % 1000) / 10
        )
    } else {
        format!(" time={}.{:03} ms", triptime_us / 1000, triptime_us % 1000)
    }
}

/// What a summary row carries, read off the row once.
#[derive(Clone, Copy, Debug, Default)]
struct SummaryFields {
    sent: u64,
    received: u64,
    loss_pct: f64,
    rtt_min_ns: u64,
    rtt_avg_ns: u64,
    rtt_max_ns: u64,
    rtt_mdev_ns: u64,
}

fn summary_fields(r: &RowRef) -> SummaryFields {
    SummaryFields {
        sent: u(r.get_named("sent")),
        received: u(r.get_named("received")),
        loss_pct: f(r.get_named("loss_pct")),
        rtt_min_ns: nanos(r.get_named("rtt_min")),
        rtt_avg_ns: nanos(r.get_named("rtt")),
        rtt_max_ns: nanos(r.get_named("rtt_max")),
        rtt_mdev_ns: nanos(r.get_named("rtt_mdev")),
    }
}

/// `finish()` (ping_common.c:874): the blank line, `--- {host} ping statistics ---`, the
/// counters, the loss with C's `%g`, `, time {ms}ms`, and the rtt line. The duplicated
/// and corrupted counts are 0 in the pilot (no dup table, no raw-socket checksum failures
/// over SOCK_DGRAM).
fn write_summary(w: &mut dyn Write, c: &SummaryFields, st: &RunState) -> io::Result<()> {
    writeln!(w)?;
    writeln!(w, "--- {} ping statistics ---", st.host)?;
    write!(w, "{} packets transmitted, {} received", c.sent, c.received)?;
    // `finish()`'s order: duplicates, corrupted, errors (ping_common.c:886-891; the
    // pilot has no checksum failures over SOCK_DGRAM).
    if st.duplicates != 0 {
        write!(w, ", +{} duplicates", st.duplicates)?;
    }
    if st.errors != 0 {
        write!(w, ", +{} errors", st.errors)?;
    }
    if c.sent != 0 {
        write!(w, ", {}% packet loss", c_g(c.loss_pct))?;
        write!(w, ", time {}ms", st.time_ms)?;
    }
    writeln!(w)?;
    // `finish()`: the rtt line (ping_common.c:904, `nreceived && timing`) carries no
    // newline of its own; the final `putchar('\n')` (ping_common.c:941) always does, so a
    // run without the rtt block ends with a blank line (the netdiff `ping-gw-down` case).
    if c.received != 0 && st.size >= 16 {
        let ms = |v: u64| format!("{}.{:03}", v / 1000, v % 1000);
        write!(
            w,
            "rtt min/avg/max/mdev = {}/{}/{}/{} ms",
            ms(c.rtt_min_ns / 1000),
            ms(c.rtt_avg_ns / 1000),
            ms(c.rtt_max_ns / 1000),
            ms(c.rtt_mdev_ns / 1000),
        )?;
    }
    writeln!(w)?;
    Ok(())
}

/// C's `%g`: six significant digits, trailing zeros and the point removed, exponent form
/// outside `[1e-4, 1e6)`.
pub fn c_g(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let av = v.abs();
    let exp = av.log10().floor() as i32;
    if !(-4..6).contains(&exp) {
        let mant = format!("{:.*e}", 5, v);
        return strip_exp(&mant);
    }
    let decimals = 5 - exp.max(0);
    let s = format!("{:.*}", decimals as usize, v);
    strip_zeros(&s)
}

fn strip_zeros(s: &str) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s.to_string()
    }
}

fn strip_exp(s: &str) -> String {
    // `{:.*e}` gives e.g. `1.23457e7`, `-1.5e-6`; C prints `e+06` style (sign and at
    // least two exponent digits) for values it keeps in exponent form.
    let (mant, expo) = s.split_once('e').unwrap_or((s, "0"));
    let mant = strip_zeros(mant);
    let e: i32 = expo.parse().unwrap_or(0);
    let sign = if e < 0 { '-' } else { '+' };
    format!("{mant}e{sign}{:02}", e.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_g_matches_the_card() {
        // 1 lost of 3: iputils casts to float and prints %g — six significant digits,
        // not seven.
        let v = ((1.0f64 * 100.0) / 3.0) as f32 as f64;
        assert_eq!(c_g(v), "33.3333");
        let v = ((2.0f64 * 100.0) / 3.0) as f32 as f64;
        assert_eq!(c_g(v), "66.6667");
        assert_eq!(c_g(100.0), "100");
        assert_eq!(c_g(0.0), "0");
        assert_eq!(c_g(50.0), "50");
        assert_eq!(c_g(12.5), "12.5");
        assert_eq!(c_g(0.0001), "0.0001");
        assert_eq!(c_g(0.00001), "1e-05");
        assert_eq!(c_g(1000000.0), "1e+06");
    }

    #[test]
    fn the_rtt_tiers_follow_iputils() {
        // >= 99950 µs: ` time=%ld ms`
        assert_eq!(time_field(99_950), " time=100 ms");
        // >= 9995 µs: one decimal
        assert_eq!(time_field(10_000), " time=10.0 ms");
        // >= 1000 µs: two decimals
        assert_eq!(time_field(1_234), " time=1.23 ms");
        // else: three decimals of µs (`time=%ld.%03ld ms`, ping_common.c:825)
        assert_eq!(time_field(500), " time=0.500 ms");
        assert_eq!(time_field(999), " time=0.999 ms");
    }

    // ---- the exact bytes, pinned without a run ----
    //
    // The rendering functions take any `Write` and plain field values, so these tests
    // pin iputils' text on every host — no socket, no host that must allow unprivileged
    // ICMP, no run.

    fn v4_state() -> RunState {
        RunState {
            host: "127.0.0.1".into(),
            addr: "127.0.0.1".into(),
            from: "127.0.0.1".into(),
            v6: false,
            size: 56,
            errors: 0,
            duplicates: 0,
            time_ms: 0,
        }
    }

    /// The v4 and v6 headers, `ping.c`'s `PING {host} ({addr}) {s}({s+28}) bytes of
    /// data.` and ping6_common.c:398's.
    #[test]
    fn the_headers_match_iputils() {
        let mut st = v4_state();
        let mut w: Vec<u8> = Vec::new();
        write_header(&mut w, &st).unwrap();
        assert_eq!(
            String::from_utf8(w).unwrap(),
            "PING 127.0.0.1 (127.0.0.1) 56(84) bytes of data.\n"
        );
        st.v6 = true;
        st.host = "ip6-localhost".into();
        st.addr = "::1".into();
        st.from = "ip6-localhost (::1)".into();
        let mut w: Vec<u8> = Vec::new();
        write_header(&mut w, &st).unwrap();
        assert_eq!(
            String::from_utf8(w).unwrap(),
            "PING ip6-localhost (::1) 56 data bytes\n"
        );
    }

    /// A reply line: `{bytes} bytes from {name}: icmp_seq={n} ttl={t}` plus the ` time=`
    /// tiers; the `-D` stamp is the formatter's business and pinned separately.
    #[test]
    fn a_reply_line_is_its_exact_bytes() {
        let st = v4_state();
        let mut f = ProbeFields {
            status: "ok".into(),
            seq: 1,
            bytes: 64,
            ttl: Some(64),
            rtt_ns: 12_000,
        };
        let mut w: Vec<u8> = Vec::new();
        write_probe(&mut w, &f, &st, None).unwrap();
        assert_eq!(
            String::from_utf8(w).unwrap(),
            "64 bytes from 127.0.0.1: icmp_seq=1 ttl=64 time=0.012 ms\n"
        );
        // `-D` prepends the `[s.us] ` stamp and nothing else changes.
        let mut w: Vec<u8> = Vec::new();
        write_probe(&mut w, &f, &st, Some(timestamp(1_700_000_000_123_456_789))).unwrap();
        let s = String::from_utf8(w).unwrap();
        assert!(
            s.starts_with("[1700000000.123456] 64 bytes from 127.0.0.1:"),
            "{s}"
        );
        // A named target keeps its name (no reverse resolution, NOTES.md).
        let mut st = st;
        st.from = "localhost (127.0.0.1)".into();
        f.ttl = None;
        f.rtt_ns = 1_234_000;
        let mut w: Vec<u8> = Vec::new();
        write_probe(&mut w, &f, &st, None).unwrap();
        assert_eq!(
            String::from_utf8(w).unwrap(),
            "64 bytes from localhost (127.0.0.1): icmp_seq=1 time=1.23 ms\n"
        );
        // `-s 0`: no `timing`, so no ` time=` at all (ping.c:1017).
        let mut st0 = st;
        st0.size = 0;
        let mut w: Vec<u8> = Vec::new();
        write_probe(&mut w, &f, &st0, None).unwrap();
        assert_eq!(
            String::from_utf8(w).unwrap(),
            "64 bytes from localhost (127.0.0.1): icmp_seq=1\n"
        );
    }

    /// `no answer yet for icmp_seq=%lu` is a `net.ping.event` side row now (review
    /// round 1, should-fix 8), rendered by the formatter's own event branch; the
    /// timeout row still prints nothing.
    #[test]
    fn the_timeout_line_is_silent() {
        let st = v4_state();
        let mut w: Vec<u8> = Vec::new();
        write_probe(
            &mut w,
            &ProbeFields {
                status: "timeout".into(),
                ..Default::default()
            },
            &st,
            None,
        )
        .unwrap();
        assert!(w.is_empty());
    }

    /// A duplicate reply: the same line with ` (DUP!)` after it, no `time=` tier (the
    /// core `Echo` carries no trip time), and the summary's `, +N duplicates`.
    #[test]
    fn the_duplicate_line_and_tier() {
        let st = v4_state();
        let mut w: Vec<u8> = Vec::new();
        write_probe(
            &mut w,
            &ProbeFields {
                status: "dup".into(),
                seq: 1,
                bytes: 64,
                ttl: Some(64),
                rtt_ns: 0,
            },
            &st,
            None,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(w).unwrap(),
            "64 bytes from 127.0.0.1: icmp_seq=1 ttl=64 (DUP!)\n"
        );
        // The summary's tier, between `received` and the errors (finish()'s order).
        let mut st = st;
        st.duplicates = 2;
        st.errors = 1;
        let mut w: Vec<u8> = Vec::new();
        write_summary(
            &mut w,
            &SummaryFields {
                sent: 3,
                received: 2,
                ..SummaryFields::default()
            },
            &st,
        )
        .unwrap();
        let s = String::from_utf8(w).unwrap();
        assert!(
            s.contains("3 packets transmitted, 2 received, +2 duplicates, +1 errors"),
            "{s}"
        );
    }

    /// The summary's exact bytes: counters, the `, time {ms}ms` tier, the rtt line, and
    /// the blank-line endings for the blocks that do not print.
    #[test]
    fn the_summary_is_its_exact_bytes() {
        let mut st = v4_state();
        st.time_ms = 2;
        let c = SummaryFields {
            sent: 3,
            received: 2,
            loss_pct: (200.0 / 3.0) as f32 as f64,
            rtt_min_ns: 1_000_000,
            rtt_avg_ns: 1_500_000,
            rtt_max_ns: 2_000_000,
            rtt_mdev_ns: 500_000,
        };
        let mut w: Vec<u8> = Vec::new();
        write_summary(&mut w, &c, &st).unwrap();
        assert_eq!(
            String::from_utf8(w).unwrap(),
            "\n--- 127.0.0.1 ping statistics ---\n3 packets transmitted, 2 received, \
             66.6667% packet loss, time 2ms\nrtt min/avg/max/mdev = 1.000/1.500/2.000/0.500 ms\n"
        );
        // A receive error counts inline (`rts->nerrors`, the `+{n} errors` tier).
        st.errors = 1;
        let mut w: Vec<u8> = Vec::new();
        write_summary(&mut w, &SummaryFields::default(), &st).unwrap();
        assert_eq!(
            String::from_utf8(w).unwrap(),
            "\n--- 127.0.0.1 ping statistics ---\n0 packets transmitted, 0 received, \
             +1 errors\n\n"
        );
        // 100 % loss keeps the counters and the loss, drops the rtt line (nreceived 0).
        st.errors = 0;
        let mut w: Vec<u8> = Vec::new();
        write_summary(
            &mut w,
            &SummaryFields {
                received: 0,
                loss_pct: 100.0,
                ..c
            },
            &st,
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(w).unwrap(),
            "\n--- 127.0.0.1 ping statistics ---\n3 packets transmitted, 0 received, \
             100% packet loss, time 2ms\n\n"
        );
    }
}
