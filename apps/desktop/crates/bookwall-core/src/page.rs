//! Decoded page images, independent of any GUI toolkit.

use std::io::Cursor;

use image::metadata::Orientation;
use image::{
    ColorType, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage, RgbaImage,
};

use crate::source::PageError;

/// Most memory one decoded page may take. Dimensions come from the file's
/// header, so a few bytes can claim an image of many gigabytes.
const MAX_DECODED_BYTES: u64 = 1 << 30;

/// Byte layout of [`PageImage::pixels`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Rgb8,
    /// Straight (not premultiplied) alpha.
    Rgba8,
}

impl PixelFormat {
    #[must_use]
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgb8 => 3,
            Self::Rgba8 => 4,
        }
    }
}

/// A decoded page: tightly packed rows, top to bottom.
#[derive(Clone, PartialEq, Eq)]
pub struct PageImage {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for PageImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageImage")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("format", &self.format)
            .finish_non_exhaustive()
    }
}

impl PageImage {
    /// Decodes an encoded image (JPEG, PNG, WebP or GIF), applying its EXIF orientation.
    ///
    /// # Errors
    ///
    /// Fails when the bytes are not an image in a supported format.
    pub fn decode(encoded: &[u8]) -> Result<Self, PageError> {
        let reader = ImageReader::new(Cursor::new(encoded))
            .with_guessed_format()
            .map_err(PageError::decode)?;
        let mut decoder = reader.into_decoder().map_err(PageError::decode)?;
        let orientation = decoder.orientation().map_err(PageError::decode)?;
        Ok(Self::read(decoder)?.oriented(orientation))
    }

    /// Decodes an encoded image scaled down to fit in a square of `max_side`
    /// pixels. A JPEG is decoded at a fraction of its size to begin with.
    ///
    /// # Errors
    ///
    /// Fails as [`Self::decode`] does.
    pub fn decode_thumbnail(encoded: &[u8], max_side: u32) -> Result<Self, PageError> {
        let image = match Self::decode_reduced_jpeg(encoded, max_side) {
            Some(image) => image,
            None => Self::decode(encoded)?,
        };
        Ok(image.into_thumbnail(max_side))
    }

    /// Decodes 8-bit images straight into the pixels kept: grey ones are
    /// spread over the colour channels in place, without a second buffer.
    fn read(decoder: impl ImageDecoder) -> Result<Self, PageError> {
        let (width, height) = decoder.dimensions();
        let mut limits = Limits::default();
        limits.max_alloc = Some(MAX_DECODED_BYTES);
        // Grey pixels are spread over three channels, so the kept image can
        // be larger than what the decoder writes.
        let kept = u64::from(width) * u64::from(height) * 4;
        limits
            .reserve(kept.max(decoder.total_bytes()))
            .map_err(PageError::decode)?;
        let (format, channels) = match decoder.color_type() {
            ColorType::L8 => (PixelFormat::Rgb8, 1),
            ColorType::Rgb8 => (PixelFormat::Rgb8, 3),
            ColorType::La8 => (PixelFormat::Rgba8, 2),
            ColorType::Rgba8 => (PixelFormat::Rgba8, 4),
            _ => {
                let image = DynamicImage::from_decoder(decoder).map_err(PageError::decode)?;
                return Ok(Self::from_dynamic(image));
            }
        };
        let count = width as usize * height as usize;
        let mut pixels = vec![0; count * format.bytes_per_pixel()];
        decoder
            .read_image(&mut pixels[..count * channels])
            .map_err(PageError::decode)?;
        expand(&mut pixels, count, channels, format.bytes_per_pixel());
        Ok(Self {
            width,
            height,
            format,
            pixels,
        })
    }

    /// A JPEG decoded at the smallest of 1/8, 1/4, 1/2 or full size that still
    /// covers `max_side`; `None` for anything else, or a JPEG it cannot read.
    fn decode_reduced_jpeg(encoded: &[u8], max_side: u32) -> Option<Self> {
        if image::guess_format(encoded).ok()? != ImageFormat::Jpeg {
            return None;
        }
        let side = u16::try_from(max_side).ok()?;
        let mut decoder = jpeg_decoder::Decoder::new(encoded);
        decoder.scale(side, side).ok()?;
        let mut pixels = decoder.decode().ok()?;
        let info = decoder.info()?;
        let channels = match info.pixel_format {
            jpeg_decoder::PixelFormat::L8 => 1,
            jpeg_decoder::PixelFormat::RGB24 => 3,
            jpeg_decoder::PixelFormat::L16 | jpeg_decoder::PixelFormat::CMYK32 => return None,
        };
        let (width, height) = (u32::from(info.width), u32::from(info.height));
        let count = width as usize * height as usize;
        pixels.resize(count * 3, 0);
        expand(&mut pixels, count, channels, 3);
        let orientation = decoder
            .exif_data()
            .and_then(Orientation::from_exif_chunk)
            .unwrap_or(Orientation::NoTransforms);
        let image = Self {
            width,
            height,
            format: PixelFormat::Rgb8,
            pixels,
        };
        Some(image.oriented(orientation))
    }

