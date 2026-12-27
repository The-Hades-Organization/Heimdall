//! This phone, as the connection with the other one sees it.

use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use heimdall_core::transfer::{self, INBOX};
use heimdall_sync::{Phone, Result};
use heimdall_types::{Catalog, Game, LinkState, Parcel, Reply, Request, Restored};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::json;

use crate::access::Failure;
use crate::commands::{parse_list, parse_or};
use crate::{Engine, Event, Host};

const UNREADABLE_PARCEL: &str = "O Heimdall não entendeu a resposta ao preparar o save para envio. \
     Nada foi alterado. Atualize o app e tente de novo.";
const UNCHECKED_PARCEL: &str = "O Heimdall não conseguiu conferir o save recebido. Nada foi \
     alterado. Atualize o app e tente de novo.";
/// The save may already have been replaced, so this cannot deny it.
const UNREADABLE_INSTALL: &str = "O Heimdall não sabe se a gravação do save terminou. \
     Confira o save na lista antes de abrir o jogo.";

#[derive(Deserialize)]
struct About {
    name: String,
    addresses: Vec<IpAddr>,
}

#[derive(Deserialize)]
struct Found {
    addresses: Vec<SocketAddr>,
}

/// The game that stopped this phone from copying during the sync under way.
#[derive(Default)]
pub struct OpenHere(Mutex<Option<Game>>);

impl OpenHere {
    pub fn take(&self) -> Option<Game> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    fn note(&self, json: &str) {
        if let Ok(Reply::<IgnoredAny>::GameOpen { game, .. }) = serde_json::from_str(json) {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(game);
        }
    }
}

pub struct AndroidPhone<H: Host> {
    engine: Arc<Engine<H>>,
    name: String,
}

impl<H: Host> AndroidPhone<H> {
    pub async fn new(engine: Arc<Engine<H>>) -> Result<Self> {
        let about: About = engine.host.call("phone", ()).await?;
        Ok(Self {
            engine,
            name: about.name,
        })
    }
}

impl<H: Host> Phone for AndroidPhone<H> {
    fn name(&self) -> String {
        self.name.clone()
    }

    async fn catalog(&self) -> Result<Catalog> {
        parse_list(&self.engine.ask(&Request::Catalog).await?)
    }

    async fn stage(&self, save_id: &str, known: Option<&str>) -> Result<Option<Parcel>> {
        let json = self.engine.ask(&stage(save_id, known)).await?;
        self.engine.open_here.note(&json);
        parse_staged(&json, known)
    }

    /// Without noting an open game: if it still is open later, the install says so.
    async fn stage_base(&self, save_id: &str, known: Option<&str>) -> Result<Option<Parcel>> {
        parse_staged(&self.engine.ask(&stage(save_id, known)).await?, known)
    }

    /// In the app itself, which owns the inbox: another trip to the privileged process
    /// would only read the same files.
    async fn check(&self, save_id: &str, parcel_id: &str) -> Result<()> {
        let (save_id, parcel_id) = (save_id.to_owned(), parcel_id.to_owned());
        let check = move || transfer::check(Path::new(INBOX), &save_id, &parcel_id);
        let checked = self.engine.host.runtime().spawn_blocking(check).await;
        checked.unwrap_or_else(|error| {
            eprintln!("check of a received save: {error}");
            Err(UNCHECKED_PARCEL.into())
        })
    }

    async fn identify(&self, save_id: &str, parcel_id: &str) -> Result<String> {
        let (save_id, parcel_id) = (save_id.to_owned(), parcel_id.to_owned());
        let identify = move || transfer::identify(Path::new(INBOX), &save_id, &parcel_id);
        let found = self.engine.host.runtime().spawn_blocking(identify).await;
        found.unwrap_or_else(|error| {
            eprintln!("check of a save from elsewhere: {error}");
            Err(UNCHECKED_PARCEL.into())
        })
    }

    async fn install(
        &self,
        save_id: &str,
        parcel_id: &str,
        expected: Option<&str>,
    ) -> Result<Restored> {
        let request = Request::Install {
            save_id: save_id.into(),
            parcel_id: parcel_id.into(),
            expected: expected.map(Into::into),
        };
        let json = self.engine.ask(&request).await;
        if let Ok(json) = &json {
            self.engine.open_here.note(json);
        }
        parse_installed(json)
    }

