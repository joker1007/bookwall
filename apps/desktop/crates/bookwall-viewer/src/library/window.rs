use relm4::adw::prelude::*;
use relm4::{ComponentParts, ComponentSender, SimpleComponent, adw, gtk};

#[derive(Debug)]
pub struct LibraryWindow;

impl SimpleComponent for LibraryWindow {
    type Init = ();
    type Input = ();
    type Output = ();
    type Root = adw::ApplicationWindow;
    type Widgets = ();

    fn init_root() -> Self::Root {
        adw::ApplicationWindow::builder()
            .title("Bookwall")
            .default_width(1100)
            .default_height(720)
            .build()
    }

    fn init(
        (): Self::Init,
        window: Self::Root,
        _sender: ComponentSender<Self>,
    ) -> ComponentParts<Self> {
        let open_file = gtk::Button::builder()
            .label("ファイルを開く")
            .action_name("app.open-file")
            .css_classes(["pill", "suggested-action"])
            .build();
        let open_folder = gtk::Button::builder()
            .label("フォルダを開く")
            .action_name("app.open-folder")
            .css_classes(["pill"])
            .build();
        let buttons = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .halign(gtk::Align::Center)
            .build();
        buttons.append(&open_file);
        buttons.append(&open_folder);

        let placeholder = adw::StatusPage::builder()
            .icon_name("library-symbolic")
            .title("Bookwall")
            .description("ローカルのファイルやフォルダを開いて読み始められます")
            .child(&buttons)
            .build();

        let view = adw::ToolbarView::new();
        view.add_top_bar(&adw::HeaderBar::new());
        view.set_content(Some(&placeholder));
        window.set_content(Some(&view));

        ComponentParts {
            model: Self,
            widgets: (),
        }
    }
}
