//! The Matter connection's own Thread radio (area 11, "Through a radio of
//! Jadpo's own"; chunk MT12): `jadpo-thread` run beside the controller,
//! and what happens to it told to the worker holding the fabric. A host
//! built without the `radio` feature has `radio_absent.rs` in its place.

use std::net::{IpAddr, Ipv6Addr, SocketAddrV6};
use std::sync::Arc;

use jadpo_matter::mesh::Registered;
use jadpo_runtime::fabric::Radio as Happened;
use jadpo_thread::border::{self, Doing, Passage, Published, Told};
use jadpo_thread::{State, Status};
use serde_json::{Value, json};

use crate::matter::RadioSetting;

/// Whether this host has a radio's code.
pub(crate) const BUILT: bool = true;

/// The network of the connection's radio, as the controller reaches its
/// devices (chunk MT13): the same one whichever of the two starts again.
#[derive(Clone, Debug, Default)]
pub(crate) struct Mesh(jadpo_thread::Mesh);

impl Mesh {
    /// What the controller is given.
    pub(crate) fn shared(&self) -> Option<Arc<dyn jadpo_matter::Mesh>> {
        Some(Arc::new(self.clone()))
    }
}

impl jadpo_matter::Mesh for Mesh {
    fn send(&self, to: SocketAddrV6, data: &[u8]) {
        self.0.send(to, data);
    }

    fn heard(&self) -> async_channel::Receiver<(SocketAddrV6, Vec<u8>)> {
        self.0.heard()
    }

    fn is_on(&self) -> bool {
        self.0.is_on()
    }

    fn carries(&self, address: &Ipv6Addr) -> bool {
        self.0.carries(address)
    }

    /// A Thread network has no IPv4 address to say.
    fn is_own(&self, address: IpAddr) -> bool {
        matches!(address, IpAddr::V6(address) if self.0.is_own(&address))
    }

    fn registered(&self) -> Vec<Registered> {
        let registered = self.0.registered().into_iter();
        let as_found = |one: jadpo_thread::srp::Registered| Registered {
            instance: one.instance,
            commissionable: one.kind == jadpo_thread::srp::Kind::Commissionable,
            port: one.port,
            addresses: one.addresses,
            text: one.text,
        };
        registered.map(as_found).collect()
    }
}

/// Why `setting`'s radio can't be used, as far as is known without opening
/// it: a server that isn't running it says so as it starts.
pub(crate) fn refused(setting: &RadioSetting) -> Option<String> {
    let refusal = jadpo_thread::probe::look(&setting.device).err()?;
    Some(said(&setting.variable, &refusal.to_string()))
}

/// What the log is told of the radio `variable` names.
fn said(variable: &str, message: &str) -> String {
    format!("`{variable}`'s radio: {message}.")
}

/// The most characters of a network's name shown: Thread has it at most 16
/// bytes long.
const NAME_MAX: usize = 16;

/// What a controller is given to reach `mesh`'s devices, for the tests that
/// run one by itself.
#[doc(hidden)]
pub fn over(mesh: &jadpo_thread::Mesh) -> Arc<dyn jadpo_matter::Mesh> {
    Arc::new(Mesh(mesh.clone()))
}

/// The thread with a border router's permissions, which nothing else of the
/// server's has, nor any program it starts.
#[derive(Debug)]
pub struct Permitted(border::Permitted);

/// Has that thread keep them, called before the server has a second.
pub(crate) fn keep_permissions() -> std::io::Result<Permitted> {
    border::keep_permissions().map(Permitted)
}

/// A word and a sentence for what a border router lacks.
fn lacks(missing: &border::Missing) -> (&'static str, String) {
    (missing.word(), missing.to_string())
}

fn failed(error: &std::io::Error) -> (&'static str, String) {
    lacks(&border::Missing::Failed(error.to_string()))
}

/// Jadpo as its Thread network's border router: a network interface of its
/// own (chunk MT16), the network announced on the home's (chunk MT17) with
/// its devices found there (chunk MT18), and what Matter takes passed on
/// between the two (chunk MT19), until it is dropped.
#[derive(Debug)]
pub(crate) struct BorderRouter(jadpo_thread::border::BorderRouter);

