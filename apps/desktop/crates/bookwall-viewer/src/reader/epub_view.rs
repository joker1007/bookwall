//! The WebKit view that runs foliate-js, behind the core's `EpubHost`.
//!
//! The reader page and the book are served on the `bookwall` URI scheme, on
//! one origin, so foliate's module imports resolve and the glue may fetch the
//! book. The glue reaches the application through a script message handler.

use std::fs;
use std::path::{Path, PathBuf};

use bookwall_core::epub::{EpubCommand, EpubEvent, EpubHost, EpubTheme};
use include_dir::{Dir, include_dir};
use relm4::gtk::{gdk, gio, glib};
use webkit6::prelude::*;

/// The reader shared with the Android app.
static FOLIATE: Dir<'static> = include_dir!("$CARGO_MANIFEST_DIR/../../../shared/foliate");

const SCHEME: &str = "bookwall";
const READER_URL: &str = "bookwall://reader/foliate/reader.html";
const ASSET_PREFIX: &str = "/foliate/";
const BOOK_PATH: &str = "/book/book.epub";
const BRIDGE: &str = "bookwall";
/// Gives the glue the bridge it calls, with the methods of Android's
/// `AndroidBridge`: each call is posted as `{name, args}`.
const BRIDGE_SCRIPT: &str = "window.BookwallBridge = new Proxy({}, {
  get: (_target, name) => (...args) =>
    window.webkit.messageHandlers.bookwall.postMessage(
      JSON.stringify({ name: String(name), args })),
});
window.bookwallTextSelection = true;";
/// Set to see the page's console messages on the terminal.
const CONSOLE_ENV: &str = "BOOKWALL_WEB_CONSOLE";

#[derive(Debug)]
pub(super) struct EpubView {
    web_view: webkit6::WebView,
}

impl EpubView {
    /// A view that reads the EPUB at `book` and reports what the glue says.
    pub(super) fn new(
        book: PathBuf,
        theme: EpubTheme,
        on_event: impl Fn(EpubEvent) + 'static,
    ) -> Self {
        let context = webkit6::WebContext::new();
        context.register_uri_scheme(SCHEME, move |request| serve(request, &book));
        if let Some(security) = context.security_manager() {
            security.register_uri_scheme_as_secure(SCHEME);
            security.register_uri_scheme_as_cors_enabled(SCHEME);
        }

        let content = webkit6::UserContentManager::new();
        content.add_script(&webkit6::UserScript::new(
            BRIDGE_SCRIPT,
            webkit6::UserContentInjectedFrames::TopFrame,
            webkit6::UserScriptInjectionTime::Start,
            &[],
            &[],
        ));
        content.register_script_message_handler(BRIDGE, None);
        content.connect_script_message_received(Some(BRIDGE), move |_, message| {
            let message = message.to_str();
            match EpubEvent::parse(&message) {
                Ok(event) => on_event(event),
                Err(error) => tracing::warn!(%error, "ignoring a message from the EPUB reader"),
            }
        });

        let settings = webkit6::Settings::new();
        settings.set_enable_back_forward_navigation_gestures(false);
        settings.set_javascript_can_open_windows_automatically(false);
        settings
            .set_enable_write_console_messages_to_stdout(std::env::var_os(CONSOLE_ENV).is_some());

        let web_view = webkit6::WebView::builder()
            .web_context(&context)
            .user_content_manager(&content)
            .settings(&settings)
            // Keys stay with the window, where the shortcuts are.
            .focusable(false)
            .hexpand(true)
            .vexpand(true)
            .build();
        web_view.connect_context_menu(|_, _, _| true);
        web_view.connect_decide_policy(|_, decision, kind| {
            if kind == webkit6::PolicyDecisionType::Response || stays_inside(decision) {
                return false;
            }
            // Books must not lead the reader's page away, to the web or elsewhere.
            decision.ignore();
            true
        });
        web_view.connect_web_process_terminated(|_, reason| {
            tracing::error!(?reason, "the EPUB reader's web process stopped");
        });

        let view = Self { web_view };
        view.set_theme(theme);
        view.web_view.load_uri(READER_URL);
        view
    }

