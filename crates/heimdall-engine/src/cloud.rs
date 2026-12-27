//! What an interface can ask of the saves on Drive. Nothing here replaces a save: what is
//! fetched waits among the arrivals, for [`Engine::use_arrival`]. What is deleted from Drive
//! are only old versions of this phone, after a send: see [`Mailbox::clean`].

use std::collections::HashMap;
use std::sync::Arc;

use heimdall_cloud::{
    Account, AccountState, Histories, Listing, MailError, Mailbox, Package, Relation, Sent, Shelf,
    ShelfError,
};
use heimdall_types::games::kind_of;
use heimdall_types::{
    Arrival, Catalog, CloudAuto, CloudFailure, CloudList, CloudSent, CloudState, CloudVersion,
    Game, SaveKind, Standing, Version, Warning,
};
use tokio::sync::OnceCell;

use crate::auto::clean;
use crate::{Engine, Host, auto};

type Result<T> = std::result::Result<T, String>;

/// In the private folder.
pub const FOLDER: &str = "cloud";

const NO_ACCOUNT: &str = "Este celular não consegue usar o Google Drive. \
     A cópia direta entre os celulares continua funcionando.";
const OFFLINE: &str = "Sem internet. Conecte o celular e tente de novo.";
const NEEDS_PERSON: &str = "O Google Drive precisa da sua permissão. Entre na conta de novo.";
const FULL: &str = "Não há espaço no seu Google Drive. Libere espaço e tente de novo. \
     A cópia direta entre os celulares continua funcionando.";
const BUSY: &str = "O Google Drive está ocupado. Espere um pouco e tente de novo.";
const FAILED: &str = "O Google Drive não respondeu como esperado. Tente de novo.";
const DAMAGED: &str = "Esta versão está danificada no Google Drive. Nada foi alterado.";
const GONE: &str = "Esta versão não está mais no Google Drive. Atualize a lista.";
const TOO_BIG: &str = "Este save é grande demais para o Google Drive. Use a cópia direta.";
const NOT_KEPT: &str = "O Heimdall não conseguiu gravar os próprios dados. Libere espaço no \
     celular e tente de novo.";
const UNREADABLE: &str = "Não deu para ler este save inteiro. Feche o jogo e tente de novo.";
const NO_SAVE: &str = "Este save não está mais neste celular.";
const NO_SAVES: &str = "Nenhum save encontrado neste celular.";
const NO_FOLDER: &str =
    "Não deu para ler a pasta dos saves. Nada foi enviado. Feche o jogo e tente de novo.";

pub struct Cloud {
    account: Option<Arc<dyn Account>>,
    mailbox: OnceCell<Mailbox>,
}

impl Cloud {
    pub fn new(account: Option<Arc<dyn Account>>) -> Self {
        Self {
            account,
            mailbox: OnceCell::new(),
        }
    }

    fn account(&self) -> Result<&Arc<dyn Account>> {
        self.account.as_ref().ok_or_else(|| NO_ACCOUNT.into())
    }
}

pub fn explain(error: MailError) -> String {
    let message = match error {
        MailError::Shelf(ShelfError::Offline) => OFFLINE,
        MailError::Shelf(ShelfError::NeedsPerson) => NEEDS_PERSON,
        MailError::Shelf(ShelfError::Full) => FULL,
        MailError::Shelf(ShelfError::Busy) => BUSY,
        MailError::Shelf(ShelfError::NotFound) | MailError::Gone => GONE,
        MailError::Shelf(ShelfError::Other(reason)) => {
            eprintln!("drive: {reason}");
            FAILED
        }
        MailError::Damaged => DAMAGED,
        MailError::TooBig => TOO_BIG,
        MailError::Local(reason) => {
            eprintln!("drive: {reason}");
            NOT_KEPT
        }
    };
    message.into()
}

fn explain_shelf(error: ShelfError) -> String {
    explain(error.into())
}

impl<H: Host> Engine<H> {
    async fn mailbox(self: &Arc<Self>) -> Result<&Mailbox> {
        let open = || async {
            let phone = self.link().await?.me();
            let folder = self.host.private_folder()?.join(FOLDER);
            Ok(Mailbox::new(phone, folder))
        };
        self.cloud.mailbox.get_or_try_init(open).await
    }

