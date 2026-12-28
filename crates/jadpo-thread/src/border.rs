//! The network interface Jadpo routes a Thread network through as its
//! border router (area 11, "Jadpo as a border router"; chunk MT16), and
//! what the machine must give for one: Linux, two of its permissions and a
//! TUN device.
//!
//! [`open`] checks each, and names every one lacking with its fix. The
//! interface it brings up is closed: it has no address and no route, so
//! the machine sends nothing into it, and nothing is read from it or
//! written to it. It lasts as long as the [`Interface`]: the kernel removes
//! it, with whatever addresses and routes it has, once its device is
//! closed, as it is when the process ends however it ends.

#[cfg(target_os = "linux")]
mod netlink;
#[cfg(target_os = "linux")]
mod tun;

use jadpo_std::matter::{
    BORDER_ROUTER_CAPABILITIES as CAPABILITIES, BORDER_ROUTER_DEVICE as DEVICE,
};

/// What this machine, or how the server runs on it, lacks for a border
/// router. [`Missing::found`] and [`Missing::fix`] say so to a person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missing {
    /// The system isn't Linux.
    Linux,
    /// A permission of Linux's, by name.
    Capability(&'static str),
    /// There is no TUN device.
    Device,
    /// There is one, which the server may not open.
    DeviceRefused,
    /// The server may not ask the kernel over netlink, as under a systemd
    /// unit that restricts which sockets it opens.
    Netlink,
    /// The kernel refuses the interface to a server that has the
    /// permission, as it does one in a container run by a user other than
    /// root on the host's network.
    Refused,
    /// IPv6 is off, in the kernel or for the network the server runs in,
    /// as it is in a container's own unless its engine is told otherwise.
    Ipv6,
    /// The interface couldn't be made, for the reason the system gave.
    Failed(String),
}

impl Missing {
    /// A word for it, for a program to read.
    pub fn word(&self) -> &'static str {
        match self {
            Missing::Linux => "border_router_unsupported",
            Missing::Capability(_) => "capability_missing",
            Missing::Device => "tun_missing",
            Missing::DeviceRefused => "tun_refused",
            Missing::Netlink => "netlink_refused",
            Missing::Refused | Missing::Failed(_) => "interface_failed",
            Missing::Ipv6 => "ipv6_off",
        }
    }

    /// What was found.
    pub fn found(&self) -> String {
        match self {
            Missing::Linux => "a border router needs Linux, and this system isn't".to_string(),
            Missing::Capability(name) => {
                format!("the server runs without Linux's `{name}` permission")
            }
            Missing::Device => format!("this machine has no TUN device, `{DEVICE}`"),
            Missing::DeviceRefused => {
                format!("the server isn't allowed to open the TUN device, `{DEVICE}`")
            }
            Missing::Netlink => {
                "the server isn't allowed the netlink socket its network interface is set up through"
                    .to_string()
            }
            Missing::Refused => {
                "the system refused the server a network interface, though it has `CAP_NET_ADMIN`"
                    .to_string()
            }
            Missing::Ipv6 => "the server runs where IPv6 is off".to_string(),
            Missing::Failed(why) => format!("its network interface couldn't be made: {why}"),
        }
    }

    /// What to do about it, as an order.
    pub fn fix(&self) -> String {
        match self {
            Missing::Linux => "Run it on Linux, or remove `border_router: true`".to_string(),
            Missing::Capability(name) => {
                let short = name.trim_start_matches("CAP_");
                format!(
                    "Add `AmbientCapabilities={}` to its systemd unit, or start its container as root with `--cap-add {short}`",
                    CAPABILITIES.join(" ")
                )
            }
            Missing::Device => format!(
                "Load the kernel's module with `modprobe tun`, or start its container with `--device {DEVICE}`"
            ),
            Missing::DeviceRefused => format!(
                "Add `DeviceAllow={DEVICE} rw` to its systemd unit, or start its container with `--device {DEVICE}`"
            ),
            Missing::Netlink => {
                "Add `AF_NETLINK` to `RestrictAddressFamilies=` in its systemd unit".to_string()
            }
            Missing::Refused => {
                "Run its container as root rather than rootless, on the host's network".to_string()
            }
            Missing::Ipv6 => {
                "Set `net.ipv6.conf.default.disable_ipv6=0` with `sysctl`, and take `ipv6.disable=1` off the kernel's command line if it is there, or start its container with `--network host`".to_string()
            }
            Missing::Failed(_) => {
                "Look for what confines the server, such as a seccomp or SELinux policy".to_string()
            }
        }
    }
}

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}. {}", self.found(), self.fix())
    }
}

