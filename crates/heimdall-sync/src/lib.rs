//! Pairs two phones and keeps their saves equal over an encrypted connection.
//!
//! Runs in the app's own process, without Tauri or Android: the phone comes in
//! through [`Phone`], so two of them can talk to each other in a test.

use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use heimdall_types::{
    Catalog, Choice, Invitation, LinkState, Parcel, Peer, Plan, Report, Restored,
};

/// Errors are ready for the person to read.
pub type Result<T> = std::result::Result<T, String>;

/// What the connection needs from the phone it runs on.
pub trait Phone: Send + Sync + 'static {
    /// How this phone introduces itself.
    fn name(&self) -> String;
    fn catalog(&self) -> impl Future<Output = Result<Catalog>> + Send;
    fn stage(&self, save_id: &str) -> impl Future<Output = Result<Parcel>> + Send;
    fn install(
        &self,
        parcel_id: &str,
        expected: Option<&str>,
    ) -> impl Future<Output = Result<Restored>> + Send;
    /// Makes this phone findable by the paired one while the app is on screen.
    fn announce(&self, id: &str, port: u16) -> impl Future<Output = Result<()>> + Send;
    /// Where the phone announced as `id` may be. Empty when not found in time.
    fn find(&self, id: &str) -> impl Future<Output = Result<Vec<SocketAddr>>> + Send;
    /// Addresses of this phone that the other one may reach.
    fn addresses(&self) -> impl Future<Output = Result<Vec<std::net::IpAddr>>> + Send;
    fn show(&self, state: LinkState);
}

/// Folders of the app. The parcels are shared with the privileged process.
pub struct Folders {
    /// Private to the app: keys, the paired phone and what was last synced.
    pub private: PathBuf,
    pub outbox: PathBuf,
    pub inbox: PathBuf,
}

pub struct Link<P> {
    _phone: P,
    _folders: Folders,
}

impl<P: Phone> Link<P> {
    /// Reads the identity of this phone, or creates it the first time.
    pub fn open(_phone: P, _folders: Folders) -> Result<Self> {
        todo!()
    }

    pub fn peer(&self) -> Option<Peer> {
        todo!()
    }

    /// Listens for the paired phone while the app is on screen.
    pub async fn resume(&self) -> Result<()> {
        todo!()
    }

    /// Stops listening once any copy under way ends.
    pub async fn pause(&self) {
        todo!()
    }

    /// Replaces any earlier invitation.
    pub async fn invite(&self) -> Result<Invitation> {
        todo!()
    }

    /// Waits for the other phone to accept the current invitation.
    pub async fn wait_for_peer(&self) -> Result<Peer> {
        todo!()
    }

    /// Accepts the invitation whose QR code says `text`.
    pub async fn accept(&self, _text: &str) -> Result<Peer> {
        todo!()
    }

    /// Ends the invitation or the search under way.
    pub fn cancel(&self) {
        todo!()
    }

    /// Unpairs. The backups and the saves stay.
    pub fn forget(&self) -> Result<()> {
        todo!()
    }

    /// Connects to the paired phone and compares both.
    pub async fn compare(&self) -> Result<Plan> {
        todo!()
    }

    /// Copies what the plan decided and what the person chose, one save at a time.
    /// A save that fails does not stop the others.
    pub async fn sync(&self, _plan_id: &str, _choices: &[Choice]) -> Result<Report> {
        todo!()
    }
}

/// Where the parcel `id` lives. `None` if `id` is not a plain name.
pub fn parcel_folder(_box_folder: &Path, _id: &str) -> Option<PathBuf> {
    todo!()
}
