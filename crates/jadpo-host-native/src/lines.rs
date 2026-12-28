//! Lines that may hold a secret, such as a device's pairing code, read so
//! that no copy of one stays in memory: each is held in one buffer, which
//! is wiped as the next is read, as it grows and as it goes. A buffered
//! reader keeps what it read, and text that grows leaves its old copies.

use std::io::Read;

use zeroize::{Zeroize as _, Zeroizing};

/// How long a line may be before the buffer grows.
const ROOM: usize = 4096;

/// The lines `from` gives, each `longest` bytes at most.
#[allow(missing_debug_implementations)] // It may hold a secret.
pub struct Lines<R> {
    from: R,
    longest: usize,
    room: Zeroizing<Vec<u8>>,
    /// How much of the buffer the line given last took, its end included.
    given: usize,
    /// How much of it has been read.
    read: usize,
}

impl<R: Read> Lines<R> {
    pub fn new(from: R, longest: usize) -> Lines<R> {
        Lines {
            from,
            longest,
            room: Zeroizing::new(vec![0; ROOM.min(longest.saturating_add(1))]),
            given: 0,
            read: 0,
        }
    }

    /// The next line without its end, or the last that has none; `None`
    /// once there are no more. One longer than it may be is an error.
    pub fn next_line(&mut self) -> std::io::Result<Option<&[u8]>> {
        self.pass_over();
        let mut looked = 0;
        let end = loop {
            let held = self.room.get(looked..self.read).unwrap_or_default();
            if let Some(at) = held.iter().position(|byte| *byte == b'\n') {
                let end = looked + at;
                self.given = end + 1;
                break end;
            }
            looked = self.read;
            if looked > self.longest {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            if self.read == self.room.len() {
                self.grow();
            }
            let free = self.room.get_mut(self.read..).unwrap_or_default();
            match self.from.read(free) {
                Ok(0) if self.read == 0 => return Ok(None),
                Ok(0) => {
                    self.given = self.read;
                    break self.read;
                }
                Ok(count) => self.read += count,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        };
        if end > self.longest {
            return Err(std::io::ErrorKind::InvalidData.into());
        }
        Ok(self.room.get(..end))
    }

    /// Wipes the line given last, and moves what came after it up.
    fn pass_over(&mut self) {
        self.room.copy_within(self.given..self.read, 0);
        let left = self.read - self.given;
        if let Some(gone) = self.room.get_mut(left..self.read) {
            gone.zeroize();
        }
        self.read = left;
        self.given = 0;
    }

    /// A buffer twice as long, the one before it wiped.
    fn grow(&mut self) {
        let mut more = Zeroizing::new(vec![0; self.room.len() * 2]);
        if let Some(start) = more.get_mut(..self.room.len()) {
            start.copy_from_slice(&self.room);
        }
        self.room = more;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gives a few bytes at a time, as a socket may.
    struct Slowly<'a>(&'a [u8]);

    impl Read for Slowly<'_> {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            let count = self.0.len().min(into.len()).min(7);
            let (now, later) = self.0.split_at(count);
            into[..count].copy_from_slice(now);
            self.0 = later;
            Ok(count)
        }
    }

    fn all(text: &[u8], longest: usize) -> Vec<Result<Vec<u8>, std::io::ErrorKind>> {
        let mut lines = Lines::new(Slowly(text), longest);
        let mut out = Vec::new();
        loop {
            match lines.next_line() {
                Ok(Some(line)) => out.push(Ok(line.to_vec())),
                Ok(None) => return out,
                Err(error) => {
                    out.push(Err(error.kind()));
                    return out;
                }
            }
        }
    }

    #[test]
    fn lines_come_whole_however_they_are_read() {
        let long = vec![b'a'; ROOM * 3];
        let text = [b"one\n\ntwo and more\n", &long[..], b"\nlast"].concat();
        let lines: Vec<_> = all(&text, usize::MAX).into_iter().flatten().collect();
        assert_eq!(
            lines,
            [&b"one"[..], b"", b"two and more", &long, b"last"].map(<[u8]>::to_vec)
        );
        assert!(all(b"", 10).is_empty());
    }

    #[test]
    fn a_line_longer_than_it_may_be_is_refused() {
        let refused = Err(std::io::ErrorKind::InvalidData);
        assert_eq!(
            all(b"12345\n123456\n", 5),
            [Ok(b"12345".to_vec()), refused.clone()]
        );
        assert_eq!(all(&[b'a'; ROOM * 2], ROOM), [refused]);
    }

    #[test]
    fn a_line_is_wiped_as_the_next_is_read() {
        let mut lines = Lines::new(Slowly(b"a longer line\nshort\n"), 100);
        lines.next_line().unwrap();
        assert_eq!(lines.next_line().unwrap(), Some(&b"short"[..]));
        let (read, room) = (lines.read, &lines.room);
        assert!(room[read..].iter().all(|byte| *byte == 0));
    }
}
