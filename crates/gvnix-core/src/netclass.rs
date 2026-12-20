//! Address classes (docs/13-curl.md §4, owner 2026-12-05): what a network policy reasons
//! about once a name has been resolved. `net.connect` is checked on each resolved address
//! with its class, never on the name alone (a name that resolves to a private address meets
//! the private rule: DNS rebinding).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// The class of an IP address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AddrClass {
    /// 127.0.0.0/8, ::1.
    Loopback,
    /// 10/8, 172.16/12, 192.168/16, fc00::/7 (unique local).
    Private,
    /// 169.254/16 (cloud metadata: 169.254.169.254), fe80::/10.
    LinkLocal,
    /// 100.64/10 (carrier-grade NAT, RFC 6598).
    Cgnat,
    /// 224/4, ff00::/8.
    Multicast,
    /// 0/8, 240/4, the broadcast address, ::, documentation and other reserved ranges.
    Reserved,
    /// Everything else.
    Public,
}

impl AddrClass {
    /// The name policy rules and audit use: `loopback`, `private`, `link-local`, `cgnat`,
    /// `multicast`, `reserved`, `public`.
    pub fn name(self) -> &'static str {
        match self {
            AddrClass::Loopback => "loopback",
            AddrClass::Private => "private",
            AddrClass::LinkLocal => "link-local",
            AddrClass::Cgnat => "cgnat",
            AddrClass::Multicast => "multicast",
            AddrClass::Reserved => "reserved",
            AddrClass::Public => "public",
        }
    }

    /// The class of `ip`. An IPv4-mapped IPv6 address (`::ffff:a.b.c.d`) is its IPv4
    /// address's class.
    pub fn of(ip: IpAddr) -> AddrClass {
        match ip {
            IpAddr::V4(a) => v4(a),
            IpAddr::V6(a) => match a.to_ipv4_mapped() {
                Some(m) => v4(m),
                None => v6(a),
            },
        }
    }
}

impl std::fmt::Display for AddrClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

fn v4(a: Ipv4Addr) -> AddrClass {
    let o = a.octets();
    match o {
        [127, ..] => AddrClass::Loopback,
        [10, ..] | [192, 168, ..] => AddrClass::Private,
        [172, b, ..] if (16..=31).contains(&b) => AddrClass::Private,
        [169, 254, ..] => AddrClass::LinkLocal,
        [100, b, ..] if (64..=127).contains(&b) => AddrClass::Cgnat,
        [a, ..] if (224..=239).contains(&a) => AddrClass::Multicast,
        [0, ..] => AddrClass::Reserved,
        [a, ..] if a >= 240 => AddrClass::Reserved, // 240/4 and 255.255.255.255
        // documentation (RFC 5737), benchmarking (RFC 2544), IETF protocol assignments
        [192, 0, 2, _] | [198, 51, 100, _] | [203, 0, 113, _] | [192, 0, 0, _] => {
            AddrClass::Reserved
        }
        [198, b, ..] if b == 18 || b == 19 => AddrClass::Reserved,
        _ => AddrClass::Public,
    }
}

fn v6(a: Ipv6Addr) -> AddrClass {
    let s = a.segments();
    if a.is_loopback() {
        AddrClass::Loopback
    } else if a.is_unspecified() {
        AddrClass::Reserved
    } else if s[0] & 0xfe00 == 0xfc00 {
        AddrClass::Private
    } else if s[0] & 0xffc0 == 0xfe80 {
        AddrClass::LinkLocal
    } else if s[0] & 0xff00 == 0xff00 {
        AddrClass::Multicast
    } else if s[0] == 0x2001 && s[1] == 0x0db8 {
        AddrClass::Reserved // documentation (RFC 3849)
    } else if s[0] == 0x0064 && s[1] == 0xff9b {
        // NAT64 (RFC 6052): the embedded IPv4 address decides
        let [a, b] = s[6].to_be_bytes();
        let [c, d] = s[7].to_be_bytes();
        v4(Ipv4Addr::new(a, b, c, d))
    } else {
        AddrClass::Public
    }
}

