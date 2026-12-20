//! The rows of rtnetlink's dumps as plain values (docs/03 §8.6): numbers stay the
//! kernel's (`IFF_*`, `ARPHRD_*`, `RT_SCOPE_*`, `RTPROT_*`, `RTN_*`, `NUD_*`), so the
//! applets name them as iproute2 does. Defined on every platform; filled on Linux and
//! Android (`route.rs`).

use std::net::IpAddr;

/// One network interface (`ip link`, `ip -j link`'s keys in the comments).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkInfo {
    /// `ifindex`
    pub ifindex: u32,
    /// `ifname`
    pub name: String,
    /// `IFF_*` (`flags`; `LOWER_UP` is `IFF_LOWER_UP`, 1 << 16)
    pub flags: u32,
    pub mtu: Option<u32>,
    pub qdisc: Option<String>,
    /// `IF_OPER_*`: 0 unknown … 6 up (`operstate`)
    pub operstate: Option<u8>,
    /// `IF_LINK_MODE_*` (`linkmode`)
    pub linkmode: Option<u8>,
    pub group: Option<u32>,
    pub txqlen: Option<u32>,
    /// `ARPHRD_*` (`link_type`)
    pub link_type: u16,
    pub address: Option<Vec<u8>>,
    pub broadcast: Option<Vec<u8>>,
    pub perm_address: Option<Vec<u8>>,
    /// `IFLA_LINK`: the peer or lower device (`link`, `link_index`)
    pub link: Option<u32>,
    /// The peer's network namespace id (`link_netnsid`)
    pub link_netnsid: Option<i32>,
    /// `master` (a bridge or bond this one belongs to)
    pub master: Option<u32>,
    /// `linkinfo.info_kind`: `veth`, `dummy`, `bridge`, …
    pub kind: Option<String>,
    /// `linkinfo.info_slave_kind`
    pub port_kind: Option<String>,
    pub alias: Option<String>,
    pub altnames: Vec<String>,
    pub promiscuity: Option<u32>,
    pub allmulti: Option<u32>,
    pub min_mtu: Option<u32>,
    pub max_mtu: Option<u32>,
    pub num_tx_queues: Option<u32>,
    pub num_rx_queues: Option<u32>,
    pub gso_max_size: Option<u32>,
    pub gso_max_segs: Option<u32>,
    pub gro_max_size: Option<u32>,
    pub tso_max_size: Option<u32>,
    pub tso_max_segs: Option<u32>,
    pub carrier_changes: Option<u32>,
    /// IPv6 address generation mode (`IN6_ADDR_GEN_MODE_*`: 0 eui64, 1 none, 2
    /// stable_secret, 3 random; `ip -d`'s `addrgenmode`); `None` without IPv6 on the link
    pub addrgenmode: Option<u8>,
    pub stats: Option<LinkStats>,
}

/// `IFLA_STATS64` (`ip -s link`, `ip -s -s link`): every counter of `rtnl_link_stats64`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkStats {
    pub rx_packets: u64,
    pub tx_packets: u64,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_errors: u64,
    pub tx_errors: u64,
    pub rx_dropped: u64,
    pub tx_dropped: u64,
    pub multicast: u64,
    pub collisions: u64,
    pub rx_length_errors: u64,
    pub rx_over_errors: u64,
    pub rx_crc_errors: u64,
    pub rx_frame_errors: u64,
    pub rx_fifo_errors: u64,
    pub rx_missed_errors: u64,
    pub tx_aborted_errors: u64,
    pub tx_carrier_errors: u64,
    pub tx_fifo_errors: u64,
    pub tx_heartbeat_errors: u64,
    pub tx_window_errors: u64,
    pub rx_compressed: u64,
    pub tx_compressed: u64,
    pub rx_nohandler: u64,
    pub rx_otherhost_dropped: u64,
}

