//! Saves made ready ahead of time, and what must never be sent in their place.

use std::fs;
use std::path::{Path, PathBuf};

use heimdall_types::Direction;

use super::cuts::ENDLESS;
use super::packing::{played_pair, source, sync_over};
use super::phone::{Handset, WORLD, fingerprint};
use super::{noise, pair, synced_pair};
use crate::{Phone, Ready, parcel_folder};

/// What the background job does, on this phone.
pub async fn prepare(phone: &Handset) {
    let inner = &phone.link.inner;
    let parcel = inner.phone.stage(WORLD, None).await.unwrap().unwrap();
    let folder = parcel_folder(&inner.folders.outbox, &parcel.id).unwrap();
    let ready = ready(phone);
    ready.keep(&folder, WORLD, &parcel.fingerprint).unwrap();
    assert!(ready.holds(WORLD, &parcel.fingerprint));
    crate::parcel::clear(&inner.folders.outbox);
    phone.with(|android| android.parcels = 0);
}

fn ready(phone: &Handset) -> Ready {
    Ready::new(phone.root.join("ready"))
}

fn copies(phone: &Handset) -> u64 {
    phone.with(|android| android.parcels)
}

/// The only save kept.
fn kept(phone: &Handset) -> PathBuf {
    let entries: Vec<_> = fs::read_dir(phone.root.join("ready")).unwrap().collect();
    let [Ok(entry)] = &entries[..] else {
        panic!("{entries:?}");
    };
    entry.path()
}

#[tokio::test]
async fn a_save_made_ready_goes_without_another_copy() {
    for direction in [Direction::Send, Direction::Receive] {
        let (ana, bia, new) = played_pair(direction).await;
        for phone in [&ana, &bia] {
            prepare(phone).await;
        }
        let (used, failure) = sync_over(&ana, &bia, ENDLESS).await;
        assert_eq!(failure, None);
        // Still only what changed.
        assert!(used < 100_000, "{used} bytes");
        for phone in [&ana, &bia] {
            assert!(phone.save(WORLD).unwrap() == new);
            assert_eq!(copies(phone), 0);
            assert!(phone.has_no_parcels());
        }
        let sender = source(direction, &ana, &bia);
        assert!(ready(sender).holds(WORLD, &fingerprint(&new)));
    }
}

/// The catalog was read just before the game saved again.
#[tokio::test]
async fn a_save_that_changed_since_the_catalog_is_not_sent_as_it_was() {
    let (ana, _bia) = synced_pair().await;
    ana.play(WORLD, "two");
    prepare(&ana).await;
    ana.play(WORLD, "three");
    let inner = &ana.link.inner;
    let refused = inner.prepare(WORLD, &fingerprint("two")).await;
    assert_eq!(refused.err().as_deref(), Some(crate::messages::CHANGED));
    assert!(!ready(&ana).holds(WORLD, &fingerprint("two")));
    assert!(inner.prepare(WORLD, &fingerprint("three")).await.is_ok());
}

#[tokio::test]
async fn an_older_version_made_ready_is_never_sent() {
    let (ana, bia) = synced_pair().await;
    prepare(&ana).await;
    ana.play(WORLD, "two");
    assert_eq!(sync_over(&ana, &bia, ENDLESS).await.1, None);
    assert_eq!(bia.save(WORLD).as_deref(), Some("two"));
    assert_eq!(copies(&ana), 1);
}

#[tokio::test]
async fn a_phone_that_refuses_a_copy_refuses_the_one_made_ready() {
    let (ana, bia) = synced_pair().await;
    ana.play(WORLD, "two");
    prepare(&ana).await;
    ana.with(|android| android.stage_error = Some("the game is open".into()));
    let (_, failure) = sync_over(&ana, &bia, ENDLESS).await;
    assert!(failure.unwrap().contains("the game is open"));
    assert_eq!(bia.save(WORLD).as_deref(), Some("one"));
    // Nothing wrong with it: it goes once the game closes.
    ana.with(|android| android.stage_error = None);
    assert_eq!(sync_over(&ana, &bia, ENDLESS).await.1, None);
    assert_eq!(copies(&ana), 0);
}

/// Killed midway, a disk that lost something, or another version of the app.
#[tokio::test]
async fn whatever_is_not_as_it_was_kept_is_not_used() {
    let damage: [fn(&Path); 6] = [
        |folder| fs::remove_file(folder.join("note.json")).unwrap(),
        |folder| fs::write(folder.join("note.json"), "{").unwrap(),
        |folder| {
            let note = fs::read_to_string(folder.join("note.json")).unwrap();
            let version = format!(r#""version":"{}""#, env!("CARGO_PKG_VERSION"));
            assert!(note.contains(&version));
            let old = note.replace(&version, r#""version":"0.0.1""#);
            fs::write(folder.join("note.json"), old).unwrap();
        },
        |folder| each(folder, false, |path| fs::write(path, "").unwrap()),
        |folder| each(folder, true, |path| fs::remove_file(path).unwrap()),
        |folder| {
            each(folder, true, |path| {
                let mut content = fs::read(path).unwrap();
                content[0] ^= 1;
                fs::write(path, content).unwrap();
            });
        },
    ];
    for (number, damage) in damage.into_iter().enumerate() {
        let (ana, bia) = pair().await;
        let world = String::from_utf8(noise(3, 50_000)).unwrap();
        ana.play(WORLD, &world);
        prepare(&ana).await;
        damage(&kept(&ana));
        assert_eq!(sync_over(&ana, &bia, ENDLESS).await.1, None, "{number}");
        assert!(bia.save(WORLD).unwrap() == world, "{number}");
        assert_eq!(copies(&ana), 1, "{number}");
        assert!(!ready(&ana).holds(WORLD, &fingerprint(&world)), "{number}");
    }
}

fn each(folder: &Path, is_packed: bool, change: impl Fn(&Path)) {
    let mut changed = 0;
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if name != "note.json" && name.ends_with(".packed") == is_packed {
            change(&path);
            changed += 1;
        }
    }
    assert!(changed > 0);
}

#[tokio::test]
async fn only_the_wanted_saves_stay_and_nothing_cut_short() {
    let (ana, _bia) = synced_pair().await;
    prepare(&ana).await;
    let ready = ready(&ana);
    for leftover in [".draft", "of-another-time"] {
        fs::create_dir(ana.root.join("ready").join(leftover)).unwrap();
    }
    ready.retain(|id| id == WORLD).unwrap();
    kept(&ana);
    assert!(ready.holds(WORLD, &fingerprint("one")));

    // A newer one takes the place of the one before, even over what a death left.
    fs::create_dir(ana.root.join("ready/.draft")).unwrap();
    ana.play(WORLD, "two");
    prepare(&ana).await;
    kept(&ana);
    assert!(!ready.holds(WORLD, &fingerprint("one")));

    ready.retain(|_| false).unwrap();
    assert!(!ready.holds(WORLD, &fingerprint("two")));
    Ready::new(ana.root.join("nowhere"))
        .retain(|_| false)
        .unwrap();
}