impl BorderRouter {
    /// Brings it up: `Err` a word and a sentence for each thing the machine
    /// or the server's permissions lack. What it announces, on the
    /// interface `named` or the home's, `told` is told. It is a thread that
    /// `permitted` starts, so it alone has the permissions from then on.
    pub(crate) fn open(
        named: Option<&str>,
        told: &async_channel::Sender<Happened>,
        permitted: &Permitted,
    ) -> Result<BorderRouter, Vec<(&'static str, String)>> {
        let links = border::Links {
            named: named.map(str::to_string),
            eligible: jadpo_matter::mdns::eligible,
        };
        let told = told.clone();
        let opened = permitted.0.run(move || BorderRouter::begin(links, told));
        opened.unwrap_or_else(|error| Err(vec![failed(&error)]))
    }

    fn begin(
        links: border::Links,
        told: async_channel::Sender<Happened>,
    ) -> Result<BorderRouter, Vec<(&'static str, String)>> {
        let interface =
            border::open().map_err(|missing| missing.iter().map(lacks).collect::<Vec<_>>())?;
        let tell = move |what: Told| {
            let happened = match what {
                Told::Doing(doing) => happened(&doing),
                Told::Unpublished(why) => Some(Happened::Unpublished {
                    message: format!("{}. {}.", capital(&why.found()), why.fix()),
                }),
                Told::Unreached(why) => Some(Happened::Unreached {
                    message: format!("{}. {}.", capital(&why.found()), why.fix()),
                }),
            };
            if let Some(happened) = happened {
                let _ = told.force_send(happened);
            }
        };
        border::BorderRouter::start(interface, links, tell)
            .map(BorderRouter)
            .map_err(|error| vec![failed(&error)])
    }

    /// Takes back what it announced, and stops.
    pub(crate) fn stop(&self) {
        self.0.stop();
    }

    /// Its own interface's name.
    pub(crate) fn interface(&self) -> &str {
        self.0.interface()
    }

    /// What `jadpo thread` is told of it.
    pub(crate) fn shown(&self) -> Value {
        routing(&self.0.doing(), &self.0.published(), &self.0.passage())
    }
}

/// What the log is told of what a border router does.
fn happened(doing: &Doing) -> Option<Happened> {
    Some(match doing {
        Doing::Looking { .. } => return None,
        Doing::Announcing {
            interface,
            route,
            range,
        } => Happened::Announced {
            interface: interface.clone(),
            route: route.to_string(),
            range: range.map(|range| range.to_string()),
        },
        Doing::Idle => Happened::Unannounced {
            message: "The radio is on no Thread network.".to_string(),
        },
        Doing::Anothers => Happened::Unannounced {
            message: "Another border router gives the Thread network its address range, and routes to it.".to_string(),
        },
        Doing::Waiting(waiting) => Happened::Unannounced {
            message: format!("{}. {}.", capital(&waiting.found()), waiting.fix()),
        },
    })
}

/// What a border router does, for `jadpo thread`: which devices are found
/// is numbers alone, since their names are their own words, and so is what
/// was passed on, since whose it was is nobody else's to know.
fn routing(doing: &Doing, published: &Published, passage: &Passage) -> Value {
    let (state, on, route, range, why) = match doing {
        Doing::Idle => ("idle", None, None, None, None),
        Doing::Anothers => ("another", None, None, None, None),
        Doing::Looking { interface } => ("looking", interface.as_ref(), None, None, None),
        Doing::Announcing {
            interface,
            route,
            range,
        } => (
            "announcing",
            Some(interface),
            Some(route),
            range.as_ref(),
            None,
        ),
        Doing::Waiting(why) => ("waiting", None, None, None, Some(why)),
    };
    json!({
        "state": state,
        "interface": on,
        "route": route.map(|route| route.to_string()),
        "range": range.map(|range| range.to_string()),
        "reason": why.map(|why| sentence(&why.found())),
        "next": why.map(border::Waiting::fix),
        "published": {
            "devices": published.count.devices,
            "elsewhere": published.count.elsewhere,
            "reason": published.refused.as_ref().map(|why| sentence(&why.found())),
            "next": published.refused.as_ref().map(border::Unpublished::fix),
        },
        "passing": passing(passage),
    })
}

