//! Phones that never meet, or only now and then, with a shelf in between.
//!
//! The content of each save says the whole story of how it was made, so that a test can
//! tell what really came after what: `a1.b2` was played on top of `a1`.

use std::path::PathBuf;
use std::sync::Arc;

use heimdall_cloud::{
    FolderShelf, MailError, Mailbox, Offered, Package, Relation, Sent, Shelf, ShelfError,
};
use heimdall_types::{Arrival, Choice, Conflict, Direction, Verdict};

use super::phone::{CUT, Handset, WORLD, fingerprint};
use super::{pair, synced_pair, verdict};

struct Drive {
    folder: Arc<FolderShelf>,
    shelf: Arc<dyn Shelf>,
    root: PathBuf,
}

impl Drive {
    /// Beside the files of `phone`, and gone with them.
    fn beside(phone: &Handset) -> Self {
        let root = phone.root.join("drive");
        let folder = Arc::new(FolderShelf::new(root.join("shelf")));
        Self {
            shelf: folder.clone(),
            folder,
            root,
        }
    }

    fn mailbox(&self, phone: &Handset) -> Mailbox {
        let me = phone.link.me();
        let folder = self.root.join(&me.id);
        Mailbox::new(me, folder)
    }

    async fn send(&self, phone: &Handset) -> Result<Sent, MailError> {
        let mailbox = self.mailbox(phone);
        let (catalog, histories) = phone.link.histories().await.unwrap();
        let version = catalog.versions.into_iter().find(|v| v.save.id == WORLD);
        let version = version.expect("a save to send");
        let fingerprint = version.fingerprint.unwrap();
        let listing = mailbox.list(&self.shelf).await?;
        let files = phone.link.take_out(WORLD, &fingerprint).await.unwrap();
        let package = Package {
            phone: mailbox.phone().clone(),
            save: version.save,
            fingerprint,
            ancestors: histories[WORLD].ancestors().to_vec(),
            files,
        };
        mailbox.send(&self.shelf, &listing, package).await
    }

    /// The last version of each other phone.
    async fn offers(&self, phone: &Handset) -> Result<Vec<Offered>, MailError> {
        let me = phone.link.me().id;
        let mut last: Vec<Offered> = Vec::new();
        for version in self.mailbox(phone).list(&self.shelf).await?.versions {
            let is_older = |known: &Offered| {
                known.phone.id == version.phone.id && known.number > version.number
            };
            if version.phone.id != me && !last.iter().any(is_older) {
                last.retain(|known| known.phone.id != version.phone.id);
                last.push(version);
            }
        }
        last.sort_by(|a, b| a.phone.id.cmp(&b.phone.id));
        Ok(last)
    }

    async fn bring(&self, phone: &Handset, id: &str) -> Result<Arrival, String> {
        let package = self.mailbox(phone).fetch(&self.shelf, id).await;
        let package = package.map_err(|error| format!("{error:?}"))?;
        phone.link.keep_fetched(package).await
    }

    async fn bring_only(&self, phone: &Handset) -> Arrival {
        let offers = self.offers(phone).await.unwrap();
        assert_eq!(offers.len(), 1);
        self.bring(phone, &offers[0].id).await.unwrap()
    }
}

/// Uses it, and checks that it went by the way of any arrival.
async fn accept(phone: &Handset, arrival: &Arrival) {
    let before = phone.save(WORLD);
    let copied = phone.link.use_arrival(arrival).await.unwrap();
    assert_eq!(copied.failure, None);
    assert_eq!(copied.replaced.is_some(), before.is_some());
    if let Some(before) = before {
        assert!(phone.with(|android| android.backups.contains(&before)));
    }
    assert!(phone.link.arrivals().await.unwrap().is_empty());
    assert!(phone.has_no_parcels());
}