/// One address of an interface (`ip addr`'s `addr_info` entries).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddrInfo {
    pub ifindex: u32,
    /// `AF_INET` 2 or `AF_INET6` 10
    pub family: u8,
    pub prefixlen: u8,
    /// `RT_SCOPE_*`: 0 global, 200 site, 253 link, 254 host
    pub scope: u8,
    /// `IFA_F_*` (the 32-bit `IFA_FLAGS` when sent, else the header's 8 bits)
    pub flags: u32,
    /// `IFA_LOCAL` (or `IFA_ADDRESS` when there is no local address)
    pub local: Option<IpAddr>,
    /// `IFA_ADDRESS` when it differs from the local one (a point-to-point peer)
    pub peer: Option<IpAddr>,
    pub broadcast: Option<IpAddr>,
    pub label: Option<String>,
    /// Seconds; `u32::MAX` is forever
    pub valid_lft: Option<u32>,
    pub preferred_lft: Option<u32>,
    pub metric: Option<u32>,
    pub protocol: Option<u8>,
}

/// One route (`ip route show table all`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RouteInfo {
    pub family: u8,
    /// `RTN_*`: 1 unicast, 2 local, 3 broadcast, 4 anycast, 5 multicast, 6 blackhole,
    /// 7 unreachable, 8 prohibit, 9 throw
    pub kind: u8,
    pub dst: Option<IpAddr>,
    pub dst_len: u8,
    pub src: Option<IpAddr>,
    pub src_len: u8,
    pub tos: u8,
    /// The full table id (`RTA_TABLE`, else the header's 8 bits): 254 main, 255 local
    pub table: u32,
    /// `RTPROT_*`: 2 kernel, 3 boot, 4 static, 16 dhcp, …
    pub protocol: u8,
    /// `RT_SCOPE_*`
    pub scope: u8,
    /// `RTNH_F_*` | `RTM_F_*`
    pub flags: u32,
    pub gateway: Option<IpAddr>,
    pub prefsrc: Option<IpAddr>,
    pub oif: Option<u32>,
    pub iif: Option<u32>,
    pub priority: Option<u32>,
    /// IPv6 router preference (`ICMPV6_ROUTER_PREF_*`: 0 medium, 1 high, 3 low)
    pub pref: Option<u8>,
    pub mtu: Option<u32>,
    pub expires: Option<u32>,
    /// `RTA_METRICS`: (`RTAX_*` id, value) in id order (`RTAX_MTU` 2 … `RTAX_FASTOPEN_NO_COOKIE`
    /// 17; `RTAX_CC_ALGO` 16 is in `cc_algo`), and `RTAX_LOCK`'s mask (bit n locks metric n)
    pub metrics: Vec<(u16, u32)>,
    pub metrics_lock: u32,
    pub cc_algo: Option<String>,
    /// `RTA_CACHEINFO`: expiry in clock ticks (USER_HZ, 100 a second; 0: none) and error
    pub cache_expires: Option<i32>,
    pub cache_error: Option<u32>,
    /// Nexthops of a multipath route: (gateway, oif, weight = hops + 1, `RTNH_F_*` flags)
    pub multipath: Vec<(Option<IpAddr>, u32, u16, u32)>,
}

/// One neighbour entry (`ip neigh`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NeighInfo {
    pub family: u8,
    pub ifindex: u32,
    /// `NUD_*` bits: 0x01 incomplete, 0x02 reachable, 0x04 stale, 0x08 delay, 0x10 probe,
    /// 0x20 failed, 0x40 noarp, 0x80 permanent
    pub state: u16,
    /// `NTF_*` (0x80 router, …)
    pub flags: u8,
    pub dst: Option<IpAddr>,
    pub lladdr: Option<Vec<u8>>,
    pub probes: Option<u32>,
    pub protocol: Option<u8>,
    /// `NDA_CACHEINFO`: (confirmed, used, updated) in clock ticks (USER_HZ, 100 per
    /// second) since that happened, and the reference count
    pub cacheinfo: Option<(u32, u32, u32, u32)>,
}
