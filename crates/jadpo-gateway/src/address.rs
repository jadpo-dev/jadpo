//! Which addresses are outside: on the public Internet, rather than this
//! machine, its network, a cloud's metadata service or a range kept for
//! some other use. A granted name the gateway finds at any other address
//! isn't connected to, so a name can't be pointed back inside.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Whether `address` is on the public Internet.
pub fn outside(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => outside_v4(address),
        IpAddr::V6(address) => outside_v6(address),
    }
}

fn outside_v4(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    !(a == 0
        || a == 10
        || a == 127
        // Shared address space, carriers' NAT.
        || (a == 100 && (64..128).contains(&b))
        // Link-local, where clouds keep their metadata services.
        || (a == 169 && b == 254)
        || (a == 172 && (16..32).contains(&b))
        || (a == 192 && b == 168)
        // Protocol assignments, and the documentation ranges.
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        // Benchmarking.
        || (a == 198 && (18..20).contains(&b))
        // Multicast, reserved and broadcast.
        || a >= 224)
}

fn outside_v6(address: Ipv6Addr) -> bool {
    if let Some(mapped) = address.to_ipv4_mapped() {
        return outside_v4(mapped);
    }
    let first = address.segments()[0];
    !(address.is_unspecified()
        || address.is_loopback()
        // Unique local, link-local and multicast.
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
        || (first & 0xff00) == 0xff00
        // Documentation, and IPv4-translated or embedded forms.
        || (first == 0x2001 && address.segments()[1] == 0x0db8)
        || first == 0x0064
        || first == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_are_outside() {
        for public in [
            "93.184.215.14",
            "1.1.1.1",
            "2606:2800:21f:cb07:6820:80da:af6b:8b2c",
        ] {
            assert!(outside(public.parse().expect("an address")), "{public}");
        }
        for inside in [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.169.254",
            "172.17.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "192.0.2.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "fd00::1",
            "fe80::1",
            "ff02::1",
            "2001:db8::1",
            "64:ff9b::a9fe:a9fe",
        ] {
            assert!(!outside(inside.parse().expect("an address")), "{inside}");
        }
    }
}
