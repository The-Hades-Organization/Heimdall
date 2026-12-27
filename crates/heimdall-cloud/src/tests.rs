mod clean;

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use heimdall_types::{Details, Game, Peer, Save, SaveKind, Warning};

use crate::format::{self, Kind, Manifest, Name, digest, pack};
use crate::{File, FolderShelf, Listing, MailError, Mailbox, Package, Sent, Shelf, ShelfError};

const WORLD: &str = "terraria/Worlds/earth.wld";

struct Place {
    root: PathBuf,
    folder: Arc<FolderShelf>,
    shelf: Arc<dyn Shelf>,
}

impl Place {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.tmp/heimdall-cloud-tests")
            .join(format!("{}-{number}", std::process::id()));
        let folder = Arc::new(FolderShelf::new(root.join("shelf")));
        Self {
            root,
            shelf: folder.clone(),
            folder,
        }
    }

    fn mailbox(&self, phone: &str) -> Mailbox {
        Mailbox::new(peer(phone), self.root.join(phone))
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).ok();
    }
}

fn peer(id: &str) -> Peer {
    Peer {
        id: id.into(),
        name: format!("Phone {id}"),
    }
}

/// `a.b` was made on top of `a`, in the same world. Plain numbers are one world too, and
/// `!` is a file that cannot be read.
fn details(content: &str) -> Option<Details> {
    let number = content.parse::<u32>().ok();
    let (seed, _) = content.split_once('.').unwrap_or((content, ""));
    (!content.contains('!')).then(|| Details::World {
        seed: number.map_or(seed, |_| "one").into(),
        width: 1,
        height: 1,
        mode: None,
        times_saved: number.unwrap_or(content.split('.').count() as u32),
    })
}

fn package(phone: &str, content: &str, ancestors: &[&str]) -> Package {
    let file = |name: &str, content: Vec<u8>| File {
        name: name.into(),
        content,
    };
    Package {
        phone: peer(phone),
        save: Save {
            id: WORLD.into(),
            game: Game::Terraria,
            kind: SaveKind::World,
            name: "Earth".into(),
            saved_at: 1,
            size: 1,
            details: details(content),
            warning: content.contains('!').then_some(Warning::UnknownFormat),
        },
        fingerprint: content.into(),
        ancestors: ancestors.iter().map(|text| (*text).into()).collect(),
        files: vec![
            file("0", content.as_bytes().to_vec()),
            file("1", vec![7; 100_000]),
            file("manifest.json", vec![]),
        ],
    }
}

async fn send(place: &Place, mailbox: &Mailbox, package: Package) -> Result<Sent, MailError> {
    let listing = mailbox.list(&place.shelf).await?;
    mailbox.send(&place.shelf, &listing, package).await
}

async fn only(place: &Place, mailbox: &Mailbox) -> crate::Offered {
    let mut listing = mailbox.list(&place.shelf).await.unwrap();
    assert_eq!((listing.versions.len(), listing.unread), (1, 0));
    listing.versions.remove(0)
}

#[tokio::test]
async fn what_is_sent_comes_back_the_same() {
    let place = Place::new();
    let (ana, bia) = (place.mailbox("a"), place.mailbox("b"));
    let sent = package("a", "two", &["one"]);
    assert_eq!(send(&place, &ana, sent.clone()).await, Ok(Sent::Done));
    assert_eq!(send(&place, &ana, sent.clone()).await, Ok(Sent::Already));
    let offered = only(&place, &bia).await;
    assert_eq!(offered.ancestors, ["one"]);
    assert_eq!(bia.fetch(&place.shelf, &offered.id).await, Ok(sent));
    assert_eq!(bia.fetch(&place.shelf, "other").await, Err(MailError::Gone));

    // Back to an older version is sent again, as the last one.
    send(&place, &ana, package("a", "three", &["two"]))
        .await
        .unwrap();
    let again = send(&place, &ana, package("a", "two", &[])).await;
    assert_eq!(again, Ok(Sent::Done));
    let listing = ana.list(&place.shelf).await.unwrap();
    let last = listing.versions.iter().max_by_key(|version| version.number);
    assert_eq!(last.unwrap().fingerprint, "two");
}

