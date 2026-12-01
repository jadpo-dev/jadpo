//! The codecs a record batch's records may be compressed in (chunk L2g):
//! gzip, Snappy (in the framing Kafka's Java client writes, or a bare
//! block), LZ4's frame format and Zstandard. Every codec Kafka names is
//! read, since a consumer that couldn't read one would stall its
//! partition there; the driver writes its own batches uncompressed. A
//! batch unpacks to at most [`MAX_UNPACKED`] bytes.

use std::io::Read;

use super::wire::{Compression, Unreadable};

/// The most one batch's records unpack to: a broker's largest batch is a
/// megabyte by default, so this is far past anything real and stops a
/// batch built to fill the server's memory.
pub const MAX_UNPACKED: usize = 64 * 1024 * 1024;

/// The framing Kafka's Java client wraps Snappy blocks in (xerial's).
const XERIAL: [u8; 8] = [0x82, b'S', b'N', b'A', b'P', b'P', b'Y', 0];

/// `bytes`, a batch's records, unpacked from `compression`.
pub fn decompress(compression: Compression, bytes: &[u8]) -> Result<Vec<u8>, Unreadable> {
    match compression {
        Compression::None => Ok(bytes.to_vec()),
        Compression::Gzip => gunzip(bytes),
        Compression::Snappy => unsnappy(bytes),
        Compression::Lz4 => bounded(lz4_flex::frame::FrameDecoder::new(bytes), "LZ4"),
        Compression::Zstd => {
            let decoder = ruzstd::decoding::StreamingDecoder::new(bytes)
                .map_err(|_| Unreadable("a Zstandard batch that doesn't read"))?;
            bounded(decoder, "Zstandard")
        }
    }
}

/// Reads `reader` whole, within [`MAX_UNPACKED`].
fn bounded(reader: impl Read, _codec: &'static str) -> Result<Vec<u8>, Unreadable> {
    let mut out = Vec::new();
    let limit = u64::try_from(MAX_UNPACKED).unwrap_or(u64::MAX);
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut out)
        .map_err(|_| Unreadable("a compressed batch that doesn't unpack"))?;
    if out.len() > MAX_UNPACKED {
        return Err(Unreadable("a batch that unpacks past 64 MB"));
    }
    Ok(out)
}

/// A gzip member (RFC 1952): its header, the deflate data and its CRC.
fn gunzip(bytes: &[u8]) -> Result<Vec<u8>, Unreadable> {
    let bad = Unreadable("a gzip batch that doesn't read");
    let header = bytes.get(..10).ok_or(bad)?;
    if header.get(..3) != Some(&[0x1f, 0x8b, 8][..]) {
        return Err(bad);
    }
    let flags = header.get(3).copied().unwrap_or(0);
    let mut at = 10usize;
    if flags & 0x04 != 0 {
        let len = bytes.get(at..at + 2).ok_or(bad)?;
        at += 2 + usize::from(u16::from_le_bytes([
            len.first().copied().unwrap_or(0),
            len.get(1).copied().unwrap_or(0),
        ]));
    }
    for flag in [0x08u8, 0x10] {
        if flags & flag != 0 {
            let end = bytes
                .get(at..)
                .ok_or(bad)?
                .iter()
                .position(|b| *b == 0)
                .ok_or(bad)?;
            at += end + 1;
        }
    }
    if flags & 0x02 != 0 {
        at += 2;
    }
    let data = bytes.get(at..bytes.len().saturating_sub(8)).ok_or(bad)?;
    let out = miniz_oxide::inflate::decompress_to_vec_with_limit(data, MAX_UNPACKED)
        .map_err(|_| Unreadable("a gzip batch that doesn't unpack within 64 MB"))?;
    let trailer = bytes.get(bytes.len().saturating_sub(8)..).ok_or(bad)?;
    let crc = u32::from_le_bytes([
        trailer.first().copied().unwrap_or(0),
        trailer.get(1).copied().unwrap_or(0),
        trailer.get(2).copied().unwrap_or(0),
        trailer.get(3).copied().unwrap_or(0),
    ]);
    if crc != crc32(&out) {
        return Err(Unreadable("a gzip batch whose CRC doesn't match"));
    }
    Ok(out)
}

