//! What is taken away from the shelf, and above all what is not.

use std::collections::BTreeMap;

use super::*;
use crate::{Cleaned, Histories, Relation};

const DAY: u64 = 24 * 60 * 60 * 1000;

fn cleaned(versions: usize, orphans: usize) -> Result<Cleaned, MailError> {
    Ok(Cleaned { versions, orphans })
}

async fn clean(place: &Place, mailbox: &Mailbox) -> Result<Cleaned, MailError> {
    mailbox.clean(&place.shelf, &[WORLD.into()]).await
}

/// Each one came after all of those before it.
async fn send_line(place: &Place, mailbox: &Mailbox, line: &[&str]) {
    let phone = mailbox.phone().id.clone();
    for (index, content) in line.iter().enumerate() {
        let sent = package(&phone, content, &line[..index]);
        assert_eq!(send(place, mailbox, sent).await, Ok(Sent::Done));
    }
}

async fn prints(place: &Place) -> Vec<String> {
    let listing = place.mailbox("f").list(&place.shelf).await.unwrap();
    let mut versions = listing.versions;
    versions.sort_by_key(|version| version.number);
    versions.into_iter().map(|v| v.fingerprint).collect()
}

#[tokio::test]
async fn the_last_three_stay() {
    let place = Place::new();
    let ana = place.mailbox("a");
    send_line(&place, &ana, &["1", "2", "3"]).await;
    assert_eq!(clean(&place, &ana).await, cleaned(0, 0));
    let place = Place::new();
    let ana = place.mailbox("a");
    send_line(&place, &ana, &["1", "2", "3", "4", "5"]).await;
    // Of a save that was not sent now, nothing.
    assert_eq!(ana.clean(&place.shelf, &[]).await, cleaned(0, 0));
    assert_eq!(clean(&place, &ana).await, cleaned(2, 0));
    assert_eq!(prints(&place).await, ["3", "4", "5"]);
    assert_eq!(place.folder.names().len(), 6);
    let deleted = place.folder.take_deleted();
    let kinds: Vec<_> = deleted.iter().map(|name| &name[10..17]).collect();
    assert_eq!(kinds, ["version", "content", "version", "content"]);
    assert_eq!(clean(&place, &ana).await, cleaned(0, 0));
}

#[tokio::test]
async fn nobody_touches_what_another_phone_sent() {
    let place = Place::new();
    let (ana, bia) = (place.mailbox("a"), place.mailbox("b"));
    send_line(&place, &ana, &["1", "2", "3", "4", "5"]).await;
    // All that `bia` has came after all that `ana` sent.
    let line = ["1", "2", "3", "4", "5"];
    let sent = package("b", "6", &line);
    send(&place, &bia, sent).await.unwrap();
    assert_eq!(clean(&place, &bia).await, cleaned(0, 0));
    assert_eq!(prints(&place).await.len(), 6);
}

#[tokio::test]
async fn what_is_not_surely_older_stays() {
    let place = Place::new();
    let ana = place.mailbox("a");
    // The last one is a backup that the person brought back: it came after nothing.
    send_line(&place, &ana, &["1", "2", "3", "4"]).await;
    send(&place, &ana, package("a", "0", &[])).await.unwrap();
    assert_eq!(clean(&place, &ana).await, cleaned(0, 0));

    // Another phone went its own way from `1`, so `2` and `3` are a question to it.
    let place = Place::new();
    let (ana, bia) = (place.mailbox("a"), place.mailbox("b"));
    let other = package("b", "other", &["1"]);
    send(&place, &bia, other).await.unwrap();
    send_line(&place, &ana, &["1", "2", "3", "4", "5", "6"]).await;
    assert_eq!(clean(&place, &ana).await, cleaned(1, 0));
    assert_eq!(prints(&place).await.len(), 6);
    // It chose what `ana` had, and there is no question anymore.
    let line = ["1", "2", "3", "4", "5", "6"];
    let chosen = package("b", "7", &line);
    send(&place, &bia, chosen).await.unwrap();
    assert_eq!(clean(&place, &ana).await, cleaned(2, 0));
}

