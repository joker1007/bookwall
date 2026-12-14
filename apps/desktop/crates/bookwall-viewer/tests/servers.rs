//! Registering OPDS servers in the library window.

mod robot;

use bookwall_core::server::{Auth, CertificatePolicy};
use bookwall_test_support::{Response, TestServer};
use bookwall_viewer::library::{AuthChoice, Connection, LibraryInput, ServerForm};
use robot::AppRobot;
use tempfile::TempDir;

const ROOT_FEED: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <title>Home Library</title><id>urn:bookwall:root</id>
  <entry><title>Recent</title><id>urn:bookwall:nav:recent</id><link rel="subsection" href="/opds/recent"/></entry>
</feed>"#;

/// `reader:secret` in Base64.
const BASIC_READER: &str = "Basic cmVhZGVyOnNlY3JldA==";

fn basic_form(url: &str, password: &str) -> ServerForm {
    ServerForm {
        name: "Home".to_owned(),
        url: url.to_owned(),
        auth: AuthChoice::Basic,
        username: "reader".to_owned(),
        secret: Some(password.to_owned()),
        certificates: CertificatePolicy::Verify,
        auto_connect: false,
    }
}

/// A server that serves its root feed to `reader` with the password `secret`.
fn guarded_server() -> TestServer {
    TestServer::http(|request| {
        if request.header("authorization") == Some(BASIC_READER) {
            Response::feed(ROOT_FEED)
        } else {
            Response::status(401)
        }
    })
}

#[test]
fn a_server_is_added_and_kept_across_runs() {
    let home = TempDir::new().expect("tempdir");
    let database = home.path().join("bookwall.db");
    AppRobot::run_with_database(&database, {
        let cwd = home.path().to_owned();
        move |app| {
            app.launch(&cwd, &[]);
            let library = app.library();
            assert_eq!(library.servers(), []);

            library
                .send(LibraryInput::AddServer)
                .assert_editor_open(true)
                .save(basic_form(" https://books.example/opds ", "secret"))
                .assert_editor_open(false);
            let server = library.server();
            assert_eq!(server.profile.name(), "Home");
            assert_eq!(
                server.profile.base_url().as_str(),
                "https://books.example/opds"
            );
            assert_eq!(
                server.profile.auth(),
                &Auth::Basic {
                    username: "reader".to_owned()
                }
            );
            app.await_secret(server.id, Some("secret"));
            assert_eq!(library.notices(), [] as [String; 0]);
        }
    });
    AppRobot::run_with_database(&database, move |app| {
        app.launch(home.path(), &[]);
        assert_eq!(app.library().server().profile.name(), "Home");
    });
}

#[test]
fn a_form_that_is_not_valid_stays_open_with_the_reason() {
    AppRobot::run(|app| {
        let cwd = TempDir::new().expect("tempdir");
        app.launch(cwd.path(), &[]);
        let library = app.library();
        library.send(LibraryInput::AddServer);

        let mut form = basic_form("books.example/opds", "secret");
        library
            .save(form.clone())
            .assert_editor_error("URL の形式が正しくありません");
        form.url = "https://books.example/opds".to_owned();
        form.username = " ".to_owned();
        library
            .save(form.clone())
            .assert_editor_error("ユーザー名を入力してください");
        form.name.clear();
        library
            .save(form)
            .assert_editor_error("名前を入力してください");
        assert_eq!(library.servers(), []);

        let dialog = library.editor_dialog();
        library
            .send(LibraryInput::CloseEditor(dialog - 1))
            .assert_editor_open(true)
            .send(LibraryInput::CloseEditor(dialog))
            .assert_editor_open(false);
    });
}

