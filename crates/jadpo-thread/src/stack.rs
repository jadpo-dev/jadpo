//! OpenThread on a thread of its own (chunk MT12): the radio opened and
//! asked what it is, a network formed or joined from its dataset, and both
//! taken up again when the radio is lost and found.
//!
//! OpenThread is C++ whose state is one a process and no other thread may
//! touch, so all of it lives in one future on one thread, and nothing of
//! it leaves: the rest of Jadpo starts a [`Radio`], hears what
//! [`Happened`], and stops it.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use async_io::Timer;
use futures_lite::future;
use getrandom::SysRng;
use openthread::spinel::{SpinelRadio, SpinelRadioResources};
use openthread::{DeviceRole, OpenThread, OtResources, Radio as _};
use rand_core::UnwrapErr;
use zeroize::Zeroizing;

use crate::kept::Kept;
use crate::link::{Broken, Guard, Line};
use crate::probe::{self, Found, Refusal};

/// How long after a radio is lost it is looked for again, doubling up to
/// [`LONGEST_WAIT`].
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// How often a device that isn't a radio is looked at, to see whether it
/// has been unplugged.
const LOOKING: Duration = Duration::from_secs(2);

/// How often the stack's role is looked at when nothing says it changed.
const WATCHING: Duration = Duration::from_secs(1);

/// The most routers a network has before another stays a child, OpenThread's
/// own threshold: past it a new router's traffic costs the network more
/// than the route it adds is worth.
const ROUTERS: usize = 16;

/// How long the network has to answer a request to be a router before it is
/// asked again.
const ASKING: Duration = Duration::from_secs(10);

/// The text [`OpenThread::version`] carries when OpenThread was compiled
/// with `jadpo_std::matter::OPENTHREAD_FLAGS`.
const BUILT: &str = "; OPENTHREAD;";

/// What a radio is started with.
pub struct Config {
    /// Its serial device.
    pub device: PathBuf,
    /// The active operational dataset of the network it is on, as Thread
    /// writes it: secret, and wiped as it is dropped.
    pub dataset: Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("device", &self.device)
            .finish_non_exhaustive()
    }
}

/// What Jadpo is on the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// On it, and forwarding for no one yet.
    Child,
    Router,
    /// The router that keeps the network's list of routers.
    Leader,
}

impl Role {
    /// Its name, as Thread has it.
    pub fn name(self) -> &'static str {
        match self {
            Role::Child => "child",
            Role::Router => "router",
            Role::Leader => "leader",
        }
    }
}

/// What a radio's owner is told, none of it secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Happened {
    /// The device isn't a radio Jadpo can use, for `refusal`. Said once for
    /// each reason; it is looked for again.
    Refused(Refusal),
    /// The radio is on its network as `role`, said again when that changes.
    Joined { firmware: String, role: Role },
    /// The radio, which was in use, is lost for the reason given, and is
    /// looked for again.
    Lost(String),
    /// The radio is given up until the app restarts, for the reason given.
    Stopped(String),
}

