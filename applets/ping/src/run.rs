//! `run()`: open the echo socket, resolve, run the probe loop, keep only the running
//! statistics (`bounded_memory`), and emit one row per probe plus the summary row last
//! (spec card §4). iputils 20240117 `ping/ping.c` (`ping4_run`, `main_loop`'s schedule)
//! and `ping/ping_common.c` (`pinger`, `gather_statistics`, `finish`) are the reference.

use std::collections::VecDeque;
use std::net::{IpAddr, ToSocketAddrs};
use std::time::{Duration, Instant};

use gvnix_applet_api::net::{Pinger, ping_open_error_text};
use gvnix_applet_api::prelude::*;

use crate::args::PingArgs;
use crate::schema::PING;
use crate::text::RunState;

/// `MAX_DUP_CHK` (ping.h:92): the sequence space the `-O` line and the kernel's `u16`
/// wrap in.
const MAX_DUP_CHK: u64 = 0x10000;
/// glibc's `EAI_ADDRFAMILY` text (`gai_strerror`), for a name that resolves to no
/// address of the family `-4`/`-6` asks for (ping.c:666).
const EAI_ADDRFAMILY: &str = "Address family for hostname not supported";
/// glibc's `EAI_NONAME` text (`gai_strerror`), for a name that does not resolve: the
/// test-hook resolver's answer for every name it is not given (job 350).
const EAI_NONAME: &str = "Name or service not known";
/// glibc's `EAI_AGAIN` text (`gai_strerror`), for a resolver that fails temporarily:
/// the fake resolver's `name=again` answer, the one failure a real resolver cannot be
/// asked for on demand (job 350).
const EAI_AGAIN: &str = "Temporary failure in name resolution";
/// `MIN_USER_INTERVAL_MS` (ping.h:67): the slowest interval a non-root user may ask
/// for. gvnix is always unprivileged, so the guard of `setup()` (ping_common.c:488-490)
/// always applies; `str_interval(2)` is `0.002` (ping_common.c:970).
const MIN_USER_INTERVAL_MS: u32 = 2;
const FLOOD_GUARD_MSG: &str =
    "cannot flood, minimal interval for user must be >= 2 ms, use -i 0.002 (or higher)";

/// EMSGSIZE (Linux/Android: 90), which the core's [`Pinger::send`] returns for a
/// payload larger than an IP datagram holds (65507 v4, 65527 v6) — before it allocates
/// (api-0.117, review round 1 item 15).
const EMSGSIZE: i32 = 90;

/// A probe awaiting its reply: when it went out and its 1-based label.
#[derive(Clone, Copy)]
struct Flight {
    sent_at: Instant,
    label: u64,
}

/// The in-flight table: `bounded_memory` made real (review round 1, blocker 3). The old
/// `VecDeque` only shrank on a reply or at the end, so a host that never answers grew it
/// forever. Now the slots are indexed by the wire seq — `seq % MAX_DUP_CHK`, the same
/// index iputils' `rcvd_tbl` uses (ping.h:267-281) — so the reply lookup and the `-O`
/// check are O(1), and the table holds at most `MAX_DUP_CHK` entries: a probe the
/// sequence space has wrapped past can never be outstanding, and when a 65537th would
/// arrive the oldest is expired as a lost probe (its label comes back for a timeout
/// row). The FIFO of live seqs evicts lazily: a replied seq stays in the queue until
/// the front scan drops it.
struct Flights {
    slots: Vec<Option<Flight>>,
    order: VecDeque<u16>,
    /// The live probes: `slots` holds exactly this many, `order` may hold dead seqs
    /// (replied probes are dropped lazily when the front scan reaches them).
    live: usize,
}

impl Flights {
    fn new() -> Flights {
        Flights {
            slots: vec![None; MAX_DUP_CHK as usize],
            order: VecDeque::new(),
            live: 0,
        }
    }
    /// Record a probe just sent. When the table is full, the oldest live probe is
    /// expired first and its label returned (a lost probe: the caller emits its timeout
    /// row).
    fn insert(&mut self, seq: u16, sent_at: Instant, label: u64) -> Option<u64> {
        let mut evicted = None;
        if self.live as u64 >= MAX_DUP_CHK {
            // Drop dead seqs off the front until a live one is found, then expire it.
            while let Some(&old) = self.order.front() {
                match self.slots[old as usize].take() {
                    Some(f) => {
                        self.order.pop_front();
                        self.live -= 1;
                        evicted = Some(f.label);
                        break;
                    }
                    None => {
                        self.order.pop_front();
                    }
                }
            }
        }
        self.slots[seq as usize] = Some(Flight { sent_at, label });
        self.order.push_back(seq);
        self.live += 1;
        evicted
    }
    /// Take the probe carried by a reply (O(1): the seq is the slot).
    fn take(&mut self, seq: u16) -> Option<Flight> {
        let f = self.slots[seq as usize].take();
        if f.is_some() {
            self.live -= 1;
        }
        f
    }
    /// Whether the probe with this label is still awaiting its reply (the `-O` check):
    /// its slot, if any, is its own — two live probes never share a seq under the cap.
    fn outstanding(&self, label: u64) -> bool {
        self.slots[(label as u16) as usize].is_some()
    }
    /// Every live label whose `-W` wait has expired (`sent_at + wait <= now`),
    /// oldest first; the table keeps the rest. The probe's wait is its own budget:
    /// once it is spent the probe is a timeout row, whether or not the run continues
    /// (review round 1, should-fix 9: a run without `-c` shows its progress).
    fn expire(&mut self, wait: Duration, now: Instant) -> Vec<u64> {
        let mut out = Vec::new();
        let mut kept: VecDeque<u16> = VecDeque::with_capacity(self.order.len());
        for &seq in &self.order {
            match &self.slots[seq as usize] {
                Some(f) if f.sent_at + wait <= now => {
                    if let Some(f) = self.slots[seq as usize].take() {
                        out.push(f.label);
                        self.live -= 1;
                    }
                }
                Some(_) => kept.push_back(seq),
                None => {} // a replied seq, dropped lazily
            }
        }
        self.order = kept;
        out
    }
    /// Every live label, oldest first, and an empty table.
    fn drain(&mut self) -> Vec<u64> {
        let mut out = Vec::with_capacity(self.live);
        for &seq in &self.order {
            if let Some(f) = self.slots[seq as usize].take() {
                out.push(f.label);
            }
        }
        self.order.clear();
        self.live = 0;
        out
    }
}

/// The seen-seq bitmap, `rts->rcvd_tbl` (ping.h:111, `MAX_DUP_CHK` bits): which seqs
/// have been answered, so a second reply for one is a duplicate (NOTES.md 5, review
/// round 1 item 10). Bounded: 8 KiB, the same bitmap iputils keeps.
struct SeenSeqs([u64; (MAX_DUP_CHK / 64) as usize]);

impl SeenSeqs {
    fn new() -> SeenSeqs {
        SeenSeqs([0; (MAX_DUP_CHK / 64) as usize])
    }
    fn set(&mut self, seq: u16) {
        let bit = seq as usize;
        self.0[bit / 64] |= 1 << (bit % 64);
    }
    fn test(&self, seq: u16) -> bool {
        let bit = seq as usize;
        self.0[bit / 64] & (1 << (bit % 64)) != 0
    }
}

/// The running statistics (`bounded_memory`: nothing else is kept). `tsum`/`tsum2` are
/// in µs, as iputils' `double tsum, tsum2` are. `ndup` counts the duplicate replies:
/// iputils' `rts->nrepeats` (they are not `nreceived`, and the summary carries them as
/// `, +N duplicates` — ping_common.c:886-887).
#[derive(Default)]
struct Stats {
    sent: u64,
    received: u64,
    errors: u64,
    ndup: u64,
    tsum: f64,
    tsum2: f64,
    tmin: i64,
    tmax: i64,
}

impl Stats {
    fn new() -> Stats {
        Stats {
            tmin: i64::MAX,
            tmax: i64::MIN,
            ..Stats::default()
        }
    }
    fn add(&mut self, rtt_us: i64) {
        if rtt_us < self.tmin {
            self.tmin = rtt_us;
        }
        if rtt_us > self.tmax {
            self.tmax = rtt_us;
        }
        self.tsum += rtt_us as f64;
        self.tsum2 += (rtt_us as f64) * (rtt_us as f64);
    }
}

