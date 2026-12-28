//! Which of the machine's networks the Thread network is announced on
//! (chunk MT17): the one `interface:` names, else the home's.

use std::net::Ipv6Addr;

/// Which networks may be announced on.
#[derive(Clone, Debug)]
pub struct Links {
    /// The one that alone may.
    pub named: Option<String>,
    /// Whether one of this name may, when none is named: not one a
    /// container engine or a VPN made.
    pub eligible: fn(&str) -> bool,
}

/// A network interface that is up with IPv6 on, and this machine's
/// link-local address there, which its neighbours know it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Link {
    pub name: String,
    pub index: u32,
    pub address: Ipv6Addr,
}

/// Why there is none to announce on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Nowhere {
    /// None is up with IPv6 on.
    Down,
    /// The one named isn't.
    Named(String),
    /// Nothing says which of these is the home's.
    Several(Vec<String>),
}

impl Links {
    /// The one of `up` to announce on. `last` was before, and stays so
    /// while it is there, by the same address if it has it still. Of
    /// several it is the one the machine's way to the internet goes by,
    /// `ways` naming those that have one, the best first.
    pub(super) fn choose(
        &self,
        up: &[Link],
        ways: &[String],
        last: Option<&Link>,
    ) -> Result<Link, Nowhere> {
        let may = |link: &&Link| match &self.named {
            Some(named) => link.name == *named,
            None => (self.eligible)(&link.name),
        };
        let may: Vec<&Link> = up.iter().filter(may).collect();
        if let Some(last) = last {
            let same = may.iter().filter(|link| link.index == last.index);
            let same: Vec<_> = same.collect();
            let kept = same.iter().find(|link| link.address == last.address);
            if let Some(link) = kept.or(same.first()) {
                return Ok((**link).clone());
            }
        }
        let on = |name: &str| may.iter().find(|link| link.name == *name);
        let mut names: Vec<&String> = may.iter().map(|link| &link.name).collect();
        names.dedup();
        let one = match names[..] {
            [] => None,
            [name] => on(name),
            _ => ways.iter().find_map(|name| on(name)),
        };
        match (one, &self.named) {
            (Some(link), _) => Ok((*link).clone()),
            (None, Some(named)) => Err(Nowhere::Named(named.clone())),
            (None, None) if names.is_empty() => Err(Nowhere::Down),
            _ => Err(Nowhere::Several(names.into_iter().cloned().collect())),
        }
    }
}

/// The interfaces with a way to the internet, the best first, IPv4's
/// before IPv6's: `v4` and `v6` are the kernel's lists of its routes.
pub(super) fn ways(v4: &str, v6: &str) -> Vec<String> {
    let mut found: Vec<(bool, u32, String)> = Vec::new();
    for line in v4.lines().skip(1) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if let [name, "00000000", _, _, _, _, metric, "00000000", ..] = fields[..] {
            found.push((false, metric.parse().unwrap_or(u32::MAX), name.to_string()));
        }
    }
    for line in v6.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if let [to, "00", _, "00", _, metric, _, _, _, name] = fields[..]
            && to.bytes().all(|digit| digit == b'0')
        {
            let metric = u32::from_str_radix(metric, 16).unwrap_or(u32::MAX);
            found.push((true, metric, name.to_string()));
        }
    }
    found.sort();
    found.into_iter().map(|(_, _, name)| name).collect()
}