    /// Does not use the network.
    pub async fn cloud_state(self: &Arc<Self>) -> Result<CloudState> {
        let Ok(account) = self.cloud.account() else {
            return Ok(CloudState::Unavailable);
        };
        Ok(match account.state().await.map_err(explain_shelf)? {
            AccountState::Unavailable => CloudState::Unavailable,
            AccountState::SignedOut => CloudState::SignedOut,
            AccountState::NeedsPerson => CloudState::NeedsPerson,
            AccountState::SignedIn => CloudState::SignedIn,
        })
    }

    /// Shows the screens of Google. Only for a tap.
    pub async fn cloud_sign_in(self: &Arc<Self>) -> Result<()> {
        let account = self.cloud.account()?;
        account.sign_in().await.map_err(explain_shelf)
    }

    /// Only on this phone. Deletes nothing.
    pub async fn cloud_sign_out(self: &Arc<Self>) -> Result<()> {
        let account = self.cloud.account()?;
        account.sign_out().await.map_err(explain_shelf)
    }

    pub async fn cloud_auto(&self) -> Result<CloudAuto> {
        let auto: CloudAuto = self.host.call("driveAuto", ()).await?;
        let failure = auto::failure(&self.host.private_folder()?);
        Ok(CloudAuto {
            failure: failure.filter(|_| auto.on),
            ..auto
        })
    }

    /// Only sends. Nothing is ever brought without a tap.
    pub async fn set_cloud_auto(&self, on: bool) -> Result<()> {
        let payload = serde_json::json!({ "on": on });
        self.host.call::<()>("setDriveAuto", payload).await?;
        auto::forget(&self.host.private_folder()?);
        Ok(())
    }

    /// Sends the version in place of one save, or of all of them. One that fails does not
    /// stop the others, unless they would fail in the same way.
    pub async fn cloud_send(self: &Arc<Self>, save_id: Option<String>) -> Result<CloudSent> {
        let engine = self.clone();
        self.own(async move { engine.cloud_send_now(save_id).await })
            .await
    }

    async fn cloud_send_now(self: &Arc<Self>, save_id: Option<String>) -> Result<CloudSent> {
        let shelf = self.cloud.account()?.shelf();
        let listing = self.mailbox().await?.list(&shelf).await.map_err(explain)?;
        let (catalog, histories) = self.link().await?.histories().await?;
        let (versions, unread) = to_send(catalog, save_id.as_deref())?;
        let mut told = CloudSent {
            unread,
            ..CloudSent::default()
        };
        let mut stopped = None;
        for version in versions {
            let save_id = version.save.id.clone();
            let sent = match &stopped {
                Some(reason) => Err(String::clone(reason)),
                None => match self.send_one(&shelf, &listing, &histories, version).await {
                    Ok(sent) => Ok(sent),
                    Err(Unsent::Here(reason)) => Err(reason),
                    Err(Unsent::There(error)) => {
                        let is_for_all = matches!(
                            error,
                            MailError::Shelf(ShelfError::Offline | ShelfError::NeedsPerson)
                        );
                        let reason = explain(error);
                        stopped = is_for_all.then(|| reason.clone());
                        Err(reason)
                    }
                },
            };
            match sent {
                Ok(Sent::Done) => told.sent.push(save_id),
                Ok(Sent::Already) => told.already.push(save_id),
                Err(reason) => told.failures.push(CloudFailure { save_id, reason }),
            }
        }
        if !told.sent.is_empty() {
            clean(self.mailbox().await?, &shelf, &told.sent).await;
        }
        let went = [&told.sent[..], &told.already].concat();
        let is_all = told.failures.is_empty() && told.unread.is_empty();
        auto::went_by_hand(&self.host.private_folder()?, &went, is_all);
        Ok(told)
    }

    async fn send_one(
        self: &Arc<Self>,
        shelf: &Arc<dyn Shelf>,
        listing: &Listing,
        histories: &Histories,
        version: Version,
    ) -> std::result::Result<Sent, Unsent> {
        let Version { save, fingerprint } = version;
        // What does not open is no backup.
        let is_whole = !matches!(
            save.warning,
            Some(Warning::Incomplete | Warning::Unreadable)
        );
        let Some(fingerprint) = fingerprint.filter(|_| is_whole) else {
            return Err(Unsent::Here(UNREADABLE.into()));
        };
        let mailbox = self.mailbox().await?;
        if mailbox
            .is_sent(shelf, listing, &save.id, &fingerprint)
            .await?
        {
            return Ok(Sent::Already);
        }
        let link = self.link().await?;
        let files = link.take_out(&save.id, &fingerprint).await?;
        let history = histories.get(&save.id);
        let package = Package {
            phone: mailbox.phone().clone(),
            ancestors: history.map_or_else(Vec::new, |history| history.ancestors().to_vec()),
            save,
            fingerprint,
            files,
        };
        Ok(mailbox.send(shelf, listing, package).await?)
    }

