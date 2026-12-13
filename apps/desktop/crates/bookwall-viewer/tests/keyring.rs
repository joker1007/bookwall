//! The desktop keyring. These tests need an unlocked Secret Service on the
//! session bus, so they run only when asked for with `--ignored`.
#![cfg(feature = "keyring")]

use bookwall_core::server::ServerId;
use bookwall_viewer::secrets::platform_secrets;

#[test]
#[ignore = "needs an unlocked Secret Service on the session bus"]
fn secrets_are_kept_per_installation_and_server() {
    let (one, two) = (ServerId::new(1), ServerId::new(2));
    let first = platform_secrets("test-installation-a");
    first.set_secret(one, "initial").expect("stored");
    first.set_secret(two, "second").expect("stored");
    first.set_secret(one, "p\u{e4}ssword").expect("replaced");

    // A new store has nothing remembered: it reads the keyring.
    let reopened = platform_secrets("test-installation-a");
    assert_eq!(
        reopened.secret(one).expect("read").as_deref(),
        Some("p\u{e4}ssword")
    );
    assert_eq!(
        reopened.secret(two).expect("read").as_deref(),
        Some("second")
    );
    let other = platform_secrets("test-installation-b");
    assert_eq!(other.secret(one).expect("read"), None);

    reopened.delete_secret(one).expect("deleted");
    reopened.delete_secret(two).expect("deleted");
    let emptied = platform_secrets("test-installation-a");
    assert_eq!(emptied.secret(one).expect("read"), None);
    assert_eq!(emptied.secret(two).expect("read"), None);
}
