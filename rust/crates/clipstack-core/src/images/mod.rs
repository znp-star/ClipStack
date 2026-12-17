//! Image encoding helpers: PNG output for clipboard captures and DIB conversion/encoding.

pub mod dib;
pub mod png;

pub use dib::DibImage;
pub use png::{ImageError, PngEncoder};

/// Reads the width and height straight from a PNG IHDR chunk, without decoding pixels.
pub fn png_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 24 || !PngEncoder::looks_like_png(data) || &data[12..16] != b"IHDR" {
        return None;
    }

    let width = u32::from_be_bytes(data[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(data[20..24].try_into().ok()?);
    if width == 0 || height == 0 {
        None
    } else {
        Some((width, height))
    }
}

/// Decodes any supported image (PNG, JPEG, BMP, GIF, TIFF) into tightly packed RGBA rows.
pub fn decode_rgba(data: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let decoded =
        image::load_from_memory(data).map_err(|error| format!("无法解码图片：{error}"))?;
    let rgba = decoded.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok((width, height, rgba.into_raw()))
}

/// Decodes a stored PNG into packed CF_DIB pixels for the clipboard writer.
pub fn dib_from_png(png: &[u8]) -> Result<Vec<u8>, String> {
    let (width, height, rgba) = decode_rgba(png)?;
    if i64::from(width) * i64::from(height) > dib::MAX_PIXELS {
        return Err("图片过大".to_string());
    }

    let mut bgra = rgba;
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }

    DibImage::encode_bgra32(width as i32, height as i32, &bgra)
}

/// Scales an image down so its longer side is at most `max_side`, keeping the aspect ratio.
/// Images already within the limit are returned as PNG without resampling.
pub fn resize_to_png(data: &[u8], max_side: u32) -> Result<Vec<u8>, String> {
    if max_side == 0 {
        return Err("尺寸无效".to_string());
    }

    let decoded =
        image::load_from_memory(data).map_err(|error| format!("无法解码图片：{error}"))?;
    let rgba = decoded.to_rgba8();
    let (width, height) = rgba.dimensions();

    let (target_width, target_height) = fit_within(width, height, max_side);
    if (target_width, target_height) != (width, height) {
        let resized = image::imageops::resize(
            &rgba,
            target_width,
            target_height,
            image::imageops::FilterType::CatmullRom,
        );
        PngEncoder::encode_rgba(resized.width(), resized.height(), resized.as_raw())
            .map_err(|error| error.to_string())
    } else {
        PngEncoder::encode_rgba(width, height, rgba.as_raw()).map_err(|error| error.to_string())
    }
}

fn fit_within(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= max_side || longest == 0 {
        return (width.max(1), height.max(1));
    }

    let scale = f64::from(max_side) / f64::from(longest);
    let scaled_width = (f64::from(width) * scale).round().max(1.0) as u32;
    let scaled_height = (f64::from(height) * scale).round().max(1.0) as u32;
    (scaled_width, scaled_height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_png(width: u32, height: u32) -> Vec<u8> {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&[(x * 40) as u8, (y * 40) as u8, 128, 255]);
            }
        }
        PngEncoder::encode_rgba(width, height, &rgba).expect("encode sample")
    }

    #[test]
    fn png_dimensions_reads_ihdr() {
        let png = sample_png(7, 3);
        assert_eq!(png_dimensions(&png), Some((7, 3)));
        assert_eq!(png_dimensions(b"not a png"), None);
    }

    #[test]
    fn dib_from_png_round_trips_through_dib_conversion() {
        let png = sample_png(2, 1);
        let dib = dib_from_png(&png).expect("convert to dib");
        let back = DibImage::try_convert_to_png(&dib).expect("convert back");
        let (width, height, rgba) = decode_rgba(&back).expect("decode");
        assert_eq!((width, height), (2, 1));
        assert_eq!(&rgba[0..4], &[0, 0, 128, 255]);
        assert_eq!(&rgba[4..8], &[40, 0, 128, 255]);
    }

    #[test]
    fn resize_to_png_caps_the_longer_side_and_keeps_aspect() {
        let png = sample_png(400, 200);
        let thumb = resize_to_png(&png, 112).expect("resize");
        assert_eq!(png_dimensions(&thumb), Some((112, 56)));
    }

    #[test]
    fn small_images_are_not_resampled() {
        let png = sample_png(20, 10);
        let same = resize_to_png(&png, 112).expect("resize");
        assert_eq!(png_dimensions(&same), Some((20, 10)));
    }
}
