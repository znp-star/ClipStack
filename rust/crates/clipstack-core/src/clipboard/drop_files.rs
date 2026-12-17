//! `CF_HDROP` layout and file-type helpers.

use std::path::Path;

/// Builds the memory layout `CF_HDROP` expects: a DROPFILES header followed by a
/// double-null-terminated list of paths. Wide (UTF-16) paths keep non-ASCII file names intact.
pub struct DropFilesData;

impl DropFilesData {
    /// DROPFILES is 20 bytes: pFiles, pt.x, pt.y, fNC, fWide.
    pub const HEADER_SIZE: usize = 20;

    pub fn build(paths: &[String]) -> Vec<u8> {
        let path_bytes: usize = paths
            .iter()
            .map(|path| path.encode_utf16().count() * 2 + 2)
            .sum();
        let mut buffer = vec![0u8; Self::HEADER_SIZE + path_bytes + 2];

        buffer[0..4].copy_from_slice(&(Self::HEADER_SIZE as i32).to_le_bytes()); // pFiles
        buffer[4..8].copy_from_slice(&0i32.to_le_bytes()); // pt.x
        buffer[8..12].copy_from_slice(&0i32.to_le_bytes()); // pt.y
        buffer[12..16].copy_from_slice(&0i32.to_le_bytes()); // fNC
        buffer[16..20].copy_from_slice(&1i32.to_le_bytes()); // fWide

        let mut offset = Self::HEADER_SIZE;
        for path in paths {
            for unit in path.encode_utf16() {
                buffer[offset..offset + 2].copy_from_slice(&unit.to_le_bytes());
                offset += 2;
            }
            // The string's null terminator (already zero) occupies two bytes.
            offset += 2;
        }

        // The final extra null terminates the list; the loop above already left one zero pair.
        buffer
    }
}

/// File-name helpers for deciding what a file drop really contains.
pub struct ClipFileTypes;

impl ClipFileTypes {
    /// Extensions a browser or image viewer can render straight from disk, so a file row can
    /// show a thumbnail.
    pub fn is_image_file(path: &str) -> bool {
        if path.trim().is_empty() {
            return false;
        }

        let Some(extension) = Path::new(path).extension().and_then(|ext| ext.to_str()) else {
            return false;
        };

        matches!(
            extension.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_describes_wide_file_path_list() {
        let data = DropFilesData::build(&[r"C:\temp\shot.png".to_string()]);

        let read = |offset: usize| i32::from_le_bytes(data[offset..offset + 4].try_into().unwrap());
        assert_eq!(read(0), DropFilesData::HEADER_SIZE as i32);
        assert_eq!(read(4), 0);
        assert_eq!(read(8), 0);
        assert_eq!(read(12), 0);
        assert_eq!(read(16), 1);
    }

    #[test]
    fn paths_are_double_null_terminated_utf16() {
        let paths = [r"C:\a\图片一.png".to_string(), r"C:\b\two.png".to_string()];
        let data = DropFilesData::build(&paths);

        let units: Vec<u16> = data[DropFilesData::HEADER_SIZE..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        let parts: Vec<String> = units
            .split(|unit| *unit == 0)
            .map(String::from_utf16_lossy)
            .collect();

        assert_eq!(parts[0], paths[0]);
        assert_eq!(parts[1], paths[1]);
        assert_eq!(parts[2], "");
        // Two terminators end the list: the last two entries are both empty.
        assert_eq!(parts[3], "");
    }

    #[test]
    fn single_path_still_ends_with_double_null() {
        let data = DropFilesData::build(&[r"C:\a.png".to_string()]);
        let len = data.len();
        assert_eq!(&data[len - 4..], &[0, 0, 0, 0]);
    }

    #[test]
    fn image_file_detection_is_case_insensitive_and_extension_based() {
        assert!(ClipFileTypes::is_image_file(r"C:\shot.png"));
        assert!(ClipFileTypes::is_image_file(r"C:\shot.PNG"));
        assert!(ClipFileTypes::is_image_file(r"C:\photo.JPEG"));
        assert!(ClipFileTypes::is_image_file(r"C:\anim.gif"));
        assert!(!ClipFileTypes::is_image_file(r"C:\doc.pdf"));
        assert!(!ClipFileTypes::is_image_file(r"C:\no-extension"));
        assert!(!ClipFileTypes::is_image_file(""));
    }
}
