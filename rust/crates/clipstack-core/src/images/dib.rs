//! Packed DIB (the payload of `CF_DIB`, without a BITMAPFILEHEADER) conversion.
//!
//! Only the shapes Windows actually puts on the clipboard are supported: 24- and 32-bit
//! uncompressed or bitfield bitmaps, either row order. Ported byte for byte from the WPF
//! build's `DibImage`.

use super::png::PngEncoder;

/// Refuse absurd sizes before allocating: 40 MP covers any multi-monitor screenshot.
pub const MAX_PIXELS: i64 = 40_000_000;

const BITMAPINFOHEADER_SIZE: usize = 40;
const BI_RGB: i32 = 0;
const BI_BITFIELDS: i32 = 3;

pub struct DibImage;

impl DibImage {
    /// Builds a packed CF_DIB (40-byte BITMAPINFOHEADER, 32bpp BI_RGB, bottom-up) from
    /// BGRA pixel rows, so image payloads can ride both the PNG format and the DIB format.
    /// Input rows are top-down; the encoder flips them.
    pub fn encode_bgra32(width: i32, height: i32, bgra: &[u8]) -> Result<Vec<u8>, String> {
        if width <= 0 || height <= 0 {
            return Err("DIB 尺寸无效".to_string());
        }
        if i64::from(width) * i64::from(height) > MAX_PIXELS {
            return Err("图片过大".to_string());
        }

        let stride = (width as usize)
            .checked_mul(4)
            .ok_or_else(|| "DIB 尺寸无效".to_string())?;
        let pixel_bytes = stride
            .checked_mul(height as usize)
            .ok_or_else(|| "图片过大".to_string())?;
        if bgra.len() < pixel_bytes {
            return Err("像素数据不足".to_string());
        }

        let mut dib = vec![0u8; BITMAPINFOHEADER_SIZE + pixel_bytes];
        dib[0..4].copy_from_slice(&(BITMAPINFOHEADER_SIZE as i32).to_le_bytes());
        dib[4..8].copy_from_slice(&width.to_le_bytes());
        // Positive height: bottom-up. Windows expects rows in reverse order.
        dib[8..12].copy_from_slice(&height.to_le_bytes());
        dib[12..14].copy_from_slice(&1i16.to_le_bytes()); // biPlanes
        dib[14..16].copy_from_slice(&32i16.to_le_bytes()); // biBitCount
        dib[16..20].copy_from_slice(&BI_RGB.to_le_bytes());
        dib[20..24].copy_from_slice(&(pixel_bytes as i32).to_le_bytes());

        for y in 0..height as usize {
            let source_row = height as usize - 1 - y;
            let source = &bgra[source_row * stride..source_row * stride + stride];
            let target = BITMAPINFOHEADER_SIZE + y * stride;
            dib[target..target + stride].copy_from_slice(source);
        }

        Ok(dib)
    }