    /// Everything on Drive, compared with what this phone has.
    pub async fn cloud_list(self: &Arc<Self>) -> Result<CloudList> {
        let shelf = self.cloud.account()?.shelf();
        let mailbox = self.mailbox().await?;
        let listing = mailbox.list(&shelf).await.map_err(explain)?;
        let link = self.link().await?;
        let (catalog, _) = link.histories().await?;
        for version in &listing.versions {
            // Only counts for the version in place.
            link.learn(&version.save.id, &version.fingerprint, &version.ancestors)?;
        }
        let (_, histories) = link.histories().await?;
        Ok(arrange(listing, &catalog, &histories, &mailbox.phone().id))
    }

    /// Brings a version of [`CloudList`] to wait here. It is also in [`Engine::arrivals`]
    /// from now on, and only [`Engine::use_arrival`] puts it in place.
    pub async fn cloud_fetch(self: &Arc<Self>, version_id: String) -> Result<Arrival> {
        let shelf = self.cloud.account()?.shelf();
        let mailbox = self.mailbox().await?;
        let package = mailbox.fetch(&shelf, &version_id).await.map_err(explain)?;
        self.link().await?.keep_fetched(package).await
    }
}

enum Unsent {
    /// Ready for the person to read.
    Here(String),
    There(MailError),
}

impl From<String> for Unsent {
    fn from(reason: String) -> Self {
        Self::Here(reason)
    }
}

impl From<MailError> for Unsent {
    fn from(error: MailError) -> Self {
        Self::There(error)
    }
}

fn arrange(listing: Listing, catalog: &Catalog, histories: &Histories, me: &str) -> CloudList {
    let mut last: HashMap<(String, String), u64> = HashMap::new();
    for version in &listing.versions {
        let key = (version.phone.id.clone(), version.save.id.clone());
        let number = last.entry(key).or_default();
        *number = version.number.max(*number);
    }
    let versions = listing.versions.into_iter().map(|version| {
        let save = version.save;
        let is_it = |here: &&Version| here.save.id == save.id;
        let untouched = catalog.untouched.iter().find(is_it);
        let here = catalog.versions.iter().find(is_it).or(untouched);
        let is_known = match here {
            Some(here) => here.fingerprint.is_some(),
            None => catalog.complete.contains(&save.game),
        };
        let history = histories.get(&save.id).cloned().unwrap_or_default();
        let has_progress = kind_of(&save.id).is_some_and(SaveKind::has_progress);
        let standing = match history.relation(&version.fingerprint, &version.ancestors) {
            _ if !is_known => Standing::Question,
            Relation::Same => Standing::Same,
            _ if untouched.is_some() => Standing::Question,
            // Nothing tells which of the two went further.
            Relation::New | Relation::After if here.is_some() && !has_progress => {
                Standing::Question
            }
            Relation::New | Relation::After => Standing::News,
            Relation::Before => Standing::Late,
            Relation::Left | Relation::Apart | Relation::Gone => Standing::Question,
        };
        let key = (version.phone.id.clone(), save.id.clone());
        CloudVersion {
            is_mine: version.phone.id == me,
            is_latest: last.get(&key) == Some(&version.number),
            standing,
            id: version.id,
            phone: version.phone,
            save,
            fingerprint: version.fingerprint,
            sent_at: version.sent_at,
        }
    });
    let mut versions: Vec<_> = versions.collect();
    let game = |version: &CloudVersion| Game::ALL.iter().position(|g| *g == version.save.game);
    versions.sort_by(|a, b| {
        (game(a), &a.save.id, b.sent_at, &a.id).cmp(&(game(b), &b.save.id, a.sent_at, &b.id))
    });
    CloudList {
        versions,
        unread: listing.unread,
    }
}

