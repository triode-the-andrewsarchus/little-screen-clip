//! Bounded, single-stream zlib blocks in binary file formats.
use flate2::{Decompress, FlushDecompress, Status};

/// Inflate into a caller-bounded buffer and require the entire input to be
/// exactly one stream, including its checksum. Return the number of bytes
/// written. Callers with a declared output size should verify it as well.
pub fn decode_block(input: &[u8], output: &mut [u8]) -> Option<usize> {
    let mut decoder = Decompress::new(true);
    let status = decoder
        .decompress(input, output, FlushDecompress::Finish)
        .ok()?;
    (status == Status::StreamEnd && decoder.total_in() == input.len() as u64)
        .then_some(decoder.total_out() as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn require_complete_single_stream_inside_both_bounds() {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(b"payload").unwrap();
        let mut bytes = encoder.finish().unwrap();
        let mut buf = [0; 8];
        assert_eq!(decode_block(&bytes, &mut buf), Some(7));
        assert_eq!(decode_block(&bytes, &mut buf[..7]), Some(7));
        assert_eq!(&buf[..7], b"payload");
        assert_eq!(decode_block(&bytes, &mut buf[..6]), None);
        assert_eq!(decode_block(&bytes[..bytes.len() - 1], &mut buf), None);
        bytes.push(0);
        assert_eq!(decode_block(&bytes, &mut buf), None);
        bytes.pop();
        *bytes.last_mut().unwrap() ^= 1;
        assert_eq!(decode_block(&bytes, &mut buf), None);
    }
}