/// A radio in use, or looked for, until it is stopped or dropped.
#[derive(Debug)]
pub struct Radio {
    stop: async_channel::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Radio {
    /// Starts a thread that runs the radio `config` names, telling `say`
    /// what happens. A process has one radio at a time.
    pub fn start(
        config: Config,
        say: impl Fn(Happened) + Send + 'static,
    ) -> std::io::Result<Radio> {
        let (stop, stopped) = async_channel::bounded::<()>(1);
        let thread = std::thread::Builder::new()
            .name("jadpo-thread".to_string())
            .spawn(move || {
                let run = std::panic::AssertUnwindSafe(|| {
                    async_io::block_on(future::or(
                        async {
                            let _ = stopped.recv().await;
                        },
                        run(&config, &say),
                    ));
                });
                // OpenThread's state after a panic is anyone's guess, so it
                // isn't started again.
                if std::panic::catch_unwind(run).is_err() {
                    say(Happened::Stopped(
                        "it failed in a way that needs the app restarted".to_string(),
                    ));
                }
            })?;
        Ok(Radio {
            stop,
            thread: Some(thread),
        })
    }

    /// Stops the radio, and waits until its device is closed.
    pub fn stop(&mut self) {
        self.stop.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Radio {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Runs the radio until dropped.
async fn run(config: &Config, say: &impl Fn(Happened)) {
    if !OpenThread::version().contains(BUILT) {
        say(Happened::Stopped(
            "OpenThread was compiled without Jadpo's settings. Build the app again from an empty target folder".to_string(),
        ));
        return;
    }
    let mut kept = Kept::default();
    let mut refused = None;
    let mut wait = FIRST_WAIT;
    loop {
        let refusal = match probe::opened(&config.device).await {
            Ok((port, found)) => {
                refused = None;
                let started = std::time::Instant::now();
                let why = on(port, &found, config, &mut kept, say).await;
                say(Happened::Lost(why));
                // One that keeps failing as it starts isn't tried in a rush.
                if started.elapsed() > LONGEST_WAIT {
                    wait = FIRST_WAIT;
                }
                None
            }
            Err(refusal) => Some(refusal),
        };
        if let Some(refusal) = refusal {
            let other = refusal.is_other();
            if refused.as_ref() != Some(&refusal) {
                say(Happened::Refused(refusal.clone()));
                refused = Some(refusal);
            }
            if other {
                unplugged(&config.device).await;
                wait = FIRST_WAIT;
                continue;
            }
        }
        Timer::after(wait).await;
        wait = (wait * 2).min(LONGEST_WAIT);
    }
}

/// Waits until the device at `path` is gone, or another is there.
async fn unplugged(path: &Path) {
    use std::os::unix::fs::MetadataExt as _;
    let seen = || {
        let about = std::fs::metadata(path).ok()?;
        Some((about.ino(), about.rdev(), about.ctime(), about.ctime_nsec()))
    };
    let first = seen();
    while seen() == first {
        Timer::after(LOOKING).await;
    }
}

/// Runs the network over the radio on `port` until the radio is lost: why.
async fn on(
    port: crate::port::Port,
    found: &Found,
    config: &Config,
    kept: &mut Kept,
    say: &impl Fn(Happened),
) -> String {
    let broken = Rc::new(Broken::default());
    let mut room: Box<SpinelRadioResources> = Box::default();
    let mut radio = SpinelRadio::new(Line::new(port, &broken), &mut room);
    let Ok(caps) = radio.init().await else {
        return "it stopped answering as it was started".to_string();
    };
    broken.started();
    let mut random = UnwrapErr(SysRng);
    // OpenThread shows this address to nobody: the one on the air is its
    // own, random and kept with the rest of what it keeps.
    let mut eui64 = [0; 8];
    if getrandom::fill(&mut eui64).is_err() {
        return "the system gave no random numbers".to_string();
    }
    let has_network = kept.has_network();
    let mut resources = Box::new(OtResources::new());
    let thread = match OpenThread::new(eui64, &caps, &mut random, kept, &mut resources) {
        Ok(thread) => thread,
        Err(error) => return format!("OpenThread didn't start ({error})"),
    };
    let begun = if has_network {
        Ok(())
    } else {
        thread.set_active_dataset_tlv(&config.dataset)
    }
    .and_then(|()| thread.enable_ipv6(true))
    .and_then(|()| thread.enable_thread(true));
    if let Err(error) = begun {
        return format!("OpenThread didn't take the network's dataset ({error})");
    }
    let running = async { thread.run(Guard::new(radio, &broken)).await };
    let watching = async {
        watch(&thread, found, say).await;
        String::new()
    };
    future::or(broken.wait(), future::or(running, watching)).await
}

/// Says each change of role, and has a child become a router.
async fn watch(thread: &OpenThread<'_>, found: &Found, say: &impl Fn(Happened)) {
    let mut last = None;
    let mut asked: Option<std::time::Instant> = None;
    loop {
        let role = match thread.device_role() {
            DeviceRole::Child => Some(Role::Child),
            DeviceRole::Router => Some(Role::Router),
            DeviceRole::Leader => Some(Role::Leader),
            _ => None,
        };
        if role != last {
            if let Some(role) = role {
                say(Happened::Joined {
                    firmware: found.firmware.clone(),
                    role,
                });
            }
            last = role;
        }
        // OpenThread would do it by itself, up to two minutes later.
        if role == Some(Role::Child) && asked.is_none_or(|asked| asked.elapsed() > ASKING) {
            let mut routers = 0;
            thread.route_table(|_| routers += 1);
            if routers < ROUTERS && thread.become_router().is_ok() {
                asked = Some(std::time::Instant::now());
            }
        }
        future::or(thread.wait_changed(), async {
            Timer::after(WATCHING).await;
        })
        .await;
    }
}