#[test]
fn the_connection_test_tells_whether_the_server_answers() {
    AppRobot::run(|app| {
        let cwd = TempDir::new().expect("tempdir");
        let server = guarded_server();
        app.launch(cwd.path(), &[]);
        let library = app.library();
        library.send(LibraryInput::AddServer);

        assert_eq!(
            library.test_connection(basic_form(&server.url("/opds"), "secret")),
            Connection::Reachable {
                title: "Home Library".to_owned()
            }
        );
        let Connection::Failed(reason) =
            library.test_connection(basic_form(&server.url("/opds"), "wrong"))
        else {
            panic!("a wrong password is refused");
        };
        assert!(reason.contains("認証に失敗"), "{reason}");
        assert_eq!(
            library.test_connection(basic_form("nonsense", "secret")),
            Connection::Failed("URL の形式が正しくありません".to_owned())
        );
        library.assert_editor_open(true);
        assert_eq!(library.servers(), [], "testing does not save");
    });
}

#[test]
fn editing_keeps_the_secret_unless_a_new_one_is_entered() {
    AppRobot::run(|app| {
        let cwd = TempDir::new().expect("tempdir");
        let server = guarded_server();
        app.launch(cwd.path(), &[]);
        let library = app.library();
        library
            .send(LibraryInput::AddServer)
            .save(basic_form(&server.url("/opds"), "secret"));
        let id = library.server().id;
        app.await_secret(id, Some("secret"));

        // The stored password is used when the form leaves it out.
        let mut form = ServerForm::of(&library.server());
        assert_eq!(form.secret, None);
        library.send(LibraryInput::EditServer(id));
        assert_eq!(
            library.test_connection(form.clone()),
            Connection::Reachable {
                title: "Home Library".to_owned()
            }
        );
        form.name = "Renamed".to_owned();
        library.save(form.clone()).assert_editor_open(false);
        assert_eq!(library.server().profile.name(), "Renamed");
        assert_eq!(library.server().id, id);
        app.await_secret(id, Some("secret"));

        form.secret = Some("changed".to_owned());
        library
            .send(LibraryInput::EditServer(id))
            .save(form.clone());
        app.await_secret(id, Some("changed"));

        // A server without authentication keeps no secret.
        form.auth = AuthChoice::None;
        form.secret = None;
        library.send(LibraryInput::EditServer(id)).save(form);
        app.await_secret(id, None);
        assert_eq!(library.server().profile.auth(), &Auth::None);
    });
}

#[test]
fn deleting_a_server_forgets_its_secret() {
    AppRobot::run(|app| {
        let cwd = TempDir::new().expect("tempdir");
        app.launch(cwd.path(), &[]);
        let library = app.library();
        library
            .send(LibraryInput::AddServer)
            .save(basic_form("https://books.example/opds", "secret"));
        let id = library.server().id;
        app.await_secret(id, Some("secret"));

        library.send(LibraryInput::DeleteServer(id));
        assert_eq!(library.servers(), []);
        app.await_secret(id, None);
    });
}

#[test]
fn a_server_chosen_to_connect_to_opens_when_the_library_starts() {
    let home = TempDir::new().expect("tempdir");
    let database = home.path().join("bookwall.db");
    let server = TestServer::http(|_| Response::feed(ROOT_FEED));
    let url = server.url("/opds");
    AppRobot::run_with_database(&database, {
        let cwd = home.path().to_owned();
        move |app| {
            app.launch(&cwd, &[]);
            let library = app.library();
            library.send(LibraryInput::AddServer).save(ServerForm {
                name: "Home".to_owned(),
                url,
                auto_connect: true,
                ..ServerForm::default()
            });
            assert_eq!(library.auto_connect(), Some(library.server().id));
            assert_eq!(library.feed_titles(), [] as [String; 0]);
        }
    });
    AppRobot::run_with_database(&database, {
        let cwd = home.path().to_owned();
        move |app| {
            app.launch(&cwd, &[]);
            let library = app.library();
            library.await_feed();
            assert_eq!(library.feed_titles(), ["Home"]);

            let server = library.server();
            library
                .send(LibraryInput::EditServer(server.id))
                .save(ServerForm::of(&server));
            assert_eq!(library.auto_connect(), None);
        }
    });
    AppRobot::run_with_database(&database, move |app| {
        app.launch(home.path(), &[]);
        assert_eq!(app.library().feed_titles(), [] as [String; 0]);
    });
}