/// What `net.connect` is asked about: one resolved address of a connection (§3).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NetTarget {
    /// The URL scheme or protocol (`https`, `http`, `socks5`, `tcp`).
    pub scheme: String,
    /// The name as asked for (the URL's host, or the address itself when it was one).
    pub host: String,
    pub addr: IpAddr,
    pub port: u16,
    pub class: AddrClass,
    /// Reached through a proxy (the target the proxy is asked to connect to); `false` for a
    /// direct connection or the proxy's own address.
    pub via_proxy: bool,
}

impl std::fmt::Display for NetTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let addr = match self.addr {
            IpAddr::V6(a) => format!("[{a}]:{}", self.port),
            IpAddr::V4(a) => format!("{a}:{}", self.port),
        };
        write!(f, "{} {} ({addr}, {})", self.scheme, self.host, self.class)?;
        if self.via_proxy {
            f.write_str(" via proxy")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(s: &str) -> AddrClass {
        AddrClass::of(s.parse().unwrap())
    }

    #[test]
    fn each_range_and_its_edges() {
        for (ip, want) in [
            ("127.0.0.1", AddrClass::Loopback),
            ("127.255.255.254", AddrClass::Loopback),
            ("::1", AddrClass::Loopback),
            ("10.0.0.1", AddrClass::Private),
            ("10.255.255.255", AddrClass::Private),
            ("172.16.0.1", AddrClass::Private),
            ("172.31.255.255", AddrClass::Private),
            ("172.15.255.255", AddrClass::Public),
            ("172.32.0.0", AddrClass::Public),
            ("192.168.7.10", AddrClass::Private),
            ("192.169.0.1", AddrClass::Public),
            ("fc00::1", AddrClass::Private),
            ("fd12:3456::1", AddrClass::Private),
            ("169.254.169.254", AddrClass::LinkLocal),
            ("fe80::1", AddrClass::LinkLocal),
            ("100.64.0.1", AddrClass::Cgnat),
            ("100.127.255.255", AddrClass::Cgnat),
            ("100.128.0.0", AddrClass::Public),
            ("100.63.255.255", AddrClass::Public),
            ("224.0.0.1", AddrClass::Multicast),
            ("239.255.255.250", AddrClass::Multicast),
            ("ff02::1", AddrClass::Multicast),
            ("0.0.0.0", AddrClass::Reserved),
            ("240.0.0.1", AddrClass::Reserved),
            ("255.255.255.255", AddrClass::Reserved),
            ("192.0.2.1", AddrClass::Reserved),
            ("198.18.0.1", AddrClass::Reserved),
            ("::", AddrClass::Reserved),
            ("2001:db8::1", AddrClass::Reserved),
            ("1.1.1.1", AddrClass::Public),
            ("8.8.8.8", AddrClass::Public),
            ("2606:4700::1111", AddrClass::Public),
        ] {
            assert_eq!(c(ip), want, "{ip}");
        }
    }

    /// A mapped or NAT64 address is classed by the IPv4 address inside it: `::ffff:127.0.0.1`
    /// is loopback, not public (a way around a v4-only rule otherwise).
    #[test]
    fn embedded_ipv4_decides() {
        assert_eq!(c("::ffff:127.0.0.1"), AddrClass::Loopback);
        assert_eq!(c("::ffff:10.1.2.3"), AddrClass::Private);
        assert_eq!(c("::ffff:169.254.169.254"), AddrClass::LinkLocal);
        assert_eq!(c("64:ff9b::a00:1"), AddrClass::Private);
        assert_eq!(c("64:ff9b::808:808"), AddrClass::Public);
    }

    #[test]
    fn names_and_display() {
        assert_eq!(AddrClass::LinkLocal.name(), "link-local");
        let t = NetTarget {
            scheme: "https".into(),
            host: "x.example".into(),
            addr: "::1".parse().unwrap(),
            port: 443,
            class: AddrClass::Loopback,
            via_proxy: true,
        };
        assert_eq!(
            t.to_string(),
            "https x.example ([::1]:443, loopback) via proxy"
        );
    }
}
