//! Packed Windows DIBs omit the BMP file header. V4/V5 embed their color
//! masks inside the info header, unlike the older BITMAPINFOHEADER layout.
use image::codecs::bmp::BmpDecoder;
use std::io::{self, Cursor};

pub fn decoder(mut bytes: Vec<u8>) -> io::Result<BmpDecoder<Cursor<Vec<u8>>>> {
    let word = |at| {
        bytes
            .get(at..at + 4)
            .and_then(|s| s.try_into().ok())
            .map(u32::from_le_bytes)
    };
    let header = word(0).unwrap_or(0);
    if !matches!(header, 108 | 124) || word(16) != Some(3) {
        return BmpDecoder::new_without_file_header(Cursor::new(bytes)).map_err(io::Error::other);
    }
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "DIB 像素偏移无效。");
    let mut offset = word(32)
        .and_then(|colors| colors.checked_mul(4))
        .and_then(|palette| header.checked_add(palette))
        .ok_or_else(invalid)?;
    if header == 124 && word(112) == Some(offset) {
        offset = word(116)
            .and_then(|profile| offset.checked_add(profile))
            .ok_or_else(invalid)?;
    }
    let length = bytes.len();
    let total = u32::try_from(length)
        .ok()
        .and_then(|n| n.checked_add(14))
        .ok_or_else(invalid)?;
    if offset as usize > length {
        return Err(invalid());
    }
    // Supply an explicit bfOffBits, avoiding an extra 12-byte mask skip in
    // image's headerless decoder. Keep one owned payload for clipboard and file.
    bytes.resize(total as usize, 0);
    bytes.copy_within(..length, 14);
    bytes[..2].copy_from_slice(b"BM");
    bytes[2..6].copy_from_slice(&total.to_le_bytes());
    bytes[6..10].fill(0);
    bytes[10..14].copy_from_slice(&(offset + 14).to_le_bytes());
    BmpDecoder::new(Cursor::new(bytes)).map_err(io::Error::other)
}