impl std::error::Error for Missing {}

/// A network interface of Jadpo's own, up until it is dropped.
#[derive(Debug)]
pub struct Interface {
    name: String,
    index: u32,
    #[cfg(target_os = "linux")]
    _device: rustix::fd::OwnedFd,
}

impl Interface {
    /// Its name on this machine, `jadpo0` for the first.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its number, which stays its own if it is renamed.
    pub fn index(&self) -> u32 {
        self.index
    }
}

/// Brings up an interface: `Err` everything it lacks.
#[cfg(target_os = "linux")]
pub fn open() -> Result<Interface, Vec<Missing>> {
    use rustix::fs::{Mode, OFlags};
    use rustix::io::Errno;
    use rustix::thread::CapabilitySet;

    let mut missing = Vec::new();
    // What can't be read isn't had.
    let held =
        rustix::thread::capabilities(None).map_or(CapabilitySet::empty(), |all| all.effective);
    let needed = [CapabilitySet::NET_ADMIN, CapabilitySet::NET_RAW];
    for (name, capability) in CAPABILITIES.into_iter().zip(needed) {
        if !held.contains(capability) {
            missing.push(Missing::Capability(name));
        }
    }
    // Closed in the programs the server starts, which would keep the
    // interface after it.
    let flags = OFlags::RDWR | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let device = match rustix::fs::open(DEVICE, flags, Mode::empty()) {
        Ok(device) => Some(device),
        Err(error) => {
            missing.push(match error {
                Errno::NOENT | Errno::NODEV | Errno::NXIO => Missing::Device,
                Errno::PERM | Errno::ACCESS => Missing::DeviceRefused,
                other => Missing::Failed(other.to_string()),
            });
            None
        }
    };
    let socket = match netlink::socket() {
        Ok(socket) => Some(socket),
        Err(error) => {
            missing.push(match error {
                Errno::AFNOSUPPORT | Errno::PERM | Errno::ACCESS => Missing::Netlink,
                other => Missing::Failed(other.to_string()),
            });
            None
        }
    };
    let (Some(device), Some(socket), true) = (device, socket, missing.is_empty()) else {
        return Err(missing);
    };
    let made = tun::attach(&device).and_then(|name| {
        let index = netlink::bring_up(&socket, &name)?;
        // The kernel brings it up all the same, and refuses it every
        // address.
        let off = format!("/proc/sys/net/ipv6/conf/{name}/disable_ipv6");
        if std::fs::read_to_string(off).is_ok_and(|off| off.trim() != "0") {
            return Err(Errno::AFNOSUPPORT);
        }
        Ok((name, index))
    });
    match made {
        Ok((name, index)) => Ok(Interface {
            name,
            index,
            _device: device,
        }),
        Err(error) => Err(vec![match error {
            Errno::PERM => Missing::Refused,
            Errno::AFNOSUPPORT => Missing::Ipv6,
            other => Missing::Failed(other.to_string()),
        }]),
    }
}

/// Brings up an interface, which only Linux has.
#[cfg(not(target_os = "linux"))]
pub fn open() -> Result<Interface, Vec<Missing>> {
    Err(vec![Missing::Linux])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each thing lacking is said in a sentence, and its fix as an order,
    /// the way a refused radio's are.
    #[test]
    fn everything_missing_names_its_fix() {
        let all = [
            Missing::Linux,
            Missing::Capability(CAPABILITIES[0]),
            Missing::Capability(CAPABILITIES[1]),
            Missing::Device,
            Missing::DeviceRefused,
            Missing::Netlink,
            Missing::Refused,
            Missing::Ipv6,
            Missing::Failed("Resource busy".to_string()),
        ];
        for missing in all {
            let (found, fix) = (missing.found(), missing.fix());
            assert!(found.starts_with(char::is_lowercase), "{found}");
            assert!(fix.starts_with(char::is_uppercase), "{fix}");
            for text in [&found, &fix] {
                assert!(!text.ends_with('.'), "{text}");
            }
            assert_eq!(missing.to_string(), format!("{found}. {fix}"));
        }
        assert_eq!(
            Missing::Capability("CAP_NET_RAW").to_string(),
            "the server runs without Linux's `CAP_NET_RAW` permission. Add `AmbientCapabilities=CAP_NET_ADMIN CAP_NET_RAW` to its systemd unit, or start its container as root with `--cap-add NET_RAW`"
        );
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn no_other_system_has_one() {
        assert_eq!(open().unwrap_err(), [Missing::Linux]);
    }
}
