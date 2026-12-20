//! rtnetlink replies (links, addresses, routes, neighbours) decoded with
//! `netlink-packet-route` (docs/03 §8.6) into plain values: numbers stay the kernel's
//! (`IFF_*`, `ARPHRD_*`, `RT_SCOPE_*`, `RTPROT_*`, `RTN_*`, `NUD_*`), so the applets name
//! them as iproute2 does and a platform without these constants can leave them out.

use super::Replies;
use super::route_types::{AddrInfo, LinkInfo, LinkStats, NeighInfo, RouteInfo};
use netlink_packet_core::{NetlinkDeserializable, NetlinkHeader};
use netlink_packet_route::{
    RouteNetlinkMessage,
    address::AddressAttribute,
    link::{LinkAttribute, LinkInfo as NlLinkInfo},
    neighbour::{NeighbourAddress, NeighbourAttribute},
    route::{RouteAddress, RouteAttribute, RouteMetric},
};
use std::io;
use std::net::IpAddr;

fn decode(r: &Replies) -> io::Result<Vec<RouteNetlinkMessage>> {
    r.iter()
        .map(|(ty, p)| {
            let mut h = NetlinkHeader::default();
            h.message_type = *ty;
            RouteNetlinkMessage::deserialize(&h, p)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("rtnetlink: {e}")))
        })
        .collect()
}

fn route_ip(a: &RouteAddress) -> Option<IpAddr> {
    match a {
        RouteAddress::Inet(v) => Some((*v).into()),
        RouteAddress::Inet6(v) => Some((*v).into()),
        _ => None,
    }
}

pub(super) fn links(r: &Replies) -> io::Result<Vec<LinkInfo>> {
    let mut out = Vec::new();
    for m in decode(r)? {
        let RouteNetlinkMessage::NewLink(m) = m else {
            continue;
        };
        let mut l = LinkInfo {
            ifindex: m.header.index,
            flags: m.header.flags.bits(),
            link_type: m.header.link_layer_type.into(),
            ..LinkInfo::default()
        };
        for a in m.attributes {
            match a {
                LinkAttribute::IfName(n) => l.name = n,
                LinkAttribute::Mtu(v) => l.mtu = Some(v),
                LinkAttribute::Qdisc(v) => l.qdisc = Some(v),
                LinkAttribute::OperState(v) => l.operstate = Some(v.into()),
                LinkAttribute::Mode(v) => l.linkmode = Some(v.into()),
                LinkAttribute::Group(v) => l.group = Some(v),
                LinkAttribute::TxQueueLen(v) => l.txqlen = Some(v),
                LinkAttribute::Address(v) => l.address = Some(v),
                LinkAttribute::Broadcast(v) => l.broadcast = Some(v),
                LinkAttribute::PermAddress(v) => l.perm_address = Some(v),
                LinkAttribute::Link(v) => l.link = Some(v),
                LinkAttribute::LinkNetNsId(v) => l.link_netnsid = Some(v),
                LinkAttribute::Controller(v) => l.master = Some(v),
                LinkAttribute::IfAlias(v) => l.alias = Some(v),
                LinkAttribute::Promiscuity(v) => l.promiscuity = Some(v),
                LinkAttribute::AllMulticast(v) => l.allmulti = Some(v),
                LinkAttribute::MinMtu(v) => l.min_mtu = Some(v),
                LinkAttribute::MaxMtu(v) => l.max_mtu = Some(v),
                LinkAttribute::NumTxQueues(v) => l.num_tx_queues = Some(v),
                LinkAttribute::NumRxQueues(v) => l.num_rx_queues = Some(v),
                LinkAttribute::GsoMaxSize(v) => l.gso_max_size = Some(v),
                LinkAttribute::GsoMaxSegs(v) => l.gso_max_segs = Some(v),
                LinkAttribute::GroMaxSize(v) => l.gro_max_size = Some(v),
                LinkAttribute::TsoMaxSize(v) => l.tso_max_size = Some(v),
                LinkAttribute::TsoMaxSegs(v) => l.tso_max_segs = Some(v),
                LinkAttribute::CarrierChanges(v) => l.carrier_changes = Some(v),
                LinkAttribute::AfSpecUnspec(specs) => {
                    use netlink_packet_route::link::{AfSpecInet6, AfSpecUnspec};
                    for sp in specs {
                        if let AfSpecUnspec::Inet6(v6) = sp {
                            for x in v6 {
                                if let AfSpecInet6::AddrGenMode(m) = x {
                                    l.addrgenmode = Some(u8::from(&m));
                                }
                            }
                        }
                    }
                }
                LinkAttribute::PropList(props) => {
                    for p in props {
                        if let netlink_packet_route::link::Prop::AltIfName(n) = p {
                            l.altnames.push(n);
                        }
                    }
                }
                LinkAttribute::LinkInfo(infos) => {
                    for i in infos {
                        match i {
                            NlLinkInfo::Kind(k) => l.kind = Some(k.to_string()),
                            NlLinkInfo::PortKind(k) => l.port_kind = Some(k.to_string()),
                            _ => {}
                        }
                    }
                }
                LinkAttribute::Stats64(s) => {
                    l.stats = Some(LinkStats {
                        rx_packets: s.rx_packets,
                        tx_packets: s.tx_packets,
                        rx_bytes: s.rx_bytes,
                        tx_bytes: s.tx_bytes,
                        rx_errors: s.rx_errors,
                        tx_errors: s.tx_errors,
                        rx_dropped: s.rx_dropped,
                        tx_dropped: s.tx_dropped,
                        multicast: s.multicast,
                        collisions: s.collisions,
                        rx_length_errors: s.rx_length_errors,
                        rx_over_errors: s.rx_over_errors,
                        rx_crc_errors: s.rx_crc_errors,
                        rx_frame_errors: s.rx_frame_errors,
                        rx_fifo_errors: s.rx_fifo_errors,
                        rx_missed_errors: s.rx_missed_errors,
                        tx_aborted_errors: s.tx_aborted_errors,
                        tx_carrier_errors: s.tx_carrier_errors,
                        tx_fifo_errors: s.tx_fifo_errors,
                        tx_heartbeat_errors: s.tx_heartbeat_errors,
                        tx_window_errors: s.tx_window_errors,
                        rx_compressed: s.rx_compressed,
                        tx_compressed: s.tx_compressed,
                        rx_nohandler: s.rx_nohandler,
                        rx_otherhost_dropped: s.rx_otherhost_dropped,
                    })
                }
                _ => {}
            }
        }
        out.push(l);
    }
    out.sort_by_key(|l| l.ifindex);
    Ok(out)
}