    fn oriented(self, orientation: Orientation) -> Self {
        if orientation == Orientation::NoTransforms {
            return self;
        }
        let (width, height) = (self.width, self.height);
        let mut image = match self.format {
            PixelFormat::Rgb8 => {
                RgbImage::from_raw(width, height, self.pixels).map(DynamicImage::from)
            }
            PixelFormat::Rgba8 => {
                RgbaImage::from_raw(width, height, self.pixels).map(DynamicImage::from)
            }
        }
        .expect("a page image holds width x height pixels");
        image.apply_orientation(orientation);
        Self::from_dynamic(image)
    }

    fn from_dynamic(image: DynamicImage) -> Self {
        let (width, height) = (image.width(), image.height());
        let (format, pixels) = if image.color().has_alpha() {
            (PixelFormat::Rgba8, image.into_rgba8().into_raw())
        } else {
            (PixelFormat::Rgb8, image.into_rgb8().into_raw())
        };
        Self {
            width,
            height,
            format,
            pixels,
        }
    }

    /// Scales the image down to fit in a square of `max_side` pixels, keeping
    /// its proportions. An image that already fits is returned as it is.
    ///
    /// # Panics
    ///
    /// Panics when the image does not hold `width` x `height` pixels.
    #[must_use]
    pub fn into_thumbnail(self, max_side: u32) -> Self {
        if self.width.max(self.height) <= max_side || self.width == 0 || self.height == 0 {
            return self;
        }
        let scale = f64::from(max_side) / f64::from(self.width.max(self.height));
        let scaled = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
        let (width, height) = (scaled(self.width), scaled(self.height));
        let pixels = match self.format {
            PixelFormat::Rgb8 => image::RgbImage::from_raw(self.width, self.height, self.pixels)
                .map(|image| image::imageops::thumbnail(&image, width, height).into_raw()),
            PixelFormat::Rgba8 => image::RgbaImage::from_raw(self.width, self.height, self.pixels)
                .map(|image| image::imageops::thumbnail(&image, width, height).into_raw()),
        };
        Self {
            width,
            height,
            format: self.format,
            pixels: pixels.expect("a page image holds width x height pixels"),
        }
    }

    /// Bytes of each row in [`Self::pixels`].
    #[must_use]
    pub fn stride(&self) -> usize {
        self.width as usize * self.format.bytes_per_pixel()
    }
}

/// Spreads the `count` pixels of `from` bytes at the start of `pixels` over
/// `to` bytes each: grey goes to red, green and blue, and alpha stays last.
/// Going from the end, no pixel is overwritten before it is read.
fn expand(pixels: &mut [u8], count: usize, from: usize, to: usize) {
    if from == to {
        return;
    }
    for index in (0..count).rev() {
        let grey = pixels[index * from];
        let alpha = (from == 2).then(|| pixels[index * from + 1]);
        let pixel = &mut pixels[index * to..(index + 1) * to];
        pixel[..3].fill(grey);
        if let Some(alpha) = alpha {
            pixel[3] = alpha;
        }
    }
}

/// A point on a page, in fractions of its width and height from its top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PagePoint {
    pub x: f32,
    pub y: f32,
}

