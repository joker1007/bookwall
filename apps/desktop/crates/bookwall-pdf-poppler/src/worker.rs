//! A Poppler document, kept on a thread of its own.
//!
//! Poppler documents must not be used from several threads at once, so each
//! one lives on a dedicated thread that renders one page at a time.

use std::path::Path;
use std::sync::mpsc;
use std::thread;

use bookwall_core::page::{PageImage, PixelFormat};
use bookwall_core::pdf::{PdfDocument, PdfError, TocEntry};

use crate::outline;

struct RenderRequest {
    index: usize,
    max_side: u32,
    reply: mpsc::Sender<Result<PageImage, PdfError>>,
}

struct Opened {
    page_count: usize,
    toc: Vec<TocEntry>,
}

#[derive(Debug)]
pub(crate) struct Document {
    requests: mpsc::Sender<RenderRequest>,
    page_count: usize,
    toc: Vec<TocEntry>,
}

impl Document {
    pub(crate) fn open(path: &Path) -> Result<Self, PdfError> {
        let (requests, inbox) = mpsc::channel::<RenderRequest>();
        let (opened, on_opened) = mpsc::channel();
        let path = path.to_owned();
        thread::Builder::new()
            .name("pdf-render".to_owned())
            .spawn(move || {
                let document = match open_document(&path) {
                    Ok(document) => document,
                    Err(error) => {
                        let _ = opened.send(Err(error));
                        return;
                    }
                };
                let info = Opened {
                    page_count: usize::try_from(document.n_pages()).unwrap_or(0),
                    toc: outline::read(&document),
                };
                if opened.send(Ok(info)).is_err() {
                    return;
                }
                // Ends when the last handle to the document is dropped.
                for request in inbox {
                    let image = render(&document, request.index, request.max_side);
                    let _ = request.reply.send(image);
                }
            })
            .map_err(|error| PdfError::Open(format!("cannot start a render thread: {error}")))?;

        let Opened { page_count, toc } = on_opened
            .recv()
            .map_err(|_| PdfError::Open("the render thread stopped".to_owned()))??;
        Ok(Self {
            requests,
            page_count,
            toc,
        })
    }
}

impl PdfDocument for Document {
    fn page_count(&self) -> usize {
        self.page_count
    }

    fn render(&self, index: usize, max_side: u32) -> Result<PageImage, PdfError> {
        let stopped = || PdfError::Render {
            page: index,
            reason: "the render thread stopped".to_owned(),
        };
        let (reply, on_reply) = mpsc::channel();
        let request = RenderRequest {
            index,
            max_side,
            reply,
        };
        self.requests.send(request).map_err(|_| stopped())?;
        on_reply.recv().map_err(|_| stopped())?
    }

    fn toc(&self) -> &[TocEntry] {
        &self.toc
    }
}

fn open_document(path: &Path) -> Result<poppler::Document, PdfError> {
    let file = gio::File::for_path(path);
    poppler::Document::from_gfile(&file, None, gio::Cancellable::NONE).map_err(|error| {
        if error.matches(poppler::Error::Encrypted) {
            PdfError::Encrypted
        } else {
            PdfError::Open(error.message().to_owned())
        }
    })
}

fn render(
    document: &poppler::Document,
    index: usize,
    max_side: u32,
) -> Result<PageImage, PdfError> {
    let failed = |reason: String| PdfError::Render {
        page: index,
        reason,
    };
    let page = i32::try_from(index)
        .ok()
        .filter(|&index| index < document.n_pages())
        .and_then(|index| document.page(index))
        .ok_or_else(|| failed("no such page".to_owned()))?;
    let (width, height) = page.size();
    if !(width > 0.0 && height > 0.0) {
        return Err(failed(format!("the page measures {width}x{height} points")));
    }
    let scale = f64::from(max_side.max(1)) / width.max(height);
    let pixels = |points: f64| ((points * scale).round() as i32).max(1);
    let (pixel_width, pixel_height) = (pixels(width), pixels(height));

    let cairo_failed = |error: cairo::Error| failed(error.to_string());
    let mut surface = cairo::ImageSurface::create(cairo::Format::Rgb24, pixel_width, pixel_height)
        .map_err(cairo_failed)?;
    {
        let context = cairo::Context::new(&surface).map_err(cairo_failed)?;
        context.set_source_rgb(1.0, 1.0, 1.0);
        context.paint().map_err(cairo_failed)?;
        context.scale(scale, scale);
        page.render(&context);
        context.status().map_err(cairo_failed)?;
    }
    surface.flush();

    let stride = usize::try_from(surface.stride()).map_err(|_| failed("bad stride".to_owned()))?;
    let (pixel_width, pixel_height) = (pixel_width as usize, pixel_height as usize);
    let data = surface
        .data()
        .map_err(|error| failed(format!("cannot read the rendered page: {error}")))?;
    let mut rgb = Vec::with_capacity(pixel_width * pixel_height * 3);
    for row in data.chunks_exact(stride).take(pixel_height) {
        for pixel in row.as_chunks::<4>().0.iter().take(pixel_width) {
            // Cairo's RGB24 is a native-endian 0x00RRGGBB word.
            let [_, red, green, blue] = u32::from_ne_bytes(*pixel).to_be_bytes();
            rgb.extend_from_slice(&[red, green, blue]);
        }
    }
    Ok(PageImage {
        width: pixel_width as u32,
        height: pixel_height as u32,
        format: PixelFormat::Rgb8,
        pixels: rgb,
    })
}