    /// Puts the text selected in the book on the clipboard.
    pub(super) fn copy_selection(&self) {
        let clipboard = self.web_view.clipboard();
        self.web_view.evaluate_javascript(
            "window.foliateGlue.selectedText()",
            None,
            None,
            gio::Cancellable::NONE,
            move |selected| match selected {
                Ok(text) if !text.to_str().is_empty() => clipboard.set_text(&text.to_str()),
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "cannot read the selected text"),
            },
        );
    }

    pub(super) fn widget(&self) -> &webkit6::WebView {
        &self.web_view
    }

    /// Paints the view in the theme's page color where the page has not drawn yet.
    pub(super) fn set_theme(&self, theme: EpubTheme) {
        let (red, green, blue) = theme.background();
        let channel = |value: u8| f32::from(value) / 255.0;
        let color = gdk::RGBA::new(channel(red), channel(green), channel(blue), 1.0);
        self.web_view.set_background_color(&color);
    }
}

impl EpubHost for EpubView {
    fn send(&self, command: &EpubCommand) {
        // The glue's calls return promises, which cannot be passed back; nothing
        // is read from the result anyway.
        let script = format!("void {}", command.to_script());
        self.web_view
            .evaluate_javascript(&script, None, None, gio::Cancellable::NONE, |result| {
                if let Err(error) = result {
                    tracing::warn!(%error, "an EPUB reader command failed");
                }
            });
    }
}

/// Whether a navigation stays within the reader: its own pages, or the
/// documents foliate builds for the book's sections.
fn stays_inside(decision: &webkit6::PolicyDecision) -> bool {
    let uri = decision
        .downcast_ref::<webkit6::NavigationPolicyDecision>()
        .and_then(webkit6::NavigationPolicyDecision::navigation_action)
        .and_then(|action| action.request())
        .and_then(|request| request.uri());
    uri.is_some_and(|uri| {
        ["bookwall://", "blob:", "about:"]
            .iter()
            .any(|prefix| uri.starts_with(prefix))
    })
}

fn serve(request: &webkit6::URISchemeRequest, book: &Path) {
    let path = request.path().unwrap_or_default();
    let response = if path == BOOK_PATH {
        book_response(book)
    } else {
        asset_response(&path)
    };
    match response {
        Ok((stream, length, content_type)) => {
            request.finish(&stream, length, Some(content_type));
        }
        Err(mut error) => {
            tracing::warn!(%path, %error, "cannot serve a request of the EPUB reader");
            request.finish_error(&mut error);
        }
    }
}

type Response = (gio::InputStream, i64, &'static str);

fn book_response(book: &Path) -> Result<Response, glib::Error> {
    let io_error = |error: std::io::Error| {
        glib::Error::new(
            gio::IOErrorEnum::Failed,
            &format!("{}: {error}", book.display()),
        )
    };
    let length = fs::metadata(book).map_err(io_error)?.len();
    let stream = gio::File::for_path(book).read(gio::Cancellable::NONE)?;
    let length = i64::try_from(length).unwrap_or(-1);
    Ok((stream.upcast(), length, "application/epub+zip"))
}

fn asset_response(path: &str) -> Result<Response, glib::Error> {
    let asset = path
        .strip_prefix(ASSET_PREFIX)
        .and_then(|name| FOLIATE.get_file(name))
        .ok_or_else(|| glib::Error::new(gio::IOErrorEnum::NotFound, "no such file"))?;
    let contents = asset.contents();
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_static(contents));
    let length = i64::try_from(contents.len()).unwrap_or(-1);
    Ok((stream.upcast(), length, content_type(path)))
}

/// Module scripts are only run when served as JavaScript.
fn content_type(path: &str) -> &'static str {
    match Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
    {
        Some("html") => "text/html",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}
