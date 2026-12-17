//! Content hashing.
//!
//! The algorithm is part of the on-disk format: the WPF build stores
//! `SHA-256("<type integer>:" + content)` where Text=0, Image=1, File=2. Keeping it byte for
//! byte identical means existing history deduplicates against new captures after the rewrite.

use sha2::{Digest, Sha256};

use crate::models::ClipType;

/// UTF-8 bytes are hashed for text and file lists; image PNG bytes are hashed raw.
pub fn content_hash(clip_type: ClipType, content: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update([b'0' + clip_type.code() as u8, b':']);
    hasher.update(content);
    hex::encode(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Golden vectors generated with the WPF build's ClipPayload implementation. They guard
    // against accidental changes to the prefix or byte encoding.
    #[test]
    fn matches_the_legacy_hash_vectors() {
        assert_eq!(
            content_hash(ClipType::Text, b"hello world"),
            "4c2d5a9e6b37a4c57831cdabab81ba6cfbfaa5ec9e2a80a4d94131970682aef6"
        );
        assert_eq!(
            content_hash(ClipType::Text, b"https://example.com/docs"),
            "909f7e7a5b99f1837417b4f4db76bbd1570b127fb04e32128c7045ee1fbd75ca"
        );
        assert_eq!(
            content_hash(ClipType::File, b"C:\\a.txt\nC:\\b.txt"),
            "79bca021eee898fc5d661e05c41ae92e009e3d48f5e4eda10547ca4109f03b41"
        );
        assert_eq!(
            content_hash(ClipType::Image, &[1, 2, 3]),
            "ae0044b70017c2c1febfe16e6faf21958d626cf8f68a514d5aeaafdff2fe6e62"
        );
        assert_eq!(
            content_hash(ClipType::Text, b""),
            "ba768b331fd86cec803be04e56ab2b3d4c0e98ef4ee4fcd4e72ad7cce61a1d1f"
        );
    }

    #[test]
    fn types_do_not_collide() {
        assert_ne!(
            content_hash(ClipType::Text, b"same"),
            content_hash(ClipType::File, b"same")
        );
    }
}
