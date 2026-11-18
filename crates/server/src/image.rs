//! Image types the asset store accepts, recognised by their magic bytes, and their pixel size
//! read from the header alone (PNG IHDR, JPEG SOF, GIF logical screen, WebP VP8/VP8L/VP8X).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Png,
    Jpeg,
    Gif,
    Webp,
}

impl Kind {
    pub fn mime(self) -> &'static str {
        match self {
            Kind::Png => "image/png",
            Kind::Jpeg => "image/jpeg",
            Kind::Gif => "image/gif",
            Kind::Webp => "image/webp",
        }
    }

    /// The kind a `Content-Type` value names, parameters and case ignored.
    pub fn from_mime(value: &str) -> Option<Kind> {
        let essence = value.split(';').next().unwrap_or_default().trim();
        [Kind::Png, Kind::Jpeg, Kind::Gif, Kind::Webp]
            .into_iter()
            .find(|k| essence.eq_ignore_ascii_case(k.mime()))
    }

    /// The kind the leading bytes say, whatever the client claimed.
    pub fn sniff(b: &[u8]) -> Option<Kind> {
        if b.starts_with(b"\x89PNG\r\n\x1a\n") {
            Some(Kind::Png)
        } else if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(Kind::Jpeg)
        } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
            Some(Kind::Gif)
        } else if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
            Some(Kind::Webp)
        } else {
            None
        }
    }
}

fn be16(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?])))
}

fn le16(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?])))
}

fn le24(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *b.get(i)?,
        *b.get(i + 1)?,
        *b.get(i + 2)?,
        0,
    ]))
}

fn be32(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

/// Width and height in pixels; `None` when the header is truncated, malformed or zero-sized.
pub fn dimensions(kind: Kind, b: &[u8]) -> Option<(u32, u32)> {
    let (w, h) = match kind {
        Kind::Png => {
            if b.get(12..16)? != b"IHDR" {
                return None;
            }
            (be32(b, 16)?, be32(b, 20)?)
        }
        Kind::Gif => (le16(b, 6)?, le16(b, 8)?),
        Kind::Jpeg => jpeg(b)?,
        Kind::Webp => webp(b)?,
    };
    (w > 0 && h > 0).then_some((w, h))
}

/// Walks the marker segments up to the first start-of-frame.
fn jpeg(b: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    loop {
        if *b.get(i)? != 0xFF {
            return None;
        }
        // Any number of 0xFF fill bytes may precede a marker.
        while *b.get(i)? == 0xFF {
            i += 1;
        }
        let marker = *b.get(i)?;
        i += 1;
        match marker {
            // Stand-alone markers carry no length.
            0x01 | 0xD0..=0xD7 => continue,
            // End of image or start of scan before any frame header.
            0xD9 | 0xDA => return None,
            _ => {}
        }
        let len = be16(b, i)? as usize;
        if len < 2 {
            return None;
        }
        let is_sof = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if is_sof {
            // length(2) precision(1) height(2) width(2)
            return Some((be16(b, i + 5)?, be16(b, i + 3)?));
        }
        i += len;
    }
}

fn webp(b: &[u8]) -> Option<(u32, u32)> {
    match b.get(12..16)? {
        b"VP8 " => {
            // 3-byte frame tag, then the start code and two 14-bit sizes.
            if b.get(23..26)? != [0x9D, 0x01, 0x2A] {
                return None;
            }
            Some((le16(b, 26)? & 0x3FFF, le16(b, 28)? & 0x3FFF))
        }
        b"VP8L" => {
            if *b.get(20)? != 0x2F {
                return None;
            }
            let bits = u32::from_le_bytes(b.get(21..25)?.try_into().ok()?);
            Some(((bits & 0x3FFF) + 1, ((bits >> 14) & 0x3FFF) + 1))
        }
        b"VP8X" => Some((le24(b, 24)? + 1, le24(b, 27)? + 1)),
        _ => None,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A minimal PNG header of the given size (enough for the sniffer and the size reader).
    pub fn png(w: u32, h: u32) -> Vec<u8> {
        let mut b = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        b.extend_from_slice(&w.to_be_bytes());
        b.extend_from_slice(&h.to_be_bytes());
        b.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
        b
    }

    #[test]
    fn reads_sizes_from_headers() {
        assert_eq!(dimensions(Kind::Png, &png(640, 480)), Some((640, 480)));

        let gif = b"GIF89a\x40\x01\xf0\x00\x00\x00\x00";
        assert_eq!(Kind::sniff(gif), Some(Kind::Gif));
        assert_eq!(dimensions(Kind::Gif, gif), Some((320, 240)));

        // SOI, an APP0 segment, then SOF2 (progressive) 100x50.
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x4A, 0x46, 0xFF, 0xC2, 0x00, 0x11, 0x08, 0x00,
            0x32, 0x00, 0x64, 0x03,
        ];
        assert_eq!(Kind::sniff(&jpeg), Some(Kind::Jpeg));
        assert_eq!(dimensions(Kind::Jpeg, &jpeg), Some((100, 50)));

        let mut vp8x = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x10\0\0\0".to_vec();
        vp8x.extend_from_slice(&[0xFF, 0x03, 0x00, 0x7F, 0x02, 0x00]); // 1024 x 640
        assert_eq!(Kind::sniff(&vp8x), Some(Kind::Webp));
        assert_eq!(dimensions(Kind::Webp, &vp8x), Some((1024, 640)));

        let mut vp8l = b"RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2f".to_vec();
        let bits: u32 = (200 - 1) | ((100 - 1) << 14);
        vp8l.extend_from_slice(&bits.to_le_bytes());
        assert_eq!(dimensions(Kind::Webp, &vp8l), Some((200, 100)));

        let mut vp8 = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0\0\0\0\x9d\x01\x2a".to_vec();
        vp8.extend_from_slice(&[0x2C, 0x01, 0xC8, 0x00]); // 300 x 200
        assert_eq!(dimensions(Kind::Webp, &vp8), Some((300, 200)));

        assert_eq!(dimensions(Kind::Png, &png(640, 480)[..20]), None);
        assert_eq!(Kind::sniff(b"<svg/>"), None);
        assert_eq!(Kind::from_mime("Image/PNG; x=1"), Some(Kind::Png));
        assert_eq!(Kind::from_mime("image/svg+xml"), None);
    }
}