pub fn run(a: &PingArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help` (gvnix's page, G11): print it and exit 0 — no socket, no clock, no rows.
    if a.help {
        let _ = io.out().bytes(crate::args::help_text().as_bytes());
        return Ok(Status::OK);
    }
    // GNU's garbage-tail warnings print while it reads the options (ping.c:237-238),
    // before any output; `parse()` stays pure, so they ride in `PingArgs::warnings`.
    for w in &a.warnings {
        let _ = io.err().bytes(format!("ping: {w}\n").as_bytes());
    }
    // GNU resolves the last operand first — it is the target (`ping.c:576`'s
    // `target = argv[argc - 1]`, resolved by `main`'s `getaddrinfo`, ping.c:656) — then
    // the source-route hops, left to right (`ping4_run`'s loop, ping.c:785). The pilot
    // pings the last operand whatever the hops are (source routing is out of scope), but
    // an operand that does not resolve stops the run before any output:
    // `ping: {host}: {gai text}`, exit 2 (spec card §6).
    let Some((last_op, hops)) = a.operands.split_last() else {
        // `parse()` refuses an empty operand list (`ping-no-host`), so a run never sees
        // one; the lint forbids `.expect()` outside tests, and with no host there is
        // nothing to ping: the usage error's exit 1.
        return Ok(Status::code(1));
    };
    let host = last_op.to_string_lossy().into_owned(); // lint: allow(lossy) the header and the resolver message show the host as typed; the core's text is UTF-8

    // The echo socket (`RunCtx::pinger`, api-0.113) opens before the resolver runs —
    // GNU's order: `main` creates the sockets (ping.c:601-606) before its `getaddrinfo`
    // (ping.c:656). On a host that refuses unprivileged ICMP the open fails here, before
    // any resolver query, and that is also where GNU stops: a failed requisite socket
    // exits 2 (`socktype: …` + `socket: …`, ping.c:191-196) — sock4 is requisite under
    // `-4` (ping.c:601), sock6 when sock4 failed (ping.c:606), so on a refusing host
    // GNU's first open already ends the run. Resolving first would instead spend glibc's
    // whole retry budget on the name — 5 s per attempt against an unreachable
    // nameserver — before reaching the same exit; that is what hung CI's `fuzz_args`
    // target (PR.md "Deep stage round 1").
    //
    // The family: `-6` opens v6 first, everything else opens v4 first. GNU creates sock4
    // unless `-6` and sock6 unless `-4` (ping.c:601, :606) and keeps both open from the
    // start; the pilot opens the second family only once the resolved address needs it
    // (below).
    //
    // The test hook (spec card §8: "Goldens cannot ping — the golden runner has no
    // network namespace"): `GVNIX_TEST_PING=answer|silent|dup|lossy` in the stage env
    // makes `RunCtx::pinger` return the core's fake ([`Pinger::fake`], api-0.117 — the
    // fake lives in the core, not in this applet), so the row/SQL/route wiring the
    // structured goldens test runs on every host, including the ones that refuse
    // unprivileged ICMP (`ping_group_range` `1 0` on the dev host and in CI). What the real
    // socket prints is netdiff's job (G5), which runs in a namespace that allows it.
    // `fake` stays only to skip the routing pre-check below: there is no socket to
    // pre-connect.
    let fake = ctx.env("GVNIX_TEST_PING").is_some();
    let primary_v6 = a.v6;
    // An open failure prints the core's text — it names `net.ipv4.ping_group_range`
    // for the unprivileged case — and exits 2, with no header (spec card §6). Under
    // `GVNIX_TEST_PING` the open is the fake and never fails.
    let mut pinger = match ctx.pinger(primary_v6, a.ttl) {
        Ok(p) => p,
        Err(e) => {
            let _ = io
                .err()
                .bytes(format!("ping: {}\n", ping_open_error_text(&e)).as_bytes());
            return Ok(Status::code(2));
        }
    };

    let to = match resolve(&host, a.v4, a.v6, Some(ctx)) {
        Ok(addr) => addr,
        Err(msg) => {
            let _ = io.err().bytes(format!("ping: {host}: {msg}\n").as_bytes());
            return Ok(Status::code(2));
        }
    };
    for hop in hops {
        let h = hop.to_string_lossy().into_owned(); // lint: allow(lossy) the resolver message shows the hop as typed; the core's text is UTF-8
        if let Err(msg) = resolve(&h, a.v4, a.v6, Some(ctx)) {
            let _ = io.err().bytes(format!("ping: {h}: {msg}\n").as_bytes());
            return Ok(Status::code(2));
        }
    }

    // The resolved family's socket, when it is not the one opened first: `-4` and the
    // default start on v4, so a name that resolves to v6 needs the other family. GNU
    // had both open from the start (ping.c:601-606) and, when one family's socket was
    // refused, limited the resolved family to the surviving one (ping.c:618-624): a name
    // with no record of the surviving family exits 2 with `EAI_ADDRFAMILY`
    // (ping.c:672), a name with one pings through it. The pilot's open failing here is
    // the same exit 2 with the core's text (NOTES.md deviation 5).
    if !fake && to.is_ipv6() != primary_v6 {
        match ctx.pinger(!primary_v6, a.ttl) {
            Ok(p) => pinger = p,
            Err(e) => {
                let _ = io
                    .err()
                    .bytes(format!("ping: {}\n", ping_open_error_text(&e)).as_bytes());
                return Ok(Status::code(2));
            }
        }
    }

    // `ping4_run`'s `connect(probe_fd, ...)` (ping.c:837): a route that refuses
    // the address fails here, before the header, with `ping: connect: {errno
    // text}`, exit 2 (the blackhole 203.0.113.0/24 case, spec card §7). The
    // pilot's socket is unconnected (SOCK_DGRAM), so the same routing decision
    // is checked on a UDP socket: the kernel answers a blackholed route with
    // EINVAL there too. Under `GVNIX_TEST_PING` there is no socket, so no route.
    if !fake && let Err(e) = preconnect(to) {
        let msg = if e.kind() == std::io::ErrorKind::PermissionDenied {
            // ping.c:838's EACCES branch.
            "Do you want to ping broadcast? Then -b. If not, check your local firewall rules"
                .to_string()
        } else {
            format!("connect: {}", error_text(&e))
        };
        let _ = io.err().bytes(format!("ping: {msg}\n").as_bytes());
        return Ok(Status::code(2));
    }

    // The text formatter with this run's wall clock for `-D` (api-0.117,
    // `RunCtx::wall_clock`): the trait hook `text_formatter` has no `RunCtx`, and a
    // formatter must be `'static`, so the clock rides on a fork of the context
    // (`RunCtx::fork` copies the environment and the pinned instant — all
    // `wall_clock` reads). The formatter the runner configured (`lib.rs`, clock-less)
    // is replaced here, before any row flows.
    let clock_ctx = ctx.fork("ping");
    io.configure_output(
        crate::schema::schema(),
        Some(Box::new(crate::text::PingText::with_clock(
            a,
            Box::new(move || clock_ctx.wall_clock()),
        ))),
    );

    drive(a, ctx, io, &host, to, &pinger)
}

/// Everything after the echo socket is open: the state, the send schedule, the receive
/// loop, the drained timeouts, the summary and the exit code. Split out of `run()` so
/// the unit tests drive it with the core's fake [`Pinger`] (`Pinger::fake`, answering
/// per `GVNIX_TEST_PING`'s modes): on a host that refuses unprivileged ICMP `run()`
/// stops at the socket, and this is the whole logic that stays covered there.
fn drive(
    a: &PingArgs,
    ctx: &RunCtx,
    io: &mut StageIo,
    host: &str,
    to: IpAddr,
    src: &Pinger,
) -> Result<Status, RunError> {
    let host = host.to_string();
    // The state the formatter renders the header and the summary from, complete before
    // the first row reaches it (ss's order, api-0.100).
    let addr = to.to_string();
    let from = if host == addr {
        addr.clone()
    } else {
        format!("{host} ({addr})")
    };
    let v6 = to.is_ipv6();
    a.state.set(RunState {
        host: host.clone(),
        addr: addr.clone(),
        from: from.clone(),
        v6,
        size: a.size,
        errors: 0,
        duplicates: 0,
        time_ms: 0,
    });

    let t0 = ctx.monotonic();
    let mut rows = Rows {
        io,
        host: &host,
        addr: &addr,
    };
    // The header, at start (review round 1, should-fix 9): iputils prints
    // `PING {host} ({addr}) …` before the first probe (`ping.c:1026`), not when the
    // first row reaches the formatter — and before `setup()`'s flood check (`:1028`),
    // which is why the guard below sits after the header. It is a side row — structure,
    // not data: `--sql` and `--select` never see it, and the text formatter renders it.
    if !rows.event("header", None) {
        return Ok(Status::OK);
    }
    // The flood guard (`setup()`, ping_common.c:488-490): a non-root user may not ask
    // for an interval under `MIN_USER_INTERVAL_MS` — and gvnix is always unprivileged, so
    // the guard always applies. Exit 2, exactly iputils' text (`str_interval(2)` =
    // `0.002`). `-f`/`-A` (the other modes with the `ipg/ewma` line) are out of scope
    // (card §3), so no pacing line is printed (NOTES.md).
    if a.interval_ms < MIN_USER_INTERVAL_MS {
        let _ = io
            .err()
            .bytes(format!("ping: {FLOOD_GUARD_MSG}\n").as_bytes());
        return Ok(Status::code(2));
    }
    let interval = Duration::from_millis(u64::from(a.interval_ms));
    let linger = Duration::from_millis(u64::from(a.linger_ms));
    // `-w 0` means no deadline in iputils: `if (rts->deadline)` guards every use, and
    // 0 is falsy (ping_common.c:552, :592, :938). `-w 0` here stopped the run at once;
    // it is unset now (review round 1, should-fix 5).
    let deadline_secs = a.deadline_secs.filter(|&s| s > 0);
    let deadline = deadline_secs.map(|s| t0 + Duration::from_secs(u64::from(s)));

    // The probes awaiting their reply, capped at the sequence space (blocker 3).
    let mut inflight = Flights::new();
    // Which seqs have been answered: the second reply for one is a duplicate (item 10).
    let mut seen = SeenSeqs::new();
    let mut st = Stats::new();
    let mut next_send = t0;
    let mut last_sent: Option<Instant> = None;
    // iputils' `-W` timer (`__schedule_exit`, ping_common.c:257, armed through the
    // `schedule_exit` gate of ping.h:337): once the last probe is out and there is no
    // `-w`, it waits `lingertime` when no reply has come, else `max(2*tmax, interval)`.
    let mut quiet_deadline: Option<Instant> = None;

    loop {
        if ctx.cancelled() {
            break;
        }
        let now = ctx.monotonic();
        if deadline.is_some_and(|d| now >= d) || quiet_deadline.is_some_and(|d| now >= d) {
            break;
        }
        // Send every probe the schedule is due for (`pinger()`'s token pace, one probe
        // per `interval`, the first at once). The send gate (`pace`, ping_common.c:320):
        // `-c` caps transmission only while no `-w` deadline is set — with a deadline,
        // probes keep going on schedule until it expires (spec card §7.4: `-c 3 -i 0.2
        // -w 1` sent 5 probes).
        while now >= next_send && (a.count.is_none_or(|c| st.sent < c) || deadline_secs.is_some()) {
            // `-O` (ping_common.c:351): the most recent probe unanswered when the next
            // one goes out. The `no answer yet` line is a side row (should-fix 8: a
            // second `net.ping` row for the same seq would double the probe in SQL) and
            // it prints under `-q` too (ping_common.c:351-356 checks no quiet flag;
            // should-fix 7).
            if a.outstanding
                && st.sent > 0
                && inflight.outstanding(st.sent)
                && !rows.event("outstanding", Some(st.sent % MAX_DUP_CHK))
            {
                return Ok(Status::OK);
            }
            let label = st.sent + 1;
            let seq = label as u16;
            match src.send(to, seq, a.size) {
                Ok(()) => {
                    let at = ctx.monotonic();
                    // A 65537th outstanding probe expires the oldest as a lost probe.
                    if let Some(evicted) = inflight.insert(seq, at, label)
                        && !rows.probe(evicted % MAX_DUP_CHK, "timeout", None, None, None)
                    {
                        return Ok(Status::OK);
                    }
                    last_sent = Some(at);
                }
                // A sendto failure. Measured against iputils 20240117 for `-s 70000`
                // (review round 1, item 15): the EMSGSIZE the core raises for a payload
                // no datagram holds is swallowed — no `local error` line, no errors
                // tier — and the probe counts as transmitted and unanswered. Any other
                // failure keeps the pilot's count (NOTES.md 6).
                Err(e) => {
                    if e.raw_os_error() != Some(EMSGSIZE) {
                        st.errors += 1;
                    }
                    let at = ctx.monotonic();
                    // Counted as transmitted, so it awaits its reply like every other
                    // probe — and drains as a timeout row when none comes.
                    if let Some(evicted) = inflight.insert(seq, at, label)
                        && !rows.probe(evicted % MAX_DUP_CHK, "timeout", None, None, None)
                    {
                        return Ok(Status::OK);
                    }
                    last_sent = Some(at);
                }
            }
            st.sent = label;
            next_send += interval;
        }
        // `main_loop`'s exit check: `npackets && nreceived + nerrors >= npackets`.
        if let Some(c) = a.count
            && st.received + st.errors >= c
        {
            break;
        }
        // A probe whose `-W` wait has expired is a timeout row now, not only at the end
        // (should-fix 9): a run without `-c` shows its losses as they happen.
        let now = ctx.monotonic();
        for label in inflight.expire(linger, now) {
            if !rows.probe(label % MAX_DUP_CHK, "timeout", None, None, None) {
                return Ok(Status::OK);
            }
        }
        // Arm the `-W` timer when the last probe is out and there is no `-w`
        // (ping.h:337's gate: `npackets && ntransmitted >= npackets && !deadline`).
        if quiet_deadline.is_none() && deadline.is_none() && a.count.is_some_and(|c| st.sent >= c) {
            let wait = if st.received > 0 {
                let tmax = Duration::from_nanos(st.tmax.max(0) as u64 * 1000);
                std::cmp::max(tmax * 2, interval)
            } else {
                linger
            };
            quiet_deadline = Some(ctx.monotonic() + wait);
        }
        // Wait for replies until the next probe or the stop. `next_send` bounds the
        // wait only while probes are still going out: once `-c`'s count is reached
        // (with no `-w`) it stops advancing, and leaving it in the horizon makes every
        // `recv` return at once — the busy spin of review round 1, should-fix 4
        // (measured ~7M `recv` calls/s for `-c 1 -i 0.2 -W 1`). The quiet deadline is
        // the stop then.
        let sending = a.count.is_none_or(|c| st.sent < c) || deadline_secs.is_some();
        let mut horizon = match (deadline, quiet_deadline) {
            (Some(d), Some(q)) => d.min(q),
            (Some(d), None) => d,
            (None, Some(q)) => q,
            (None, None) => next_send,
        };
        if sending {
            horizon = horizon.min(next_send);
        }
        let wait = horizon.saturating_duration_since(ctx.monotonic());
        match src.recv(ctx.monotonic() + wait) {
            Ok(Some(echo)) => {
                // The probe carrying this seq (the slot is the seq: O(1), blocker 3).
                let Some(Flight { sent_at, .. }) = inflight.take(echo.seq) else {
                    // No probe awaiting it: either a duplicate — iputils counts it
                    // through `rcvd_tbl` and prints the line with ` (DUP!)`
                    // (gather_statistics, ping_common.c:776-782, :828; the summary
                    // carries `, +N duplicates`, :886) — or a reply to nothing this
                    // run sent, which over SOCK_DGRAM the kernel does not deliver.
                    if seen.test(echo.seq) {
                        st.ndup += 1;
                        // The reply's own trip time is not recoverable here: the core
                        // `Echo` carries no timestamp (iputils reads it from the raw
                        // packet), so the line has no `time=` tier and the stats keep
                        // the first reply's (NOTES.md 5).
                        if !rows.probe(
                            u64::from(echo.seq),
                            "dup",
                            Some(echo.bytes as u64),
                            echo.ttl.map(u64::from),
                            None,
                        ) {
                            return Ok(Status::OK);
                        }
                    }
                    continue;
                };
                seen.set(echo.seq);
                let rtt_us = sent_at.elapsed().as_micros() as i64;
                st.received += 1;
                st.add(rtt_us);
                if !rows.probe(
                    u64::from(echo.seq),
                    "ok",
                    Some(echo.bytes as u64),
                    echo.ttl.map(u64::from),
                    Some(rtt_us * 1000),
                ) {
                    return Ok(Status::OK);
                }
            }
            Ok(None) => {}
            Err(_) => {
                // `recvmsg` failing: iputils prints `recvmsg: {errno}` and breaks out of
                // the receive loop; the pilot counts one error and keeps the loop.
                st.errors += 1;
            }
        }
    }

    // Whatever is still in flight at the stop is a timeout (the rows the `-O` lines
    // promised); iputils prints nothing for them, the schema carries them (§4).
    for label in inflight.drain() {
        if !rows.probe(label % MAX_DUP_CHK, "timeout", None, None, None) {
            return Ok(Status::OK);
        }
    }

    // The summary row, last (§4). `finish()`'s `, time {ms}ms` is the wall time from
    // the first probe to the last (`rts->cur_time - rts->start_time`, rounded).
    let time_ms = last_sent
        .map(|t| t.duration_since(t0).as_nanos() as u64)
        .map(|ns| (ns + 500_000) / 1_000_000)
        .unwrap_or(0);
    a.state.set(RunState {
        errors: st.errors,
        duplicates: st.ndup,
        time_ms,
        ..a.state.get()
    });
    emit_summary(io, &st, &host, a, time_ms);

    // `finish()`'s return (ping_common.c:939): `!nreceived || (deadline && nreceived <
    // npackets)` — 0 when at least one reply came (and, with `-w -c`, all came), 1
    // otherwise. `^C` lands here too: iputils exits 0 or 1 after it, never 130 (card
    // §7 pitfall 8).
    let code = if st.received == 0
        || (deadline_secs.is_some() && a.count.is_some_and(|c| st.received < c))
    {
        1
    } else {
        0
    };
    Ok(Status::code(code))
}

/// One probe row: the running table's reply to a probe, carrying the host and address
/// every probe row names. `probe()` returns `false` when the stream stopped the run
/// (`Flow::Stop`). The `-O` line and the header are not rows of this schema (they are
/// `net.ping.event` side rows, [`emit_event`]).
struct Rows<'a> {
    io: &'a mut StageIo,
    host: &'a str,
    addr: &'a str,
}

