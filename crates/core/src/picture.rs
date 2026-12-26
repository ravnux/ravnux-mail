//! Decodes pictures that came with a message.
//!
//! Only four common formats, all read by code without unsafe tricks, with
//! limits on size and memory. Drawings with scripts such as SVG are left out.

use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use std::io::Cursor;

const MAX_SIDE: u32 = 12_000;
const MAX_BYTES: usize = 25_000_000;

pub struct Pic {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

pub fn decode(data: &[u8], side: u32) -> Option<Pic> {
    if data.len() > MAX_BYTES {
        return None;
    }
    let format = image::guess_format(data).ok()?;
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP) {
        return None;
    }
    std::panic::catch_unwind(|| {
        let mut r = ImageReader::with_format(Cursor::new(data), format);
        let mut l = Limits::default();
        l.max_image_width = Some(MAX_SIDE);
        l.max_image_height = Some(MAX_SIDE);
        l.max_alloc = Some(200_000_000);
        r.limits(l);
        let mut d = r.into_decoder().ok()?;
        let (w, h) = d.dimensions();
        if w.checked_mul(h)? > 50_000_000 {
            return None;
        }
        let turn = d.orientation().ok();
        let mut i = DynamicImage::from_decoder(d).ok()?;
        if let Some(t) = turn {
            i.apply_orientation(t);
        }
        if i.width() > side || i.height() > side {
            i = i.thumbnail(side, side);
        }
        let i = i.into_rgba8();
        Some(Pic { w: i.width() as usize, h: i.height() as usize, rgba: i.into_raw() })
    })
    .ok()
    .flatten()
}

/// Makes a picture small enough to go along with every message. Returns the
/// file and its kind.
pub fn shrink(data: &[u8], side: u32) -> Option<(Vec<u8>, &'static str)> {
    let p = decode(data, side)?;
    let clear = p.rgba.as_chunks::<4>().0.iter().any(|c| c[3] < 255);
    let i = image::RgbaImage::from_raw(p.w as u32, p.h as u32, p.rgba)?;
    let mut o = Cursor::new(Vec::new());
    if clear {
        i.write_to(&mut o, ImageFormat::Png).ok()?;
        return Some((o.into_inner(), "image/png"));
    }
    let j = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut o, 88);
    DynamicImage::ImageRgba8(i).to_rgb8().write_with_encoder(j).ok()?;
    Some((o.into_inner(), "image/jpeg"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures() {
        let mut b = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(300, 100).write_to(&mut b, ImageFormat::Png).unwrap();
        let b = b.into_inner();
        let p = decode(&b, 150).unwrap();
        assert_eq!((p.w, p.h, p.rgba.len()), (150, 50, 150 * 50 * 4));
        assert!(decode(b"<svg onload=alert(1)>", 100).is_none() && decode(b"", 100).is_none());
        for i in 0..b.len() {
            let mut x = b.clone();
            x[i] ^= 0x55;
            let _ = decode(&x, 100);
            let _ = decode(&b[..i], 100);
        }
        // A tiny file that claims to be enormous.
        let mut x = b;
        x[16..24].copy_from_slice(&[0x7f, 0xff, 0xff, 0xff, 0x7f, 0xff, 0xff, 0xff]);
        assert!(decode(&x, 100).is_none());
    }
}
