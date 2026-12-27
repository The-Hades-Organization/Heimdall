//! What is taken away from the shelf, and above all what is not.

use std::collections::BTreeMap;

use heimdall_types::City;

use super::*;
use crate::{Cleaned, Entry, Histories, Relation, Work};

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
        let before: Vec<_> = line[..index].iter().rev().copied().collect();
        let sent = package(&phone, content, &before);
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
    let sent = package("a", "6", &["5", "4", "3", "2", "1"]);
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
            let sent = package("a", "6", &["5", "4", "3", "2", "1"]);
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
    send(&place, &ana, other.clone()).await.unwrap();
    // Seen like that for the first time.
    assert_eq!(ana.clean(&place.shelf, &[]).await, cleaned(0, 0));
    place.folder.pass_time(DAY + 1);
    assert_eq!(ana.clean(&place.shelf, &[]).await, cleaned(0, 0));
    other.fingerprint = "z".into();
    send(&place, &ana, other).await.unwrap();
    // Not with a list that lacks something.
    let hiding = Hiding::over(&place);
    let last = place.folder.now();
    hiding.hide(|entry| entry.created_ms == last);
    let late: Arc<dyn Shelf> = hiding;
    assert_eq!(ana.clean(&late, &[]).await, cleaned(0, 0));
    assert_eq!(ana.clean(&place.shelf, &[]).await, cleaned(0, 1));
    let deleted = place.folder.take_deleted();
    assert!(deleted[0].starts_with("heimdall1-content-a-"));
    // And the one of `bia` goes on as if nothing had happened.
    let sent = package("b", "x", &[]);
    assert_eq!(send(&place, &bia, sent).await, Ok(Sent::Done));
}

/// Shows all but some, in no order: another request may see a file that this one misses.
struct Hiding {
    folder: Arc<FolderShelf>,
    hidden: std::sync::Mutex<Vec<String>>,
}

impl Hiding {
    fn over(place: &Place) -> Arc<Self> {
        Arc::new(Self {
            folder: place.folder.clone(),
            hidden: std::sync::Mutex::default(),
        })
    }

    fn hide(&self, mut is_hidden: impl FnMut(&Entry) -> bool) {
        let mut entries = self.folder.entries();
        entries.retain(|entry| is_hidden(entry));
        *self.hidden.lock().unwrap() = entries.into_iter().map(|entry| entry.id).collect();
    }
}

impl Shelf for Hiding {
    fn list(&self) -> Work<'_, Vec<Entry>> {
        Box::pin(async {
            let mut entries = self.folder.list().await?;
            let hidden = self.hidden.lock().unwrap();
            entries.retain(|entry| !hidden.contains(&entry.id));
            Ok(entries)
        })
    }

    fn reserve(&self, count: usize) -> Work<'_, Vec<String>> {
        self.folder.reserve(count)
    }

    fn put<'a>(&'a self, id: &'a str, name: &'a str, content: &'a [u8]) -> Work<'a, Entry> {
        self.folder.put(id, name, content)
    }

    fn get<'a>(&'a self, id: &'a str, limit: u64) -> Work<'a, Vec<u8>> {
        self.folder.get(id, limit)
    }

    fn delete<'a>(&'a self, id: &'a str) -> Work<'a, ()> {
        self.folder.delete(id)
    }
}

const MOON: &str = "terraria/Worlds/moon.wld";

fn of_moon(phone: &str, content: &str, line: &[&str]) -> Package {
    let mut package = package(phone, content, line);
    package.save.id = MOON.into();
    package
}

/// The content went days before its version, which the list does not show yet, and shows
/// what came later.
#[tokio::test]
async fn the_content_of_a_resumed_send_is_no_orphan() {
    for loses_notes in [false, true] {
        let place = Place::new();
        let ana = place.mailbox("a");
        place.folder.fail_after(3, ShelfError::Offline, false);
        assert!(send(&place, &ana, package("a", "1", &[])).await.is_err());
        place.folder.work_again();
        place.folder.pass_time(3 * DAY);
        send(&place, &ana, package("a", "1", &[])).await.unwrap();
        if loses_notes {
            fs::write(place.root.join("a/sent.json"), "damaged").unwrap();
        }
        send(&place, &ana, of_moon("a", "1", &[])).await.unwrap();
        let hiding = Hiding::over(&place);
        let version = place.mailbox("f").list(&place.shelf).await.unwrap();
        let version = version.versions.into_iter().find(|v| v.save.id == WORLD);
        let version = version.unwrap().id;
        hiding.hide(|entry| entry.id == version);
        let shelf: Arc<dyn Shelf> = hiding;
        let sent = [WORLD.into(), MOON.into()];
        assert_eq!(ana.clean(&shelf, &sent).await, cleaned(0, 0));
        let listing = place.mailbox("f").list(&place.shelf).await.unwrap();
        assert_eq!((listing.versions.len(), listing.unread), (2, 0));
    }
}

