//! This phone, as the connection sees it: everything goes through the Kotlin bridge.

use std::net::{IpAddr, SocketAddr};

use heimdall_bridge::{Bridge, CallError};
use heimdall_sync::{Phone, Result};
use heimdall_types::{Catalog, LINK_EVENT, LinkState, Parcel, Restored};
use serde::Deserialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, State, Wry};

use crate::connection::Connection;
use crate::{RawReply, parse_list, parse_or};

const UNREADABLE_PARCEL: &str = "O Heimdall não entendeu a resposta ao preparar o save para envio. \
     Nada foi alterado. Atualize o app e tente de novo.";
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

pub struct AndroidPhone {
    app: AppHandle,
    name: String,
}

impl AndroidPhone {
    pub async fn new(app: AppHandle) -> Result<Self> {
        let about: About = app.state::<Bridge<Wry>>().call("phone", ()).await?;
        Ok(Self {
            app,
            name: about.name,
        })
    }

    fn bridge(&self) -> State<'_, Bridge<Wry>> {
        self.app.state()
    }
}

impl Phone for AndroidPhone {
    fn name(&self) -> String {
        self.name.clone()
    }

    async fn catalog(&self) -> Result<Catalog> {
        let raw: RawReply = self.bridge().call("catalog", ()).await?;
        parse_list(&raw.json)
    }

    async fn stage(&self, save_id: &str) -> Result<Parcel> {
        let payload = json!({ "id": save_id });
        let raw: RawReply = self.bridge().call("stage", payload).await?;
        parse_or(&raw.json, UNREADABLE_PARCEL)
    }

    async fn install(
        &self,
        save_id: &str,
        parcel_id: &str,
        expected: Option<&str>,
    ) -> Result<Restored> {
        let expected = expected.unwrap_or_default();
        let payload = json!({ "saveId": save_id, "id": parcel_id, "expected": expected });
        parse_installed(self.bridge().call("install", payload).await)
    }

    async fn announce(&self, id: &str, port: u16) -> Result<()> {
        let payload = json!({ "id": id, "port": port });
        Ok(self.bridge().call("announce", payload).await?)
    }

    async fn find(&self, id: &str) -> Result<Vec<SocketAddr>> {
        let found: Found = self.bridge().call("find", json!({ "id": id })).await?;
        Ok(found.addresses)
    }

    async fn addresses(&self) -> Result<Vec<IpAddr>> {
        let about: About = self.bridge().call("phone", ()).await?;
        Ok(about.addresses)
    }

    fn show(&self, state: LinkState) {
        let connection = self.app.state::<Connection>();
        connection
            .copies()
            .observe(&state, || connection.presence().cover());
        // Before the event, so that whoever asks after hearing it gets no older one.
        connection.state().send_replace(state.clone());
        if let Err(error) = self.app.emit(LINK_EVENT, state) {
            eprintln!("link: the interface missed a state: {error}");
        }
    }
}

/// Without an answer the save may already have been replaced, which the message of the
/// bridge does not say.
fn parse_installed(raw: std::result::Result<RawReply, CallError>) -> Result<Restored> {
    match raw {
        Ok(raw) => parse_or(&raw.json, UNREADABLE_INSTALL),
        Err(CallError::Refused(message)) => Err(message),
        Err(CallError::NoAnswer(_)) => Err(UNREADABLE_INSTALL.into()),
    }
}

/// One task applies every change, so that they reach Android in order.
pub async fn keep_screen_on_while_copying(app: AppHandle) {
    let mut states = app.state::<Connection>().state().subscribe();
    let mut is_on = false;
    while states.changed().await.is_ok() {
        let on = matches!(*states.borrow_and_update(), LinkState::Copying { .. });
        if on == is_on {
            continue;
        }
        is_on = on;
        let bridge = app.state::<Bridge<Wry>>();
        if let Err(error) = bridge.call::<()>("keepScreenOn", json!({ "on": on })).await {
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
    fn an_install_without_a_clear_answer_is_uncertain() {
        let raw = |json: &str| Ok(RawReply { json: json.into() });
        let unclear = [
            raw(r#"{"ok":{"replaced":"i"#),
            Err(CallError::NoAnswer("reason".into())),
        ];
        for reply in unclear {
            assert_eq!(parse_installed(reply), Err(UNREADABLE_INSTALL.into()));
        }
        let told = parse_installed(raw(r#"{"unsure":"reason"}"#));
        assert_eq!(told, Err("reason".into()));
        assert!(!UNREADABLE_INSTALL.contains("Nada foi alterado"));
    }
}
