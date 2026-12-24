//! What a picture is, read from its own first bytes: what the sender calls it
//! is not asked. Three formats and nothing that can hold a script.

/// The type and the size of a PNG, a JPEG or a WebP; none for anything else.
pub(super) fn read(b: &[u8]) -> Option<(&'static str, (u32, u32))> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(("image/png", png(b)?));
    }
    if b.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some(("image/jpeg", jpeg(b)?));
    }
    if b.starts_with(b"RIFF") && b.get(8..12)? == b"WEBP" {
        return Some(("image/webp", webp(b)?));
    }
    None
}

fn be16(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes(
        b.get(at..at + 2)?.try_into().ok()?,
    )))
}
fn le16(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes(
        b.get(at..at + 2)?.try_into().ok()?,
    )))
}
fn le24(b: &[u8], at: usize) -> Option<u32> {
    let b = b.get(at..at + 3)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], 0]))
}

fn png(b: &[u8]) -> Option<(u32, u32)> {
    if b.get(12..16)? != b"IHDR" {
        return None;
    }
    let side = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?));
    Some((side(16)?, side(20)?))
}

/// The first frame header (`SOFn`), past the segments before it.
fn jpeg(b: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        if *b.get(at)? != 0xff {
            return None;
        }
        let marker = *b.get(at + 1)?;
        match marker {
            0xff => at += 1,
            // A frame header, but for DHT, JPG and DAC, which share its range.
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                return Some((be16(b, at + 7)?, be16(b, at + 5)?));
            }
            // The picture itself, or its end, before any frame header.
            0xd9 | 0xda => return None,
            _ => {
                let len = be16(b, at + 2)? as usize;
                if len < 2 {
                    return None;
                }
                at += 2 + len;
            }
        }
    }
}

fn webp(b: &[u8]) -> Option<(u32, u32)> {
    match b.get(12..16)? {
        b"VP8X" => Some((le24(b, 24)? + 1, le24(b, 27)? + 1)),
        b"VP8L" => {
            if *b.get(20)? != 0x2f {
                return None;
            }
            let bits = u32::from_le_bytes(b.get(21..25)?.try_into().ok()?);
            Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
        }
        b"VP8 " => {
            if b.get(23..26)? != [0x9d, 0x01, 0x2a] {
                return None;
            }
            Some((le16(b, 26)? & 0x3fff, le16(b, 28)? & 0x3fff))
        }
        _ => None,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A PNG's head, all this reads of it.
    pub(in crate::service::web::parts) fn png_of(w: u32, h: u32) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        b.extend(w.to_be_bytes());
        b.extend(h.to_be_bytes());
        b
    }

    #[test]
    fn each_format_says_its_size() {
        assert_eq!(read(&png_of(700, 346)), Some(("image/png", (700, 346))));
        // A JPEG with an APP0 segment and a Huffman table before its frame.
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc4, 0, 3, 9];
        jpeg.extend([0xff, 0xff, 0xc2, 0, 11, 8, 1, 0, 2, 0, 3]);
        assert_eq!(read(&jpeg), Some(("image/jpeg", (512, 256))));
        let riff = |chunk: &[u8], rest: &[u8]| [b"RIFF\0\0\0\0WEBP", chunk, &[0; 4], rest].concat();
        assert_eq!(
            read(&riff(b"VP8X", &[0, 0, 0, 0, 0xff, 1, 0, 0xff, 0, 0])),
            Some(("image/webp", (512, 256)))
        );
        assert_eq!(
            read(&riff(b"VP8 ", &[0, 0, 0, 0x9d, 1, 0x2a, 0, 2, 0, 1])),
            Some(("image/webp", (512, 256)))
        );
        let bits = 511u32 | (255 << 14);
        assert_eq!(
            read(&riff(b"VP8L", &[&[0x2f][..], &bits.to_le_bytes()].concat())),
            Some(("image/webp", (512, 256)))
        );
    }

    #[test]
    fn nothing_else_is_a_picture() {
        for no in [
            &b""[..],
            b"<svg xmlns='http://www.w3.org/2000/svg'><script/></svg>",
            b"<!doctype html>",
            b"GIF89a\x01\0\x01\0",
            b"\x89PNG\r\n\x1a\n",
            b"\xff\xd8\xff\xda\0\x02",
            b"\xff\xd8\xff\xe0\0\0",
            b"\xff\xd8\xff\xe0\xff\xff",
            b"RIFF\0\0\0\0WAVEfmt ",
            b"RIFF\0\0\0\0WEBPVP8X",
        ] {
            assert_eq!(read(no), None, "{no:?}");
        }
    }
}
