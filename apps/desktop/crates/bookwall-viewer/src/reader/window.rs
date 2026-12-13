use std::num::NonZeroU32;

use bookwall_core::local::{LocalKind, LocalTarget};
use relm4::adw::prelude::*;
use relm4::gtk::gio;
use relm4::{ComponentParts, ComponentSender, SimpleComponent, adw};

/// What a reader window is opened with.
#[derive(Debug, Clone)]
pub struct ReaderInit {
    pub target: LocalTarget,
    /// Page to start on, counted from 1; the saved position when absent.
    pub start_page: Option<NonZeroU32>,
    pub fullscreen: bool,
}

#[derive(Debug)]
pub struct ReaderWindow {
    target: LocalTarget,
    start_page: Option<NonZeroU32>,
    fullscreen: bool,
}

#[derive(Debug)]
pub enum ReaderInput {
    ToggleFullscreen,
    /// The window manager changed the fullscreen state.
    FullscreenChanged(bool),
}

#[derive(Debug)]
pub struct ReaderWidgets {
    window: adw::ApplicationWindow,
}

impl ReaderWindow {
    #[must_use]
    pub fn target(&self) -> &LocalTarget {
        &self.target
    }

    #[must_use]
    pub fn start_page(&self) -> Option<NonZeroU32> {
        self.start_page
    }

    #[must_use]
    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen
    }
}

impl SimpleComponent for ReaderWindow {
    type Init = ReaderInit;
    type Input = ReaderInput;
    type Output = ();
    type Root = adw::ApplicationWindow;
    type Widgets = ReaderWidgets;

    fn init_root() -> Self::Root {
        adw::ApplicationWindow::builder()
            .default_width(1000)
            .default_height(800)
            .build()
    }

    fn init(
        init: Self::Init,
        window: Self::Root,
        sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let model = Self {
            target: init.target,
            start_page: init.start_page,
            fullscreen: init.fullscreen,
        };

        let title = model
            .target
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        window.set_title(Some(&title));

        let placeholder = adw::StatusPage::builder()
            .title(&title)
            .description(kind_label(model.target.kind))
            .build();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&placeholder));
        window.set_content(Some(&view));

        let toggle_fullscreen = gio::ActionEntry::builder("toggle-fullscreen")
            .activate({
                let sender = sender.clone();
                move |_: &adw::ApplicationWindow, _, _| sender.input(ReaderInput::ToggleFullscreen)
            })
            .build();
        window.add_action_entries([toggle_fullscreen]);
        window.connect_fullscreened_notify(move |window| {
            sender.input(ReaderInput::FullscreenChanged(window.is_fullscreen()));
        });
        window.set_fullscreened(model.fullscreen);

        ComponentParts {
            model,
            widgets: ReaderWidgets { window },
        }
    }

    fn update(&mut self, input: Self::Input, _sender: ComponentSender<Self>) {
        match input {
            ReaderInput::ToggleFullscreen => self.fullscreen = !self.fullscreen,
            ReaderInput::FullscreenChanged(fullscreen) => self.fullscreen = fullscreen,
        }
    }

    fn update_view(&self, widgets: &mut Self::Widgets, _sender: ComponentSender<Self>) {
        if widgets.window.is_fullscreen() != self.fullscreen {
            widgets.window.set_fullscreened(self.fullscreen);
        }
    }
}

fn kind_label(kind: LocalKind) -> &'static str {
    match kind {
        LocalKind::ImageDir => "画像フォルダ",
        LocalKind::ImageArchive => "画像アーカイブ",
        LocalKind::Pdf => "PDF",
        LocalKind::Epub => "EPUB",
    }
}
