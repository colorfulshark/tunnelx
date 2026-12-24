//! Exercise the same desktop credential backend as the installed daemon.
#![cfg(feature = "desktop-keyring")]

use std::time::{SystemTime, UNIX_EPOCH};
use tunnelx_secret::{Error, Store};

#[test]
#[ignore = "requires an unlocked, disposable native keychain"]
fn native_credential_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let reference = format!("release-test-{}-{nonce}", std::process::id());
    let store = Store::desktop();
    let entry = keyring::Entry::new("dev.tunnelx.desktop", &reference)?;
    assert!(matches!(entry.get_password(), Err(keyring::Error::NoEntry)));
    assert!(matches!(store.get(&reference), Err(Error::Missing)));

    // Delete the test entry before asserting so even a read failure leaves no fixture.
    let marker = format!("test-{nonce}");
    entry.set_password(&marker)?;
    let read = store.get(&reference);
    entry.delete_credential()?;
    assert!(read.is_ok_and(|value| *value == marker));
    assert!(matches!(store.get(&reference), Err(Error::Missing)));
    Ok(())
}