#[tokio::test]
async fn a_new_phone_gets_the_saves_back_with_no_pair() {
    let ana = Handset::new("Ana");
    let drive = Drive::beside(&ana);
    for content in ["a1", "a1.a2"] {
        ana.play(WORLD, content);
        assert_eq!(drive.send(&ana).await, Ok(Sent::Done));
    }
    let new = Handset::new("New");
    let arrival = drive.bring_only(&new).await;
    assert_eq!(arrival.comparison.verdict, Verdict::Go(Direction::Receive));
    assert_eq!(arrival.from, Some(ana.link.me()));
    // Nothing before the tap, also after the app closes and opens.
    assert_eq!(new.save(WORLD), None);
    let new = new.restart().await;
    assert_eq!(
        new.link.arrivals().await.unwrap(),
        std::slice::from_ref(&arrival)
    );
    accept(&new, &arrival).await;
    assert_eq!(new.save(WORLD).as_deref(), Some("a1.a2"));

    // What it plays is news to the first one.
    new.play(WORLD, "a1.a2.n3");
    drive.send(&new).await.unwrap();
    let arrival = drive.bring_only(&ana).await;
    assert_eq!(arrival.comparison.verdict, Verdict::Go(Direction::Receive));
    accept(&ana, &arrival).await;
}

#[tokio::test]
async fn a_phone_with_no_history_neither_replaces_nor_is_replaced() {
    let ana = Handset::new("Ana");
    let drive = Drive::beside(&ana);
    ana.play(WORLD, "a1");
    drive.send(&ana).await.unwrap();
    let new = Handset::new("New");
    new.play(WORLD, "n1");
    drive.send(&new).await.unwrap();
    for phone in [&new, &ana] {
        let arrival = drive.bring_only(phone).await;
        let verdict = arrival.comparison.verdict;
        assert_eq!(verdict, Verdict::Ask(Conflict::NeverSynced));
    }
    assert_eq!(drive.folder.names().len(), 4);
}

#[tokio::test]
async fn both_played_and_sent_so_the_person_chooses() {
    let (ana, bia) = synced_pair().await;
    let drive = Drive::beside(&ana);
    ana.play(WORLD, "one.a");
    bia.play(WORLD, "one.b");
    let sent = tokio::join!(drive.send(&ana), drive.send(&bia));
    assert_eq!(sent, (Ok(Sent::Done), Ok(Sent::Done)));
    let arrival = drive.bring_only(&bia).await;
    let verdict_here = arrival.comparison.verdict;
    assert_eq!(verdict_here, Verdict::Ask(Conflict::BothChanged));
    // It changed after the person looked.
    bia.play(WORLD, "one.b.b");
    assert!(bia.link.use_arrival(&arrival).await.is_err());
    assert_eq!(bia.save(WORLD).as_deref(), Some("one.b.b"));
    let arrival = bia.link.arrivals().await.unwrap().remove(0);
    accept(&bia, &arrival).await;

    // Chosen over the other, it is not above it: directly, a difference is a question.
    bia.play(WORLD, "one.a.b");
    ana.play(WORLD, "one.a.a");
    ana.only_knows(bia.address());
    let plan = ana.link.compare().await.unwrap();
    assert_eq!(verdict(&plan), Verdict::Ask(Conflict::BothChanged));
}

/// What came through the shelf counts for the direct copy too.
#[tokio::test]
async fn the_direct_copy_goes_on_from_what_came_by_the_shelf() {
    let (ana, bia) = synced_pair().await;
    let drive = Drive::beside(&ana);
    ana.play(WORLD, "one.a");
    drive.send(&ana).await.unwrap();
    let arrival = drive.bring_only(&bia).await;
    accept(&bia, &arrival).await;
    bia.play(WORLD, "one.a.b");
    ana.only_knows(bia.address());
    let plan = ana.link.compare().await.unwrap();
    assert_eq!(verdict(&plan), Verdict::Go(Direction::Receive));
    ana.link.sync(&plan.id, &[]).await.unwrap();

    // And the other way around: what was copied directly is above what is on the shelf.
    let offers = drive.offers(&bia).await.unwrap();
    let (_, histories) = bia.link.histories().await.unwrap();
    let relation = histories[WORLD].relation(&offers[0].fingerprint, &offers[0].ancestors);
    assert_eq!(relation, Relation::Before);
}