impl Rows<'_> {
    /// A `net.ping.event@1` side row: text-only structure — the header at start, the
    /// `-O` `no answer yet` line at the next send. `--sql`/`--select` never see side
    /// rows; the text formatter renders them. `false` when the stream stopped the run.
    fn event(&mut self, event: &str, seq: Option<u64>) -> bool {
        let vals = vec![Value::from(event), seq.map_or(Value::Null, Value::U64)];
        let flow = self.io.out().side_row(&crate::schema::event_schema(), vals);
        // iputils flushes stdout after every line it prints for progress
        // (`fflush(stdout)`, ping_common.c:355); a batched stream shows no progress.
        let _ = self.io.out().flush();
        flow != Flow::Stop
    }

    fn probe(
        &mut self,
        seq: u64,
        status: &str,
        bytes: Option<u64>,
        ttl: Option<u64>,
        rtt_ns: Option<i64>,
    ) -> bool {
        let u = |v: Option<u64>| v.map_or(Value::Null, Value::U64);
        let mut row = self.io.out().row();
        row = row
            .set(PING::KIND, "probe")
            .set(PING::SEQ, seq)
            .set(PING::HOST, self.host)
            .set(PING::ADDR, self.addr)
            .set(PING::BYTES, u(bytes))
            .set(PING::TTL, u(ttl))
            .set(PING::RTT, rtt_ns.map_or(Value::Null, Value::Dur))
            .set(PING::STATUS, status)
            .set(PING::SENT, Value::Null)
            .set(PING::RECEIVED, Value::Null)
            .set(PING::LOSS_PCT, Value::Null)
            .set(PING::RTT_MIN, Value::Null)
            .set(PING::RTT_MAX, Value::Null)
            .set(PING::RTT_MDEV, Value::Null);
        let flow = row.emit();
        let _ = self.io.out().flush();
        flow != Flow::Stop
    }
}