    async fn announce(&self, id: &str, port: u16) -> Result<()> {
        let payload = json!({ "id": id, "port": port });
        self.engine.host.call("announce", payload).await
    }

    async fn find(&self, id: &str) -> Result<Vec<SocketAddr>> {
        let found: Found = self.engine.host.call("find", json!({ "id": id })).await?;
        Ok(found.addresses)
    }

    async fn addresses(&self) -> Result<Vec<IpAddr>> {
        let about: About = self.engine.host.call("phone", ()).await?;
        Ok(about.addresses)
    }

    fn arrived(&self) {
        self.engine.host.tell(Event::Arrival);
    }

    fn show(&self, state: LinkState) {
        let connection = &self.engine.connection;
        connection
            .copies()
            .observe(&state, || connection.presence().cover());
        // Before the event, so that whoever asks after hearing it gets no older one.
        connection.state().send_replace(state.clone());
        self.engine.host.tell(Event::Link(state));
    }
}

fn stage(save_id: &str, known: Option<&str>) -> Request {
    let save_id = save_id.into();
    match known {
        Some(known) => Request::StageUnless {
            save_id,
            known: known.into(),
        },
        None => Request::Stage { save_id },
    }
}

fn parse_staged(json: &str, known: Option<&str>) -> Result<Option<Parcel>> {
    match known {
        Some(_) => parse_or(json, UNREADABLE_PARCEL),
        None => parse_or(json, UNREADABLE_PARCEL).map(Some),
    }
}

fn parse_installed(json: std::result::Result<String, Failure>) -> Result<Restored> {
    parse_or(&json?, UNREADABLE_INSTALL)
}

/// One task applies every change, so that they reach Android in order.
pub async fn keep_screen_on_while_copying<H: Host>(engine: Arc<Engine<H>>) {
    let mut states = engine.connection.state().subscribe();
    let mut is_on = false;
    while states.changed().await.is_ok() {
        let on = matches!(*states.borrow_and_update(), LinkState::Copying { .. });
        if on == is_on {
            continue;
        }
        is_on = on;
        let payload = json!({ "on": on });
        if let Err(error) = engine.host.call::<()>("keepScreenOn", payload).await {
            eprintln!("link: screen: {error:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_from_kotlin_are_understood() {
        let about: About =
            serde_json::from_str(r#"{"name":"Galaxy","addresses":["192.168.0.7"]}"#).unwrap();
        assert_eq!(about.addresses, [IpAddr::from([192, 168, 0, 7])]);
        let found: Found =
            serde_json::from_str(r#"{"addresses":["192.168.0.7:4000","[fd00::1]:4000"]}"#).unwrap();
        assert!(found.addresses[0].is_ipv4() && found.addresses[1].is_ipv6());
        assert!(found.addresses.iter().all(|address| address.port() == 4000));
    }

    #[test]
    fn only_a_known_version_can_do_without_a_parcel() {
        let parcel = r#"{"ok":{"id":"a","fingerprint":"b","size":1}}"#;
        for known in [None, Some("b")] {
            let staged = parse_staged(parcel, known).unwrap();
            assert_eq!(staged.unwrap().id, "a");
        }
        let nothing = r#"{"ok":null}"#;
        assert_eq!(parse_staged(nothing, Some("b")), Ok(None));
        assert_eq!(parse_staged(nothing, None), Err(UNREADABLE_PARCEL.into()));
    }

    #[test]
    fn only_an_open_game_is_noted() {
        let open = OpenHere::default();
        open.note(r#"{"error":"O Terraria está aberto."}"#);
        open.note(r#"{"ok":{"id":"a"}}"#);
        assert_eq!(open.take(), None);
        open.note(r#"{"gameOpen":{"game":"terraria","reason":"reason"}}"#);
        assert_eq!(open.take(), Some(Game::Terraria));
        assert_eq!(open.take(), None);
    }

    #[test]
    fn an_install_without_a_clear_answer_is_uncertain() {
        let cut = parse_installed(Ok(r#"{"ok":{"replaced":"i"#.into()));
        assert_eq!(cut, Err(UNREADABLE_INSTALL.into()));
        let lost = parse_installed(Err(Failure::Unsure("reason".into())));
        assert_eq!(lost, Err("reason".into()));
        let told = parse_installed(Ok(r#"{"unsure":"reason"}"#.into()));
        assert_eq!(told, Err("reason".into()));
        assert!(!UNREADABLE_INSTALL.contains("Nada foi alterado"));
    }
}