/// Each call, with and without having been carried out, and by the same app or another
/// that has nothing in memory.
#[tokio::test]
async fn cut_at_any_step_there_is_the_whole_version_or_none() {
    for is_done in [false, true] {
        for calls in 0..4 {
            let place = Place::new();
            let ana = place.mailbox("a");
            let sent = package("a", "two", &["one"]);
            place.folder.fail_after(calls, ShelfError::Offline, is_done);
            let failed = send(&place, &ana, sent.clone()).await;
            assert_eq!(failed, Err(MailError::Shelf(ShelfError::Offline)));
            place.folder.work_again();

            let bia = place.mailbox("b");
            let listing = bia.list(&place.shelf).await.unwrap();
            let is_there = is_done && calls == 3;
            assert_eq!(listing.versions.len(), usize::from(is_there), "{calls}");
            let ana = place.mailbox("a");
            // Another copy of the same save may have other bytes.
            let mut again = sent.clone();
            again.files[1].content.push(1);
            send(&place, &ana, again).await.unwrap();
            let offered = only(&place, &bia).await;
            let fetched = bia.fetch(&place.shelf, &offered.id).await.unwrap();
            assert_eq!(fetched.fingerprint, "two");
            let contents = place.folder.names();
            assert_eq!(contents.len(), 2, "{contents:?}");
        }
    }
}

#[tokio::test]
async fn a_late_list_does_not_duplicate_nor_a_wiped_shelf_deceive() {
    let place = Place::new();
    let ana = place.mailbox("a");
    place.folder.set_late(true);
    let sent = package("a", "two", &[]);
    assert_eq!(send(&place, &ana, sent.clone()).await, Ok(Sent::Done));
    assert_eq!(ana.list(&place.shelf).await, Ok(Listing::default()));
    assert_eq!(send(&place, &ana, sent.clone()).await, Ok(Sent::Already));
    place.folder.set_late(false);
    only(&place, &ana).await;
    place.folder.remove_all("");
    assert_eq!(send(&place, &ana, sent).await, Ok(Sent::Done));
    only(&place, &ana).await;
}

#[tokio::test]
async fn a_version_without_its_content_is_sent_again() {
    let place = Place::new();
    let ana = place.mailbox("a");
    let sent = package("a", "two", &[]);
    send(&place, &ana, sent.clone()).await.unwrap();
    place.folder.remove_all("content");
    assert_eq!(send(&place, &ana, sent.clone()).await, Ok(Sent::Done));
    let bia = place.mailbox("b");
    let listing = bia.list(&place.shelf).await.unwrap();
    assert_eq!((listing.versions.len(), listing.unread), (1, 1));
    let id = &listing.versions[0].id;
    assert_eq!(bia.fetch(&place.shelf, id).await, Ok(sent));
}

#[tokio::test]
async fn a_look_that_fails_is_not_a_damaged_file() {
    let place = Place::new();
    let ana = place.mailbox("a");
    send(&place, &ana, package("a", "x", &[])).await.unwrap();
    let error = ShelfError::Other("server".into());
    place.folder.fail_after(1, error.clone(), false);
    let listing = place.mailbox("b").list(&place.shelf).await;
    assert_eq!(listing, Err(MailError::Shelf(error)));
}

#[tokio::test]
async fn two_phones_at_once_leave_two_versions() {
    let place = Place::new();
    let (ana, bia) = (place.mailbox("a"), place.mailbox("b"));
    let (one, other) = tokio::join!(
        send(&place, &ana, package("a", "x", &["base"])),
        send(&place, &bia, package("b", "y", &["base"])),
    );
    assert_eq!((one, other), (Ok(Sent::Done), Ok(Sent::Done)));
    let listing = place.mailbox("c").list(&place.shelf).await.unwrap();
    let mut prints: Vec<_> = listing.versions.iter().map(|v| &v.fingerprint).collect();
    prints.sort();
    assert_eq!(prints, ["x", "y"]);
}

#[tokio::test]
async fn a_full_shelf_and_a_lost_permission_are_said_as_they_are() {
    for error in [ShelfError::Full, ShelfError::NeedsPerson, ShelfError::Busy] {
        let place = Place::new();
        place.folder.fail_after(2, error.clone(), false);
        let sent = send(&place, &place.mailbox("a"), package("a", "x", &[])).await;
        assert_eq!(sent, Err(MailError::Shelf(error)));
    }
}