pub(super) fn addrs(r: &Replies) -> io::Result<Vec<AddrInfo>> {
    let mut out = Vec::new();
    for m in decode(r)? {
        let RouteNetlinkMessage::NewAddress(m) = m else {
            continue;
        };
        let mut a = AddrInfo {
            ifindex: m.header.index,
            family: m.header.family.into(),
            prefixlen: m.header.prefix_len,
            scope: m.header.scope.into(),
            flags: m.header.flags.bits() as u32,
            ..AddrInfo::default()
        };
        let mut address = None;
        for at in m.attributes {
            match at {
                AddressAttribute::Address(v) => address = Some(v),
                AddressAttribute::Local(v) => a.local = Some(v),
                AddressAttribute::Label(v) => a.label = Some(v),
                AddressAttribute::Broadcast(v) => a.broadcast = Some(v.into()),
                AddressAttribute::CacheInfo(c) => {
                    a.valid_lft = Some(c.ifa_valid);
                    a.preferred_lft = Some(c.ifa_preferred);
                }
                AddressAttribute::Flags(f) => a.flags = f.bits(),
                AddressAttribute::RoutePriority(v) => a.metric = Some(v),
                AddressAttribute::Protocol(p) => a.protocol = Some(p.into()),
                _ => {}
            }
        }
        match (a.local, address) {
            (None, x) => a.local = x,
            (Some(l), Some(x)) if l != x => a.peer = Some(x),
            _ => {}
        }
        out.push(a);
    }
    Ok(out)
}

