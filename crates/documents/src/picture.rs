//! Pictures, fitted to what the AI providers take.

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, Rgb, RgbImage};

use crate::{Reading, Shown};

/// The longest side sent. Anthropic takes no more in a request with over
/// twenty pictures, and small print is still legible at it.
const MAX_SIDE: u32 = 2000;
/// A picture is sent as it came up to this size: under 5 MB in base64, the
/// least any provider takes.
const MAX_BYTES: usize = 3_600_000;
/// Memory a picture may take to open.
const MAX_ALLOC: u64 = 512 * 1024 * 1024;

/// The picture format `bytes` are in, if it's one that can be read.
pub fn format(bytes: &[u8]) -> Option<ImageFormat> {
    image::guess_format(bytes).ok().filter(|f| {
        matches!(
            f,
            ImageFormat::Png
                | ImageFormat::Jpeg
                | ImageFormat::Gif
                | ImageFormat::WebP
                | ImageFormat::Bmp
                | ImageFormat::Tiff
        )
    })
}

pub fn read(bytes: &[u8], format: ImageFormat) -> Result<Reading, String> {
    let bad = |e: image::ImageError| format!("The picture couldn't be opened: {e}.");
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(bad)?;
    let turned = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    // Opened even when it's sent as it is: a damaged one the provider
    // refuses would be refused again with every later question.
    let mut picture = DynamicImage::from_decoder(decoder).map_err(bad)?;
    let (width, height) = (picture.width(), picture.height());
    let sent_as_is = matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP
    ) && turned == Orientation::NoTransforms
        && width.max(height) <= MAX_SIDE
        && bytes.len() <= MAX_BYTES;
    let shown = if sent_as_is {
        Shown::new(format.to_mime_type(), bytes)
    } else {
        picture.apply_orientation(turned);
        if width.max(height) > MAX_SIDE {
            picture = picture.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::CatmullRom);
        }
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 88)
            .encode_image(&on_white(&picture))
            .map_err(bad)?;
        Shown::new("image/jpeg", &jpeg)
    };
    let mut text = format!("A picture, {width} × {height} pixels.");
    if format == ImageFormat::Tiff {
        text.push_str(" If the TIFF has more pages, only the first is shown.");
    }
    Ok(Reading {
        text,
        file: Some(shown),
        next: None,
    })
}

/// JPEG has no transparency: what's behind the picture is white, as in an
/// email.
fn on_white(picture: &DynamicImage) -> RgbImage {
    if !picture.color().has_alpha() {
        return picture.to_rgb8();
    }
    let picture = picture.to_rgba8();
    RgbImage::from_fn(picture.width(), picture.height(), |x, y| {
        let [r, g, b, a] = picture.get_pixel(x, y).0;
        let over = |c: u8| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a))) / 255) as u8;
        Rgb([over(r), over(g), over(b)])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use image::{Rgba, RgbaImage};

    fn encoded(picture: &DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Vec::new();
        picture
            .write_to(&mut Cursor::new(&mut bytes), format)
            .unwrap();
        bytes
    }

    fn shown(bytes: &[u8]) -> (String, Vec<u8>) {
        let file = read(bytes, format(bytes).unwrap()).unwrap().file.unwrap();
        (file.mime, STANDARD.decode(file.data).unwrap())
    }

    #[test]
    fn a_picture_that_fits_goes_as_it_came() {
        let png = encoded(&DynamicImage::new_rgb8(40, 30), ImageFormat::Png);
        assert_eq!(shown(&png), ("image/png".into(), png));
    }

    #[test]
    fn a_big_or_foreign_picture_is_fitted() {
        let wide = RgbaImage::from_pixel(4000, 100, Rgba([0, 0, 0, 0]));
        let (mime, bytes) = shown(&encoded(&wide.into(), ImageFormat::Png));
        assert_eq!(mime, "image/jpeg");
        let sent = image::load_from_memory(&bytes).unwrap().to_rgb8();
        assert_eq!(sent.dimensions(), (2000, 50));
        // Transparent is white.
        assert!(sent.get_pixel(5, 5).0.iter().all(|&c| c > 250));

        for format in [ImageFormat::Bmp, ImageFormat::Tiff] {
            let (mime, _) = shown(&encoded(&DynamicImage::new_rgb8(20, 10), format));
            assert_eq!(mime, "image/jpeg");
        }
    }

    #[test]
    fn a_photo_taken_sideways_is_turned_upright() {
        let mut jpeg = encoded(&DynamicImage::new_rgb8(40, 20), ImageFormat::Jpeg);
        // An Exif block saying "turn 90° clockwise", after the start marker.
        let exif = b"\xff\xe1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        jpeg.splice(2..2, exif.iter().copied());
        let (_, bytes) = shown(&jpeg);
        let sent = image::load_from_memory(&bytes).unwrap();
        assert_eq!((sent.width(), sent.height()), (20, 40));
    }

    #[test]
    fn a_damaged_picture_is_an_error() {
        let png = encoded(&DynamicImage::new_rgb8(400, 300), ImageFormat::Png);
        assert!(read(&png[..png.len() / 2], ImageFormat::Png).is_err());
    }
}