/// The summary row: `finish()`'s numbers as fields (§4).
fn emit_summary(io: &mut StageIo, st: &Stats, host: &str, a: &PingArgs, time_ms: u64) {
    let received = st.received;
    // `finish()`: `%g%% packet loss` with iputils' `(float)` cast — six significant
    // digits, not the f64's seventeen.
    let loss = if st.sent == 0 {
        0.0
    } else {
        f64::from((((st.sent - received) as f64 * 100.0) / st.sent as f64) as f32)
    };
    let status = if st.sent == received { "ok" } else { "loss" };
    // `finish()`'s rtt block, only when replies came and `timing` (datalen >= 16, so
    // `-s 0` has none).
    let stats = if received > 0 && a.size >= 16 {
        rtt_stats(st)
    } else {
        None
    };
    let (avg, min, max, mdev) = match stats {
        Some((avg, min, max, mdev)) => (
            Some(avg * 1000),
            Some(min * 1000),
            Some(max * 1000),
            Some(mdev * 1000),
        ),
        None => (None, None, None, None),
    };
    let ns = |v: Option<i64>| v.map_or(Value::Null, Value::Dur);
    let mut row = io.out().row();
    row = row
        .set(PING::KIND, "summary")
        .set(PING::SEQ, Value::Null)
        .set(PING::HOST, host)
        .set(PING::ADDR, Value::Null)
        .set(PING::BYTES, Value::Null)
        .set(PING::TTL, Value::Null)
        .set(PING::RTT, ns(avg))
        .set(PING::STATUS, status)
        .set(PING::SENT, st.sent)
        .set(PING::RECEIVED, received)
        .set(PING::LOSS_PCT, loss)
        .set(PING::RTT_MIN, ns(min))
        .set(PING::RTT_MAX, ns(max))
        .set(PING::RTT_MDEV, ns(mdev));
    let _ = time_ms;
    let _ = row.emit();
}

/// The family the name resolves to, filtered by `-4`/`-6`: the first address of the
/// family asked for, or the glibc error text (`gai_strerror`) the run prints. With a
/// `ctx`, the name goes through [`fake_resolve`] instead of the host's resolver under
/// `GVNIX_TEST_PING` (job 350), so a unit test never depends on the network or on the
/// host's DNS.
fn resolve(host: &str, v4: bool, v6: bool, ctx: Option<&RunCtx>) -> Result<IpAddr, String> {
    let addrs = match ctx {
        Some(ctx) if ctx.env("GVNIX_TEST_PING").is_some() => {
            let table = ctx
                .env("GVNIX_TEST_RESOLVE")
                .map(|v| v.to_string_lossy().into_owned()); // lint: allow(lossy) the test-hook value is shown as typed
            fake_resolve(host, table.as_deref())?
        }
        _ => match (host, 0u16).to_socket_addrs() {
            Ok(it) => it.map(|a| a.ip()).collect::<Vec<_>>(),
            Err(e) => return Err(gai_text(&e)),
        },
    };
    let want = |a: IpAddr| (!v4 || a.is_ipv4()) && (!v6 || a.is_ipv6());
    addrs
        .into_iter()
        .find(|a| want(*a))
        .ok_or_else(|| EAI_ADDRFAMILY.to_string())
}

/// The resolver half of the test hook (job 350) — the counterpart of the core's fake
/// socket ([`Pinger::fake`], api-0.117), which is what lets a test reach `resolve()`
/// with no socket at all. Under `GVNIX_TEST_PING` a name must never reach the host's
/// resolver: on 2026-12-10 the hub's CI got `EAI_AGAIN` ("Temporary failure in name
/// resolution") for `999.999.999.999` where the test expected `EAI_NONAME`, and a
/// retry passed on DNS luck. The rules are curl's `GVNIX_TEST_RESOLVE` hook
/// (api-0.118), with the glibc words ping prints as the errors:
///
/// - a literal address resolves to itself;
/// - `GVNIX_TEST_RESOLVE=name=addr[,addr…]` answers that name with those addresses;
///   the answer `again` is glibc's `EAI_AGAIN` text, the failure a real resolver
///   cannot be made to produce on demand;
/// - any other name is glibc's `EAI_NONAME` text.
fn fake_resolve(host: &str, table: Option<&str>) -> Result<Vec<IpAddr>, String> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![ip]);
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Some(table) = table {
        for entry in table.split(';') {
            let Some((name, addrs)) = entry.split_once('=') else {
                continue;
            };
            if name.trim().eq_ignore_ascii_case(bare) {
                let mut out = Vec::new();
                for a in addrs.split(',') {
                    let a = a.trim();
                    if a.eq_ignore_ascii_case("again") {
                        return Err(EAI_AGAIN.to_string());
                    }
                    match a.parse::<IpAddr>() {
                        Ok(ip) => out.push(ip),
                        Err(_) => return Err(format!("GVNIX_TEST_RESOLVE: bad address {a:?}")),
                    }
                }
                return Ok(out);
            }
        }
    }
    Err(EAI_NONAME.to_string())
}

/// std's resolver error minus its prefix: `failed to lookup address information: Name
/// or service not known` → glibc's `gai_strerror` text, which is what iputils prints.
/// The text comes from the core's `error_text` (2026-12-10): on Linux it words std's
/// resolver errors with glibc's `gai_strerror` on every libc, so the arm64 image (a musl
/// build, "Name does not resolve") prints what iputils prints.
fn gai_text(e: &std::io::Error) -> String {
    let s = error_text(e);
    const P: &str = "failed to lookup address information: ";
    s.strip_prefix(P).unwrap_or(&s).to_string()
}

/// `finish()`'s rtt quartet (ping_common.c:904-930), in whole microseconds:
/// `avg = tsum/total` (truncated), `tmvar = (tsum2 - (tsum*tsum)/total) / total` while
/// `tsum < INT_MAX` — the clumsy order that avoids integer rounding for small pings —
/// else `tsum2/total - tmavg²`, and `mdev = llsqrt(tmvar)` (floor of the root). The
/// variance divides by `total` once: `(tsum2 - tsum²/total) / total`, not
/// `tsum2 - tsum²/total²` (review round 1, blocker 1: three 100 µs replies gave mdev
/// 0.141 ms under the misparenthesized form, iputils prints 0.000).
fn rtt_stats(st: &Stats) -> Option<(i64, i64, i64, i64)> {
    let received = st.received;
    if received == 0 {
        return None;
    }
    let total = received as f64;
    let tmavg = (st.tsum / total) as i64;
    let tmvar = if st.tsum < i64::from(i32::MAX) as f64 {
        ((st.tsum2 - (st.tsum * st.tsum) / total) / total) as i64
    } else {
        (st.tsum2 / total - (tmavg as f64) * (tmavg as f64)) as i64
    };
    let tmdev = (tmvar.max(0) as f64).sqrt() as i64;
    Some((tmavg, st.tmin, st.tmax, tmdev))
}

/// The routing check of `ping4_run`'s `connect(probe_fd, ...)`, on a UDP socket (the
/// kernel's route lookup is the same; a blackholed route answers EINVAL either way).
fn preconnect(to: IpAddr) -> std::io::Result<()> {
    let s = if to.is_ipv4() {
        std::net::UdpSocket::bind("0.0.0.0:0")?
    } else {
        std::net::UdpSocket::bind("[::]:0")?
    };
    // iputils connects to port 1025 (ping.c:834); the port never changes the route.
    s.connect((to, 1025))?;
    Ok(())
}

