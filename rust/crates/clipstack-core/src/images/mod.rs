//! Image encoding helpers: PNG output for clipboard captures and DIB conversion/encoding.

pub mod dib;
pub mod png;

pub use dib::DibImage;
pub use png::{ImageError, PngEncoder};
