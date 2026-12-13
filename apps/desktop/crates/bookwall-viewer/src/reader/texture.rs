use bookwall_core::page::{PageImage, PixelFormat};
use relm4::gtk::{gdk, glib, prelude::*};

/// Wraps decoded pixels in a texture without copying them. Returns the
/// texture and the bytes it holds.
pub(super) fn texture_from(image: PageImage) -> Result<(gdk::Texture, usize), String> {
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
    let cost = image.pixels.len();
    let bytes = glib::Bytes::from_owned(image.pixels);
    let texture = gdk::MemoryTexture::new(width, height, format, &bytes, stride);
    Ok((texture.upcast(), cost))
}

/// An error and its causes on one line.
pub(super) fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}
