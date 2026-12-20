//! ip's text and JSON (`-j`, `-p`): `print_linkinfo`, `print_addrinfo` and the
//! `ipaddr_list_flush_or_save` loop (ipaddress.c), `print_route` (iproute.c), `print_neigh`
//! (ipneigh.c) of iproute2 6.1.0, over the rows and the links in the [`Stash`]. Every
//! printing call goes through [`P`], so the text and the JSON come from one path, as in ip.

use crate::args::{AF_INET6, AF_PACKET, IpArgs, Mode, Obj, Stash};
use crate::pr::{J, P};
use gvnix_applet_api::net::{self, LinkInfo, LinkStats};
use gvnix_applet_api::prelude::*;
use std::io;

pub struct IpText {
    a: IpArgs,
    obj: Option<Obj>,
    p: P,
    /// addr: the link whose addresses are being printed.
    cur: Option<u32>,
    /// addr: how far through the shown links the output is.
    done: usize,
}

impl IpText {
    pub fn new(a: &IpArgs) -> IpText {
        let obj = match a.mode {
            Mode::Show(o) => Some(o),
            Mode::Version => None,
        };
        IpText {
            a: a.clone(),
            obj,
            p: P::new(a.opts.json, a.opts.pretty, a.opts.oneline),
            cur: None,
            done: 0,
        }
    }

    fn flush(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
        let s = self.p.take();
        w.write_all(s.as_bytes())
    }

    fn failed(&self) -> bool {
        self.a.state.with(|s| s.failed)
    }
}

