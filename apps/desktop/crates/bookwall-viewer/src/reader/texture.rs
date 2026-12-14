use bookwall_core::page::{PageImage, PixelFormat};
use relm4::gtk::{gdk, glib, prelude::*};

/// Wraps decoded pixels in a texture without copying them. Returns the
/// texture and the bytes it holds.
pub(crate) fn texture_from(image: PageImage) -> Result<(gdk::Texture, usize), String> {
    let format = match image.format {
        PixelFormat::Rgb8 => gdk::MemoryFormat::R8g8b8,
        PixelFormat::Rgba8 => gdk::MemoryFormat::R8g8b8a8,
    };
    let stride = image.stride();
    let (Ok(width), Ok(height)) = (i32::try_from(image.width), i32::try_from(image.height)) else {
        return Err(format!(
            "page is too large: {}x{}",
            image.width, image.height
        ));
    };
    // GTK aborts on a texture without pixels or with fewer than it is told.
    let needed = stride.checked_mul(image.height as usize);
    if width == 0 || height == 0 || needed.is_none_or(|needed| image.pixels.len() < needed) {
        return Err(format!(
            "page has no usable pixels: {}x{} in {} bytes",
            image.width,
            image.height,
            image.pixels.len()
        ));
    }
    let cost = image.pixels.len();
    let bytes = glib::Bytes::from_owned(image.pixels);
    let texture = gdk::MemoryTexture::new(width, height, format, &bytes, stride);
    Ok((texture.upcast(), cost))
}

/// An error and its causes on one line.
pub(crate) fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, bytes: usize) -> PageImage {
        PageImage {
            width,
            height,
            format: PixelFormat::Rgb8,
            pixels: vec![0; bytes],
        }
    }

    #[test]
    fn pages_without_pixels_or_short_of_them_make_no_texture() {
        assert!(texture_from(image(0, 4, 0)).is_err());
        assert!(texture_from(image(4, 0, 0)).is_err());
        assert!(texture_from(image(4, 4, 4 * 4 * 3 - 1)).is_err());
    }
}