/// The interfaces that are up with IPv6 on, but for `own`, Jadpo's.
/// Not by if-addrs, as elsewhere, which leaves out link-local addresses.
#[cfg(target_os = "linux")]
pub(super) fn up(own: u32) -> Result<Vec<Link>, nix::errno::Errno> {
    use nix::net::if_::InterfaceFlags;

    let running = InterfaceFlags::IFF_UP | InterfaceFlags::IFF_RUNNING;
    let link = |one: nix::ifaddrs::InterfaceAddress| {
        let address = *one.address.as_ref()?.as_sockaddr_in6()?;
        let link = Link {
            name: one.interface_name,
            // Which a link-local address is always given with.
            index: address.scope_id(),
            address: address.ip(),
        };
        let may = one.flags.contains(running) && !one.flags.contains(InterfaceFlags::IFF_LOOPBACK);
        (may && link.address.is_unicast_link_local() && link.index != own).then_some(link)
    };
    Ok(nix::ifaddrs::getifaddrs()?.filter_map(link).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(name: &str, index: u32, host: u16) -> Link {
        Link {
            name: name.to_string(),
            index,
            address: Ipv6Addr::new(0xFE80, 0, 0, 0, 0, 0, 0, host),
        }
    }

    fn links(named: Option<&str>) -> Links {
        Links {
            named: named.map(str::to_string),
            eligible: |name| !name.starts_with("docker"),
        }
    }

    #[test]
    fn the_homes_network_is_the_one_the_internet_is_reached_by() {
        let (wired, wireless) = (link("eth0", 2, 2), link("wlan0", 3, 3));
        let engines = link("docker0", 4, 4);
        let ways = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_string()).collect()
        };
        let all = [engines.clone(), wired.clone(), wireless.clone()];
        let choose = |up: &[Link], by: &[&str]| links(None).choose(up, &ways(by), None);
        assert_eq!(choose(&all, &["wlan0", "eth0"]), Ok(wireless.clone()));
        assert_eq!(choose(&all, &["tun0", "eth0"]), Ok(wired.clone()));
        assert_eq!(choose(&all[..2], &[]), Ok(wired.clone()));
        let both = ways(&["eth0", "wlan0"]);
        assert_eq!(choose(&all, &["docker0"]), Err(Nowhere::Several(both)));
        assert_eq!(choose(&all[..1], &["docker0"]), Err(Nowhere::Down));
        // One that is named is that one or none, whatever made it.
        let named = |name: &str| links(Some(name)).choose(&all, &ways(&["eth0"]), None);
        assert_eq!(named("docker0"), Ok(engines));
        assert_eq!(named("eth1"), Err(Nowhere::Named("eth1".to_string())));
    }

    #[test]
    fn a_network_stays_the_one_while_it_is_there() {
        let (wired, wireless) = (link("eth0", 2, 2), link("wlan0", 3, 3));
        let by = ["wlan0".to_string()];
        let links = links(None);
        let choose = |up: &[Link]| links.choose(up, &by, Some(&wired));
        let both = [wired.clone(), wireless.clone()];
        assert_eq!(choose(&both), Ok(wired.clone()));
        // Another address first, then another alone.
        let moved = link("eth0", 2, 9);
        assert_eq!(choose(&[moved.clone(), wired.clone()]), Ok(wired.clone()));
        assert_eq!(choose(&[wireless.clone(), moved.clone()]), Ok(moved));
        // Gone, or another interface of that name.
        assert_eq!(
            choose(&[link("eth0", 7, 2), wireless.clone()]),
            Ok(wireless)
        );
    }

    #[test]
    fn the_ways_to_the_internet_are_read_from_the_kernels_lists() {
        let v4 = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
            wlan0\t00000000\t010200C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\n\
            eth0\t00000000\t010200C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
            eth1\t000200C0\t00000000\t0001\t0\t0\t10\t00FFFFFF\t0\t0\t0\n";
        let zeros = "0".repeat(32);
        let v6 = format!(
            "{zeros} 00 {zeros} 00 {zeros} 00000400 00000001 00000000 00000003 ppp0\n\
             20010db8{} 40 {zeros} 00 {zeros} 00000100 00000001 00000000 00000001 eth2\n",
            "0".repeat(24)
        );
        assert_eq!(ways(v4, &v6), ["eth0", "wlan0", "ppp0"]);
        assert_eq!(ways("", "not a route\n\n"), Vec::<String>::new());
    }
}