/// A rectangle on a page, in fractions of its width and height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageArea {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// The text of a page between two points, and the areas it covers.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextSelection {
    pub text: String,
    pub areas: Vec<PageArea>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{
        GrayAlphaImage, GrayImage, ImageFormat, Luma, LumaA, Rgb, RgbImage, Rgba, RgbaImage,
    };

    fn encode(image: &DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image
            .write_to(&mut bytes, format)
            .expect("in-memory encoding succeeds");
        bytes.into_inner()
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffff_u32;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn an_image_claiming_huge_dimensions_is_refused_before_it_is_allocated() {
        let tiny = RgbImage::from_pixel(1, 1, Rgb([0, 0, 0]));
        let mut png = encode(&tiny.into(), ImageFormat::Png);
        // The IHDR chunk: its type at 12, width and height at 16, CRC at 29.
        png[16..20].copy_from_slice(&65_535_u32.to_be_bytes());
        png[20..24].copy_from_slice(&65_535_u32.to_be_bytes());
        let crc = crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        assert!(matches!(PageImage::decode(&png), Err(PageError::Decode(_))));
    }

    #[test]
    fn opaque_images_decode_to_rgb() {
        let image = RgbImage::from_pixel(3, 2, Rgb([10, 20, 30]));
        let page =
            PageImage::decode(&encode(&image.into(), ImageFormat::Png)).expect("png decodes");
        assert_eq!(
            (page.width, page.height, page.format),
            (3, 2, PixelFormat::Rgb8)
        );
        assert_eq!(page.stride(), 9);
        assert_eq!(page.pixels, [10, 20, 30].repeat(6));
    }

    #[test]
    fn translucent_images_keep_their_alpha() {
        let image = RgbaImage::from_pixel(2, 2, Rgba([1, 2, 3, 128]));
        let page =
            PageImage::decode(&encode(&image.into(), ImageFormat::Png)).expect("png decodes");
        assert_eq!(page.format, PixelFormat::Rgba8);
        assert_eq!(page.pixels, [1, 2, 3, 128].repeat(4));
    }

    #[test]
    fn grey_images_are_spread_over_the_colour_channels() {
        let image = GrayImage::from_fn(3, 2, |x, y| {
            Luma([u8::try_from(x + 3 * y).expect("small") * 10])
        });
        let page =
            PageImage::decode(&encode(&image.into(), ImageFormat::Png)).expect("png decodes");
        assert_eq!(page.format, PixelFormat::Rgb8);
        let expected: Vec<u8> = (0..6).flat_map(|value| [value * 10; 3]).collect();
        assert_eq!(page.pixels, expected);
    }

    #[test]
    fn grey_images_keep_their_alpha() {
        let image = GrayAlphaImage::from_pixel(2, 2, LumaA([40, 200]));
        let page =
            PageImage::decode(&encode(&image.into(), ImageFormat::Png)).expect("png decodes");
        assert_eq!(page.format, PixelFormat::Rgba8);
        assert_eq!(page.pixels, [40, 40, 40, 200].repeat(4));
    }

    #[test]
    fn jpeg_thumbnails_are_decoded_reduced_and_fit_the_square() {
        let colour: DynamicImage = RgbImage::from_pixel(800, 400, Rgb([200, 100, 50])).into();
        let grey: DynamicImage = GrayImage::from_pixel(400, 800, Luma([90])).into();
        for (image, size) in [(colour, (100, 50)), (grey, (50, 100))] {
            let encoded = encode(&image, ImageFormat::Jpeg);
            assert!(
                PageImage::decode_reduced_jpeg(&encoded, 100)
                    .is_some_and(|reduced| reduced.width.max(reduced.height) == 100),
                "decoded at an eighth of its size"
            );
            let thumbnail = PageImage::decode_thumbnail(&encoded, 100).expect("jpeg decodes");
            assert_eq!((thumbnail.width, thumbnail.height), size);
            assert_eq!(thumbnail.format, PixelFormat::Rgb8);
            assert_eq!(thumbnail.pixels.len(), 100 * 50 * 3);
        }
    }

    #[test]
    fn other_thumbnails_are_decoded_whole_then_scaled() {
        let image: DynamicImage = RgbaImage::from_pixel(300, 150, Rgba([1, 2, 3, 4])).into();
        let encoded = encode(&image, ImageFormat::Png);
        assert!(PageImage::decode_reduced_jpeg(&encoded, 100).is_none());
        let thumbnail = PageImage::decode_thumbnail(&encoded, 100).expect("png decodes");
        assert_eq!(
            (thumbnail.width, thumbnail.height, thumbnail.format),
            (100, 50, PixelFormat::Rgba8)
        );
    }

    #[test]
    fn jpeg_and_webp_decode() {
        let image: DynamicImage = RgbImage::from_pixel(8, 4, Rgb([200, 100, 50])).into();
        for format in [ImageFormat::Jpeg, ImageFormat::WebP] {
            let page = PageImage::decode(&encode(&image, format))
                .unwrap_or_else(|e| panic!("{format:?} should decode: {e}"));
            assert_eq!((page.width, page.height), (8, 4), "format {format:?}");
        }
    }

    #[test]
    fn thumbnails_fit_the_square_and_keep_proportions() {
        let page = PageImage {
            width: 400,
            height: 200,
            format: PixelFormat::Rgb8,
            pixels: vec![90; 400 * 200 * 3],
        };
        let thumbnail = page.into_thumbnail(100);
        assert_eq!((thumbnail.width, thumbnail.height), (100, 50));
        assert_eq!(thumbnail.pixels.len(), 100 * 50 * 3);
        assert!(thumbnail.pixels.iter().all(|&value| value == 90));

        let small = PageImage {
            width: 10,
            height: 20,
            format: PixelFormat::Rgba8,
            pixels: vec![7; 10 * 20 * 4],
        };
        assert_eq!(small.clone().into_thumbnail(100), small);
    }

    #[test]
    fn garbage_is_a_decode_error() {
        assert!(matches!(
            PageImage::decode(b"not an image"),
            Err(PageError::Decode(_))
        ));
    }
}