/// A game without a reader, even if a manifest comes with details.
#[tokio::test]
async fn a_plain_save_is_never_cleaned() {
    const OAK: &str = "invented/worlds/oak";
    for has_details in [false, true] {
        let place = Place::new();
        let ana = place.mailbox("a");
        let line = ["1", "2", "3", "4", "5", "6"];
        for (index, content) in line.iter().enumerate() {
            let before: Vec<_> = line[..index].iter().rev().copied().collect();
            let mut sent = package("a", content, &before);
            sent.save.id = OAK.into();
            sent.save.game = Game::Invented;
            sent.save.kind = SaveKind::Plain;
            sent.save.details.take_if(|_| !has_details);
            assert_eq!(send(&place, &ana, sent).await, Ok(Sent::Done));
            place.folder.pass_time(DAY + 1);
            let done = ana.clean(&place.shelf, &[OAK.into()]).await;
            assert_eq!(done, cleaned(0, 0));
        }
        assert_eq!(prints(&place).await, line);
    }
}

/// Of a region, a version goes only if no city of it, one by one, went back up to the newest.
#[tokio::test]
async fn an_old_version_of_a_region_goes_only_if_every_city_went_on() {
    const REGION: &str = "theotown/regions/default";
    const ALL: [&str; 5] = ["1", "2", "3", "4", "5"];
    // How many times two cities were saved in each version. None is not there.
    type Line = [(u64, Option<u64>); 5];
    const GOING_ON: Line = [
        (2, None),
        (3, None),
        (3, Some(4)),
        (3, Some(5)),
        (4, Some(5)),
    ];
    async fn check(line: Line, change: impl Fn(usize, &mut Package), left: &[&str]) {
        let place = Place::new();
        let ana = place.mailbox("a");
        for (index, (one, two)) in line.into_iter().enumerate() {
            let before: Vec<_> = ALL[..index].iter().rev().copied().collect();
            let mut sent = package("a", ALL[index], &before);
            let city = |times_saved| City {
                id: "c".into(),
                name: "Porto".into(),
                inhabitants: 1,
                times_saved,
                played: times_saved * 60,
            };
            let cities = [("1_1.city", Some(one)), ("2_1.city", two)].into_iter();
            sent.save.id = REGION.into();
            sent.save.game = Game::Theotown;
            sent.save.kind = SaveKind::Region;
            sent.save.details = Some(Details::Region {
                region: "r".into(),
                cities: cities
                    .filter_map(|(file, saved)| Some((file.to_owned(), city(saved?))))
                    .collect(),
            });
            change(index, &mut sent);
            assert_eq!(send(&place, &ana, sent).await, Ok(Sent::Done));
        }
        ana.clean(&place.shelf, &[REGION.into()]).await.unwrap();
        assert_eq!(prints(&place).await, left);
    }
    check(GOING_ON, |_, _| {}, &ALL[2..]).await;

    // The first city went ahead, and the second one went back or vanished.
    for second in [Some(4), None] {
        let mut line = GOING_ON;
        line[4] = (9, second);
        check(line, |_, _| {}, &ALL).await;
    }

    // Another region in the same folder, or one that could not be read, from any step.
    for step in 1..5 {
        let another = |index: usize, sent: &mut Package| {
            if index >= step
                && let Some(Details::Region { region, .. }) = &mut sent.save.details
            {
                *region = "other".into();
            }
        };
        let unread = |index: usize, sent: &mut Package| {
            if index == step {
                sent.save.details = None;
                sent.save.warning = Some(Warning::UnknownFormat);
            }
        };
        // What is after the change goes as always.
        let left: &[&str] = if step == 1 {
            &["1", "3", "4", "5"]
        } else {
            &ALL
        };
        check(GOING_ON, another, left).await;
        check(GOING_ON, unread, &ALL).await;
    }
}

/// `prints` in the order they were sent, each after all the others, and how many go.
async fn check_line(prints: &[&str], change: impl Fn(&mut Package), gone: &[&str]) {
    let place = Place::new();
    let ana = place.mailbox("a");
    for (index, content) in prints.iter().enumerate() {
        let line: Vec<_> = prints[..index].iter().rev().copied().collect();
        let mut sent = package("a", content, &line);
        change(&mut sent);
        assert_eq!(send(&place, &ana, sent).await, Ok(Sent::Done));
    }
    clean(&place, &ana).await.unwrap();
    let left = self::prints(&place).await;
    let expected: Vec<_> = prints
        .iter()
        .filter(|p| !gone.contains(p))
        .copied()
        .collect();
    assert_eq!(left, expected, "{prints:?}");
}

