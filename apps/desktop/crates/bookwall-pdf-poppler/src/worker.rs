//! A Poppler document, kept on a thread of its own.
//!
//! Poppler documents must not be used from several threads at once, so each
//! one lives on a dedicated thread that renders one page at a time.

use std::path::Path;
use std::sync::{Mutex, Once, PoisonError, RwLock, mpsc};
use std::thread;

use bookwall_core::page::{PageArea, PageImage, PagePoint, PixelFormat, TextSelection};
use bookwall_core::pdf::{PdfDocument, PdfError, TocEntry};

use crate::outline;

/// Units per point at which the areas of a selection are measured.
const AREA_SCALE: f64 = 8.0;

/// Held for reading while Poppler works, and taken for good on exit: Poppler's
/// static data is torn down by `exit`, under any render thread still running.
static POPPLER_IN_USE: RwLock<()> = RwLock::new(());

unsafe extern "C" {
    fn atexit(callback: extern "C" fn()) -> std::ffi::c_int;
}

extern "C" fn stop_poppler() {
    std::mem::forget(POPPLER_IN_USE.write());
}

/// Registered after Poppler has set up its static data, so it runs before that is torn down.
fn stop_poppler_on_exit() {
    static REGISTER: Once = Once::new();
    // SAFETY: `stop_poppler` is a plain function that never unwinds.
    REGISTER.call_once(|| unsafe {
        atexit(stop_poppler);
    });
}

/// Runs `draw`, which must draw a page or lay out its text, alone until the first one is done.
///
/// The first one sets up color profiles that Poppler shares between all
/// documents, without a lock: two at once free the same profile twice.
fn draw_after_setup<T>(draw: impl FnOnce() -> T) -> T {
    static SET_UP: Mutex<bool> = Mutex::new(false);
    let mut set_up = SET_UP.lock().unwrap_or_else(PoisonError::into_inner);
    if *set_up {
        drop(set_up);
        return draw();
    }
    let drawn = draw();
    *set_up = true;
    drawn
}

enum Request {
    Render {
        index: usize,
        max_side: u32,
        reply: mpsc::Sender<Result<PageImage, PdfError>>,
    },
    Select {
        index: usize,
        from: PagePoint,
        to: PagePoint,
        reply: mpsc::Sender<Option<TextSelection>>,
    },
}

struct Opened {
    page_count: usize,
    toc: Vec<TocEntry>,
}

#[derive(Debug)]
pub(crate) struct Document {
    requests: mpsc::Sender<Request>,
    page_count: usize,
    toc: Vec<TocEntry>,
}

impl Document {
    pub(crate) fn open(path: &Path) -> Result<Self, PdfError> {
        let (requests, inbox) = mpsc::channel::<Request>();
        let (opened, on_opened) = mpsc::channel();
        let path = path.to_owned();
        stop_poppler_on_exit();
        thread::Builder::new()
            .name("pdf-render".to_owned())
            .spawn(move || {
                let in_use = POPPLER_IN_USE.read();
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
                drop(in_use);
                if opened.send(Ok(info)).is_err() {
                    return;
                }
                // Ends when the last handle to the document is dropped.
                for request in inbox {
                    let _in_use = POPPLER_IN_USE.read();
                    match request {
                        Request::Render {
                            index,
                            max_side,
                            reply,
                        } => {
                            let _ = reply.send(render(&document, index, max_side));
                        }
                        Request::Select {
                            index,
                            from,
                            to,
                            reply,
                        } => {
                            let _ = reply.send(select(&document, index, from, to));
                        }
                    }
                }
                let _in_use = POPPLER_IN_USE.read();
                drop(document);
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
        let request = Request::Render {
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

    fn select_text(&self, index: usize, from: PagePoint, to: PagePoint) -> Option<TextSelection> {
        let (reply, on_reply) = mpsc::channel();
        let request = Request::Select {
            index,
            from,
            to,
            reply,
        };
        self.requests.send(request).ok()?;
        on_reply.recv().ok()?
    }
}

fn select(
    document: &poppler::Document,
    index: usize,
    from: PagePoint,
    to: PagePoint,
) -> Option<TextSelection> {
    let page = document.page(i32::try_from(index).ok()?)?;
    let (width, height) = page.size();
    if !(width > 0.0 && height > 0.0) {
        return None;
    }
    let mut between = poppler::Rectangle::new();
    between.set_x1(f64::from(from.x) * width);
    between.set_y1(f64::from(from.y) * height);
    between.set_x2(f64::from(to.x) * width);
    between.set_y2(f64::from(to.y) * height);
    let style = poppler::SelectionStyle::Glyph;
    let text = draw_after_setup(|| page.selected_text(style, &mut between))?;
    if text.is_empty() {
        return None;
    }
    let region = page.selected_region(AREA_SCALE, style, &mut between)?;
    let fraction = |units: i32, side: f64| (f64::from(units) / AREA_SCALE / side) as f32;
    let areas = (0..region.num_rectangles()).map(|position| {
        let area = region.rectangle(position);
        PageArea {
            left: fraction(area.x(), width),
            top: fraction(area.y(), height),
            right: fraction(area.x() + area.width(), width),
            bottom: fraction(area.y() + area.height(), height),
        }
    });
    Some(TextSelection {
        text: text.to_string(),
        areas: areas.collect(),
    })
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
        draw_after_setup(|| page.render(&context));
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