/// The versions to be sent, never none, and the games that may have others.
pub(crate) fn to_send(
    catalog: Catalog,
    save_id: Option<&str>,
) -> Result<(Vec<Version>, Vec<Game>)> {
    let Catalog {
        mut versions,
        mut unread,
        ..
    } = catalog;
    if let Some(save_id) = save_id {
        versions.retain(|version| version.save.id == save_id);
        unread.clear();
    }
    if !versions.is_empty() {
        return Ok((versions, unread));
    }
    Err(match save_id {
        Some(_) => NO_SAVE,
        None if unread.is_empty() => NO_SAVES,
        None => NO_FOLDER,
    }
    .into())
}

#[cfg(test)]
mod tests {
    use heimdall_cloud::Offered;
    use heimdall_types::{Peer, Save};

    use super::*;

    const WORLD: &str = "terraria/Worlds/earth.wld";

    fn save(id: &str) -> Save {
        Save {
            id: id.into(),
            game: Game::Terraria,
            kind: SaveKind::World,
            name: "Earth".into(),
            saved_at: 1,
            size: 1,
            details: None,
            warning: None,
        }
    }

    fn offered(phone: &str, number: u64, fingerprint: &str, ancestors: &[&str]) -> Offered {
        Offered {
            id: format!("{phone}{number}"),
            phone: Peer {
                id: phone.into(),
                name: phone.into(),
            },
            number,
            save: save(WORLD),
            fingerprint: fingerprint.into(),
            ancestors: ancestors.iter().map(|old| (*old).into()).collect(),
            sent_at: number,
        }
    }

    #[test]
    fn the_list_says_what_each_version_is_to_the_one_here() {
        let listing = Listing {
            versions: vec![
                offered("a", 1, "one", &[]),
                offered("a", 2, "two", &["one"]),
                offered("b", 3, "three", &["two", "one"]),
                offered("c", 4, "other", &["one"]),
            ],
            unread: 2,
        };
        let mut histories = Histories::default();
        for now in ["one", "two"] {
            let history = histories.entry(WORLD.into()).or_default();
            history.observe(Some(now));
        }
        let version = Version {
            save: save(WORLD),
            fingerprint: Some("two".into()),
        };
        let mut catalog = Catalog {
            versions: vec![version],
            complete: vec![Game::Terraria],
            unread: vec![],
            untouched: vec![],
        };
        let list = arrange(listing.clone(), &catalog, &histories, "a");
        let told: Vec<_> = list
            .versions
            .iter()
            .map(|v| (v.id.as_str(), v.standing, v.is_mine, v.is_latest))
            .collect();
        assert_eq!(
            told,
            [
                ("c4", Standing::Question, false, true),
                ("b3", Standing::News, false, true),
                ("a2", Standing::Same, true, true),
                ("a1", Standing::Late, true, false),
            ]
        );
        assert_eq!(list.unread, 2);
        // Without being able to read the one here, nothing is sure.
        catalog.versions[0].fingerprint = None;
        let list = arrange(listing, &catalog, &histories, "a");
        let is_question = |v: &CloudVersion| v.standing == Standing::Question;
        assert!(list.versions.iter().all(is_question));
    }

    #[test]
    fn a_newer_version_of_a_game_without_a_reader_is_a_question() {
        let id = "invented/worlds/oak";
        let version = |print: &str| {
            let mut offered = offered("b", 2, print, &["one"]);
            offered.ancestors.retain(|old| old != print);
            offered.save.id = id.into();
            offered.save.game = Game::Invented;
            offered
        };
        let listing = |print| Listing {
            versions: vec![version(print)],
            unread: 0,
        };
        let mut histories = Histories::default();
        let history = histories.entry(id.into()).or_default();
        history.observe(Some("one"));
        let mut catalog = Catalog {
            versions: vec![Version {
                save: version("one").save,
                fingerprint: Some("one".into()),
            }],
            complete: vec![Game::Invented],
            unread: vec![],
            untouched: vec![],
        };
        let standing = |print, catalog: &Catalog, histories: &Histories| {
            arrange(listing(print), catalog, histories, "a").versions[0].standing
        };
        assert_eq!(standing("two", &catalog, &histories), Standing::Question);
        assert_eq!(standing("one", &catalog, &histories), Standing::Same);
        // Here, but with nothing of the person inside.
        let none = Histories::default();
        catalog.untouched = std::mem::take(&mut catalog.versions);
        assert_eq!(standing("two", &catalog, &none), Standing::Question);
        // On a phone that never had it, there is nothing to lose.
        catalog.untouched.clear();
        assert_eq!(standing("two", &catalog, &none), Standing::News);
    }
}
