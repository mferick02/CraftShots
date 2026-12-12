//! Recognizes image files and checks whether they have been fully written.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const PNG_END: [u8; 12] = [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82];

/// Java screenshots are PNG; Bedrock and some mods save JPEG.
pub fn is_image(path: &Path) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => {
            let ext = ext.to_ascii_lowercase();
            ext == "png" || ext == "jpg" || ext == "jpeg"
        }
        None => false,
    }
}

/// Checks that the file is whole: that it can be opened and has the beginning and the end that
/// correspond to its format.
pub fn is_complete(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let Ok(size) = file.metadata().map(|m| m.len()) else {
        return false;
    };
    let is_png = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    if is_png {
        if size < (PNG_SIGNATURE.len() + PNG_END.len()) as u64 {
            return false;
        }
        let mut start = [0u8; 8];
        let mut end = [0u8; 12];
        file.read_exact(&mut start).is_ok()
            && start == PNG_SIGNATURE
            && file.seek(SeekFrom::End(-12)).is_ok()
            && file.read_exact(&mut end).is_ok()
            && end == PNG_END
    } else {
        if size < 4 {
            return false;
        }
        let mut start = [0u8; 2];
        let mut end = [0u8; 2];
        file.read_exact(&mut start).is_ok()
            && start == [0xFF, 0xD8]
            && file.seek(SeekFrom::End(-2)).is_ok()
            && file.read_exact(&mut end).is_ok()
            && end == [0xFF, 0xD9]
    }
}

/// Bytes of a 1×1 PNG (a transparent pixel); useful for tests.
pub fn minimal_png() -> Vec<u8> {
    let mut v = PNG_SIGNATURE.to_vec();
    // IHDR: 1×1, 8 bits, RGBA
    v.extend_from_slice(&[0, 0, 0, 13, b'I', b'H', b'D', b'R']);
    v.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]);
    v.extend_from_slice(&[0x1F, 0x15, 0xC4, 0x89]);
    // IDAT
    v.extend_from_slice(&[0, 0, 0, 10, b'I', b'D', b'A', b'T']);
    v.extend_from_slice(&[0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01]);
    v.extend_from_slice(&[0x0D, 0x0A, 0x2D, 0xB4]);
    v.extend_from_slice(&PNG_END);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_extensions() {
        assert!(is_image(Path::new("2026-12-09_14.32.05.png")));
        assert!(is_image(Path::new("a.JPEG")));
        assert!(!is_image(Path::new("a.json")));
        assert!(!is_image(Path::new("screenshots")));
    }

    #[test]
    fn a_half_written_png_is_not_complete() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.png");
        let bytes = minimal_png();
        std::fs::write(&path, &bytes[..bytes.len() - 5]).unwrap();
        assert!(!is_complete(&path));
        std::fs::write(&path, &bytes).unwrap();
        assert!(is_complete(&path));
    }

    #[test]
    fn complete_jpeg() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.jpeg");
        std::fs::write(&path, [0xFF, 0xD8, 1, 2, 3]).unwrap();
        assert!(!is_complete(&path));
        std::fs::write(&path, [0xFF, 0xD8, 1, 2, 3, 0xFF, 0xD9]).unwrap();
        assert!(is_complete(&path));
    }
}