#[tokio::test]
async fn what_does_not_open_or_lies_never_waits() {
    let ana = Handset::new("Ana");
    let drive = Drive::beside(&ana);
    ana.play(WORLD, CUT);
    drive.send(&ana).await.unwrap();
    let new = Handset::new("New");
    let offers = drive.offers(&new).await.unwrap();
    assert!(drive.bring(&new, &offers[0].id).await.is_err());

    ana.play(WORLD, "a1");
    drive.send(&ana).await.unwrap();
    let offers = drive.offers(&new).await.unwrap();
    let mailbox = drive.mailbox(&new);
    let package = mailbox.fetch(&drive.shelf, &offers[0].id).await.unwrap();
    let lie = Package {
        fingerprint: "print-other".into(),
        ..package.clone()
    };
    assert!(new.link.keep_fetched(lie).await.is_err());
    let mut bad = package;
    bad.files[0].name = "../escape".into();
    assert!(new.link.keep_fetched(bad).await.is_err());
    assert!(new.link.arrivals().await.unwrap().is_empty());
    assert!(new.has_no_parcels());
}

#[tokio::test]
async fn a_deleted_save_only_comes_back_by_choice() {
    let ana = Handset::new("Ana");
    let drive = Drive::beside(&ana);
    ana.play(WORLD, "a1");
    drive.send(&ana).await.unwrap();
    let new = Handset::new("New");
    let arrival = drive.bring_only(&new).await;
    accept(&new, &arrival).await;
    new.delete(WORLD);
    let arrival = drive.bring_only(&new).await;
    let verdict = arrival.comparison.verdict;
    assert_eq!(verdict, Verdict::Ask(Conflict::DeletedHere));
    accept(&new, &arrival).await;
    // One that this phone went past is also there for whoever wants it.
    new.play(WORLD, "a1.n2");
    let arrival = drive.bring_only(&new).await;
    let verdict = arrival.comparison.verdict;
    assert_eq!(verdict, Verdict::Ask(Conflict::WentBack));
}

#[tokio::test]
async fn a_restored_backup_is_a_question_to_the_other_phone() {
    let ana = Handset::new("Ana");
    let drive = Drive::beside(&ana);
    ana.play(WORLD, "a2");
    drive.send(&ana).await.unwrap();
    let bia = Handset::new("Bia");
    let arrival = drive.bring_only(&bia).await;
    accept(&bia, &arrival).await;
    // Of before Heimdall looked at anything.
    ana.link.before_replacing().unwrap();
    ana.play(WORLD, "a1");
    ana.link.after_replacing().await.unwrap();
    drive.send(&ana).await.unwrap();
    let arrival = drive.bring_only(&bia).await;
    assert!(matches!(arrival.comparison.verdict, Verdict::Ask(_)));
    // And so is what was played from there.
    ana.play(WORLD, "a1.a3");
    drive.send(&ana).await.unwrap();
    let arrival = drive.bring_only(&bia).await;
    assert!(matches!(arrival.comparison.verdict, Verdict::Ask(_)));
}

/// Nothing can be written, and even so the restore does not pass for what came after.
#[tokio::test]
async fn a_restore_that_cannot_be_noted_is_still_a_question() {
    let ana = Handset::new("Ana");
    let drive = Drive::beside(&ana);
    ana.play(WORLD, "a2");
    drive.send(&ana).await.unwrap();
    let bia = Handset::new("Bia");
    let arrival = drive.bring_only(&bia).await;
    accept(&bia, &arrival).await;

    let link = ana.root.join("private");
    let draft = link.join(".history.json.draft");
    std::fs::create_dir(&draft).unwrap();
    ana.link.before_replacing().unwrap();
    assert!(!link.join("history.json").exists());
    ana.play(WORLD, "a1");
    // Not even now, and then the app dies.
    ana.link.after_replacing().await.ok();
    let ana = ana.restart().await;
    std::fs::remove_dir(&draft).unwrap();
    drive.send(&ana).await.unwrap();
    let arrival = drive.bring_only(&bia).await;
    assert!(matches!(arrival.comparison.verdict, Verdict::Ask(_)));

    // When not even that can be done, it is an error, for nothing to be restored.
    std::fs::create_dir(&draft).unwrap();
    std::fs::remove_file(link.join("history.json")).unwrap();
    std::fs::create_dir_all(link.join("history.json/full")).unwrap();
    assert!(ana.link.before_replacing().is_err());
}

