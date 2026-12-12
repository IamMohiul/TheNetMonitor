//! Decides whether a remote address is on the internet or on the local network.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Internet,
    Lan,
    /// Traffic to this computer itself; not counted.
    Local,
}

/// This computer's addresses and the subnets they are on.
#[derive(Clone, Debug, Default)]
pub struct LocalNets {
    pub addrs: Vec<IpAddr>,
    pub nets: Vec<(IpAddr, u8)>,
}

impl LocalNets {
    pub fn is_own_addr(&self, ip: &IpAddr) -> bool {
        let ip = canonical(*ip);
        ip.is_loopback() || self.addrs.iter().any(|a| *a == ip)
    }

    fn on_link(&self, ip: &IpAddr) -> bool {
        self.nets.iter().any(|(net, prefix)| in_subnet(ip, net, *prefix))
    }

    /// Classifies traffic to or from `remote`.
    pub fn classify(&self, remote: IpAddr) -> Scope {
        let remote = canonical(remote);
        if remote.is_unspecified() || self.is_own_addr(&remote) {
            return Scope::Local;
        }
        if is_lan_range(&remote) || self.on_link(&remote) {
            return Scope::Lan;
        }
        Scope::Internet
    }

    /// Classifies one packet when it is not known which address is ours.
    /// `fallback_remote` is used when neither address is a known local address
    /// (for example right after the address changed).
    pub fn classify_pair(&self, a: IpAddr, b: IpAddr, fallback_remote: IpAddr) -> Scope {
        let a_own = self.is_own_addr(&a);
        let b_own = self.is_own_addr(&b);
        match (a_own, b_own) {
            (true, false) => self.classify(b),
            (false, true) => self.classify(a),
            (true, true) => Scope::Local,
            (false, false) => self.classify(fallback_remote),
        }
    }
}

/// Turns IPv4-mapped IPv6 addresses (::ffff:a.b.c.d) into IPv4.
pub fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(v6),
        },
        v4 => v4,
    }
}

/// Address ranges that never leave the local network.
pub fn is_lan_range(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_lan_v4(v4),
        IpAddr::V6(v6) => is_lan_v6(v6),
    }
}

fn is_lan_v4(ip: &Ipv4Addr) -> bool {
    ip.is_private()          // 10/8, 172.16/12, 192.168/16
        || ip.is_link_local() // 169.254/16
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.is_loopback()
}

fn is_lan_v6(ip: &Ipv6Addr) -> bool {
    let seg0 = ip.segments()[0];
    ip.is_loopback()
        || ip.is_multicast()
        || (seg0 & 0xffc0) == 0xfe80 // link-local fe80::/10
        || (seg0 & 0xfe00) == 0xfc00 // unique local fc00::/7
}

pub fn in_subnet(ip: &IpAddr, net: &IpAddr, prefix: u8) -> bool {
    match (canonical(*ip), canonical(*net)) {
        (IpAddr::V4(a), IpAddr::V4(n)) => {
            let prefix = prefix.min(32) as u32;
            if prefix == 0 {
                return false; // a /0 "subnet" would make everything LAN
            }
            let mask = if prefix == 32 { u32::MAX } else { !(u32::MAX >> prefix) };
            (u32::from(a) & mask) == (u32::from(n) & mask)
        }
        (IpAddr::V6(a), IpAddr::V6(n)) => {
            let prefix = prefix.min(128) as u32;
            if prefix == 0 {
                return false;
            }
            let mask = if prefix == 128 { u128::MAX } else { !(u128::MAX >> prefix) };
            (u128::from(a) & mask) == (u128::from(n) & mask)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nets() -> LocalNets {
        LocalNets {
            addrs: vec!["192.168.1.10".parse().unwrap(), "2001:db8:1::10".parse().unwrap()],
            nets: vec![
                ("192.168.1.0".parse().unwrap(), 24),
                ("2001:db8:1::".parse().unwrap(), 64),
            ],
        }
    }

    #[test]
    fn classifies() {
        let n = nets();
        assert_eq!(n.classify("8.8.8.8".parse().unwrap()), Scope::Internet);
        assert_eq!(n.classify("192.168.1.20".parse().unwrap()), Scope::Lan);
        assert_eq!(n.classify("10.0.0.5".parse().unwrap()), Scope::Lan);
        assert_eq!(n.classify("127.0.0.1".parse().unwrap()), Scope::Local);
        assert_eq!(n.classify("192.168.1.10".parse().unwrap()), Scope::Local);
        assert_eq!(n.classify("2001:db8:1::99".parse().unwrap()), Scope::Lan);
        assert_eq!(n.classify("2606:4700::1111".parse().unwrap()), Scope::Internet);
        assert_eq!(n.classify("fe80::1".parse().unwrap()), Scope::Lan);
        assert_eq!(n.classify("::ffff:8.8.4.4".parse().unwrap()), Scope::Internet);
        assert_eq!(n.classify("::ffff:192.168.1.30".parse().unwrap()), Scope::Lan);
    }

    #[test]
    fn pair_uses_the_other_side() {
        let n = nets();
        let me: IpAddr = "192.168.1.10".parse().unwrap();
        let web: IpAddr = "1.1.1.1".parse().unwrap();
        assert_eq!(n.classify_pair(me, web, me), Scope::Internet);
        assert_eq!(n.classify_pair(web, me, me), Scope::Internet);
    }
}
