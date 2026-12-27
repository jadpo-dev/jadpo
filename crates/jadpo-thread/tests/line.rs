//! A serial line to a radio that isn't there: a pseudo-terminal, whose
//! one end Jadpo opens by its name as it would a dongle's serial device,
//! and at whose other end a test's own radio answers, or OpenThread's
//! simulated one.

use std::fs::File;
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rustix::fs::{Mode, OFlags};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{OptionalActions, tcgetattr, tcsetattr};

/// A line, and the name Jadpo opens it by.
pub struct Line {
    pub path: PathBuf,
    /// The radio's end.
    pub radio: File,
    /// Jadpo's end, held open so that the line outlives each time Jadpo
    /// closes it.
    _held: OwnedFd,
}

impl Line {
    pub fn new() -> Line {
        let radio = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&radio).unwrap();
        unlockpt(&radio).unwrap();
        let name = ptsname(&radio, Vec::new()).unwrap();
        let held = rustix::fs::open(&*name, OFlags::RDWR | OFlags::NOCTTY, Mode::empty()).unwrap();
        // Nothing is echoed back before Jadpo opens it.
        let mut raw = tcgetattr(&held).unwrap();
        raw.make_raw();
        tcsetattr(&held, OptionalActions::Now, &raw).unwrap();
        Line {
            path: PathBuf::from(name.into_string().unwrap()),
            radio: File::from(radio),
            _held: held,
        }
    }
}

/// A radio of a test's own, answering on a thread until it is dropped.
pub struct Radio {
    pub path: PathBuf,
    done: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Radio {
    /// A radio that answers whatever bytes come in with what `answer`
    /// gives for them.
    pub fn answering(mut answer: impl FnMut(&[u8]) -> Vec<u8> + Send + 'static) -> Radio {
        let Line {
            path,
            mut radio,
            _held,
        } = Line::new();
        rustix::fs::fcntl_setfl(&radio, OFlags::RDWR | OFlags::NONBLOCK).unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&done);
        let thread = std::thread::spawn(move || {
            let _held = _held;
            let mut room = [0; 4096];
            while !stop.load(Ordering::SeqCst) {
                match radio.read(&mut room) {
                    Ok(read) => {
                        let mut answer = &answer(&room[..read])[..];
                        while !answer.is_empty() && !stop.load(Ordering::SeqCst) {
                            match radio.write(answer) {
                                Ok(wrote) => answer = &answer[wrote..],
                                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                                    std::thread::sleep(Duration::from_millis(1));
                                }
                                Err(error) => panic!("the line failed: {error}"),
                            }
                        }
                    }
                    Err(error) if error.kind() == ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    Err(error) => panic!("the line failed: {error}"),
                }
            }
        });
        Radio {
            path,
            done,
            thread: Some(thread),
        }
    }

    /// A radio that speaks Spinel, answering each request with the
    /// property's value `give` has for it, and a reset with its status.
    pub fn speaking(give: impl Fn(u8) -> Option<Vec<u8>> + Send + 'static) -> Radio {
        use jadpo_thread::hdlc::{Decoder, encoded};
        let mut decoder = Decoder::default();
        Radio::answering(move |bytes| {
            let mut out = Vec::new();
            for frame in bytes.iter().filter_map(|&byte| decoder.take(byte)) {
                match frame[..] {
                    [_, 1, ..] => out.extend(encoded(&[0x80, 6, 0, 114])),
                    [header, 2, property, ..] => {
                        // `SPINEL_STATUS_PROP_NOT_FOUND`, for one it lacks.
                        let answer = match give(property) {
                            Some(value) => [&[header, 6, property][..], &value].concat(),
                            None => vec![header, 6, 0, 13],
                        };
                        out.extend(encoded(&answer));
                    }
                    _ => {}
                }
            }
            out
        })
    }
}

impl Drop for Radio {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