#[tokio::test]
async fn damaged_files_are_no_version() {
    for hides_digests in [false, true] {
        type Change = fn(&mut Vec<u8>);
        let changes: [(&str, Change); 4] = [
            ("content", |data| data[3] ^= 1),
            ("content", |data| data.truncate(10)),
            ("version", |data| data.truncate(10)),
            ("version", |data| data.clear()),
        ];
        for (part, change) in changes {
            let place = Place::new();
            if hides_digests {
                place.folder.hide_digests();
            }
            let ana = place.mailbox("a");
            send(&place, &ana, package("a", "x", &[])).await.unwrap();
            place.folder.damage(part, change);
            let bia = place.mailbox("b");
            let listing = bia.list(&place.shelf).await.unwrap();
            for version in &listing.versions {
                let fetched = bia.fetch(&place.shelf, &version.id).await;
                assert_eq!(fetched, Err(MailError::Damaged));
            }
            assert_eq!(listing.versions.len() as u32 + listing.unread, 1);
        }
        let place = Place::new();
        let ana = place.mailbox("a");
        send(&place, &ana, package("a", "x", &[])).await.unwrap();
        place.folder.remove_all("content");
        let listing = place.mailbox("b").list(&place.shelf).await.unwrap();
        assert_eq!((listing.versions.len(), listing.unread), (0, 1));
    }
}

#[tokio::test]
async fn hostile_files_are_refused_before_they_cost_anything() {
    let (good, content) = pack(&package("a", "x", &[]), 1).unwrap();
    let name = |kind, tag: &str| {
        let (phone, tag) = ("a".into(), tag.into());
        Name { kind, phone, tag }.text()
    };
    let changes: Vec<fn(&mut Manifest)> = vec![
        |m| m.format = 2,
        |m| m.phone.id = "b".into(),
        |m| m.save.id = "../../data/x".into(),
        |m| m.save.id = "stardew/Saves/x".into(),
        |m| m.save.id = "terraria/\n".into(),
        |m| m.files[0].name = "../0".into(),
        |m| m.files[0].name = ".hidden".into(),
        |m| m.files[0].name = "MANIFEST.json".into(),
        |m| m.files[0].size = u64::MAX,
        |m| m.files.clear(),
        |m| m.fingerprint = String::new(),
        |m| m.fingerprint = "a b".into(),
        |m| m.ancestors = vec!["x".into()],
        |m| m.ancestors = vec!["y".into(); 501],
        |m| m.number = u64::MAX,
        |m| m.packed = 0,
        |m| m.digest = "0".into(),
    ];
    let place = Place::new();
    let bia = place.mailbox("b");
    for (index, change) in changes.iter().enumerate() {
        let tag = format!("{index:x}");
        let mut manifest = good.clone();
        change(&mut manifest);
        place.folder.plant(&name(Kind::Content, &tag), &content);
        let data = serde_json::to_vec(&manifest).unwrap();
        place.folder.plant(&name(Kind::Version, &tag), &data);
    }
    place
        .folder
        .plant(&name(Kind::Version, "ff"), &vec![b'['; 3_000_000]);
    place.folder.plant("heimdall1-version-../../x-1", b"{}");
    place.folder.plant("somebody else's", b"{}");
    let listing = bia.list(&place.shelf).await.unwrap();
    assert_eq!(listing.versions, []);
    assert_eq!(listing.unread as usize, changes.len() + 1);

    // More than announced, less than announced, and what is not even compressed.
    let mut lies = vec![];
    for change in [
        |m: &mut Manifest| m.files[1].size -= 1,
        |m: &mut Manifest| m.files[1].size += 1,
        |m: &mut Manifest| m.files[1].digest = "0".repeat(64),
    ] {
        let mut manifest = good.clone();
        change(&mut manifest);
        lies.push((manifest, content.clone()));
    }
    let mut manifest = good.clone();
    manifest.digest = digest(b"junk");
    manifest.packed = 4;
    lies.push((manifest, b"junk".to_vec()));
    for (manifest, content) in lies {
        assert_eq!(format::unpack(manifest, &content), None);
    }
    assert!(format::unpack(good, &content).is_some());
}

#[tokio::test]
async fn an_id_that_the_shelf_forgot_does_not_block_the_save() {
    // Without the content, and with it but without the version.
    for calls in [2, 3] {
        let place = Place::new();
        let ana = place.mailbox("a");
        let sent = package("a", "two", &[]);
        place.folder.fail_after(calls, ShelfError::Offline, false);
        assert!(send(&place, &ana, sent.clone()).await.is_err());
        place.folder.work_again();
        place.folder.forget_reserved();
        assert_eq!(send(&place, &ana, sent.clone()).await, Ok(Sent::Done));
        let offered = only(&place, &ana).await;
        assert_eq!(ana.fetch(&place.shelf, &offered.id).await, Ok(sent));
    }
}