/// What passes between the Thread network and the home's.
fn passing(passage: &Passage) -> Value {
    let (passed, refused) = (&passage.passed, &passage.passed.refused);
    let nat64 = passage.nat64.map(|range| {
        json!({
            "range": range.to_string(),
            "sessions": passed.sessions,
        })
    });
    json!({
        "open": passage.is_passing,
        "to_devices": passed.inward,
        "from_devices": passed.outward,
        "refused": {
            "elsewhere": refused.elsewhere,
            "not_matter": refused.not_matter,
            "here": refused.here,
            "too_many": refused.too_many,
            "broken": refused.broken,
        },
        "nat64": nat64,
        "nat64_elsewhere": passage.nat64_elsewhere,
        "reason": passage.refused.as_ref().map(|why| sentence(&why.found())),
        "next": passage.refused.as_ref().map(border::Unreached::fix),
    })
}

/// A radio in use, on a thread of its own, until it is stopped.
pub(crate) struct Radio {
    running: jadpo_thread::Radio,
}

impl Radio {
    /// Starts using `setting`'s radio on the network `dataset` holds. A
    /// radio that can't be used stops nothing else, since devices on other
    /// networks are reached all the same: `told` is what happened to it.
    /// `border` is the network's border router, when Jadpo is.
    pub(crate) fn start(
        setting: &RadioSetting,
        dataset: &jadpo_matter::ThreadDataset,
        border: Option<&BorderRouter>,
        mesh: &Mesh,
        told: &async_channel::Sender<Happened>,
    ) -> Option<Radio> {
        let config = jadpo_thread::Config {
            device: setting.device.clone(),
            dataset: zeroize::Zeroizing::new(dataset.tlvs().to_vec()),
            mesh: mesh.0.clone(),
            border: border.map(|border| border.0.side()),
        };
        let variable = setting.variable.clone();
        let said = move |message: &str| said(&variable, message);
        let tell = {
            let (told, said) = (told.clone(), said.clone());
            move |happened| {
                let happened = match happened {
                    jadpo_thread::Happened::Refused(refusal) => Happened::Refused {
                        message: said(&refusal.to_string()),
                    },
                    jadpo_thread::Happened::Joined { firmware, role } => Happened::Joined {
                        firmware,
                        role: role.name(),
                    },
                    jadpo_thread::Happened::Lost(why) => Happened::Lost {
                        message: said(&why),
                    },
                    jadpo_thread::Happened::Stopped(why) => Happened::Stopped {
                        message: said(&why),
                    },
                };
                // The newest matter most to whoever reads them late.
                let _ = told.force_send(happened);
            }
        };
        match jadpo_thread::Radio::start(config, tell) {
            Ok(running) => Some(Radio { running }),
            Err(error) => {
                let _ = told.force_send(Happened::Stopped {
                    message: said(&format!("its thread didn't start: {error}")),
                });
                None
            }
        }
    }

    /// How it is, in a word: all that `/health/ready` says of it.
    pub(crate) fn word(&self) -> &'static str {
        word(&self.running.status().state)
    }

    /// What `jadpo thread` is told of it ([`shown`]).
    pub(crate) fn shown(&self) -> Value {
        shown(&self.running.status())
    }

    /// Stops it, and waits until its device is let go.
    pub(crate) fn stop(self) {
        drop(self.running);
    }
}

fn word(state: &State) -> &'static str {
    match state {
        State::Opening => "opening",
        State::Refused(_) => "refused",
        State::Joining => "joining",
        State::Joined(_) => "joined",
        State::Lost(_) => "lost",
        State::Stopped { .. } => "stopped",
    }
}