#[tokio::test]
async fn a_good_version_stays_behind_what_did_not_grow_from_it() {
    let as_it_is = |_: &mut Package| {};
    check_line(&["1", "2", "3", "4", "5"], as_it_is, &["1", "2"]).await;
    // Made again with the same name: another seed.
    check_line(&["1", "2", "b", "b.1", "b.1.1"], as_it_is, &[]).await;
    // And what came after that goes on being cleaned.
    let line = ["1", "2", "b", "b.1", "b.1.1", "b.1.1.1"];
    check_line(&line, as_it_is, &["b"]).await;
    // The same seed, with less progress.
    check_line(&["8", "9", "1", "2", "3"], as_it_is, &[]).await;
    // Even if it caught up since.
    check_line(&["5", "1", "6", "7", "8"], as_it_is, &["1"]).await;
    // Damaged, for good or for a moment.
    check_line(&["1", "2", "!3", "!4", "!5"], as_it_is, &[]).await;
    check_line(&["1", "!2", "3", "4", "5"], as_it_is, &[]).await;
    // The details that a warning goes with prove nothing.
    let warned = |sent: &mut Package| {
        sent.save.warning = (sent.fingerprint == "2").then_some(Warning::UnknownFormat);
    };
    check_line(&["1", "2", "3", "4", "5"], warned, &[]).await;
    // A game without a reader.
    let no_details = |sent: &mut Package| sent.save.details = None;
    check_line(&["1", "2", "3", "4", "5"], no_details, &[]).await;
    // It was in place and never sent, so nobody knows what it was.
    let had_another = |sent: &mut Package| {
        if let Some(place) = sent.ancestors.iter().position(|step| step == "2") {
            sent.ancestors.insert(place, "unseen".into());
        }
    };
    check_line(&["1", "2", "3", "4", "5"], had_another, &[]).await;
    check_line(&["1", "2", "3", "4", "5", "6"], had_another, &["3"]).await;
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
async fn run(seed: u64) -> Cleaned {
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
    let mut moons = 0;
    let mut gone = Cleaned::default();
    for step in 0..150 {
        let index = random.below(players.len());
        let player = &mut players[index];
        let me = player.mailbox.phone().id.clone();
        match random.below(20) {
            // Made again with the same name, or damaged. The history says it came after.
            12 if player.now.is_some() && random.below(3) == 0 => {
                made += 1;
                let mark = ["", "!"][random.below(2)];
                let now = format!("{mark}{me}{made}");
                player.become_(&now);
                player.history().observe(Some(&now));
            }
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
                let mut done = send(&place, &player.mailbox, parcel.clone()).await;
                if done.is_err() && random.below(2) == 0 {
                    // It goes on days later, with a content that is old by then.
                    place.folder.work_again();
                    place.folder.pass_time(2 * DAY);
                    done = send(&place, &player.mailbox, parcel).await;
                }
                if done.is_ok() {
                    sent.push(now.clone());
                    if done == Ok(Sent::Done) {
                        last_of.entry(me.clone()).or_default().push(now);
                    }
                    // Another save, so that newer files are listed than those of this one.
                    if random.below(3) == 0 {
                        moons += 1;
                        let moon = of_moon(&me, &moons.to_string(), &[]);
                        send(&place, &player.mailbox, moon).await.ok();
                    }
                    let hiding = Hiding::over(&place);
                    let now = place.folder.now();
                    let may_hide = random.below(2) == 0;
                    hiding.hide(|entry| {
                        may_hide && now - entry.created_ms < 12 && random.below(3) == 0
                    });
                    let shelf: Arc<dyn Shelf> = hiding;
                    let sent = [WORLD.into(), MOON.into()];
                    if let Ok(cleaned) = player.mailbox.clean(&shelf, &sent).await {
                        gone.versions += cleaned.versions;
                        gone.orphans += cleaned.orphans;
                    }
                }
                place.folder.work_again();
                place.folder.set_late(false);
            }
        }
        let deleted = place.folder.take_deleted();
        let mine = format!("-{me}-");
        assert!(deleted.iter().all(|name| name.contains(&mine)));
        let mut listing = place.mailbox("f").list(&place.shelf).await.unwrap();
        assert_eq!(listing.unread, 0, "{seed}, {step}");
        listing.versions.retain(|version| version.save.id == WORLD);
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

#[test]
fn no_version_is_lost_whatever_happens() {
    let play = |seed| {
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().build();
            runtime.unwrap().block_on(run(seed))
        })
    };
    let runs: Vec<_> = (1..=48).map(play).collect();
    let gone: Vec<_> = runs.into_iter().map(|run| run.join().unwrap()).collect();
    // It would prove nothing if nothing had ever been deleted.
    let versions: usize = gone.iter().map(|cleaned| cleaned.versions).sum();
    let orphans: usize = gone.iter().map(|cleaned| cleaned.orphans).sum();
    println!("gone: {versions}, {orphans}");
    assert!(versions > 30 && orphans > 5, "{versions}, {orphans}");
}
