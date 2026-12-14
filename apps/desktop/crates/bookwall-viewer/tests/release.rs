//! Closed windows, feeds and dialogs let go of every widget they had:
//! a handler that holds its own widget, or an ancestor of it, keeps the
//! whole tree, with its textures, alive.

mod fixtures;
mod robot;

use std::fs;

use bookwall_core::epub::{EpubEvent, EpubTocEntry};
use bookwall_core::server::CertificatePolicy;
use bookwall_viewer::library::{AuthChoice, LibraryInput, ServerForm};
use bookwall_viewer::reader::ReaderInput;
use robot::{AppRobot, ReaderRobot, await_released};
use tempfile::TempDir;

/// Opens `book` in `dir`, uses it and shows its panels, closes it and
/// waits for its window to let go of its widgets.
fn read_and_close(dir: TempDir, book: &'static str, use_it: fn(&ReaderRobot)) {
    AppRobot::run(move |app| {
        app.launch(dir.path(), &[book]);
        let reader = app.reader(0);
        use_it(&reader);
        for action in ["show-thumbnails", "show-toc", "show-settings"] {
            reader.activate(action);
        }
        let tree = reader.close_for_good();
        app.assert_reader_count(0);
        await_released(&tree);
    });
}

#[test]
fn a_closed_comic_lets_go_of_its_widgets() {
    let dir = TempDir::new().expect("tempdir");
    fixtures::write_cbz(&dir.path().join("comic.cbz"), 6);
    read_and_close(dir, "comic.cbz", |reader| {
        reader.resize(400, 600).go_to(3).await_drawn_pages(&[3]);
    });
}

#[test]
fn a_closed_pdf_lets_go_of_its_widgets() {
    let dir = TempDir::new().expect("tempdir");
    fixtures::write_pdf(&dir.path().join("book.pdf"), 4);
    read_and_close(dir, "book.pdf", |reader| {
        reader.resize(400, 600).go_to(2).await_drawn_pages(&[2]);
    });
}

#[test]
fn a_closed_epub_lets_go_of_its_widgets() {
    let dir = TempDir::new().expect("tempdir");
    fs::write(dir.path().join("novel.epub"), b"").expect("fixture is writable");
    read_and_close(dir, "novel.epub", |reader| {
        let toc = vec![EpubTocEntry {
            title: "第一章".to_owned(),
            href: Some("ch1.xhtml".to_owned()),
            depth: 0,
        }];
        reader
            .send(ReaderInput::Epub(EpubEvent::Ready))
            .send(ReaderInput::Epub(EpubEvent::BookOpened { toc, rtl: false }));
    });
}

#[test]
fn a_closed_server_editor_lets_go_of_its_widgets() {
    AppRobot::run(|app| {
        let cwd = TempDir::new().expect("tempdir");
        app.launch(cwd.path(), &[]);
        let library = app.library();
        library.send(LibraryInput::AddServer);
        let tree = library.close_dialog();
        library.assert_editor_open(false);
        await_released(&tree);

        library.send(LibraryInput::AddServer).save(ServerForm {
            name: "Home".to_owned(),
            url: "https://books.example/opds".to_owned(),
            auth: AuthChoice::Basic,
            username: "reader".to_owned(),
            secret: Some("secret".to_owned()),
            certificates: CertificatePolicy::Verify,
            auto_connect: false,
        });
        app.await_secret(library.server().id, Some("secret"));
        library.send(LibraryInput::EditServer(library.server().id));
        let tree = library.close_dialog();
        library.assert_editor_open(false);
        await_released(&tree);
    });
}