#[tokio::test]
async fn a_doubtful_list_deletes_nothing() {
    let line = ["1", "2", "3", "4", "5"];
    // Late: without what was just sent.
    let place = Place::new();
    let ana = place.mailbox("a");
    send_line(&place, &ana, &line).await;
    place.folder.set_late(true);
    let sent = package("a", "6", &line);
    send(&place, &ana, sent).await.unwrap();
    assert_eq!(clean(&place, &ana).await, cleaned(0, 0));
    place.folder.set_late(false);
    assert_eq!(clean(&place, &ana).await, cleaned(3, 0));

    // Something there cannot be read, whosever it is.
    let strange = [
        "heimdall1-version-b-1",
        "heimdall1-other-b-1",
        "heimdall2-x",
    ];
    for name in strange {
        let place = Place::new();
        let ana = place.mailbox("a");
        send_line(&place, &ana, &line).await;
        let id = place.folder.plant(name, b"{}");
        assert_eq!(clean(&place, &ana).await, cleaned(0, 0), "{name}");
        place.shelf.delete(&id).await.unwrap();
        assert_eq!(clean(&place, &ana).await, cleaned(2, 0));
    }

    // It failed, also in the middle.
    for calls in 0..3 {
        let place = Place::new();
        send_line(&place, &place.mailbox("a"), &line).await;
        // The one that has read no manifest yet.
        let ana = place.mailbox("a");
        fs::remove_dir_all(place.root.join("a/versions")).ok();
        let error = ShelfError::Offline;
        place.folder.fail_after(calls, error.clone(), false);
        assert_eq!(clean(&place, &ana).await, Err(MailError::Shelf(error)));
        assert_eq!(place.folder.take_deleted(), [""; 0]);
    }

    // The shelf does not say whether they are whole.
    let place = Place::new();
    let ana = place.mailbox("a");
    send_line(&place, &ana, &line).await;
    place.folder.hide_digests();
    assert_eq!(clean(&place, &ana).await, cleaned(0, 0));

    // The notes of what was sent are gone.
    let place = Place::new();
    let ana = place.mailbox("a");
    send_line(&place, &ana, &line).await;
    fs::remove_file(place.root.join("a/sent.json")).unwrap();
    assert_eq!(clean(&place, &ana).await, cleaned(0, 0));
}

/// Cut at each call, carried out or not. The worst is a content without its version.
#[tokio::test]
async fn a_cut_leaves_nothing_worse_than_an_orphan() {
    for is_done in [false, true] {
        // The list, and the two files of each one.
        for calls in 0..5 {
            let place = Place::new();
            let ana = place.mailbox("a");
            let line = ["1", "2", "3", "4", "5"];
            send_line(&place, &ana, &line).await;
            place.folder.fail_after(calls, ShelfError::Offline, is_done);
            assert!(clean(&place, &ana).await.is_err());
            place.folder.work_again();
            let listing = ana.list(&place.shelf).await.unwrap();
            assert_eq!(listing.unread, 0);
            let left = prints(&place).await;
            assert!(left.ends_with(&["3".into(), "4".into(), "5".into()]));
            let files = place.folder.names().len();
            let orphans = files - 2 * left.len();
            assert!(orphans <= 1);

            // An orphan of today may be a version on its way.
            clean(&place, &ana).await.unwrap();
            assert_eq!(place.folder.names().len(), 6 + orphans);
            place.folder.pass_time(DAY + 1);
            let sent = package("a", "6", &line);
            send(&place, &ana, sent).await.unwrap();
            assert_eq!(clean(&place, &ana).await, cleaned(1, orphans));
            assert_eq!(place.folder.names().len(), 6);
        }
    }
}

#[tokio::test]
async fn only_lost_contents_of_this_phone_go() {
    let place = Place::new();
    let (ana, bia) = (place.mailbox("a"), place.mailbox("b"));
    for mailbox in [&ana, &bia] {
        let sent = package(&mailbox.phone().id, "x", &[]);
        place.folder.fail_after(3, ShelfError::Offline, false);
        assert!(send(&place, mailbox, sent).await.is_err());
        place.folder.work_again();
    }
    place.folder.plant("somebody else's", b"?");
    place.folder.pass_time(DAY + 1);
    // Of another save, for the send that was cut to be still there. This makes the note of
    // it give way, so the content is lost for good.
    let mut other = package("a", "y", &[]);
    other.save.id = "terraria/Worlds/moon.wld".into();
    let before = ana.clean(&place.shelf, &[]).await;
    assert_eq!(before, cleaned(0, 0));
    send(&place, &ana, other).await.unwrap();
    assert_eq!(ana.clean(&place.shelf, &[]).await, cleaned(0, 1));
    let deleted = place.folder.take_deleted();
    assert!(deleted[0].starts_with("heimdall1-content-a-"));
    // And the one of `bia` goes on as if nothing had happened.
    let sent = package("b", "x", &[]);
    assert_eq!(send(&place, &bia, sent).await, Ok(Sent::Done));
}

struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % limit
    }
}

