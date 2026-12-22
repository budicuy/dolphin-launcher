use std::io::Read;

use crate::PatchError;

/// Decodes an HDiffPatch big-endian 7-bit variable-length unsigned integer with
/// `k_tag_bit` high tag bits (`0..=7`).
///
/// Returns `(tag, value)`.
pub(crate) fn unpack_uint_with_tag<R: Read>(
    r: &mut R,
    k_tag_bit: u8,
) -> Result<(u8, u64), PatchError> {
    if k_tag_bit > 7 {
        return Err(PatchError::Internal(format!(
            "invalid varint k_tag_bit: {k_tag_bit}"
        )));
    }
    let mut byte = [0u8; 1];
    r.read_exact(&mut byte)
        .map_err(|e| PatchError::CorruptOrChecksum(format!("truncated varint start: {e}")))?;
    let b = byte[0];
    let tag = if k_tag_bit == 0 {
        0
    } else {
        b >> (8 - k_tag_bit)
    };
    let cont_bit = 1u8 << (7 - k_tag_bit);
    let mut value = u64::from(b & (cont_bit - 1));
    if (b & cont_bit) != 0 {
        loop {
            if (value >> 57) != 0 {
                return Err(PatchError::CorruptOrChecksum("varint overflow".to_string()));
            }
            r.read_exact(&mut byte).map_err(|e| {
                PatchError::CorruptOrChecksum(format!("truncated varint continuation: {e}"))
            })?;
            let next = byte[0];
            value = (value << 7) | u64::from(next & 0x7F);
            if (next & 0x80) == 0 {
                break;
            }
        }
    }
    Ok((tag, value))
}

/// Decodes an untagged (`k_tag_bit = 0`) HDiffPatch unsigned varint.
pub(crate) fn unpack_uint<R: Read>(r: &mut R) -> Result<u64, PatchError> {
    Ok(unpack_uint_with_tag(r, 0)?.1)
}

/// Reads bytes until `delim` (exclusive), failing on EOF or if length exceeds `max_len`.
pub(crate) fn read_cstr_until<R: Read>(
    r: &mut R,
    delim: u8,
    max_len: usize,
) -> Result<String, PatchError> {
    let mut buf = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        r.read_exact(&mut byte).map_err(|e| {
            PatchError::CorruptOrChecksum(format!("unexpected EOF reading header tag: {e}"))
        })?;
        if byte[0] == delim {
            break;
        }
        if buf.len() >= max_len {
            return Err(PatchError::CorruptOrChecksum(format!(
                "header tag exceeds max length {max_len}"
            )));
        }
        buf.push(byte[0]);
    }
    String::from_utf8(buf)
        .map_err(|e| PatchError::CorruptOrChecksum(format!("non-UTF-8 header tag: {e}")))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn pack_uint_with_tag(val: u64, high_tag: u8, k_tag_bit: u8) -> Vec<u8> {
        let max_first = (1u64 << (7 - k_tag_bit)) - 1;
        let mut cont_bytes = 0usize;
        while (val >> (7 * cont_bytes)) > max_first {
            cont_bytes += 1;
        }
        let mut out = Vec::with_capacity(1 + cont_bytes);
        let tag_shifted = if k_tag_bit == 0 {
            0
        } else {
            high_tag << (8 - k_tag_bit)
        };
        let first_cont = if cont_bytes > 0 {
            1u8 << (7 - k_tag_bit)
        } else {
            0
        };
        out.push(((val >> (7 * cont_bytes)) as u8) | tag_shifted | first_cont);
        while cont_bytes > 0 {
            cont_bytes -= 1;
            let b = ((val >> (7 * cont_bytes)) as u8) & 0x7F;
            let c = if cont_bytes > 0 { 0x80 } else { 0 };
            out.push(b | c);
        }
        out
    }

    #[test]
    fn varint_roundtrip_tag_0_1_2() {
        let values = [0u64, 1, 31, 32, 63, 64, 127, 128, 16_383, 16_384, 1_000_000];
        for k_tag_bit in 0..=2u8 {
            let max_tag = (1u8 << k_tag_bit) - 1;
            for tag in 0..=max_tag {
                for &v in &values {
                    let encoded = pack_uint_with_tag(v, tag, k_tag_bit);
                    let mut cur = Cursor::new(encoded);
                    let (dec_tag, dec_val) = unpack_uint_with_tag(&mut cur, k_tag_bit).unwrap();
                    assert_eq!((dec_tag, dec_val), (tag, v));
                }
            }
        }
    }

    #[test]
    fn varint_u64_max() {
        let encoded = pack_uint_with_tag(u64::MAX, 0, 0);
        let mut cur = Cursor::new(encoded);
        assert_eq!(unpack_uint(&mut cur).unwrap(), u64::MAX);

        let encoded_t1 = pack_uint_with_tag(u64::MAX, 1, 1);
        let mut cur_t1 = Cursor::new(encoded_t1);
        assert_eq!(unpack_uint_with_tag(&mut cur_t1, 1).unwrap(), (1, u64::MAX));
    }

    #[test]
    fn varint_rejects_overflow_and_eof() {
        // 11 continuation bytes overflows u64
        let overflow = [0xFFu8; 11];
        let mut cur = Cursor::new(overflow);
        assert!(matches!(
            unpack_uint(&mut cur),
            Err(PatchError::CorruptOrChecksum(_))
        ));

        // Empty slice
        let mut empty = Cursor::new([]);
        assert!(matches!(
            unpack_uint(&mut empty),
            Err(PatchError::CorruptOrChecksum(_))
        ));

        // Continuation bit set at EOF
        let mut trunc = Cursor::new([0x81u8]);
        assert!(matches!(
            unpack_uint(&mut trunc),
            Err(PatchError::CorruptOrChecksum(_))
        ));
    }

    #[test]
    fn read_cstr_until_handles_delim_and_max_len() {
        let mut cur = Cursor::new(b"HDIFF19&zstd&fadler64\0");
        assert_eq!(read_cstr_until(&mut cur, b'&', 64).unwrap(), "HDIFF19");
        assert_eq!(read_cstr_until(&mut cur, b'&', 64).unwrap(), "zstd");
        assert_eq!(read_cstr_until(&mut cur, 0, 64).unwrap(), "fadler64");

        let mut too_long = Cursor::new(b"ABCDEFGHIJ\0");
        assert!(matches!(
            read_cstr_until(&mut too_long, 0, 4),
            Err(PatchError::CorruptOrChecksum(_))
        ));

        let mut no_delim = Cursor::new(b"ABC");
        assert!(matches!(
            read_cstr_until(&mut no_delim, 0, 16),
            Err(PatchError::CorruptOrChecksum(_))
        ));
    }
}
