//! Reading what a border router sends, one length at a time: every read
//! says how much it wants, and gives nothing when there isn't as much.

/// What is left to read of a message.
#[derive(Clone, Copy, Debug)]
pub struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader(bytes)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The next `length` bytes.
    pub fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(taken)
    }

    /// Everything left.
    pub fn rest(&mut self) -> &'a [u8] {
        core::mem::take(&mut self.0)
    }

    pub fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.array().map(u8::from_be_bytes)
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.array().map(u16::from_be_bytes)
    }

    /// A length of three bytes, as a handshake message writes its own.
    pub fn u24(&mut self) -> Option<usize> {
        let [high, mid, low] = self.array()?;
        usize::try_from(u32::from_be_bytes([0, high, mid, low])).ok()
    }

    /// The bytes after their length in one byte.
    pub fn short(&mut self) -> Option<&'a [u8]> {
        let length = self.u8()?;
        self.take(usize::from(length))
    }

    /// The bytes after their length in two.
    pub fn long(&mut self) -> Option<&'a [u8]> {
        let length = self.u16()?;
        self.take(usize::from(length))
    }
}

/// `length` in three bytes. Nothing written here is near 16 MiB.
pub fn u24(length: usize) -> [u8; 3] {
    let [.., high, mid, low] = length.to_be_bytes();
    [high, mid, low]
}

/// `length` in two bytes. Nothing written here is near 64 KiB.
pub fn u16(length: usize) -> [u8; 2] {
    let [.., high, low] = length.to_be_bytes();
    [high, low]
}
