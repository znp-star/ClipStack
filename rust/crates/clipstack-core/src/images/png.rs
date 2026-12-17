//! Minimal PNG support: recognising, encoding tightly packed 8-bit RGBA rows.

const SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A];

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("PNG dimensions must be positive")]
    InvalidDimensions,
    #[error("Pixel buffer is smaller than width * height * 4")]
    BufferTooSmall,
    #[error("PNG encoding failed: {0}")]
    Encode(#[from] png::EncodingError),
}

pub struct PngEncoder;

impl PngEncoder {
    pub fn looks_like_png(data: &[u8]) -> bool {
        data.len() >= SIGNATURE.len() && data[..SIGNATURE.len()] == SIGNATURE
    }

    /// Encodes tightly packed 8-bit RGBA rows (stride = width * 4) as a PNG file.
    pub fn encode_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, ImageError> {
        if width == 0 || height == 0 {
            return Err(ImageError::InvalidDimensions);
        }

        let stride = (width as usize)
            .checked_mul(4)
            .ok_or(ImageError::InvalidDimensions)?;
        let required = stride
            .checked_mul(height as usize)
            .ok_or(ImageError::InvalidDimensions)?;
        if rgba.len() < required {
            return Err(ImageError::BufferTooSmall);
        }

        let mut output = Vec::with_capacity(required / 4 + 1024);
        let mut encoder = png::Encoder::new(&mut output, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&rgba[..required])?;
        writer.finish()?;
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_png_signature() {
        let png = PngEncoder::encode_rgba(1, 1, &[1, 2, 3, 4]).expect("encode");
        assert!(PngEncoder::looks_like_png(&png));
        assert!(!PngEncoder::looks_like_png(&png[..7]));
        assert!(!PngEncoder::looks_like_png(b"not a png"));
    }

    #[test]
    fn rejects_invalid_dimensions_and_short_buffers() {
        assert!(matches!(
            PngEncoder::encode_rgba(0, 1, &[]),
            Err(ImageError::InvalidDimensions)
        ));
        assert!(matches!(
            PngEncoder::encode_rgba(2, 2, &[0; 15]),
            Err(ImageError::BufferTooSmall)
        ));
    }
}