    /// Converts a packed DIB to PNG (8-bit RGBA). Returns a reason on unsupported input.
    pub fn try_convert_to_png(dib: &[u8]) -> Result<Vec<u8>, String> {
        if dib.len() < BITMAPINFOHEADER_SIZE {
            return Err("DIB 太小".to_string());
        }

        let read_i32 = |offset: usize| -> i32 {
            i32::from_le_bytes([
                dib[offset],
                dib[offset + 1],
                dib[offset + 2],
                dib[offset + 3],
            ])
        };
        let read_i16 =
            |offset: usize| -> i16 { i16::from_le_bytes([dib[offset], dib[offset + 1]]) };

        let header_size = read_i32(0);
        if header_size < BITMAPINFOHEADER_SIZE as i32 {
            return Err(format!("不支持的 DIB 头（{header_size} 字节）"));
        }
        let header_size = header_size as usize;

        let width = read_i32(4);
        let height = read_i32(8);
        let bit_count = read_i16(14);
        let compression = read_i32(16);

        if width <= 0 || height == 0 {
            return Err("DIB 尺寸无效".to_string());
        }

        let top_down = height < 0;
        let pixel_height = i64::from(height).abs();
        if i64::from(width) * pixel_height > MAX_PIXELS {
            return Err(format!("图片过大（{width}×{pixel_height}）"));
        }

        if bit_count != 24 && bit_count != 32 {
            return Err(format!("不支持的色深（{bit_count} 位）"));
        }

        if compression != BI_RGB && compression != BI_BITFIELDS {
            return Err(format!("不支持的 DIB 压缩方式（{compression}）"));
        }

        // BITMAPINFOHEADER (40) declares masks right after itself; V4/V5 headers carry them inside.
        let mut data_offset = header_size;
        if compression == BI_BITFIELDS && header_size == BITMAPINFOHEADER_SIZE {
            data_offset += 16; // three colour masks plus the optional alpha mask
        }

        let width_usize = width as usize;
        let height_usize = pixel_height as usize;
        let stride = ((i64::from(width) * i64::from(bit_count) + 31) / 32) * 4;
        let required = data_offset as i64 + stride * pixel_height;
        if (dib.len() as i64) < required {
            return Err(format!(
                "DIB 数据不完整（需要 {required} 字节，实际 {}）",
                dib.len()
            ));
        }

        let bytes_per_pixel = (bit_count / 8) as usize;
        // A 32-bit BI_RGB bitmap has no defined alpha byte; treating it as opaque is what
        // Windows itself does when it hands one to other applications.
        let use_alpha = bit_count == 32 && compression == BI_BITFIELDS;

        let mut rgba = vec![0u8; width_usize * height_usize * 4];
        let stride = stride as usize;
        let row_bytes = width_usize * bytes_per_pixel;

        for y in 0..height_usize {
            let source_row = if top_down { y } else { height_usize - 1 - y };
            let source_start = data_offset + source_row * stride;
            let source = &dib[source_start..source_start + row_bytes];
            let target = &mut rgba[y * width_usize * 4..(y + 1) * width_usize * 4];

            for x in 0..width_usize {
                let source_index = x * bytes_per_pixel;
                let target_index = x * 4;
                target[target_index] = source[source_index + 2]; // R
                target[target_index + 1] = source[source_index + 1]; // G
                target[target_index + 2] = source[source_index]; // B
                target[target_index + 3] = if use_alpha {
                    source[source_index + 3]
                } else {
                    255
                };
            }
        }

        PngEncoder::encode_rgba(width as u32, pixel_height as u32, &rgba)
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_rgba(png: &[u8]) -> (u32, u32, Vec<u8>) {
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = decoder.read_info().expect("read png info");
        let mut buffer = vec![0u8; reader.output_buffer_size().expect("buffer size")];
        let frame = reader.next_frame(&mut buffer).expect("decode frame");
        assert_eq!(frame.color_type, png::ColorType::Rgba);
        buffer.truncate(frame.buffer_size());
        (frame.width, frame.height, buffer)
    }

    fn pixel(rgba: &[u8], width: usize, x: usize, y: usize) -> (u8, u8, u8, u8) {
        let index = (y * width + x) * 4;
        (
            rgba[index],
            rgba[index + 1],
            rgba[index + 2],
            rgba[index + 3],
        )
    }

    /// Builds a BITMAPINFOHEADER DIB. Row data is given top-down for readability.
    fn build_dib(
        width: i32,
        height: i32,
        bit_count: i16,
        compression: i32,
        top_down: bool,
        rows: &[&[u8]],
    ) -> Vec<u8> {
        let stride = (((width * i32::from(bit_count)) + 31) / 32 * 4) as usize;
        let offset = 40 + if compression == 3 { 16 } else { 0 };
        let mut data = vec![0u8; offset + stride * height as usize];

        data[0..4].copy_from_slice(&40i32.to_le_bytes());
        data[4..8].copy_from_slice(&width.to_le_bytes());
        data[8..12].copy_from_slice(&(if top_down { -height } else { height }).to_le_bytes());
        data[12..14].copy_from_slice(&1i16.to_le_bytes());
        data[14..16].copy_from_slice(&bit_count.to_le_bytes());
        data[16..20].copy_from_slice(&compression.to_le_bytes());
        data[20..24].copy_from_slice(&((stride * height as usize) as i32).to_le_bytes());

        for (y, row) in rows.iter().enumerate().take(height as usize) {
            let target_row = if top_down { y } else { height as usize - 1 - y };
            let start = offset + target_row * stride;
            data[start..start + row.len()].copy_from_slice(row);
        }
        data
    }

    #[test]
    fn twenty_four_bit_bottom_up_bitmap_converts_with_correct_pixel_order() {
        // 2x2, bottom-up: the first row in memory is the bottom row of the image.
        let dib = build_dib(
            2,
            2,
            24,
            0,
            false,
            &[
                &[255, 0, 0, 255, 255, 255], // top row: blue, white
                &[0, 0, 255, 0, 255, 0],     // bottom row: red, green
            ],
        );

        let png = DibImage::try_convert_to_png(&dib).expect("convert");
        let (width, height, rgba) = decode_rgba(&png);
        assert_eq!((width, height), (2, 2));

        // Top-left is blue, bottom-left is red.
        assert_eq!(pixel(&rgba, 2, 0, 0), (0, 0, 255, 255));
        assert_eq!(pixel(&rgba, 2, 1, 0), (255, 255, 255, 255));
        assert_eq!(pixel(&rgba, 2, 0, 1), (255, 0, 0, 255));
        assert_eq!(pixel(&rgba, 2, 1, 1), (0, 255, 0, 255));
    }

    #[test]
    fn top_down_bitmap_is_not_flipped() {
        let dib = build_dib(1, 2, 24, 0, true, &[&[0, 0, 255], &[0, 255, 0]]);

        let png = DibImage::try_convert_to_png(&dib).expect("convert");
        let (_, _, rgba) = decode_rgba(&png);
        assert_eq!(pixel(&rgba, 1, 0, 0), (255, 0, 0, 255));
        assert_eq!(pixel(&rgba, 1, 0, 1), (0, 255, 0, 255));
    }

    #[test]
    fn thirty_two_bit_rgb_bitmap_is_treated_as_opaque() {
        // DIB bytes are B, G, R, A; alpha byte is zero but BI_RGB must still be opaque.
        let dib = build_dib(1, 1, 32, 0, false, &[&[10, 20, 30, 0]]);

        let png = DibImage::try_convert_to_png(&dib).expect("convert");
        let (_, _, rgba) = decode_rgba(&png);
        assert_eq!(pixel(&rgba, 1, 0, 0), (30, 20, 10, 255));
    }

    #[test]
    fn thirty_two_bit_bitfields_bitmap_keeps_alpha() {
        let dib = build_dib(1, 1, 32, 3, false, &[&[10, 20, 30, 40]]);

        let png = DibImage::try_convert_to_png(&dib).expect("convert");
        let (_, _, rgba) = decode_rgba(&png);
        assert_eq!(pixel(&rgba, 1, 0, 0), (30, 20, 10, 40));
    }

    #[test]
    fn unsupported_colour_depth_is_rejected() {
        let dib = build_dib(1, 1, 8, 0, false, &[&[0, 0, 0, 0]]);

        let error = DibImage::try_convert_to_png(&dib).expect_err("reject 8-bit");
        assert!(error.contains("色深"), "{error}");
    }

    #[test]
    fn truncated_bitmap_is_rejected() {
        let dib = build_dib(4, 4, 24, 0, false, &[&[], &[], &[], &[]]);
        let truncated = &dib[..dib.len() - 8];

        let error = DibImage::try_convert_to_png(truncated).expect_err("reject truncated");
        assert!(error.contains("不完整"), "{error}");
    }

    #[test]
    fn encode_bgra32_builds_bottom_up_32bpp_dib() {
        // One row, two pixels: blue then red, as BGRA quads left-to-right.
        let bgra = [255u8, 0, 0, 255, 0, 0, 255, 255];
        let dib = DibImage::encode_bgra32(2, 1, &bgra).expect("encode");

        assert_eq!(dib.len(), 40 + 8);
        assert_eq!(&dib[40..48], &bgra[..]);
    }

    #[test]
    fn encode_bgra32_flips_rows_for_multi_row_images() {
        // Top row red, bottom row green, each 1 pixel wide.
        let bgra = [0u8, 0, 255, 255, 0, 255, 0, 255];
        let dib = DibImage::encode_bgra32(1, 2, &bgra).expect("encode");
        // Bottom-up: first stored pixel is the bottom row (green: B=0,G=255,R=0,A=255).
        assert_eq!(&dib[40..44], &[0, 255, 0, 255]);
        assert_eq!(&dib[44..48], &[0, 0, 255, 255]);
    }
}
