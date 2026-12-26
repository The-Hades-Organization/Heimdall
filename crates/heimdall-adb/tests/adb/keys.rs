use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use heimdall_adb::{KeyError, KeyStore};

use crate::phone::new_folder;

const PAIRED: &str = "adb-key.pem";

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_key_counts_as_paired_only_after_the_phone_takes_it() {
    let folder = new_folder("paired");
    let store = KeyStore::new(folder.clone());
    assert!(store.paired().unwrap().is_none());

    store.for_pairing().unwrap();
    assert!(store.paired().unwrap().is_none());

    // A second attempt offers the same key, and accepting it twice changes nothing.
    let key = store.for_pairing().unwrap();
    store.confirm(&key).unwrap();
    let stored = fs::read(folder.join(PAIRED)).unwrap();
    assert!(store.paired().unwrap().is_some());
    store.confirm(&store.for_pairing().unwrap()).unwrap();
    assert_eq!(fs::read(folder.join(PAIRED)).unwrap(), stored);

    assert_eq!(mode(&folder), 0o700);
    assert_eq!(mode(&folder.join(PAIRED)), 0o600);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
}

#[test]
fn a_damaged_key_is_an_error_until_a_new_pairing_works() {
    let folder = new_folder("damaged");
    fs::create_dir_all(&folder).unwrap();
    let store = KeyStore::new(folder.clone());
    for content in [&b""[..], b"not a key", b"\xff"] {
        fs::write(folder.join(PAIRED), content).unwrap();
        assert!(matches!(store.paired(), Err(KeyError::Damaged(_))));
        assert_eq!(fs::read(folder.join(PAIRED)).unwrap(), content);
    }

    let key = store.for_pairing().unwrap();
    assert!(matches!(store.paired(), Err(KeyError::Damaged(_))));
    store.confirm(&key).unwrap();
    assert!(store.paired().unwrap().is_some());
}

#[test]
fn a_key_that_cannot_be_opened_is_not_replaced() {
    let folder = new_folder("unreadable");
    fs::create_dir_all(folder.join(PAIRED)).unwrap();
    let store = KeyStore::new(folder);
    assert!(matches!(store.paired(), Err(KeyError::Storage(_))));
    assert!(matches!(store.for_pairing(), Err(KeyError::Storage(_))));
}