/// Somebody looks between the note and the restore, and what is there is not the last word.
#[tokio::test]
async fn a_look_in_the_middle_of_a_restore_settles_nothing() {
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Case {
        /// Forgotten because it could not be written.
        NoRoom,
        /// And by whoever has no connection.
        NoLink,
        /// Written, when nothing was known of the save yet.
        Unknown,
        Noted,
    }
    for case in [Case::NoRoom, Case::NoLink, Case::Unknown, Case::Noted] {
        let ana = Handset::new("Ana");
        let drive = Drive::beside(&ana);
        ana.play(WORLD, "a2");
        drive.send(&ana).await.unwrap();
        let bia = Handset::new("Bia");
        let arrival = drive.bring_only(&bia).await;
        accept(&bia, &arrival).await;

        let private = ana.root.join("private");
        let draft = private.join(".history.json.draft");
        match case {
            Case::NoRoom => {
                std::fs::create_dir(&draft).unwrap();
                ana.link.before_replacing().unwrap();
                std::fs::remove_dir(&draft).unwrap();
            }
            Case::NoLink => crate::forget_past(&private).unwrap(),
            Case::Unknown => {
                crate::forget_past(&private).unwrap();
                crate::restore_ended(&private);
                ana.link.before_replacing().unwrap();
            }
            Case::Noted => ana.link.before_replacing().unwrap(),
        }
        for _ in 0..2 {
            ana.link.histories().await.unwrap();
        }
        ana.play(WORLD, "a1");
        if case == Case::NoLink {
            crate::restore_ended(&private);
        } else {
            ana.link.after_replacing().await.unwrap();
        }
        drive.send(&ana).await.unwrap();
        let arrival = drive.bring_only(&bia).await;
        let verdict = arrival.comparison.verdict;
        assert!(matches!(verdict, Verdict::Ask(_)), "{case:?}");
        // From there on, what is played counts again.
        ana.play(WORLD, "a1.a3");
        let (_, histories) = ana.link.histories().await.unwrap();
        assert_eq!(
            histories[WORLD].ancestors(),
            [fingerprint("a1")],
            "{case:?}"
        );
    }
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % limit
    }

    fn one_in(&mut self, times: u64) -> bool {
        self.below(times) == 0
    }
}

fn is_after(new: &str, old: &str) -> bool {
    new.strip_prefix(old)
        .is_some_and(|rest| rest.starts_with('.'))
}

