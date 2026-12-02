//! Bounded reading of editable text, with a streaming UTF-8 fast path.
use super::{DiskVersion, TextFile, file_key};
use crate::{
    Encoding,
    read::{self, FileReadError, TEXT_PREFIX_BYTES, TextPrefix},
    text_codec,
};
use ropey::Rope;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, BufReader, Cursor, Read, Seek, SeekFrom},
    path::Path,
};

const STREAM_FROM_BYTES: u64 = 1024 * 1024;
const BUFFER_BYTES: usize = 128 * 1024;

pub fn open_text_rope(
    path: &Path,
    requested: Option<Encoding>,
    maximum: Option<u64>,
) -> Result<(TextFile, Rope), FileReadError> {
    let path = file_key(path).map_err(read_error)?;
    let mut file = File::open(&path).map_err(read_error)?;
    let size = file.metadata().map_err(read_error)?.len();
    if maximum.is_some_and(|limit| size > limit) {
        return Err(FileReadError::SizeLimitExceeded { size });
    }
    let (text, encoding, expected) = if size >= STREAM_FROM_BYTES
        && matches!(requested, None | Some(Encoding::Utf8 | Encoding::Utf8Bom))
    {
        if let Some(fast) = stream_utf8(&mut file, size, maximum, requested)? {
            fast
        } else {
            file.seek(SeekFrom::Start(0)).map_err(read_error)?;
            buffered(&mut file, size, requested)?
        }
    } else {
        buffered(&mut file, size, requested)?
    };
    Ok((
        TextFile {
            path,
            encoding,
            expected,
        },
        text,
    ))
}

fn buffered(
    file: &mut File,
    limit: u64,
    requested: Option<Encoding>,
) -> Result<(Rope, Encoding, DiskVersion), FileReadError> {
    let (file, expected) = read::read_open_file(file, Some(limit), requested, |raw| {
        DiskVersion::of(&[], raw)
    })?;
    Ok((Rope::from_str(&file.content), file.encoding, expected))
}

fn stream_utf8(
    file: &mut File,
    size: u64,
    maximum: Option<u64>,
    requested: Option<Encoding>,
) -> Result<Option<(Rope, Encoding, DiskVersion)>, FileReadError> {
    let mut reader = BufReader::with_capacity(BUFFER_BYTES, file);
    let mut prefix = Vec::with_capacity(TEXT_PREFIX_BYTES);
    reader
        .by_ref()
        .take(TEXT_PREFIX_BYTES as u64)
        .read_to_end(&mut prefix)
        .map_err(read_error)?;
    match read::classify_text_prefix(&prefix, requested) {
        TextPrefix::Binary => return Err(FileReadError::UnsupportedText),
        TextPrefix::BomlessUtf16 => return Err(FileReadError::EncodingRequired(None)),
        TextPrefix::Text => {}
    }
    let bom = text_codec::detect_bom(&prefix);
    if matches!(bom, Some(Encoding::Utf16Le | Encoding::Utf16Be)) {
        return Ok(None);
    }
    let encoding = requested.or(bom).unwrap_or(Encoding::Utf8);
    let skip = if bom == Some(Encoding::Utf8Bom) { 3 } else { 0 };
    let (bom_bytes, body) = prefix.split_at(skip);
    let mut source = Hashed {
        input: Cursor::new(body).chain(reader.take(size.saturating_add(1) - prefix.len() as u64)),
        sha256: Sha256::new().chain_update(bom_bytes),
        size: skip as u64,
    };
    let text = Rope::from_reader(&mut source);
    if source.size > size {
        let actual = source
            .input
            .get_ref()
            .1
            .get_ref()
            .get_ref()
            .metadata()
            .map_or(source.size, |metadata| metadata.len().max(source.size));
        return Err(if maximum.is_some_and(|max| actual > max) {
            FileReadError::SizeLimitExceeded { size: actual }
        } else {
            FileReadError::ChangedDuringRead
        });
    }
    let text = match text {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            if requested.is_none() && bom.is_none() {
                return Ok(None);
            }
            return Err(FileReadError::EncodingRequired(requested));
        }
        Err(error) => return Err(read_error(error)),
    };
    if text
        .chunks()
        .any(|chunk| chunk.chars().any(read::is_nontext_control))
    {
        return Err(FileReadError::UnsupportedText);
    }
    let expected = DiskVersion {
        size: source.size,
        sha256: source.sha256.finalize().into(),
    };
    Ok(Some((text, encoding, expected)))
}

struct Hashed<R> {
    input: R,
    sha256: Sha256,
    size: u64,
}

impl<R: Read> Read for Hashed<R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let n = self.input.read(bytes)?;
        self.sha256.update(&bytes[..n]);
        self.size += n as u64;
        Ok(n)
    }
}

fn read_error(error: io::Error) -> FileReadError {
    FileReadError::Io(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn streamed_bom_and_utf8_preserve_text_and_exact_disk_baseline() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("stream.txt");
        // Crossing both prefix and reader chunks exercises UTF-8 character boundaries.
        let text = "abcd🐱\r\n甲\n".repeat(100_000);
        let original = format!("\u{feff}{text}");
        fs::write(&path, &original).unwrap();
        let (mut file, rope) = open_text_rope(&path, None, Some(original.len() as u64)).unwrap();
        assert_eq!(file.encoding(), Encoding::Utf8Bom);
        assert_eq!(file.raw_len(), original.len() as u64);
        assert_eq!(rope, Rope::from_str(&text));
        assert_eq!(rope.len_lines(), 200_001);
        file.save(&text).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        let mut changed = original.into_bytes();
        changed[3] = b'z';
        fs::write(&path, &changed).unwrap();
        assert!(file.save(&text).is_err());
        assert_eq!(fs::read(&path).unwrap(), changed);
    }

    #[test]
    fn large_gbk_falls_back_without_changing_the_lossless_decoder() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("legacy.txt");
        let text = "这里是用简体中文书写的文本文档。\r\n".repeat(55_000);
        let (bytes, _, invalid) = encoding_rs::GBK.encode(&text);
        assert!(!invalid);
        assert!(bytes.len() as u64 >= STREAM_FROM_BYTES);
        fs::write(&path, &bytes).unwrap();
        let (file, rope) = open_text_rope(&path, None, None).unwrap();
        assert_eq!(file.encoding(), Encoding::Gbk);
        assert_eq!(rope, Rope::from_str(&text));
    }
}
