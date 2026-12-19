//! Thumbnail rendering (same sizes as the JS version: generation 2, 600 px tall, panoramas
//! capped at 1800 px wide, JPEG 0.86) and the duplicate-detection hash.

use image::imageops::{self, FilterType};
use image::{DynamicImage, RgbaImage};
use serde_json::Value;
use std::path::Path;

/// Must match `ThumbInfo::g` of thumbnails already on disk.
pub const THUMB_GEN: i64 = 2;
pub const THUMB_H: u32 = 600;
pub const THUMB_MAX_W: u32 = 1800;
const WORK_MAX: u32 = 2400;
const THUMB_QUALITY: u8 = 86;

/// Applies non-destructive edits (rotate, crop, tone, filters) to a bitmap. Supplied by the
/// pipeline module; the library only needs it for photos that have edits.
pub type EditRenderer = dyn Fn(RgbaImage, &Value) -> RgbaImage + Send + Sync;

pub struct Thumbnail { pub jpeg: Vec<u8>, pub hash: Option<String>, pub width: u32, pub height: u32 }

/// Decode a file as RGBA with its EXIF orientation applied (what a browser would show).
pub fn decode_oriented(path: &Path, orientation: u32) -> Result<RgbaImage, String> {
    let mut img = image::ImageReader::open(path).map_err(|e| e.to_string())?
        .with_guessed_format().map_err(|e| e.to_string())?
        .decode().map_err(|e| e.to_string())?;
    if (2..=8).contains(&orientation) {
        if let Some(o) = image::metadata::Orientation::from_exif(orientation as u8) { img.apply_orientation(o); }
    }
    Ok(img.to_rgba8())
}

/// Shrink so the longest side is at most `max` (never enlarges).
pub fn fit_within(img: RgbaImage, max: u32) -> RgbaImage {
    let long = img.width().max(img.height());
    if long <= max { return img; }
    let k = max as f64 / long as f64;
    let (w, h) = (((img.width() as f64 * k).round() as u32).max(1), ((img.height() as f64 * k).round() as u32).max(1));
    imageops::resize(&img, w, h, FilterType::Triangle)
}

/// Shrink so the height is at most `h` (never enlarges).
pub fn fit_within_h(img: RgbaImage, h: u32) -> RgbaImage {
    if img.height() <= h { return img; }
    let w = ((img.width() as f64 * h as f64 / img.height() as f64).round() as u32).max(1);
    imageops::resize(&img, w, h, FilterType::Triangle)
}

/// `edits` of `None`/`Null` means an untouched photo. A photo with edits needs `renderer`.
pub fn render(path: &Path, orientation: u32, edits: Option<&Value>, want_hash: bool, renderer: Option<&EditRenderer>) -> Result<Thumbnail, String> {
    let small = fit_within(decode_oriented(path, orientation)?, WORK_MAX);
    let hash = want_hash.then(|| dhash(&small));
    let edited = match edits.filter(|e| !e.is_null()) {
        None => small,
        Some(e) => (renderer.ok_or("edits need the pipeline renderer")?)(small, e),
    };
    let ar = edited.width() as f64 / edited.height().max(1) as f64;
    let max = if ar >= 1.0 { ((THUMB_H as f64 * ar).round() as u32).min(THUMB_MAX_W) } else { THUMB_H };
    let out = fit_within(edited, max);
    let (width, height) = out.dimensions();
    let jpeg = crate::capture::encode_jpeg(&DynamicImage::ImageRgba8(out).to_rgb8(), THUMB_QUALITY);
    Ok(Thumbnail { jpeg, hash, width, height })
}

/// 64-bit difference hash as 16 hex digits (from the unedited image).
pub fn dhash(img: &RgbaImage) -> String {
    let s = imageops::resize(img, 9, 8, FilterType::Triangle);
    let luma = |x: u32, y: u32| { let p = s.get_pixel(x, y).0; p[0] as f64 * 0.3 + p[1] as f64 * 0.59 + p[2] as f64 * 0.11 };
    let mut hex = String::with_capacity(16);
    for y in 0..8 {
        let mut byte = 0u8;
        for x in 0..8 { byte = (byte << 1) | (luma(x, y) > luma(x + 1, y)) as u8; }
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// Number of differing bits between two hashes; small = near-duplicate.
pub fn hamming(a: &str, b: &str) -> u32 {
    match (u64::from_str_radix(a, 16), u64::from_str_radix(b, 16)) {
        (Ok(x), Ok(y)) => (x ^ y).count_ones(),
        _ => 64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_is_stable_and_hamming_counts_bits() {
        let img = RgbaImage::from_fn(90, 80, |x, _| image::Rgba([(x * 2) as u8, 10, 10, 255]));
        let h = dhash(&img);
        assert_eq!(h.len(), 16);
        assert_eq!(h, dhash(&img));
        assert_eq!(hamming(&h, &h), 0);
        assert_eq!(hamming("0000000000000000", "ffffffffffffffff"), 64);
        assert_eq!(hamming("zz", "00"), 64);
    }

    #[test]
    fn fit_within_never_enlarges() {
        assert_eq!(fit_within(RgbaImage::new(100, 50), 400).dimensions(), (100, 50));
        assert_eq!(fit_within(RgbaImage::new(4000, 2000), 2000).dimensions(), (2000, 1000));
    }
}
