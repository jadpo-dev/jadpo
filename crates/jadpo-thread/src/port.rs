//! The radio's serial device, read and written a Spinel frame at a time:
//! opened for this process alone, in raw mode, on the thread that runs the
//! radio.
//!
//! A dongle with USB of its own takes any speed; one behind a serial chip
//! answers only at its firmware's, so [`crate::probe`] tries each of
//! [`SPEEDS`].

use std::io::{Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;
use std::time::Duration;

use async_io::{Async, Timer};
use futures_lite::future;
use rustix::fs::{FlockOperation, OFlags};
use serial2::{CharSize, FlowControl, Parity, StopBits};
use zeroize::Zeroizing;

use crate::hdlc;

/// The speeds radios' firmware is built with, in bits a second, in the
/// order they are tried: OpenThread's own default for a co-processor
/// behind a serial chip, then the one older builds have.
pub const SPEEDS: [u32; 2] = [460_800, 115_200];

/// The longest a frame waits to be written: a dongle that takes nothing
/// for this long is no longer there.
const WRITING: Duration = Duration::from_secs(2);

/// How much of what came in last is kept for telling a radio on other
/// firmware by.
const HEARD: usize = 512;

/// An open serial device.
#[derive(Debug)]
pub struct Port {
    line: Async<std::fs::File>,
    settings: serial2::SerialPort,
    decoder: hdlc::Decoder,
    /// What was read and not yet taken, and how much of it was.
    came: Vec<u8>,
    taken: usize,
    heard: Vec<u8>,
}

impl Port {
    /// Opens the serial device at `path` for this process alone.
    pub fn open(path: &Path) -> std::io::Result<Port> {
        // Not waiting for a line that says it is ready, nor taking the
        // device as the terminal this process is run from.
        let flags = OFlags::NONBLOCK | OFlags::NOCTTY;
        let file = std::fs::File::options()
            .read(true)
            .write(true)
            .custom_flags(flags.bits().cast_signed())
            .open(path)?;
        // Before any of it is changed: another kind of device is not ours.
        if !rustix::termios::isatty(&file) {
            return Err(rustix::io::Errno::NOTTY.into());
        }
        // Held, before anything of the line's is changed, in both ways
        // other programs that use a serial device look for: a lock on it,
        // which some take as they open one, and the terminal's own mark,
        // which refuses whoever opens it later.
        if let Err(rustix::io::Errno::WOULDBLOCK) =
            rustix::fs::flock(&file, FlockOperation::NonBlockingLockExclusive)
        {
            return Err(std::io::ErrorKind::ResourceBusy.into());
        }
        rustix::termios::ioctl_tiocexcl(&file)?;
        let settings = serial2::SerialPort::from(OwnedFd::from(file.try_clone()?));
        let port = Port {
            line: Async::new(file)?,
            settings,
            decoder: hdlc::Decoder::default(),
            came: Vec::new(),
            taken: 0,
            heard: Vec::new(),
        };
        port.set(raw)?;
        Ok(port)
    }

    /// Changes the line's settings. The system first waits until what was
    /// written has gone, which on a radio that takes nothing is for ever,
    /// so what hasn't is dropped.
    fn set(
        &self,
        change: impl FnOnce(serial2::Settings) -> std::io::Result<serial2::Settings>,
    ) -> std::io::Result<()> {
        self.settings.discard_output_buffer()?;
        let settings = change(self.settings.get_configuration()?)?;
        self.settings.set_configuration(&settings)
    }

    /// Sets the line's speed, dropping what came before: `false` when the
    /// device has none to set, as one with USB of its own.
    pub fn speed(&mut self, bits: u32) -> bool {
        let set = self
            .set(|mut settings| {
                settings.set_baud_rate(bits)?;
                Ok(settings)
            })
            .is_ok();
        self.forget();
        set
    }

    /// Drops what has come in.
    pub fn forget(&mut self) {
        let _ = self.settings.discard_input_buffer();
        self.decoder = hdlc::Decoder::default();
        self.came.clear();
        self.taken = 0;
        self.heard.clear();
    }

    /// What came in since [`Port::forget`], the last [`HEARD`] bytes of it.
    pub fn heard(&self) -> &[u8] {
        &self.heard
    }

    /// Writes `bytes` as they are.
    pub async fn write(&mut self, mut bytes: &[u8]) -> std::io::Result<()> {
        let writing = async {
            while !bytes.is_empty() {
                let wrote = self.line.write_with(|mut line| line.write(bytes)).await?;
                if wrote == 0 {
                    return Err(std::io::ErrorKind::WriteZero.into());
                }
                bytes = bytes.get(wrote..).unwrap_or_default();
            }
            Ok(())
        };
        future::or(writing, async {
            Timer::after(WRITING).await;
            Err(std::io::ErrorKind::TimedOut.into())
        })
        .await
    }

    /// Writes one Spinel `frame`. One of them gives the radio the
    /// network's keys, so what was made of it for the line is wiped however
    /// the writing ends: done, failed or dropped halfway.
    pub async fn send(&mut self, frame: &[u8]) -> std::io::Result<()> {
        let line = Zeroizing::new(hdlc::encoded(frame));
        self.write(&line).await
    }

    /// The next frame. Dropped before it is done, it loses nothing: what
    /// was read is kept for the next call.
    pub async fn frame(&mut self) -> std::io::Result<Vec<u8>> {
        loop {
            while let Some(&byte) = self.came.get(self.taken) {
                self.taken += 1;
                if let Some(frame) = self.decoder.take(byte) {
                    return Ok(frame);
                }
            }
            self.more().await?;
        }
    }

    /// Reads what has come in, waiting for the first of it.
    async fn more(&mut self) -> std::io::Result<()> {
        let mut room = [0; HEARD];
        let read = self.line.read_with(|mut line| line.read(&mut room)).await?;
        let read = room.get(..read).unwrap_or_default();
        if read.is_empty() {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        self.came.clear();
        self.came.extend_from_slice(read);
        self.taken = 0;
        self.heard.extend_from_slice(read);
        let over = self.heard.len().saturating_sub(HEARD);
        self.heard.drain(..over);
        Ok(())
    }
}

impl Drop for Port {
    /// The next to open the device may, even while another holds it open;
    /// and closing it waits for nothing a radio never took. The lock is let
    /// go by name, or it would last as long as any copy of the open file: a
    /// program that is being started has one until it runs.
    fn drop(&mut self) {
        let _ = self.settings.discard_output_buffer();
        let _ = rustix::termios::ioctl_tiocnxcl(self.line.get_ref());
        let _ = rustix::fs::flock(self.line.get_ref(), FlockOperation::Unlock);
    }
}

/// A radio's line: eight bits, no parity, one stop bit, and every byte
/// given as it is.
fn raw(mut settings: serial2::Settings) -> std::io::Result<serial2::Settings> {
    settings.set_raw();
    settings.set_char_size(CharSize::Bits8);
    settings.set_parity(Parity::None);
    settings.set_stop_bits(StopBits::One);
    settings.set_flow_control(FlowControl::None);
    Ok(settings)
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::ffi::OsStrExt as _;

    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};

    use super::*;

    /// A program another thread is starting has a copy of the open device
    /// until it runs, which may be after this one is done with it.
    #[test]
    fn the_device_is_free_once_dropped_whoever_has_a_copy_of_it() {
        let radio = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&radio).unwrap();
        unlockpt(&radio).unwrap();
        let name = ptsname(&radio, Vec::new()).unwrap();
        let path = Path::new(std::ffi::OsStr::from_bytes(name.to_bytes()));
        let port = Port::open(path).unwrap();
        let copy = port.line.get_ref().try_clone().unwrap();
        drop(port);
        assert!(Port::open(path).is_ok());
        drop(copy);
    }
}
