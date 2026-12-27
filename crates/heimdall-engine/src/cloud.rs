//! What an interface can ask of the saves on Drive. Nothing here replaces a save: what is
//! fetched waits among the arrivals, for [`Engine::use_arrival`].

use std::sync::Arc;

use heimdall_cloud::{Account, AccountState};
use heimdall_types::{Arrival, CloudList, CloudSent, CloudState};

use crate::{Engine, Host};

type Result<T> = std::result::Result<T, String>;

const NO_ACCOUNT: &str = "Este celular não consegue usar o Google Drive. \
     A cópia direta entre os celulares continua funcionando.";
const NOT_YET: &str = "Ainda não dá para fazer isso nesta versão.";

pub struct Cloud {
    account: Option<Arc<dyn Account>>,
}

impl Cloud {
    pub fn new(account: Option<Arc<dyn Account>>) -> Self {
        Self { account }
    }

    fn account(&self) -> Result<&Arc<dyn Account>> {
        self.account.as_ref().ok_or_else(|| NO_ACCOUNT.into())
    }
}

impl<H: Host> Engine<H> {
    /// Does not use the network.
    pub async fn cloud_state(self: &Arc<Self>) -> Result<CloudState> {
        let Ok(account) = self.cloud.account() else {
            return Ok(CloudState::Unavailable);
        };
        Ok(match account.state().await.map_err(|_| NOT_YET)? {
            AccountState::Unavailable => CloudState::Unavailable,
            AccountState::SignedOut => CloudState::SignedOut,
            AccountState::NeedsPerson => CloudState::NeedsPerson,
            AccountState::SignedIn => CloudState::SignedIn,
        })
    }

    /// Shows the screens of Google. Only for a tap.
    pub async fn cloud_sign_in(self: &Arc<Self>) -> Result<()> {
        Err(NOT_YET.into())
    }

    /// Only on this phone. Deletes nothing.
    pub async fn cloud_sign_out(self: &Arc<Self>) -> Result<()> {
        Err(NOT_YET.into())
    }

    /// Sends the version in place of one save, or of all of them. One that fails does not
    /// stop the others.
    pub async fn cloud_send(self: &Arc<Self>, _save_id: Option<String>) -> Result<CloudSent> {
        Err(NOT_YET.into())
    }

    /// Everything on Drive, compared with what this phone has.
    pub async fn cloud_list(self: &Arc<Self>) -> Result<CloudList> {
        Err(NOT_YET.into())
    }

    /// Brings a version of [`CloudList`] to wait here. It is also in [`Engine::arrivals`]
    /// from now on, and only [`Engine::use_arrival`] puts it in place.
    pub async fn cloud_fetch(self: &Arc<Self>, _version_id: String) -> Result<Arrival> {
        Err(NOT_YET.into())
    }
}