/// glibc's `strerror` text for an errno, as `error(2, errno, ...)` prints it.
fn error_text(e: &std::io::Error) -> String {
    gvnix_applet_api::error_text(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::net::PingFake;

    /// Whether an ICMP socket opens here: the unprivileged one (`ping_group_range` must
    /// include this process's group), or a raw one with `CAP_NET_RAW` (api-0.138: root).
    /// NOTES.md's deviation 3 already names the same dependency for the structured goldens;
    /// where neither opens (the dev host's `1 0`, a user) the loopback cases skip rather than fail.
    fn loopback_icmp_allowed() -> bool {
        gvnix_applet_api::net::Pinger::open(false, None).is_ok()
    }

    /// The whole applet in-process: header, reply lines, summary, exit 0. The reply text
    /// is exactly what iputils prints (netdiff proves it on the fixture network).
    #[test]
    fn the_loopback_run() {
        if !loopback_icmp_allowed() {
            return;
        }
        let out = gvnix_applet_api::testing::run::<crate::Ping>(
            &["-c", "2", "-i", "0.05", "127.0.0.1"],
            b"",
        );
        let text = String::from_utf8(out.stdout).expect("utf-8");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            text.contains("PING 127.0.0.1 (127.0.0.1) 56(84) bytes of data."),
            "{text}"
        );
        assert_eq!(
            text.matches("64 bytes from 127.0.0.1: icmp_seq=").count(),
            2,
            "{text}"
        );
        assert!(text.contains("ttl=64 time="), "{text}");
        assert!(text.contains("--- 127.0.0.1 ping statistics ---"), "{text}");
        assert!(
            text.contains("2 packets transmitted, 2 received, 0% packet loss"),
            "{text}"
        );
        assert!(text.contains("rtt min/avg/max/mdev = "), "{text}");
    }

    /// `-s 0` turns timing off (`rts->timing`, ping.c:1017): no `time=` on the reply
    /// lines, no rtt quartet in the summary.
    #[test]
    fn size_zero_turns_timing_off() {
        if !loopback_icmp_allowed() {
            return;
        }
        let out = gvnix_applet_api::testing::run::<crate::Ping>(
            &["-c", "1", "-i", "0.05", "-s", "0", "127.0.0.1"],
            b"",
        );
        let text = String::from_utf8(out.stdout).expect("utf-8");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!text.contains("time="), "{text}");
        assert!(!text.contains("rtt min/avg/max/mdev"), "{text}");
        assert!(text.contains("1 packets transmitted, 1 received"), "{text}");
    }

    /// `-q` suppresses the per-probe lines; the summary still prints.
    #[test]
    fn quiet_prints_only_the_summary() {
        if !loopback_icmp_allowed() {
            return;
        }
        let out = gvnix_applet_api::testing::run::<crate::Ping>(
            &["-q", "-c", "2", "-i", "0.05", "127.0.0.1"],
            b"",
        );
        let text = String::from_utf8(out.stdout).expect("utf-8");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!text.contains("icmp_seq="), "{text}");
        assert!(text.contains("2 packets transmitted, 2 received"), "{text}");
    }

    /// `-D` stamps every line (`print_timestamp`, ping_common.c:295).
    #[test]
    fn timestamps_stamp_every_line() {
        if !loopback_icmp_allowed() {
            return;
        }
        let out = gvnix_applet_api::testing::run::<crate::Ping>(
            &["-D", "-c", "1", "-i", "0.05", "127.0.0.1"],
            b"",
        );
        let text = String::from_utf8(out.stdout).expect("utf-8");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        // iputils stamps only the reply and "no answer yet" lines (ping_common.c:798,
        // :353) — never the header or the summary.
        let reply = text
            .lines()
            .find(|l| l.contains("icmp_seq="))
            .expect("a reply line");
        assert!(reply.starts_with('['), "un-stamped reply: {reply}");
        let header = text.lines().next().expect("a header");
        assert!(!header.starts_with('['), "stamped header: {header}");
    }

    /// The v6 loopback runs the same way.
    #[test]
    fn the_v6_loopback_run() {
        if !loopback_icmp_allowed() {
            return;
        }
        let out = gvnix_applet_api::testing::run::<crate::Ping>(
            &["-6", "-c", "1", "-i", "0.05", "::1"],
            b"",
        );
        let text = String::from_utf8(out.stdout).expect("utf-8");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(text.contains("PING ::1"), "{text}");
        assert!(text.contains("1 packets transmitted, 1 received"), "{text}");
    }

    /// The garbage-tail warnings print before anything else (ping.c:237-238) and the run
    /// carries on (measured: `-i 1x` warns and pings, exit 0).
    #[test]
    fn garbage_warnings_print_above_the_run() {
        if !loopback_icmp_allowed() {
            return;
        }
        let out = gvnix_applet_api::testing::run::<crate::Ping>(
            &["-i", "0.05x", "-c", "1", "127.0.0.1"],
            b"",
        );
        let err = String::from_utf8(out.stderr).expect("utf-8");
        assert_eq!(
            err.lines().next(),
            Some("ping: option argument contains garbage: x"),
            "{err}"
        );
        assert_eq!(out.code, 0, "stderr: {err}");
        let text = String::from_utf8(out.stdout).expect("utf-8");
        assert!(text.contains("1 packets transmitted, 1 received"), "{text}");
    }

    /// The flood guard (review round 1, blocker 2): any `-i` under 2 ms is refused
    /// with iputils' text, exit 2 — gvnix is always unprivileged, so `setup()`'s guard
    /// (ping_common.c:488-490) always applies. 2 ms itself passes.
    #[test]
    fn the_flood_guard_refuses_sub_2ms_intervals() {
        for bad in ["0", "0.001", "0.0019", "xyz"] {
            let out = gvnix_applet_api::testing::run_env::<crate::Ping>(
                &["-i", bad, "-c", "1", "127.0.0.1"],
                b"",
                &[("GVNIX_TEST_PING", "answer")],
            );
            assert_eq!(out.code, 2, "-i {bad}");
            let err = String::from_utf8(out.stderr).expect("utf-8");
            assert!(
                err.contains(
                    "ping: cannot flood, minimal interval for user must be >= 2 ms, \
                              use -i 0.002 (or higher)"
                ),
                "-i {bad}: {err}"
            );
        }
        // 2 ms is the guard's own suggestion: it passes and pings.
        let out = gvnix_applet_api::testing::run_env::<crate::Ping>(
            &["-i", "0.002", "-c", "1", "127.0.0.1"],
            b"",
            &[("GVNIX_TEST_PING", "answer")],
        );
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// An invalid address literal is a resolution error (`EAI_NONAME`): exit 2, nothing
    /// on stdout, and the glibc text (ping.c:666). Under `GVNIX_TEST_PING` the name goes
    /// through the fake resolver ([`fake_resolve`], job 350), so no lookup reaches the
    /// host's DNS: `999.999.999.999` yields `EAI_NONAME` on every host, whatever the
    /// network does (2026-12-10 CI once got `EAI_AGAIN` from the real resolver here).
    /// The socket is the core fake too, so the case pins the resolver branch on every
    /// host: on the `1 0` hosts the real open fails first (GNU's order, ping.c:601
    /// before :656), so the resolution text is only reached with the socket out of the
    /// way.
    #[test]
    fn an_invalid_literal_is_a_resolution_error() {
        let out = gvnix_applet_api::testing::run_env::<crate::Ping>(
            &["-c", "1", "999.999.999.999"],
            b"",
            &[("GVNIX_TEST_PING", "answer")],
        );
        assert_eq!(out.code, 2);
        let err = String::from_utf8(out.stderr).expect("utf-8");
        assert!(
            err.contains("999.999.999.999: Name or service not known"),
            "{err}"
        );
        assert!(out.stdout.is_empty());
    }

    /// `EAI_AGAIN`'s glibc text, end to end and without DNS: the fake resolver answers
    /// `name=again` (job 350), so both words the run can print for a failed lookup are
    /// pinned here — `EAI_AGAIN` cannot be produced by a real resolver on demand, which
    /// is why it goes through the hook rather than a real name.
    #[test]
    fn a_temporary_failure_is_worded_as_eai_again() {
        let out = gvnix_applet_api::testing::run_env::<crate::Ping>(
            &["-c", "1", "flaky.invalid"],
            b"",
            &[
                ("GVNIX_TEST_PING", "answer"),
                ("GVNIX_TEST_RESOLVE", "flaky.invalid=again"),
            ],
        );
        assert_eq!(out.code, 2);
        let err = String::from_utf8(out.stderr).expect("utf-8");
        assert!(
            err.contains("flaky.invalid: Temporary failure in name resolution"),
            "{err}"
        );
        assert!(out.stdout.is_empty());
    }

    /// [`fake_resolve`] on its own (job 350): a literal is itself, a table answer is
    /// its addresses (family filtering happens in `resolve`), `again` is `EAI_AGAIN`,
    /// any other name is `EAI_NONAME` — and no call ever touches the network.
    #[test]
    fn the_fake_resolver_answers_without_dns() {
        assert_eq!(
            fake_resolve("127.0.0.1", None).unwrap(),
            vec!["127.0.0.1".parse::<IpAddr>().unwrap()]
        );
        assert_eq!(
            fake_resolve("999.999.999.999", None),
            Err(EAI_NONAME.to_string())
        );
        assert_eq!(
            fake_resolve("flaky.invalid", Some("flaky.invalid=again")),
            Err(EAI_AGAIN.to_string())
        );
        assert_eq!(
            fake_resolve(
                "web.invalid",
                Some("other.invalid=10.0.0.1;web.invalid=10.0.0.2,::1")
            ),
            Ok(vec![
                "10.0.0.2".parse::<IpAddr>().unwrap(),
                "::1".parse::<IpAddr>().unwrap()
            ])
        );
    }

    /// The argument vector that hung CI's `fuzz_args` target (deep stage round 1,
    /// artifact `timeout-dd213453d29e88bd5719d615c4c39487f41d11f7`), byte for byte: a
    /// name target (`ha`) among garbage flags. It runs here through the fuzz target's
    /// own pipeline (lossy UTF-8, NUL-split, drop empties, take 16) and must finish
    /// inside libFuzzer's 5 s budget — the contract G9 states. Not gated: on a host
    /// that refuses unprivileged ICMP the socket open fails before the resolver is
    /// reached at all (GNU's order, ping.c:601 before :656), so no resolver query is
    /// made; on a host that allows it the fake resolver answers `ha` without DNS
    /// (job 350), so the test runs off the network on every host. Either way this is
    /// the input that set the budget, so it runs everywhere.
    #[test]
    fn the_fuzz_artifact_operands_finish_inside_the_budget() {
        let data: [u8; 36] = [
            172, 8, 0, 105, 0, 45, 87, 0, 52, 69, 45, 0, 110, 87, 13, 0, 0, 13, 20, 0, 0, 0, 0, 45,
            105, 52, 52, 52, 52, 52, 58, 45, 0, 0, 104, 97,
        ];
        let text = String::from_utf8_lossy(&data);
        let args: Vec<&str> = text
            .split('\0')
            .filter(|a| !a.is_empty())
            .take(16)
            .collect();
        let start = test_ctx().monotonic();
        let out = gvnix_applet_api::testing::run_env::<crate::Ping>(
            &args,
            b"",
            &[("GVNIX_TEST_PING", "answer")],
        );
        let elapsed = start.elapsed();
        assert_eq!(
            out.code,
            2,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "the artifact took {elapsed:?}; libFuzzer's budget is 5 s per input"
        );
    }

    /// GNU's order, pinned from the other side: on a host that refuses unprivileged
    /// ICMP, a name target stops at the socket open — the open error, never a resolution
    /// error (ping.c:601-606 before :656; NOTES.md deviation 5). The resolver must not
    /// be reached at all on these hosts.
    #[test]
    fn a_name_target_stops_at_the_socket_when_icmp_is_refused() {
        if loopback_icmp_allowed() {
            return;
        }
        let out =
            gvnix_applet_api::testing::run::<crate::Ping>(&["-c", "1", "nosuchhost.invalid"], b"");
        assert_eq!(out.code, 2);
        let err = String::from_utf8(out.stderr).expect("utf-8");
        assert!(
            err.contains("ping_group_range") && err.contains("CAP_NET_RAW"),
            "{err}"
        );
        assert!(!err.contains("Name or service not known"), "{err}");
        assert!(
            !err.contains("Temporary failure in name resolution"),
            "{err}"
        );
        assert!(out.stdout.is_empty());
    }

    #[test]
    fn the_gai_text_loses_the_prefix() {
        let e = std::io::Error::other(
            "failed to lookup address information: Name or service not known",
        );
        assert_eq!(gai_text(&e), "Name or service not known");
        // EAI_AGAIN's words (job 350): the same strip on the other text the run prints.
        let e = std::io::Error::other(
            "failed to lookup address information: Temporary failure in name resolution",
        );
        assert_eq!(gai_text(&e), "Temporary failure in name resolution");
        let e2 = std::io::Error::other("something else");
        assert_eq!(gai_text(&e2), "something else");
    }

    #[test]
    fn the_loss_casts_through_f32() {
        // iputils: `(float)(((long long)(ntransmitted - nreceived) * 100.0) / ntransmitted)`
        // — 1 lost of 3 is 33.3333 in C's %g, not 33.333333.
        let loss = f64::from((((3.0f64 - 2.0f64) * 100.0) / 3.0f64) as f32);
        assert_eq!(crate::text::c_g(loss), "33.3333");
    }

    #[test]
    fn the_stats_add_up() {
        let mut st = Stats::new();
        st.add(100);
        st.add(300);
        st.add(200);
        assert_eq!((st.tmin, st.tmax), (100, 300));
        assert_eq!(st.tsum, 600.0);
        assert_eq!(st.tsum2, 100.0 * 100.0 + 300.0 * 300.0 + 200.0 * 200.0);
    }

    /// `finish()`'s min/avg/max/mdev on known inputs (review round 1, blocker 1): the
    /// variance is `(tsum2 - tsum²/total) / total`, one division by `total` at a time.
    #[test]
    fn the_rtt_quartet_follows_finish() {
        // Equal round trips: zero deviation. The misparenthesized form
        // `tsum2 - (tsum*tsum)/total/total` gave sqrt(20000) = 141 µs here.
        let mut st = Stats::new();
        for _ in 0..3 {
            st.add(100);
        }
        st.received = 3;
        assert_eq!(rtt_stats(&st), Some((100, 100, 100, 0)));
        // Spread: tsum 600, tsum2 140000, total 3 → tmvar = (140000-120000)/3 = 6666,
        // mdev = llsqrt(6666) = 81 µs.
        let mut st = Stats::new();
        st.add(100);
        st.add(200);
        st.add(300);
        st.received = 3;
        assert_eq!(rtt_stats(&st), Some((200, 100, 300, 81)));
        // A zero and a slow reply: tmvar = (1000000 - 500000)/2 = 250000, mdev 500 µs.
        let mut st = Stats::new();
        st.add(0);
        st.add(1000);
        st.received = 2;
        assert_eq!(rtt_stats(&st), Some((500, 0, 1000, 500)));
        // One reply: zero deviation by construction.
        let mut st = Stats::new();
        st.add(12_345);
        st.received = 1;
        assert_eq!(rtt_stats(&st), Some((12_345, 12_345, 12_345, 0)));
        // No replies: no quartet at all.
        assert_eq!(rtt_stats(&Stats::new()), None);
        // tsum >= i32::MAX: the other `tmvar` branch, `tsum2/total - tmavg²`.
        let mut st = Stats::new();
        for _ in 0..3 {
            st.add(1_000_000_000);
        }
        st.received = 3;
        assert_eq!(
            rtt_stats(&st),
            Some((1_000_000_000, 1_000_000_000, 1_000_000_000, 0))
        );
    }

    // ---- the probe loop, driven without a socket ----
    //
    // `ping_group_range` is `1 0` on the dev host and in CI, so every socket case above skips
    // there and `drive()`'s logic would be uncovered exactly where G3 measures. These
    // tests answer from the core's fake (`Pinger::fake`, api-0.117 — `GVNIX_TEST_PING`
    // in the stage env routes `RunCtx::pinger` to it): the same loop, the same rows,
    // the same exit codes, on every host.

    use std::sync::Mutex as StdMutex;

    /// A sink that keeps every byte, optionally stopping like a closed pipe after
    /// `cap` bytes (the `Flow::Stop` path).
    #[derive(Clone, Default)]
    struct Buf(std::sync::Arc<StdMutex<(Vec<u8>, usize)>>);

    impl Buf {
        fn capped(cap: usize) -> Buf {
            Buf(std::sync::Arc::new(StdMutex::new((Vec::new(), cap))))
        }
        fn bytes(&self) -> Vec<u8> {
            self.0.lock().unwrap().0.clone()
        }
    }

    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            let (v, cap) = &mut *self.0.lock().unwrap();
            if v.len() >= *cap {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "cap reached",
                ));
            }
            let take = (*cap - v.len()).min(b.len());
            v.extend_from_slice(&b[..take]);
            Ok(take)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn ping_args(argv: &[&str]) -> PingArgs {
        let m = crate::args::command()
            .get_matches_from(std::iter::once("ping").chain(argv.iter().copied()));
        crate::args::parse(&m, &ParseCtx::default()).expect("parse")
    }

    /// A test context: the clocks come from it (`ctx.monotonic()`), as every shipped
    /// read does — the applet reads no clock of its own (api-0.117, G2).
    fn test_ctx() -> RunCtx {
        RunCtx::new(".".into(), Default::default(), 0, Default::default())
    }

    /// `--help`: the page prints and the run ends 0 — no socket, no rows, no clock
    /// (G11 reads this text; the in-scope options must appear in it).
    #[test]
    fn the_help_page_lists_every_in_scope_option() {
        let out = gvnix_applet_api::testing::run::<crate::Ping>(&["--help"], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let help = String::from_utf8_lossy(&out.stdout);
        for o in [
            "-c", "-i", "-W", "-w", "-s", "-t", "-4", "-6", "-n", "-q", "-D", "-O",
        ] {
            assert!(help.contains(o), "the help does not list {o}: {help}");
        }
        assert!(
            out.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// `drive()` with the applet's text formatter configured: the returned bytes are
    /// the rendered text, as a user sees it. The echo side is the core's fake
    /// ([`Pinger::fake`], api-0.117): no socket, no `ping_group_range`.
    fn drive_fmt(argv: &[&str], mode: PingFake, cap: usize) -> (u8, Vec<u8>) {
        let a = ping_args(argv);
        let to: IpAddr = argv[argv.len() - 1].parse().unwrap();
        let out = Buf::capped(cap);
        let mut io = StageIo::new(
            Box::new(std::io::empty()),
            Box::new(out.clone()),
            Box::new(std::io::sink()),
        );
        io.configure_output(
            crate::schema::schema(),
            Some(Box::new(crate::text::PingText::new(&a))),
        );
        let ctx = test_ctx();
        let pinger = Pinger::fake(false, mode);
        let status = drive(&a, &ctx, &mut io, "127.0.0.1", to, &pinger).expect("run");
        drop(io);
        (status.as_u8(), out.bytes())
    }

    /// `drive()` with the raw row emit and the core's fake: the exit code and the rows.
    fn drive_fake(argv: &[&str], mode: PingFake, cap: usize) -> (u8, Vec<u8>) {
        let a = ping_args(argv);
        let to: IpAddr = argv[argv.len() - 1].parse().unwrap();
        let out = Buf::capped(cap);
        let mut io = StageIo::new(
            Box::new(std::io::empty()),
            Box::new(out.clone()),
            Box::new(std::io::sink()),
        );
        io.configure_output(crate::schema::schema(), None);
        let ctx = test_ctx();
        let pinger = Pinger::fake(false, mode);
        let status = drive(&a, &ctx, &mut io, "127.0.0.1", to, &pinger).expect("run");
        // rows leave Output in batches: dropping the stage flushes them, as the real
        // runner's drop does (the testing harness reads its sinks the same way)
        drop(io);
        (status.as_u8(), out.bytes())
    }

    /// The whole loop with the core fake answering every probe (`answer`): the probes
    /// paced by the schedule, the replies counted, the summary row last, exit 0.
    #[test]
    fn the_loop_answers_every_probe() {
        let (code, out) = drive_fake(
            &["-c", "2", "-i", "0.01", "127.0.0.1"],
            PingFake::Answer,
            usize::MAX,
        );
        assert_eq!(code, 0, "{out:?}");
        let s = String::from_utf8_lossy(&out);
        assert_eq!(s.matches("probe").count(), 2, "{s}");
        assert!(s.contains("summary"), "{s}");
        assert!(s.contains("127.0.0.1"), "{s}");
    }

    /// The core fake that never answers (`silent`): both probes drain as timeouts,
    /// exit 1 (`finish()`'s `!nreceived`).
    #[test]
    fn the_loop_drains_timeouts() {
        let (code, out) = drive_fake(
            &["-c", "2", "-i", "0.01", "-W", "0.02", "127.0.0.1"],
            PingFake::Silent,
            usize::MAX,
        );
        assert_eq!(code, 1, "{out:?}");
        let s = String::from_utf8_lossy(&out);
        assert_eq!(s.matches("timeout").count(), 2, "{s}");
        assert!(s.contains("summary"), "{s}");
    }

    /// This process's CPU time (user + system) in clock ticks, read at a conservative
    /// 100 Hz: the spin test compares it against a bound no honest run of a sleeping
    /// loop approaches. `/proc/self/stat` is the test's own process — the same kind of
    /// /proc read the `ping_group_range` gate above makes.
    fn self_cpu_ticks() -> u64 {
        let stat = std::fs::read_to_string("/proc/self/stat").expect("read /proc/self/stat");
        let after_comm = stat.rsplit(')').next().expect(")");
        let f: Vec<&str> = after_comm.split_whitespace().collect();
        // after `state` (field 3): utime is field 14, stime field 15
        f[11].parse::<u64>().unwrap() + f[12].parse::<u64>().unwrap()
    }

    /// No busy spin after the last probe of `-c` (review round 1, should-fix 4): with
    /// replies missing, `next_send` stops advancing, and the old horizon left it in —
    /// every `recv` returned at once (~7M calls/s for `-c 1 -i 0.2 -W 1`). The quiet
    /// deadline is the stop now: the core fake's `recv` blocks like a socket's, so the
    /// run takes its `-W` in wall time and spends almost no CPU — a spun loop burns the
    /// whole `-W` in CPU instead.
    #[test]
    fn the_loop_does_not_busy_spin_after_the_last_probe() {
        let cpu0 = self_cpu_ticks();
        let (code, out) = drive_fake(
            &["-c", "1", "-i", "0.02", "-W", "0.2", "127.0.0.1"],
            PingFake::Silent,
            usize::MAX,
        );
        let cpu = self_cpu_ticks() - cpu0;
        assert_eq!(code, 1, "{out:?}");
        // 10 ticks is 100 ms at the lowest `USER_HZ` (100): a 0.2 s spin reads 20+ at
        // any host frequency, an honest run reads ~0.
        assert!(
            cpu <= 10,
            "{cpu} CPU ticks for a 0.2 s run: the loop spun after the last probe"
        );
    }

    /// `-w 0` is no deadline at all (iputils' `if (rts->deadline)`): the probe goes
    /// out, drains as a timeout, exit 1 — not the stop-at-once of review round 1,
    /// should-fix 5.
    #[test]
    fn a_zero_deadline_is_no_deadline() {
        let (code, out) = drive_fake(
            &[
                "-c",
                "1",
                "-i",
                "0.01",
                "-W",
                "0.01",
                "-w",
                "0",
                "127.0.0.1",
            ],
            PingFake::Silent,
            usize::MAX,
        );
        assert_eq!(code, 1, "{out:?}");
        let text = String::from_utf8_lossy(&out);
        assert_eq!(text.matches("timeout").count(), 1, "{text}");
    }

    /// A payload no datagram holds (`-s 70000`, review round 1 item 15): the core's
    /// `Pinger::send` refuses it with EMSGSIZE, and the run swallows it the way
    /// iputils 20240117 measured on the host does — the header prints,
    /// no reply line, no `local error`, no errors tier; the probe counts as
    /// transmitted and unanswered. The `, time {ms}ms` tier varies with scheduling
    /// (text.yaml's header), so the golden pins the rows and this pins the text
    /// shape; the golden `ping-size-to-big` carries the row match.
    #[test]
    fn an_oversized_payload_is_swallowed_like_iputils() {
        let (code, out) = drive_fmt(
            &["-c", "1", "-W", "1", "-s", "70000", "127.0.0.1"],
            PingFake::Answer,
            usize::MAX,
        );
        assert_eq!(code, 1, "{out:?}");
        let s = String::from_utf8_lossy(&out);
        assert!(
            s.starts_with("PING 127.0.0.1 (127.0.0.1) 70000(70028) bytes of data.\n\n"),
            "{s}"
        );
        assert!(
            s.contains("1 packets transmitted, 0 received, 100% packet loss, time ")
                && !s.contains("errors")
                && !s.contains("DUP"),
            "{s}"
        );
    }

    /// The core fake that loses the even sequences (`lossy`): half the probes go
    /// unanswered — the summary carries the loss percentage, and the lost probes drain
    /// as timeouts (item 13: `lossy` for the loss %).
    #[test]
    fn the_lossy_fake_shows_the_loss_percentage() {
        let (code, out) = drive_fmt(
            &["-c", "4", "-i", "0.01", "-W", "0.05", "127.0.0.1"],
            PingFake::Lossy,
            usize::MAX,
        );
        assert_eq!(code, 0, "{out:?}");
        let s = String::from_utf8_lossy(&out);
        assert!(
            s.contains("4 packets transmitted, 2 received, 50% packet loss"),
            "{s}"
        );
        // the raw rows carry the two lost probes as timeouts
        let (_code, rows) = drive_fake(
            &["-c", "4", "-i", "0.01", "-W", "0.05", "127.0.0.1"],
            PingFake::Lossy,
            usize::MAX,
        );
        let s = String::from_utf8_lossy(&rows);
        assert_eq!(s.matches("timeout").count(), 2, "{s}");
    }

    /// `-O`: the second probe goes out while the first is unanswered, so the
    /// `net.ping.event` side row `outstanding` precedes the next send (should-fix 8:
    /// no second row of the data schema).
    #[test]
    fn the_outstanding_event_precedes_the_next_send() {
        let (code, out) = drive_fake(
            &["-O", "-c", "3", "-i", "0.01", "-W", "0.01", "127.0.0.1"],
            PingFake::Silent,
            usize::MAX,
        );
        assert_eq!(code, 1, "{out:?}");
        let s = String::from_utf8_lossy(&out);
        assert!(s.contains("outstanding"), "{s}");
    }

    /// A sink that stamps every write with the time since the run started: the
    /// progress test reads when a row reached the stream, not just what it said.
    struct TimedWriter {
        start: Instant,
        log: std::sync::Arc<StdMutex<Vec<(Duration, String)>>>,
    }

    impl std::io::Write for TimedWriter {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.log.lock().unwrap().push((
                self.start.elapsed(),
                String::from_utf8_lossy(b).into_owned(),
            ));
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Timeouts surface as their wait expires, not only at the end (review round 1,
    /// should-fix 9): a run without `-c` shows its progress. Probe 1 goes out at t0
    /// with `-W 0.3`; its timeout row must reach the stream long before the `-w 1`
    /// deadline ends the run (the old code emitted every timeout row after the loop).
    #[test]
    fn timeouts_surface_as_their_wait_expires() {
        let a = ping_args(&["-i", "0.1", "-W", "0.3", "-w", "1", "127.0.0.1"]);
        let to: IpAddr = "127.0.0.1".parse().unwrap();
        let ctx = test_ctx();
        let log = std::sync::Arc::new(StdMutex::new(Vec::new()));
        let tw = TimedWriter {
            start: ctx.monotonic(),
            log: log.clone(),
        };
        let mut io = StageIo::new(
            Box::new(std::io::empty()),
            Box::new(tw),
            Box::new(std::io::sink()),
        );
        io.configure_output(crate::schema::schema(), None);
        let pinger = Pinger::fake(false, PingFake::Silent);
        let status = drive(&a, &ctx, &mut io, "127.0.0.1", to, &pinger).expect("run");
        assert_eq!(status.as_u8(), 1);
        drop(io);
        let log = log.lock().unwrap().clone();
        let first_timeout = log
            .iter()
            .find(|(_, s)| s.contains("timeout"))
            .map(|(t, _)| *t)
            .expect("a timeout row");
        assert!(
            first_timeout < Duration::from_millis(700),
            "the first timeout row came at {first_timeout:?}: the run ended before it"
        );
    }

    /// The whole applet with the text formatter configured: the header prints at
    /// start (should-fix 9), and the `-O` line prints under `-q` too (should-fix 7;
    /// ping_common.c:351-356 checks no quiet flag).
    #[test]
    fn the_header_prints_at_start_and_outstanding_under_quiet() {
        let a = ping_args(&[
            "-q",
            "-O",
            "-c",
            "3",
            "-i",
            "0.05",
            "-W",
            "0.2",
            "127.0.0.1",
        ]);
        let to: IpAddr = "127.0.0.1".parse().unwrap();
        let out = Buf::capped(usize::MAX);
        let mut io = StageIo::new(
            Box::new(std::io::empty()),
            Box::new(out.clone()),
            Box::new(std::io::sink()),
        );
        io.configure_output(
            crate::schema::schema(),
            Some(Box::new(crate::text::PingText::new(&a))),
        );
        let ctx = test_ctx();
        let pinger = Pinger::fake(false, PingFake::Silent);
        let status = drive(&a, &ctx, &mut io, "127.0.0.1", to, &pinger).expect("run");
        drop(io);
        assert_eq!(status.as_u8(), 1);
        let bytes = out.bytes();
        let s = String::from_utf8_lossy(&bytes);
        assert!(
            s.starts_with("PING 127.0.0.1 (127.0.0.1) 56(84) bytes of data.\n"),
            "{s}"
        );
        assert_eq!(s.matches("no answer yet for icmp_seq=").count(), 2, "{s}");
        assert!(s.contains("--- 127.0.0.1 ping statistics ---"), "{s}");
    }

    /// The duplicate reply (item 10, iputils `rcvd_tbl`/`nrepeats`): counted, printed
    /// with ` (DUP!)` after the reply line, and carried in the summary as
    /// `+N duplicates` — not counted as received. The core fake's `dup` mode answers
    /// every probe twice; the count gate ends the run once both probes are answered,
    /// so the first probe's second reply is the duplicate the run lives to see.
    #[test]
    fn the_duplicate_reply_is_counted_printed_and_summarized() {
        let (code, out) = drive_fmt(
            &["-c", "2", "-i", "0.01", "-W", "0.1", "127.0.0.1"],
            PingFake::Dup,
            usize::MAX,
        );
        assert_eq!(code, 0, "{}", String::from_utf8_lossy(&out));
        let s = String::from_utf8_lossy(&out);
        assert_eq!(s.matches(" (DUP!)").count(), 1, "{s}");
        assert!(
            s.contains("2 packets transmitted, 2 received, +1 duplicates"),
            "{s}"
        );
        assert!(s.contains("0% packet loss"), "{s}");
    }

    /// The summary's edges the loop cannot reach: nothing sent (`sent == 0`, no loss
    /// tier) and `tsum >= i32::MAX` (the second `tmvar` branch of `finish()`).
    #[test]
    fn the_summary_covers_the_edge_arithmetic() {
        let a = ping_args(&["127.0.0.1"]);
        let out = Buf::capped(usize::MAX);
        let mut io = StageIo::new(
            Box::new(std::io::empty()),
            Box::new(out.clone()),
            Box::new(std::io::sink()),
        );
        io.configure_output(crate::schema::schema(), None);
        emit_summary(&mut io, &Stats::new(), "h", &a, 0);
        let mut st = Stats::new();
        st.sent = 3;
        st.received = 3;
        st.tsum = 3.0e9; // over i32::MAX: the other tmvar branch
        st.tsum2 = 3.0e18;
        st.tmin = 1_000_000_000;
        st.tmax = 1_000_000_000;
        emit_summary(&mut io, &st, "h", &a, 42);
        drop(io);
        let bytes = out.bytes();
        let s = String::from_utf8_lossy(&bytes);
        assert!(s.contains("summary"), "{s}");
        // both summary rows went out (nothing sent, then the huge-rtt one)
        assert_eq!(s.matches("summary").count(), 2, "{s}");
    }

    /// The routing pre-check on loopback: a UDP bind+connect to 127.0.0.1 needs no
    /// privileges, so it runs (and passes) on every host.
    #[test]
    fn the_preconnect_accepts_loopback() {
        assert!(preconnect("127.0.0.1".parse().unwrap()).is_ok());
    }

    /// The wiring a structured golden pins: under `GVNIX_TEST_PING=answer` the whole
    /// applet answers probes from the core's fake ([`Pinger::fake`], api-0.117), so the
    /// rows, the emit and the exit code come out on any host — including the ones that
    /// refuse unprivileged ICMP.
    #[test]
    fn the_core_fake_answers_the_whole_applet() {
        let out = gvnix_applet_api::testing::run_rows::<crate::Ping>(
            &["-c", "1", "127.0.0.1"],
            gvnix_applet_api::testing::Feed::Bytes(b""),
            &[("GVNIX_TEST_PING", "answer")],
            None,
        );
        assert_eq!(
            out.run.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.run.stderr)
        );
        assert_eq!(
            out.rows.len(),
            3,
            "the header event, the probe and the summary: {} rows",
            out.rows.len()
        );
        assert!(String::from_utf8_lossy(&out.run.stderr).is_empty());
    }

    /// The family logic of `resolve`, the other socket family of `preconnect` and the
    /// shared `error_text` — none of them needs ICMP permission.
    /// The in-flight table (review round 1, blocker 3): 100k unanswered probes never
    /// grow it past the 65536-entry sequence space; the overflow expires the oldest as
    /// a lost probe, and the lookup is the slot itself.
    #[test]
    fn the_inflight_table_is_capped_at_the_sequence_space() {
        let mut fl = Flights::new();
        let at = test_ctx().monotonic();
        let mut evicted = Vec::new();
        for label in 1..=100_000u64 {
            if let Some(old) = fl.insert(label as u16, at, label) {
                evicted.push(old);
            }
            assert!(fl.live <= MAX_DUP_CHK as usize, "label {label}");
        }
        assert_eq!(fl.live, MAX_DUP_CHK as usize);
        // 100000 - 65536 = 34464 expired, oldest first: labels 1..=34464.
        assert_eq!(evicted.len(), 34_464);
        assert_eq!((evicted.first(), evicted.last()), (Some(&1), Some(&34_464)));
        // The live probes are 34465..=100000. Under the cap the seq space is exact:
        // the wrapped-away labels' slots (1, 34464, …) now hold the newest probes that
        // map there (65537, 100000), exactly as iputils' `rcvd_tbl` wraps (ping.h:267).
        assert!(fl.outstanding(34_465) && fl.outstanding(100_000));
        assert!(fl.outstanding(1), "slot 1 holds label 65537");
        // The reply lookup takes a probe once, by its seq, and frees its slot: label
        // 100000 and the wrapped label 34464 share that slot.
        assert_eq!(fl.take(100_000u64 as u16).map(|f| f.label), Some(100_000));
        assert!(fl.take(100_000u64 as u16).is_none());
        assert!(!fl.outstanding(100_000) && !fl.outstanding(34_464));
        // The drain yields the rest, oldest first, and empties the table.
        let rest = fl.drain();
        assert_eq!(rest.len(), MAX_DUP_CHK as usize - 1);
        assert_eq!((rest.first(), rest.last()), (Some(&34_465), Some(&99_999)));
        assert_eq!(fl.live, 0);
    }

    #[test]
    fn resolve_picks_the_family_without_icmp() {
        assert_eq!(
            resolve("127.0.0.1", true, false, None).unwrap(),
            IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
        );
        // A v4 literal has no v6 address: the family mismatch is an error.
        assert!(resolve("127.0.0.1", false, true, None).is_err());
        assert!(resolve("::1", true, false, None).is_err());
        // Under `GVNIX_TEST_PING` the name goes through the fake resolver (job 350):
        // an unanswered name is `EAI_NONAME`, with no DNS, and a table answer is
        // filtered by family like any real answer.
        let ctx = RunCtx::new(
            ".".into(),
            [("GVNIX_TEST_PING".into(), "answer".into())].into(),
            0,
            Default::default(),
        );
        assert_eq!(
            resolve("999.999.999.999", true, false, Some(&ctx)).unwrap_err(),
            EAI_NONAME
        );
        let ctx2 = RunCtx::new(
            ".".into(),
            [
                ("GVNIX_TEST_PING".into(), "answer".into()),
                (
                    "GVNIX_TEST_RESOLVE".into(),
                    "web.invalid=127.0.0.1,::1".into(),
                ),
            ]
            .into(),
            0,
            Default::default(),
        );
        assert_eq!(
            resolve("web.invalid", true, false, Some(&ctx2)).unwrap(),
            IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
        );
        assert_eq!(
            resolve("web.invalid", false, true, Some(&ctx2)).unwrap(),
            IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)
        );
        // A v6-only answer under `-4`: no address of the family asked for.
        let ctx3 = RunCtx::new(
            ".".into(),
            [
                ("GVNIX_TEST_PING".into(), "answer".into()),
                ("GVNIX_TEST_RESOLVE".into(), "web6.invalid=::1".into()),
            ]
            .into(),
            0,
            Default::default(),
        );
        assert_eq!(
            resolve("web6.invalid", true, false, Some(&ctx3)).unwrap_err(),
            EAI_ADDRFAMILY
        );
        // Both bind branches of `preconnect` route loopback without privileges.
        assert!(preconnect("::1".parse().unwrap()).is_ok());
        assert_eq!(
            error_text(&std::io::Error::from_raw_os_error(13)),
            "Permission denied"
        );
    }
}