/// What `jadpo thread` is told of a radio: its firmware and network, which
/// are strangers' words, cleaned as the radio's are read and here, and when
/// it isn't in use why, and what to do. Of the network it is told what
/// anyone in range of it hears, and nothing else its dataset holds.
fn shown(status: &Status) -> Value {
    let (role, reason, next) = match &status.state {
        State::Opening | State::Joining => (None, None, None),
        State::Joined(role) => (Some(role.name()), None, None),
        State::Refused(refusal) => (None, Some(refusal.found()), Some(refusal.fix())),
        State::Lost(why) => (
            None,
            Some(why.clone()),
            Some(
                "Check that the radio is plugged in. Jadpo uses it again by itself once it answers"
                    .to_string(),
            ),
        ),
        State::Stopped { why, fix } => (None, Some(why.clone()), Some(fix.clone())),
    };
    let network = status.network.as_ref().map(|network| {
        json!({
            "name": jadpo_matter::device::cleaned(&network.name, NAME_MAX),
            "channel": network.channel,
            "pan_id": network.pan_id,
        })
    });
    json!({
        "state": word(&status.state),
        "firmware": status.firmware,
        "network": network,
        "role": role,
        "reason": reason.as_deref().map(sentence),
        "next": next,
    })
}

/// `words` as a sentence of its own.
fn sentence(words: &str) -> String {
    capital(words) + "."
}

