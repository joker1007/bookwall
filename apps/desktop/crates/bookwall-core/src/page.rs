//! Decoded page images, independent of any GUI toolkit.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageReader};

use crate::source::PageError;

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
        let mut image = DynamicImage::from_decoder(decoder).map_err(PageError::decode)?;
        image.apply_orientation(orientation);

        let (width, height) = (image.width(), image.height());
        let (format, pixels) = if image.color().has_alpha() {
            (PixelFormat::Rgba8, image.into_rgba8().into_raw())
        } else {
            (PixelFormat::Rgb8, image.into_rgb8().into_raw())
        };
        Ok(Self {
            width,
            height,
            format,
            pixels,
        })
    }

    /// Scales the image down to fit in a square of `max_side` pixels, keeping
    /// its proportions. An image that already fits is returned as it is.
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
    use image::{ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};

    fn encode(image: &DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        image
            .write_to(&mut bytes, format)
            .expect("in-memory encoding succeeds");
        bytes.into_inner()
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