/// Snappy: xerial's framing, each block its length and a raw block, or
/// one raw block alone.
fn unsnappy(bytes: &[u8]) -> Result<Vec<u8>, Unreadable> {
    let bad = Unreadable("a Snappy batch that doesn't read");
    let mut decoder = snap::raw::Decoder::new();
    let one = |decoder: &mut snap::raw::Decoder, block: &[u8]| -> Result<Vec<u8>, Unreadable> {
        let len = snap::raw::decompress_len(block).map_err(|_| bad)?;
        if len > MAX_UNPACKED {
            return Err(Unreadable("a batch that unpacks past 64 MB"));
        }
        decoder.decompress_vec(block).map_err(|_| bad)
    };
    let Some(rest) = bytes.strip_prefix(XERIAL.as_slice()) else {
        return one(&mut decoder, bytes);
    };
    // The framing's version and the oldest version that reads it.
    let mut rest = rest.get(8..).ok_or(bad)?;
    let mut out = Vec::new();
    while !rest.is_empty() {
        let len = rest.get(..4).ok_or(bad)?;
        let len = u32::from_be_bytes([
            len.first().copied().unwrap_or(0),
            len.get(1).copied().unwrap_or(0),
            len.get(2).copied().unwrap_or(0),
            len.get(3).copied().unwrap_or(0),
        ]);
        let len = usize::try_from(len).map_err(|_| bad)?;
        let block = rest.get(4..4 + len).ok_or(bad)?;
        out.extend(one(&mut decoder, block)?);
        if out.len() > MAX_UNPACKED {
            return Err(Unreadable("a batch that unpacks past 64 MB"));
        }
        rest = rest.get(4 + len..).unwrap_or_default();
    }
    Ok(out)
}

/// `bytes` compressed with `compression`: what the double writes a batch
/// in. The driver itself writes none.
pub fn compress(compression: Compression, bytes: &[u8]) -> Vec<u8> {
    match compression {
        Compression::None => bytes.to_vec(),
        Compression::Gzip => {
            let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
            out.extend(miniz_oxide::deflate::compress_to_vec(bytes, 6));
            out.extend_from_slice(&crc32(bytes).to_le_bytes());
            out.extend_from_slice(&u32::try_from(bytes.len()).unwrap_or(0).to_le_bytes());
            out
        }
        Compression::Snappy => {
            let block = snap::raw::Encoder::new()
                .compress_vec(bytes)
                .unwrap_or_default();
            let mut out = XERIAL.to_vec();
            out.extend_from_slice(&1i32.to_be_bytes());
            out.extend_from_slice(&1i32.to_be_bytes());
            out.extend_from_slice(&u32::try_from(block.len()).unwrap_or(0).to_be_bytes());
            out.extend(block);
            out
        }
        Compression::Lz4 => {
            use std::io::Write;
            let mut encoder = lz4_flex::frame::FrameEncoder::new(Vec::new());
            let _ = encoder.write_all(bytes);
            encoder.finish().unwrap_or_default()
        }
        Compression::Zstd => {
            ruzstd::encoding::compress_to_vec(bytes, ruzstd::encoding::CompressionLevel::Fastest)
        }
    }
}

/// CRC-32 (IEEE), gzip's.
fn crc32(bytes: &[u8]) -> u32 {
    // `n` stays below 256, the table's length.
    #[allow(clippy::indexing_slicing)]
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut n = 0;
        while n < 256 {
            let mut c = n as u32;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
                k += 1;
            }
            table[n] = c;
            n += 1;
        }
        table
    };
    let mut crc = !0u32;
    for byte in bytes {
        let index = ((crc ^ u32::from(*byte)) & 0xff) as usize;
        crc = TABLE.get(index).copied().unwrap_or(0) ^ (crc >> 8);
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_codec_reads_back_what_it_wrote() {
        let text = b"order.shipped order.shipped order.shipped stock.low".repeat(20);
        for compression in [
            Compression::None,
            Compression::Gzip,
            Compression::Snappy,
            Compression::Lz4,
            Compression::Zstd,
        ] {
            let packed = compress(compression, &text);
            assert_eq!(
                decompress(compression, &packed).as_deref(),
                Ok(&text[..]),
                "{compression:?}"
            );
        }
        // A bare Snappy block, as some producers write it.
        let bare = snap::raw::Encoder::new().compress_vec(&text).unwrap();
        assert_eq!(
            decompress(Compression::Snappy, &bare).as_deref(),
            Ok(&text[..])
        );
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn what_doesnt_unpack_is_unreadable() {
        for compression in [
            Compression::Gzip,
            Compression::Snappy,
            Compression::Lz4,
            Compression::Zstd,
        ] {
            assert!(
                decompress(compression, b"not compressed at all").is_err(),
                "{compression:?}"
            );
        }
    }
}