fn str_of<'a>(r: &'a RowRef<'_>, k: &str) -> Option<&'a str> {
    match r.get_named(k) {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    }
}
fn u_of(r: &RowRef<'_>, k: &str) -> Option<u64> {
    match r.get_named(k) {
        Some(Value::U64(n)) => Some(*n),
        _ => None,
    }
}
fn list_of(r: &RowRef<'_>, k: &str) -> Vec<String> {
    match r.get_named(k) {
        Some(Value::List(v)) => v
            .iter()
            .filter_map(|x| match x {
                Value::Str(s) => Some(s.to_string()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

impl TextFormatter for IpText {
    fn header(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
        if self.obj.is_some() && !self.failed() {
            self.p.start();
        }
        self.flush(w)
    }

    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let Some(obj) = self.obj else { return Ok(()) };
        let st = self.a.state.get();
        match obj {
            Obj::Link => {
                if let Some(i) = u_of(r, "ifindex")
                    && let Some(l) = st.links.iter().find(|l| l.ifindex as u64 == i)
                {
                    self.p.open_obj(None);
                    let res = print_linkinfo(&mut self.p, &self.a, &st, l, true);
                    let _ = res;
                    self.p.close_obj();
                }
            }
            Obj::Addr => {
                let i = u_of(r, "ifindex").unwrap_or(0) as u32;
                if self.cur != Some(i) {
                    self.end_link(&st);
                    self.bare_links_before(&st, Some(i));
                    self.begin_link(&st, i);
                }
                print_addr_row(&mut self.p, &self.a, &st, r);
            }
            Obj::Route => print_route_row(&mut self.p, &self.a, r),
            Obj::Neigh => print_neigh_row(&mut self.p, &self.a, r),
        }
        self.flush(w)
    }

    fn header_without_rows(&self) -> bool {
        !self.failed() && (self.a.opts.json || self.obj == Some(Obj::Addr))
    }

    fn footer(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
        if self.obj.is_none() || self.failed() {
            return Ok(());
        }
        if self.obj == Some(Obj::Addr) {
            let st = self.a.state.get();
            self.end_link(&st);
            self.bare_links_before(&st, None);
        }
        self.p.finish();
        self.flush(w)
    }
}

impl IpText {
    /// The addr loop's per-link start: the link block (or its brief line start).
    fn begin_link(&mut self, st: &Stash, i: u32) {
        self.cur = Some(i);
        if let Some(pos) = st.shown.iter().position(|&x| x == i) {
            self.done = self.done.max(pos + 1);
        }
        let Some(l) = st.links.iter().find(|l| l.ifindex == i) else {
            return;
        };
        self.p.open_obj(None);
        let o = &self.a.opts;
        if o.brief || !o.oneline {
            // an AF_INET6 link dump carries only the inet6 view of the link (no qdisc,
            // group, mode, …): the kernel's inet6_fill_ifinfo
            if st.family == AF_INET6 {
                let v6 = LinkInfo {
                    ifindex: l.ifindex,
                    name: l.name.clone(),
                    flags: l.flags,
                    mtu: l.mtu,
                    link: l.link.filter(|&x| x != l.ifindex),
                    operstate: l.operstate,
                    txqlen: l.txqlen,
                    address: l.address.clone(),
                    link_type: l.link_type,
                    ..LinkInfo::default()
                };
                print_linkinfo(&mut self.p, &self.a, st, &v6, false);
            } else {
                print_linkinfo(&mut self.p, &self.a, st, l, false);
            }
        }
        if st.family != AF_PACKET {
            self.p.open_array(Some("addr_info"), "");
        }
    }

    /// The addr loop's per-link end: closes `addr_info`, the brief line, `-s`'s counters.
    fn end_link(&mut self, st: &Stash) {
        let Some(i) = self.cur.take() else { return };
        if st.family != AF_PACKET {
            self.p.close_array("");
        }
        let o = &self.a.opts;
        if o.brief && st.family != AF_PACKET {
            self.p.text("\n");
        }
        // print_link_stats after the addresses (res > 0: the link block was printed); an
        // AF_INET6 link dump has no counters, and the newline still comes
        if o.stats > 0
            && !o.brief
            && !o.oneline
            && self.a.sel.label.is_none()
            && let Some(l) = st.links.iter().find(|l| l.ifindex == i)
        {
            if st.family != AF_INET6
                && let Some(s) = &l.stats
            {
                print_stats64(&mut self.p, o.stats, s, l.carrier_changes, "stats64");
            }
            self.p.nl();
        }
        self.p.close_obj();
    }

    /// The shown links before `upto` (all with `None`) that have no address at all: ip
    /// prints them with an empty address list.
    fn bare_links_before(&mut self, st: &Stash, upto: Option<u32>) {
        while self.done < st.shown.len() {
            let i = st.shown[self.done];
            if Some(i) == upto {
                return;
            }
            self.done += 1;
            if st.bare_links.contains(&i) {
                self.begin_link(st, i);
                self.end_link(st);
            }
        }
    }
}

const IFF_UP: u32 = 0x1;
const IFF_POINTOPOINT: u32 = 0x10;

/// `print_name_and_link`; returns M-DOWN (the peer is down).
fn print_name_and_link(p: &mut P, fmt_brief: bool, st: &Stash, l: &LinkInfo) -> bool {
    let mut name = l.name.clone();
    let mut mdown = false;
    if let Some(iflink) = l.link {
        if iflink != 0 {
            if l.link_netnsid.is_some() {
                if p.is_json() {
                    p.json(Some("link_index"), J::U(iflink.into()));
                } else {
                    name = format!("{name}@if{iflink}");
                }
            } else {
                let peer = st.links.iter().find(|x| x.ifindex == iflink);
                let pname = peer.map_or_else(|| format!("if{iflink}"), |x| x.name.clone());
                if p.is_json() {
                    p.json(Some("link"), J::Str(&pname));
                } else {
                    name = format!("{name}@{pname}");
                }
                mdown = peer.is_some_and(|x| x.flags & IFF_UP == 0);
            }
        } else if p.is_json() {
            p.json(Some("link"), J::Null);
        } else {
            name = format!("{name}@NONE");
        }
    }
    let text = if fmt_brief {
        format!("{name:<16} ")
    } else {
        format!("{name}: ")
    };
    p.any(Some("ifname"), &text, J::Str(&name));
    mdown
}

/// `print_link_flags`.
fn print_link_flags(p: &mut P, flags: u32, mdown: bool) {
    p.open_array(Some("flags"), "<");
    let names = net::link_flag_names(flags);
    for (k, n) in names.iter().enumerate() {
        let last = k + 1 == names.len();
        let t = if last { n.clone() } else { format!("{n},") };
        p.any(None, &t, J::Str(n));
    }
    if mdown {
        p.any(None, ",M-DOWN", J::Str("M-DOWN"));
    }
    p.close_array("> ");
}

/// `print_operstate`.
fn print_operstate(p: &mut P, brief: bool, s: u8) {
    if s > 6 {
        if p.is_json() {
            p.json(Some("operstate_index"), J::U(s.into()));
        } else {
            p.text(&format!("state {s:#x} "));
        }
        return;
    }
    let n = net::operstate_name(s);
    if brief {
        p.any(Some("operstate"), &format!("{n:<14} "), J::Str(&n));
    } else {
        p.any(Some("operstate"), &format!("state {n} "), J::Str(&n));
    }
}

/// `print_linkinfo`: `do_link` for `ip link`, not for `ip addr`. Returns 0 when the label
/// filter hides the link block (ip still prints its addresses).
fn print_linkinfo(p: &mut P, a: &IpArgs, st: &Stash, l: &LinkInfo, do_link: bool) -> i32 {
    let o = &a.opts;
    if a.sel.label.is_some() {
        return 0;
    }
    let family = if do_link { AF_PACKET } else { st.family };
    if o.brief {
        let mdown = print_name_and_link(p, true, st, l);
        if let Some(s) = l.operstate {
            print_operstate(p, true, s);
        }
        if family == AF_PACKET {
            if let Some(ad) = &l.address {
                let s = net::hw_addr(ad);
                p.any(Some("address"), &format!("{s} "), J::Str(&s));
            }
            print_link_flags(p, l.flags, mdown);
            p.text("\n");
        }
        return 0;
    }
    p.any(
        Some("ifindex"),
        &format!("{}: ", l.ifindex),
        J::U(l.ifindex.into()),
    );
    let mdown = print_name_and_link(p, false, st, l);
    print_link_flags(p, l.flags, mdown);
    if let Some(m) = l.mtu {
        p.any(Some("mtu"), &format!("mtu {m} "), J::U(m.into()));
    }
    if let Some(q) = &l.qdisc {
        p.any(Some("qdisc"), &format!("qdisc {q} "), J::Str(q));
    }
    if let Some(m) = l.master {
        let n = st
            .links
            .iter()
            .find(|x| x.ifindex == m)
            .map_or_else(|| format!("if{m}"), |x| x.name.clone());
        p.any(Some("master"), &format!("master {n} "), J::Str(&n));
    }
    if let Some(s) = l.operstate {
        print_operstate(p, false, s);
    }
    if do_link && let Some(m) = l.linkmode {
        match m {
            0 => p.any(Some("linkmode"), "mode DEFAULT ", J::Str("DEFAULT")),
            1 => p.any(Some("linkmode"), "mode DORMANT ", J::Str("DORMANT")),
            m => p.any(
                Some("linkmode_index"),
                &format!("mode {m} "),
                J::U(m.into()),
            ),
        }
    }
    if let Some(g) = l.group {
        let n = st
            .names
            .as_ref()
            .map_or_else(|| g.to_string(), |x| x.group(g));
        p.any(Some("group"), &format!("group {n} "), J::Str(&n));
    }
    if let Some(q) = l.txqlen
        && q != 0
    {
        p.any(Some("txqlen"), &format!("qlen {q}"), J::U(q.into()));
    }
    if family == 0 || family == AF_PACKET || o.details > 0 {
        p.nl();
        let t = net::link_type_name(l.link_type);
        p.any(Some("link_type"), &format!("    link/{t} "), J::Str(&t));
        if let Some(ad) = &l.address {
            let s = net::hw_addr(ad);
            p.any(Some("address"), &s, J::Str(&s));
        }
        if let Some(b) = &l.broadcast {
            if l.flags & IFF_POINTOPOINT != 0 {
                p.text(" peer ");
                p.json(Some("link_pointtopoint"), J::Bool(true));
            } else {
                p.text(" brd ");
            }
            let s = net::hw_addr(b);
            p.any(Some("broadcast"), &s, J::Str(&s));
        }
        if let Some(pa) = &l.perm_address
            && l.address.as_ref() != Some(pa)
        {
            p.text(" permaddr ");
            let s = net::hw_addr(pa);
            p.any(Some("permaddr"), &s, J::Str(&s));
        }
    }
    if let Some(id) = l.link_netnsid {
        if p.is_json() {
            p.json(Some("link_netnsid"), J::I(id.into()));
        } else if id >= 0 {
            p.text(&format!(" link-netnsid {id}"));
        } else {
            p.text(" link-netnsid unknown");
        }
    }
    if o.details > 0 {
        if let Some(v) = l.promiscuity {
            p.any(
                Some("promiscuity"),
                &format!(" promiscuity {v} "),
                J::U(v.into()),
            );
        }
        if let Some(v) = l.allmulti {
            p.any(Some("allmulti"), &format!(" allmulti {v} "), J::U(v.into()));
        }
        if let Some(v) = l.min_mtu {
            p.any(Some("min_mtu"), &format!("minmtu {v} "), J::U(v.into()));
        }
        if let Some(v) = l.max_mtu {
            p.any(Some("max_mtu"), &format!("maxmtu {v} "), J::U(v.into()));
        }
        if l.kind.is_some() || l.port_kind.is_some() {
            p.open_obj(Some("linkinfo"));
            if let Some(k) = &l.kind {
                p.nl();
                p.any(Some("info_kind"), &format!("    {k} "), J::Str(k));
            }
            if let Some(k) = &l.port_kind {
                p.nl();
                p.any(
                    Some("info_slave_kind"),
                    &format!("    {k}_slave "),
                    J::Str(k),
                );
            }
            p.close_obj();
        }
        if do_link && let Some(m) = l.addrgenmode {
            let n = match m {
                0 => "eui64".to_string(),
                1 => "none".into(),
                2 => "stable_secret".into(),
                3 => "random".into(),
                m => format!("{m:#04x}"),
            };
            p.any(
                Some("inet6_addr_gen_mode"),
                &format!("addrgenmode {n} "),
                J::Str(&n),
            );
        }
        let u = |p: &mut P, k: &str, t: &str, v: Option<u32>| {
            if let Some(v) = v {
                p.any(Some(k), &format!("{t} {v} "), J::U(v.into()));
            }
        };
        u(p, "num_tx_queues", "numtxqueues", l.num_tx_queues);
        u(p, "num_rx_queues", "numrxqueues", l.num_rx_queues);
        u(p, "gso_max_size", "gso_max_size", l.gso_max_size);
        u(p, "gso_max_segs", "gso_max_segs", l.gso_max_segs);
        u(p, "tso_max_size", "tso_max_size", l.tso_max_size);
        u(p, "tso_max_segs", "tso_max_segs", l.tso_max_segs);
        u(p, "gro_max_size", "gro_max_size", l.gro_max_size);
    }
    if (do_link || o.details > 0)
        && let Some(al) = &l.alias
    {
        let sl = p.sl;
        p.text(&format!("{sl}    "));
        p.any(Some("ifalias"), &format!("alias {al}"), J::Str(al));
    }
    if do_link
        && o.stats > 0
        && let Some(s) = &l.stats
    {
        p.nl();
        print_stats64(p, o.stats, s, l.carrier_changes, "stats64");
    }
    print_altnames(p, l);
    p.text("\n");
    1
}

fn print_altnames(p: &mut P, l: &LinkInfo) {
    if l.altnames.is_empty() {
        return;
    }
    if p.is_json() {
        p.open_array(Some("altnames"), "");
        for n in &l.altnames {
            p.json(None, J::Str(n));
        }
        p.close_array("");
    } else {
        let sl = p.sl;
        for n in &l.altnames {
            p.text(&format!("{sl}    altname {n}"));
        }
    }
}

/// `size_columns`: each column as wide as its widest number.
fn size_columns(cols: &mut [usize], vals: &[u64]) {
    for (c, v) in cols.iter_mut().zip(vals) {
        let len = v.to_string().len();
        if len > *c {
            *c = len;
        }
    }
}

fn num(w: usize, v: u64) -> String {
    format!("{v:>w$} ")
}

/// `print_stats64`.
fn print_stats64(p: &mut P, stats: u8, s: &LinkStats, carrier_changes: Option<u32>, what: &str) {
    if p.is_json() {
        p.open_obj(Some(what));
        p.open_obj(Some("rx"));
        for (k, v) in [
            ("bytes", s.rx_bytes),
            ("packets", s.rx_packets),
            ("errors", s.rx_errors),
            ("dropped", s.rx_dropped),
            ("over_errors", s.rx_over_errors),
            ("multicast", s.multicast),
        ] {
            p.json(Some(k), J::U(v));
        }
        if s.rx_compressed != 0 {
            p.json(Some("compressed"), J::U(s.rx_compressed));
        }
        if stats > 1 {
            for (k, v) in [
                ("length_errors", s.rx_length_errors),
                ("crc_errors", s.rx_crc_errors),
                ("frame_errors", s.rx_frame_errors),
                ("fifo_errors", s.rx_fifo_errors),
                ("missed_errors", s.rx_missed_errors),
            ] {
                p.json(Some(k), J::U(v));
            }
            if s.rx_nohandler != 0 {
                p.json(Some("nohandler"), J::U(s.rx_nohandler));
            }
            if s.rx_otherhost_dropped != 0 {
                p.json(Some("otherhost"), J::U(s.rx_otherhost_dropped));
            }
        }
        p.close_obj();
        p.open_obj(Some("tx"));
        for (k, v) in [
            ("bytes", s.tx_bytes),
            ("packets", s.tx_packets),
            ("errors", s.tx_errors),
            ("dropped", s.tx_dropped),
            ("carrier_errors", s.tx_carrier_errors),
            ("collisions", s.collisions),
        ] {
            p.json(Some(k), J::U(v));
        }
        if s.tx_compressed != 0 {
            p.json(Some("compressed"), J::U(s.tx_compressed));
        }
        if stats > 1 {
            for (k, v) in [
                ("aborted_errors", s.tx_aborted_errors),
                ("fifo_errors", s.tx_fifo_errors),
                ("window_errors", s.tx_window_errors),
                ("heartbeat_errors", s.tx_heartbeat_errors),
            ] {
                p.json(Some(k), J::U(v));
            }
            if let Some(c) = carrier_changes {
                p.json(Some("carrier_changes"), J::U(c.into()));
            }
        }
        p.close_obj();
        p.close_obj();
        return;
    }
    let mut cols = [10usize, 7, 6, 7, 7, 7, 10, 9];
    size_columns(
        &mut cols,
        &[
            s.rx_bytes,
            s.rx_packets,
            s.rx_errors,
            s.rx_dropped,
            s.rx_missed_errors,
            s.multicast,
            s.rx_compressed,
            0,
        ],
    );
    if stats > 1 {
        size_columns(
            &mut cols,
            &[
                0,
                s.rx_length_errors,
                s.rx_crc_errors,
                s.rx_frame_errors,
                s.rx_fifo_errors,
                s.rx_over_errors,
                s.rx_nohandler,
                s.rx_otherhost_dropped,
            ],
        );
    }
    size_columns(
        &mut cols,
        &[
            s.tx_bytes,
            s.tx_packets,
            s.tx_errors,
            s.tx_dropped,
            s.tx_carrier_errors,
            s.collisions,
            s.tx_compressed,
            0,
        ],
    );
    let cc = carrier_changes.unwrap_or(0) as u64;
    if stats > 1 {
        size_columns(
            &mut cols,
            &[
                0,
                0,
                s.tx_aborted_errors,
                s.tx_fifo_errors,
                s.tx_window_errors,
                s.tx_heartbeat_errors,
                cc,
                0,
            ],
        );
    }
    let sl = p.sl;
    let c = cols;
    let mut t = String::new();
    t.push_str(&format!(
        "    RX: {:>w0$} {:>w1$} {:>w2$} {:>w3$} {:>w4$} {:>w5$} {:>w6$}{sl}",
        "bytes",
        "packets",
        "errors",
        "dropped",
        "missed",
        "mcast",
        if s.rx_compressed != 0 {
            "compressed"
        } else {
            ""
        },
        w0 = c[0] - 4,
        w1 = c[1],
        w2 = c[2],
        w3 = c[3],
        w4 = c[4],
        w5 = c[5],
        w6 = c[6],
    ));
    t.push_str("    ");
    for (w, v) in [
        (c[0], s.rx_bytes),
        (c[1], s.rx_packets),
        (c[2], s.rx_errors),
        (c[3], s.rx_dropped),
        (c[4], s.rx_missed_errors),
        (c[5], s.multicast),
    ] {
        t.push_str(&num(w, v));
    }
    if s.rx_compressed != 0 {
        t.push_str(&num(c[6], s.rx_compressed));
    }
    if stats > 1 {
        t.push_str(sl);
        let (nh_w, nh) = if s.rx_nohandler != 0 {
            (c[6] + 1, " nohandler")
        } else {
            (0, "")
        };
        let (oh_w, oh) = if s.rx_otherhost_dropped != 0 {
            (c[7] + 1, " otherhost")
        } else {
            (0, "")
        };
        t.push_str(&format!(
            "    RX errors:{:>w0$} {:>w1$} {:>w2$} {:>w3$} {:>w4$} {:>w5$}{:>w6$}{:>w7$}{sl}",
            "",
            "length",
            "crc",
            "frame",
            "fifo",
            "overrun",
            nh,
            oh,
            w0 = c[0] - 10,
            w1 = c[1],
            w2 = c[2],
            w3 = c[3],
            w4 = c[4],
            w5 = c[5],
            w6 = nh_w,
            w7 = oh_w,
        ));
        t.push_str(&" ".repeat(c[0] + 5));
        for (w, v) in [
            (c[1], s.rx_length_errors),
            (c[2], s.rx_crc_errors),
            (c[3], s.rx_frame_errors),
            (c[4], s.rx_fifo_errors),
            (c[5], s.rx_over_errors),
        ] {
            t.push_str(&num(w, v));
        }
        if s.rx_nohandler != 0 {
            t.push_str(&num(c[6], s.rx_nohandler));
        }
        if s.rx_otherhost_dropped != 0 {
            t.push_str(&num(c[7], s.rx_otherhost_dropped));
        }
    }
    t.push_str(sl);
    t.push_str(&format!(
        "    TX: {:>w0$} {:>w1$} {:>w2$} {:>w3$} {:>w4$} {:>w5$} {:>w6$}{sl}",
        "bytes",
        "packets",
        "errors",
        "dropped",
        "carrier",
        "collsns",
        if s.tx_compressed != 0 {
            "compressed"
        } else {
            ""
        },
        w0 = c[0] - 4,
        w1 = c[1],
        w2 = c[2],
        w3 = c[3],
        w4 = c[4],
        w5 = c[5],
        w6 = c[6],
    ));
    t.push_str("    ");
    for (w, v) in [
        (c[0], s.tx_bytes),
        (c[1], s.tx_packets),
        (c[2], s.tx_errors),
        (c[3], s.tx_dropped),
        (c[4], s.tx_carrier_errors),
        (c[5], s.collisions),
    ] {
        t.push_str(&num(w, v));
    }
    if s.tx_compressed != 0 {
        t.push_str(&num(c[6], s.tx_compressed));
    }
    if stats > 1 {
        t.push_str(sl);
        t.push_str(&format!(
            "    TX errors:{:>w0$} {:>w1$} {:>w2$} {:>w3$} {:>w4$} {:>w5$}{sl}",
            "",
            "aborted",
            "fifo",
            "window",
            "heartbt",
            if carrier_changes.is_some() {
                "transns"
            } else {
                ""
            },
            w0 = c[0] - 10,
            w1 = c[1],
            w2 = c[2],
            w3 = c[3],
            w4 = c[4],
            w5 = c[5],
        ));
        t.push_str(&" ".repeat(c[0] + 5));
        for (w, v) in [
            (c[1], s.tx_aborted_errors),
            (c[2], s.tx_fifo_errors),
            (c[3], s.tx_window_errors),
            (c[4], s.tx_heartbeat_errors),
        ] {
            t.push_str(&num(w, v));
        }
        if let Some(cc) = carrier_changes {
            t.push_str(&num(c[5], cc.into()));
        }
    }
    p.text(&t);
}

/// `print_addrinfo`, from an address row.
fn print_addr_row(p: &mut P, a: &IpArgs, st: &Stash, r: &RowRef<'_>) {
    let o = &a.opts;
    p.open_obj(None);
    let fam = str_of(r, "family").unwrap_or("");
    let family: u8 = if fam == "inet6" { AF_INET6 } else { 2 };
    if !o.brief {
        if o.oneline {
            let i = u_of(r, "ifindex").unwrap_or(0);
            let dev = st
                .links
                .iter()
                .find(|l| l.ifindex as u64 == i)
                .map_or("", |l| l.name.as_str());
            if p.is_json() {
                p.json(Some("index"), J::U(i));
                p.json(Some("dev"), J::Str(dev));
            } else {
                p.text(&format!("{i}: {dev}"));
            }
        }
        p.any(Some("family"), &format!("    {fam} "), J::Str(fam));
    }
    if let Some(local) = str_of(r, "local") {
        p.any(Some("local"), local, J::Str(local));
        if let Some(peer) = str_of(r, "peer") {
            p.text(" peer ");
            p.any(Some("address"), peer, J::Str(peer));
        }
        let pl = u_of(r, "prefixlen").unwrap_or(0);
        p.any(Some("prefixlen"), &format!("/{pl} "), J::U(pl));
        if let Some(m) = u_of(r, "metric") {
            p.any(Some("metric"), &format!("metric {m} "), J::U(m));
        }
    }
    if o.brief {
        p.close_obj();
        return;
    }
    if let Some(b) = str_of(r, "broadcast") {
        p.text("brd ");
        p.any(Some("broadcast"), &format!("{b} "), J::Str(b));
    }
    let scope = str_of(r, "scope").unwrap_or("global");
    p.any(Some("scope"), &format!("scope {scope} "), J::Str(scope));
    for f in list_of(r, "flags") {
        if let Some(hex) = f.strip_prefix("flags ") {
            if p.is_json() {
                p.json(Some("ifa_flags"), J::Str(hex));
            } else {
                p.text(&format!("{f} "));
            }
        } else if f == "dynamic" || (f == "temporary" && family == AF_INET6) {
            p.any(Some(&f), &format!("{f} "), J::Bool(true));
        } else {
            p.text(&format!("{f} "));
            p.json(Some(&f), J::Bool(true));
        }
    }
    if let Some(l) = str_of(r, "label") {
        p.any(Some("label"), l, J::Str(l));
    }
    if let (Some(v), Some(pf)) = (u_of(r, "valid_lft"), u_of(r, "preferred_lft")) {
        const FOREVER: u64 = u32::MAX as u64;
        p.nl();
        p.text("       valid_lft ");
        if v == FOREVER {
            p.json(Some("valid_life_time"), J::U(FOREVER));
            p.text("forever");
        } else {
            p.any(Some("valid_life_time"), &format!("{v}sec"), J::U(v));
        }
        p.text(" preferred_lft ");
        if pf == FOREVER {
            p.json(Some("preferred_life_time"), J::U(FOREVER));
            p.text("forever");
        } else if list_of(r, "flags").iter().any(|f| f == "deprecated") {
            let s = pf as u32 as i32;
            p.any(
                Some("preferred_life_time"),
                &format!("{s}sec"),
                J::I(s.into()),
            );
        } else {
            p.any(Some("preferred_life_time"), &format!("{pf}sec"), J::U(pf));
        }
    }
    p.text("\n");
    p.close_obj();
}

/// `print_route`, from a route row.
fn print_route_row(p: &mut P, a: &IpArgs, r: &RowRef<'_>) {
    let o = &a.opts;
    let s = &a.sel;
    p.open_obj(None);
    let ty = str_of(r, "type").unwrap_or("unicast");
    if ty != "unicast" || o.details > 0 {
        p.any(Some("type"), &format!("{ty} "), J::Str(ty));
    }
    let dst = str_of(r, "dst").unwrap_or("default");
    p.any(Some("dst"), &format!("{dst} "), J::Str(dst));
    let tos = u_of(r, "tos").unwrap_or(0);
    if tos != 0 {
        let t = format!("0x{tos:02x}");
        p.any(Some("tos"), &format!("tos {t} "), J::Str(&t));
    }
    if let Some(g) = str_of(r, "gateway") {
        p.text("via ");
        p.any(Some("gateway"), &format!("{g} "), J::Str(g));
    }
    if s.dev.is_none()
        && let Some(d) = str_of(r, "dev")
    {
        if p.is_json() {
            p.json(Some("dev"), J::Str(d));
        } else {
            p.text(&format!("dev {d} "));
        }
    }
    let table = str_of(r, "table").unwrap_or("main");
    let all = matches!(s.table, Some(crate::args::Table::All));
    if all && (table != "main" || o.details > 0) {
        p.any(Some("table"), &format!("table {table} "), J::Str(table));
    }
    if !list_of(r, "flags").iter().any(|f| f == "cloned") {
        let proto = str_of(r, "protocol").unwrap_or("boot");
        if (proto != "boot" || o.details > 0) && s.proto.as_deref().is_none_or(|p| p == "all") {
            p.any(Some("protocol"), &format!("proto {proto} "), J::Str(proto));
        }
        let scope = str_of(r, "scope").unwrap_or("global");
        if (scope != "global" || o.details > 0) && s.scope.as_deref().is_none_or(|p| p == "all") {
            p.any(Some("scope"), &format!("scope {scope} "), J::Str(scope));
        }
    }
    if let Some(ps) = str_of(r, "prefsrc") {
        if p.is_json() {
            p.json(Some("prefsrc"), J::Str(ps));
        } else {
            p.text(&format!("src {ps} "));
        }
    }
    if let Some(m) = u_of(r, "metric") {
        p.any(Some("metric"), &format!("metric {m} "), J::U(m));
    }
    p.open_array(Some("flags"), "");
    for f in list_of(r, "flags") {
        p.any(None, &format!("{f} "), J::Str(&f));
    }
    p.close_array("");
    // print_rta_cacheinfo: `expires Nsec`
    if let Some(e) = u_of(r, "expires")
        && e != 0
    {
        p.any(Some("expires"), &format!("expires {e}sec "), J::I(e as i64));
    }
    // print_rta_metrics: each `name [lock] value`; in JSON one object in a "metrics" array
    let metrics = list_of(r, "metrics");
    if !metrics.is_empty() {
        p.open_array(Some("metrics"), "");
        p.open_obj(None);
        for m in &metrics {
            p.text(&format!("{m} "));
            if p.is_json() {
                let w: Vec<&str> = m.split(' ').filter(|x| *x != "lock").collect();
                let (k, v) = (w[0], w.get(1).copied().unwrap_or(""));
                let key = if k == "congctl" { "congestion" } else { k };
                let num = v
                    .strip_suffix("ms")
                    .and_then(|x| x.parse::<u64>().ok())
                    .or_else(|| {
                        v.strip_suffix('s')
                            .and_then(|x| x.parse::<f64>().ok())
                            .map(|x| (x * 1e3) as u64)
                    })
                    .or_else(|| v.parse::<u64>().ok());
                match num {
                    Some(n) => p.json(Some(key), J::U(n)),
                    None => p.json(Some(key), J::Str(v)),
                }
            }
        }
        p.close_obj();
        p.close_array("");
    }
    if let Some(pref) = str_of(r, "pref") {
        p.any(Some("pref"), &format!("pref {pref}"), J::Str(pref));
    }
    // print_rta_multipath
    let hops = list_of(r, "nexthops");
    if !hops.is_empty() {
        p.open_array(Some("nexthops"), "");
        for h in &hops {
            p.open_obj(None);
            let sl = p.sl;
            p.text(&format!("{sl}\tnexthop "));
            let w: Vec<&str> = h.split(' ').collect();
            let mut k = 0;
            let mut flags: Vec<&str> = Vec::new();
            while k < w.len() {
                match w[k] {
                    "via" if k + 1 < w.len() => {
                        p.text("via ");
                        p.any(Some("gateway"), &format!("{} ", w[k + 1]), J::Str(w[k + 1]));
                        k += 2;
                    }
                    "dev" if k + 1 < w.len() => {
                        p.any(Some("dev"), &format!("dev {} ", w[k + 1]), J::Str(w[k + 1]));
                        k += 2;
                    }
                    "weight" if k + 1 < w.len() => {
                        let n: i64 = w[k + 1].parse().unwrap_or(0);
                        p.any(Some("weight"), &format!("weight {n} "), J::I(n));
                        k += 2;
                    }
                    f => {
                        flags.push(f);
                        k += 1;
                    }
                }
            }
            p.open_array(Some("flags"), "");
            for f in flags {
                p.any(None, &format!("{f} "), J::Str(f));
            }
            p.close_array("");
            p.close_obj();
        }
        p.close_array("");
    }
    p.text("\n");
    p.close_obj();
}

/// `print_neigh`, from a neighbour row.
fn print_neigh_row(p: &mut P, a: &IpArgs, r: &RowRef<'_>) {
    let o = &a.opts;
    p.open_obj(None);
    let dst = str_of(r, "dst");
    let dev = str_of(r, "dev");
    let ll = str_of(r, "lladdr");
    if o.brief {
        if let Some(d) = dst {
            p.any(Some("dst"), &format!("{d:<39} "), J::Str(d));
        }
        if a.sel.dev.is_none()
            && let Some(d) = dev
        {
            p.any(Some("dev"), &format!("{d:<16} "), J::Str(d));
        }
        if let Some(l) = ll {
            p.any(Some("lladdr"), l, J::Str(l));
        }
        p.text("\n");
        p.close_obj();
        return;
    }
    if let Some(d) = dst {
        p.any(Some("dst"), &format!("{d} "), J::Str(d));
    }
    if a.sel.dev.is_none()
        && let Some(d) = dev
    {
        p.text("dev ");
        p.any(Some("dev"), &format!("{d} "), J::Str(d));
    }
    if let Some(l) = ll {
        p.text("lladdr ");
        p.any(Some("lladdr"), &format!("{l} "), J::Str(l));
    }
    if matches!(r.get_named("router"), Some(Value::Bool(true))) {
        p.any(Some("router"), "router ", J::Null);
    }
    if o.stats > 0 {
        // print_cacheinfo: seconds (clock ticks / USER_HZ, truncated)
        let secs = |k: &str| match r.get_named(k) {
            Some(Value::Dur(ns)) => Some((*ns / 1_000_000_000) as u64),
            _ => None,
        };
        if let (Some(u), Some(c), Some(up)) = (secs("used"), secs("confirmed"), secs("updated")) {
            if let Some(rc) = u_of(r, "refcnt")
                && rc != 0
            {
                p.any(Some("refcnt"), &format!(" ref {rc}"), J::U(rc));
            }
            p.any(Some("used"), &format!(" used {u}"), J::U(u));
            p.any(Some("confirmed"), &format!("/{c}"), J::U(c));
            p.any(Some("updated"), &format!("/{up}"), J::U(up));
        }
        if let Some(n) = u_of(r, "probes") {
            p.any(Some("probes"), &format!("probes {n} "), J::U(n));
        }
    }
    let states = list_of(r, "state");
    if !(states.len() == 1 && states[0] == "NONE") {
        p.open_array(Some("state"), "");
        for s in &states {
            p.any(None, &format!("{s} "), J::Str(s));
        }
        p.close_array("");
    }
    // NDA_PROTOCOL 0 is not printed
    if let Some(pr) = str_of(r, "protocol")
        && pr != "unspec"
    {
        p.any(Some("protocol"), &format!("proto {pr} "), J::Str(pr));
    }
    p.text("\n");
    p.close_obj();
}