pub(super) fn routes(r: &Replies) -> io::Result<Vec<RouteInfo>> {
    let mut out = Vec::new();
    for m in decode(r)? {
        let RouteNetlinkMessage::NewRoute(m) = m else {
            continue;
        };
        let h = &m.header;
        let mut rt = RouteInfo {
            family: h.address_family.into(),
            kind: h.kind.into(),
            dst_len: h.destination_prefix_length,
            src_len: h.source_prefix_length,
            tos: h.tos,
            table: h.table as u32,
            protocol: h.protocol.into(),
            scope: h.scope.into(),
            flags: h.flags.bits(),
            ..RouteInfo::default()
        };
        for a in m.attributes {
            match a {
                RouteAttribute::Destination(v) => rt.dst = route_ip(&v),
                RouteAttribute::Source(v) => rt.src = route_ip(&v),
                RouteAttribute::Gateway(v) => rt.gateway = route_ip(&v),
                RouteAttribute::PrefSource(v) => rt.prefsrc = route_ip(&v),
                RouteAttribute::Oif(v) => rt.oif = Some(v),
                RouteAttribute::Iif(v) => rt.iif = Some(v),
                RouteAttribute::Priority(v) => rt.priority = Some(v),
                RouteAttribute::Table(v) => rt.table = v,
                RouteAttribute::Preference(p) => rt.pref = Some(p.into()),
                RouteAttribute::Expires(v) => rt.expires = Some(v),
                RouteAttribute::Metrics(ms) => {
                    for x in ms {
                        let (id, v) = match x {
                            RouteMetric::Lock(v) => {
                                rt.metrics_lock = v;
                                continue;
                            }
                            RouteMetric::Mtu(v) => {
                                rt.mtu = Some(v);
                                (2, v)
                            }
                            RouteMetric::Window(v) => (3, v),
                            RouteMetric::Rtt(v) => (4, v),
                            RouteMetric::RttVar(v) => (5, v),
                            RouteMetric::SsThresh(v) => (6, v),
                            RouteMetric::Cwnd(v) => (7, v),
                            RouteMetric::Advmss(v) => (8, v),
                            RouteMetric::Reordering(v) => (9, v),
                            RouteMetric::Hoplimit(v) => (10, v),
                            RouteMetric::InitCwnd(v) => (11, v),
                            RouteMetric::Features(v) => (12, v),
                            RouteMetric::RtoMin(v) => (13, v),
                            RouteMetric::InitRwnd(v) => (14, v),
                            RouteMetric::QuickAck(v) => (15, v),
                            RouteMetric::CcAlgo(n) => {
                                rt.cc_algo = Some(n);
                                continue;
                            }
                            RouteMetric::FastopenNoCookie(v) => (17, v),
                            _ => continue,
                        };
                        rt.metrics.push((id, v));
                    }
                    rt.metrics.sort_by_key(|m| m.0);
                }
                RouteAttribute::CacheInfo(c) => {
                    rt.cache_expires = Some(c.expires as i32);
                    rt.cache_error = Some(c.error);
                }
                RouteAttribute::MultiPath(hops) => {
                    for nh in hops {
                        let gw = nh.attributes.iter().find_map(|a| match a {
                            RouteAttribute::Gateway(g) => route_ip(g),
                            _ => None,
                        });
                        rt.multipath.push((
                            gw,
                            nh.interface_index,
                            nh.hops as u16 + 1,
                            nh.flags.bits().into(),
                        ));
                    }
                }
                _ => {}
            }
        }
        out.push(rt);
    }
    Ok(out)
}

pub(super) fn neighbours(r: &Replies) -> io::Result<Vec<NeighInfo>> {
    let mut out = Vec::new();
    for m in decode(r)? {
        let RouteNetlinkMessage::NewNeighbour(m) = m else {
            continue;
        };
        let mut n = NeighInfo {
            family: m.header.family.into(),
            ifindex: m.header.ifindex,
            state: m.header.state.into(),
            flags: m.header.flags.bits(),
            ..NeighInfo::default()
        };
        for a in m.attributes {
            match a {
                NeighbourAttribute::Destination(d) => {
                    n.dst = match d {
                        NeighbourAddress::Inet(v) => Some(v.into()),
                        NeighbourAddress::Inet6(v) => Some(v.into()),
                        _ => None,
                    }
                }
                NeighbourAttribute::LinkLayerAddress(v) => n.lladdr = Some(v),
                NeighbourAttribute::Probes(v) => n.probes = Some(v),
                NeighbourAttribute::CacheInfo(c) => {
                    n.cacheinfo = Some((c.confirmed, c.used, c.updated, c.refcnt))
                }
                NeighbourAttribute::Protocol(p) => n.protocol = Some(p.into()),
                _ => {}
            }
        }
        out.push(n);
    }
    Ok(out)
}