fn capital(words: &str) -> String {
    let mut rest = words.chars();
    let first = rest.next().map(|first| first.to_ascii_uppercase());
    first.into_iter().chain(rest).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jadpo_thread::border::announce::Ranges;
    use jadpo_thread::border::gate::{Passed, Refused};
    use jadpo_thread::border::nat64::Mapped;
    use jadpo_thread::border::{Count, Unpublished, Unreached, Waiting};
    use jadpo_thread::{Network, Refusal, Role};

    fn status(state: State, name: Option<&str>) -> Status {
        Status {
            state,
            firmware: name.map(|_| "OPENTHREAD/1".to_string()),
            network: name.map(|name| Network {
                name: name.to_string(),
                channel: 15,
                pan_id: 0x4f1e,
            }),
        }
    }

    #[test]
    fn what_is_told_of_a_radio_is_its_state_and_what_to_do() {
        let joined = shown(&status(State::Joined(Role::Leader), Some("jadpo-4f1e")));
        assert_eq!(
            joined,
            json!({
                "state": "joined",
                "firmware": "OPENTHREAD/1",
                "network": {"name": "jadpo-4f1e", "channel": 15, "pan_id": 0x4f1e},
                "role": "leader",
                "reason": null,
                "next": null,
            })
        );
        let busy = shown(&status(State::Refused(Refusal::Busy), None));
        assert_eq!(busy["state"], "refused");
        assert_eq!(busy["reason"], "Another program is using it.");
        assert_eq!(busy["next"], Refusal::Busy.fix());
        for (state, word) in [
            (State::Lost("it stopped answering".to_string()), "lost"),
            (
                State::Stopped {
                    why: "it failed".to_string(),
                    fix: "Start the app again".to_string(),
                },
                "stopped",
            ),
        ] {
            let told = shown(&status(state, Some("jadpo-4f1e")));
            assert_eq!(told["state"], word);
            assert!(told["reason"].is_string() && told["next"].is_string());
            assert_eq!(told["network"]["channel"], 15, "what it was is known");
        }
    }

    /// Whoever made the network named it.
    #[test]
    fn a_networks_name_is_cleaned() {
        let named = |name: &str| {
            let told = shown(&status(State::Joining, Some(name)));
            told["network"]["name"].clone()
        };
        assert_eq!(named("\u{1b}[2JHome\u{202E}"), "[2JHome");
        assert_eq!(named(&"x".repeat(40)), "x".repeat(16));
        assert_eq!(named("\u{7}"), Value::Null);
    }

    /// What the log and `jadpo thread` are told of each thing a border
    /// router does (area 11, "What it announces on your network"; chunk
    /// MT17).
    #[test]
    fn what_a_border_router_does_is_logged_and_shown() {
        let network = Ranges::of([0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF]);
        let (route, range) = (network.route, network.range);
        let announcing = |range| Doing::Announcing {
            interface: "eth0".to_string(),
            route,
            range,
        };
        let shown = |state: &str, interface: Value, route: Value, range: Value| {
            json!({
                "state": state,
                "interface": interface,
                "route": route,
                "range": range,
                "reason": null,
                "next": null,
                "published": {
                    "devices": 3,
                    "elsewhere": 1,
                    "reason": null,
                    "next": null,
                },
                "passing": {
                    "open": true,
                    "to_devices": 20,
                    "from_devices": 10,
                    "refused": {
                        "elsewhere": 1,
                        "not_matter": 2,
                        "here": 3,
                        "too_many": 4,
                        "broken": 5,
                    },
                    "nat64": {"range": "fd64::64:0:0:0/96", "sessions": 6},
                    "nat64_elsewhere": false,
                    "reason": null,
                    "next": null,
                },
            })
        };
        let mut published = Published {
            count: Count {
                devices: 3,
                elsewhere: 1,
            },
            refused: None,
        };
        let mut passage = Passage {
            is_passing: true,
            passed: Passed {
                inward: 20,
                outward: 10,
                refused: Refused {
                    elsewhere: 1,
                    not_matter: 2,
                    here: 3,
                    too_many: 4,
                    broken: 5,
                },
                sessions: 6,
            },
            nat64: Some(Mapped::new([0xFD, 0x64, 0, 0, 0, 0, 0, 0, 0, 0x64, 0, 0])),
            nat64_elsewhere: false,
            refused: None,
        };
        let (routed, given) = ("fded:1e33:f167:1::/64", "fd01:2345:6789:cdef::/64");
        let announced = |range: Option<&str>| {
            Some(Happened::Announced {
                interface: "eth0".to_string(),
                route: routed.to_string(),
                range: range.map(str::to_string),
            })
        };
        let quiet = |message: &str| {
            Some(Happened::Unannounced {
                message: message.to_string(),
            })
        };
        let on = json!("eth0");
        for (doing, logged, expected) in [
            (
                announcing(Some(range)),
                announced(Some(given)),
                shown("announcing", on.clone(), json!(routed), json!(given)),
            ),
            (
                announcing(None),
                announced(None),
                shown("announcing", on.clone(), json!(routed), Value::Null),
            ),
            (
                Doing::Looking {
                    interface: Some("eth0".to_string()),
                },
                None,
                shown("looking", on, Value::Null, Value::Null),
            ),
            (
                Doing::Idle,
                quiet("The radio is on no Thread network."),
                shown("idle", Value::Null, Value::Null, Value::Null),
            ),
            (
                Doing::Anothers,
                quiet(
                    "Another border router gives the Thread network its address range, and routes to it.",
                ),
                shown("another", Value::Null, Value::Null, Value::Null),
            ),
        ] {
            assert_eq!(happened(&doing), logged);
            assert_eq!(routing(&doing, &published, &passage), expected);
        }

        let waiting = Doing::Waiting(Waiting::Several(vec!["eth0".into(), "wlan0".into()]));
        let why = "This machine is on several networks (`eth0`, `wlan0`), and has no default route to say which is the home's.";
        let fix = "Name the home's with `interface:` in the Matter connection";
        assert_eq!(happened(&waiting), quiet(&format!("{why} {fix}.")));
        let shown = routing(&waiting, &published, &passage);
        assert_eq!(shown["state"], "waiting");
        assert_eq!(shown["reason"], why);
        assert_eq!(shown["next"], fix);

        published.refused = Some(Unpublished::Taken);
        let shown = routing(&announcing(None), &published, &passage);
        assert_eq!(shown["reason"], Value::Null, "it announces all the same");
        assert_eq!(
            shown["published"]["reason"],
            "Another program on this machine keeps mDNS's port, UDP 5353, to itself, so nothing on the home's network finds the Thread network's devices."
        );
        assert_eq!(shown["published"]["next"], Unpublished::Taken.fix());

        let unreached = Unreached::Addressless("eth0".to_string());
        passage = Passage {
            nat64_elsewhere: true,
            refused: Some(unreached.clone()),
            ..Passage::default()
        };
        let shown = routing(&announcing(None), &published, &passage);
        let passing = &shown["passing"];
        assert_eq!(passing["nat64"], Value::Null);
        assert_eq!(passing["nat64_elsewhere"], true);
        let why = passing["reason"].as_str().unwrap();
        assert!(why.starts_with("This machine has no IPv6 address on `eth0`"));
        assert_eq!(passing["next"], unreached.fix());
    }
}