/// `a.b` was made on top of `a`, whatever the phones believe.
fn covers(new: &str, old: &str) -> bool {
    new.strip_prefix(old)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// A phone as far as this matters: what is in place, and what it came after.
struct Player {
    mailbox: Mailbox,
    now: Option<String>,
    histories: Histories,
    /// What it had, for the person to bring one back.
    old: Vec<String>,
}

impl Player {
    fn become_(&mut self, now: &str) {
        self.old.extend(self.now.replace(now.into()));
    }

    fn history(&mut self) -> &mut crate::History {
        self.histories.entry(WORLD.into()).or_default()
    }
}

/// One to three phones that play, bring versions of each other, bring backups back, send and
/// clean, cut at any call and with lists that are late. For each version that was ever
/// sent, there is always one on the shelf, whole, that is the same or was made on top of it.
async fn run(seed: u64) -> usize {
    let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let place = Place::new();
    let mut players: Vec<_> = ["a", "b", "c"]
        .map(|phone| Player {
            mailbox: place.mailbox(phone),
            now: None,
            histories: Histories::default(),
            old: vec![],
        })
        .into();
    // With more than one, most of what they do ends in a question, and then nothing goes.
    players.truncate(1 + seed as usize % 3);
    let mut sent: Vec<String> = vec![];
    let mut last_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut made = 0;
    let mut gone = 0;
    for step in 0..150 {
        let index = random.below(players.len());
        let player = &mut players[index];
        let me = player.mailbox.phone().id.clone();
        match random.below(12) {
            0..=3 => {
                made += 1;
                let on_top = player.now.as_ref().map(|now| format!("{now}."));
                let now = format!("{}{me}{made}", on_top.unwrap_or_default());
                player.become_(&now);
                player.history().observe(Some(&now));
            }
            4 => {
                let listing = player.mailbox.list(&place.shelf).await.unwrap();
                if listing.versions.is_empty() {
                    continue;
                }
                let history = player.history();
                let relation_of =
                    |v: &crate::Offered| history.relation(&v.fingerprint, &v.ancestors);
                let mut news = listing.versions.iter();
                let news = news.rfind(|v| relation_of(v) == Relation::After);
                let any = &listing.versions[random.below(listing.versions.len())];
                let picked = news.unwrap_or(any);
                let relation = relation_of(picked);
                let follows = matches!(relation, Relation::New | Relation::After);
                history.expect(&picked.fingerprint, &picked.ancestors, follows);
                history.observe(Some(&picked.fingerprint));
                player.become_(&picked.fingerprint);
            }
            5 if !player.old.is_empty() && random.below(3) == 0 => {
                let back = player.old[random.below(player.old.len())].clone();
                player.history().doubt();
                player.history().observe(Some(&back));
                player.history().trust();
                player.become_(&back);
            }
            6 => place.folder.pass_time(DAY / 2),
            _ => {
                let Some(now) = player.now.clone() else {
                    continue;
                };
                let ancestors = player.history().ancestors().to_vec();
                let known: Vec<_> = ancestors.iter().map(String::as_str).collect();
                let parcel = package(&me, &now, &known);
                place.folder.set_late(random.below(4) == 0);
                if random.below(3) == 0 {
                    let calls = random.below(8) as u32;
                    let is_done = random.below(2) == 0;
                    place.folder.fail_after(calls, ShelfError::Offline, is_done);
                }
                let done = send(&place, &player.mailbox, parcel).await;
                if done.is_ok() {
                    sent.push(now.clone());
                    if done == Ok(Sent::Done) {
                        last_of.entry(me.clone()).or_default().push(now);
                    }
                    clean(&place, &player.mailbox).await.ok();
                }
                place.folder.work_again();
                place.folder.set_late(false);
            }
        }
        let deleted = place.folder.take_deleted();
        let mine = format!("-{me}-");
        assert!(deleted.iter().all(|name| name.contains(&mine)));
        gone += deleted.len();
        let listing = place.mailbox("f").list(&place.shelf).await.unwrap();
        assert_eq!(listing.unread, 0, "{seed}, {step}");
        for old in &sent {
            let has = |v: &crate::Offered| covers(&v.fingerprint, old);
            assert!(listing.versions.iter().any(has), "{seed}, {step}: {old}");
        }
        for (phone, line) in &last_of {
            let of_phone = |v: &&crate::Offered| v.phone.id == *phone;
            let of_phone = listing.versions.iter().filter(of_phone);
            // One that was cut after it was carried out is there too, and also counts.
            let there: Vec<_> = of_phone.map(|v| v.fingerprint.as_str()).collect();
            assert!(there.len() >= line.len().min(crate::KEPT), "{seed}, {step}");
            let last = line.last().unwrap();
            assert!(there.contains(&last.as_str()), "{seed}, {step}: {last}");
        }
    }
    // And each one that is listed is there to be brought.
    let reader = place.mailbox("f");
    for version in reader.list(&place.shelf).await.unwrap().versions {
        let package = reader.fetch(&place.shelf, &version.id).await.unwrap();
        assert_eq!(package.files[0].content, version.fingerprint.as_bytes());
    }
    gone
}

#[tokio::test]
async fn no_version_is_lost_whatever_happens() {
    let mut gone = 0;
    for seed in 1..=15 {
        gone += run(seed).await;
    }
    // It would prove nothing if nothing had ever been deleted.
    assert!(gone > 60, "{gone}");
}