/// No version that a person made and that was sent may vanish without one that came after
/// it, a backup, or a copy still on the shelf; and only what really came after what is in
/// place may be offered without a question.
async fn run(seed: u64) {
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let (ana, bia) = pair().await;
    let drive = Drive::beside(&ana);
    let mut phones = vec![ana, bia];
    let mut sent: Vec<String> = Vec::new();
    let mut made = 0;
    let mut story = Vec::new();
    for step in 0..60 {
        if step == 30 {
            phones.push(Handset::new("New"));
        }
        let index = random.below(phones.len() as u64) as usize;
        let phone = &phones[index];
        let here = phone.save(WORLD);
        let action = random.below(12);
        story.push((index, action));
        match action {
            0..=3 => {
                made += 1;
                let old = here.map_or(String::new(), |old| format!("{old}."));
                phone.play(WORLD, &format!("{old}{index}x{made}"));
                // Sometimes nobody looks before it changes again.
                if random.one_in(2) {
                    phone.link.histories().await.unwrap();
                }
            }
            4..=5 if here.is_some() => {
                let is_cut = random.one_in(3);
                if is_cut {
                    let calls = random.below(5) as u32;
                    drive
                        .folder
                        .fail_after(calls, ShelfError::Offline, random.one_in(2));
                }
                drive.folder.set_late(random.one_in(4));
                let done = drive.send(phone).await;
                drive.folder.work_again();
                assert!(is_cut || done.is_ok(), "{seed} {story:?}: {done:?}");
                if done.is_ok() {
                    sent.push(here.unwrap());
                }
            }
            6..=8 => {
                let offers = drive.offers(phone).await.unwrap();
                if !offers.is_empty() {
                    let offer = &offers[random.below(offers.len() as u64) as usize];
                    let arrival = drive.bring(phone, &offer.id).await.unwrap();
                    check_offer(phone, &drive, offer, &arrival, seed, &story).await;
                    if arrival.comparison.verdict == Verdict::Same || random.one_in(4) {
                        let dropped = phone.link.drop_arrival(WORLD, &arrival.fingerprint);
                        dropped.unwrap();
                    } else {
                        // Now and then the app dies in the install, or the game is open.
                        let trouble = random.below(6);
                        phone.with(|android| {
                            android.loses_reply = trouble == 0;
                            android.install_error = (trouble == 1).then(|| "open".into());
                        });
                        let copied = phone.link.use_arrival(&arrival).await.unwrap();
                        assert_eq!(copied.failure.is_some(), trouble < 2);
                        phone.with(|android| {
                            android.loses_reply = false;
                            android.install_error = None;
                        });
                    }
                }
            }
            9 if random.one_in(2) => {
                phone.delete(WORLD);
                phone.link.histories().await.unwrap();
            }
            9 => {
                let backups = phone.with(|android| android.backups.clone());
                if let (Some(old), Some(now)) = (backups.last(), &here) {
                    let old = old.clone();
                    phone.link.before_replacing().unwrap();
                    phone.with(|android| android.backups.push(now.clone()));
                    phone.play(WORLD, &old);
                    // The app may die before it looks.
                    if random.one_in(2) {
                        phone.link.after_replacing().await.unwrap();
                    }
                }
            }
            10 if index < 2 => {
                let (leader, other) = (&phones[index], &phones[1 - index]);
                leader.only_knows(other.address());
                other.only_knows(leader.address());
                let plan = leader.link.compare().await.unwrap();
                let choices: Vec<_> = plan
                    .comparisons
                    .iter()
                    .filter(|comparison| matches!(comparison.verdict, Verdict::Ask(_)))
                    .map(|comparison| Choice {
                        save_id: comparison.save_id.clone(),
                        direction: if comparison.here.is_some() {
                            Direction::Send
                        } else {
                            Direction::Receive
                        },
                    })
                    .collect();
                leader.link.sync(&plan.id, &choices).await.unwrap();
            }
            _ => {
                let phone = phones.remove(index);
                phones.insert(index, phone.restart().await);
            }
        }

        // A deletion is the person's, and is not what this is about: the shelf has it.
        drive.folder.set_late(false);
        let listing = drive.mailbox(&phones[0]).list(&drive.shelf).await.unwrap();
        assert_eq!(listing.unread, 0, "{seed} {story:?}");
        for old in &sent {
            let print = fingerprint(old);
            let is_there = listing.versions.iter().any(|v| v.fingerprint == print);
            assert!(is_there, "{seed} {story:?}: {old} is gone");
        }
    }
    for phone in &phones {
        assert!(phone.has_no_parcels(), "{seed}");
    }
}

/// What the phone says of the offered version, against how both were really made.
async fn check_offer(
    phone: &Handset,
    drive: &Drive,
    offer: &Offered,
    arrival: &Arrival,
    seed: u64,
    story: &[(usize, u64)],
) {
    let id = &offer.id;
    let package = drive.mailbox(phone).fetch(&drive.shelf, id).await.unwrap();
    let is_content = |file: &&heimdall_cloud::File| file.name == "0";
    let content = package.files.iter().find(is_content).unwrap();
    let new = String::from_utf8(content.content.clone()).unwrap();
    if arrival.comparison.verdict == Verdict::Go(Direction::Receive)
        && let Some(old) = phone.save(WORLD)
    {
        assert!(is_after(&new, &old), "{seed} {story:?}: {new} over {old}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_that_was_sent_vanishes_whatever_happens() {
    for seed in 1..=15 {
        run(seed).await;
    }
}
