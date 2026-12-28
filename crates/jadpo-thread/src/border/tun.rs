//! A TUN device attached to a network interface of its own.
//!
//! Linux makes such an interface for one `ioctl` alone, `TUNSETIFF`, which
//! neither the standard library nor rustix has a safe call for, and which
//! netlink refuses, so this file has the `unsafe` it takes. What must hold
//! for it:
//!
//! - the kernel reads and writes one `ifreq` at the pointer, 40 bytes on
//!   the 64-bit systems Jadpo builds for, and [`Request`] is as long and
//!   as aligned, so it stays within it;
//! - every byte pattern the kernel may write there is a [`Request`];
//! - it keeps no pointer once the call returns.
#![allow(unsafe_code)]

use std::ffi::c_int;

use rustix::fd::OwnedFd;
use rustix::io::Errno;
use rustix::ioctl::{Opcode, Updater, ioctl, opcode};

/// What its interface is called, the kernel putting the first number free
/// in place of `%d`. `jadpo-matter`'s mDNS leaves such names out.
const NAME: &[u8] = b"jadpo%d";

/// `TUNSETIFF`: Linux defines it over an `int`, though it takes an `ifreq`.
const TUNSETIFF: Opcode = opcode::write::<c_int>(b'T', 202);

/// A layer 3 interface, whose packets come with nothing before them.
const IFF_TUN: u16 = 0x0001;
const IFF_NO_PI: u16 = 0x1000;

/// Linux's `ifreq`, as `TUNSETIFF` uses it.
#[repr(C, align(8))]
struct Request {
    name: [u8; 16],
    flags: u16,
    rest: [u8; 22],
}

const _: () = assert!(size_of::<Request>() == 40);

/// Makes an interface that lasts while `device`, a TUN device just opened,
/// stays open: its name.
pub(super) fn attach(device: &OwnedFd) -> rustix::io::Result<String> {
    let mut request = Request {
        name: [0; 16],
        flags: IFF_TUN | IFF_NO_PI,
        rest: [0; 22],
    };
    for (to, from) in request.name.iter_mut().zip(NAME) {
        *to = *from;
    }
    // SAFETY: `request` is a whole `ifreq`, live and borrowed by nothing
    // else until the call returns, and `TUNSETIFF` reads and writes one.
    unsafe { ioctl(device, Updater::<TUNSETIFF, Request>::new(&mut request)) }?;
    let name = request.name.split(|byte| *byte == 0).next();
    let name = name.and_then(|name| std::str::from_utf8(name).ok());
    name.map(str::to_string).ok_or(Errno::INVAL)
}
