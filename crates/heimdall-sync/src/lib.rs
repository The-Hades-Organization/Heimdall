//! Pairs two phones and keeps their saves equal over an encrypted connection.
//!
//! Runs in the app's own process, without Tauri or Android: the phone comes in
//! through [`Phone`], so two of them can talk to each other in a test.

mod arrivals;
mod courier;
mod fetched;
mod hex;
mod inner;
mod invitation;
mod lead;
mod ledger;
mod messages;
mod pack;
mod pair;
mod parcel;
mod plan;
mod qr;
mod queue;
mod reach;
mod ready;
mod secure;
mod serve;
mod store;
#[cfg(test)]
mod tests;
mod turns;
mod view;
mod wire;

use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use heimdall_cloud::{File, Histories, Package};
use heimdall_types::{
    Arrival, Catalog, Choice, Copied, Invitation, LinkState, Parcel, Peer, Plan, Report, Restored,
};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

pub use courier::{Courier, Delivered, Visit};
pub use fetched::{Lineage, forget_past, restore_ended};
pub use parcel::clear;
pub use queue::{Queue, SETTLE};
pub use ready::Ready;

use inner::{Inner, Limits};
use serve::Listener;

/// Errors are ready for the person to read.
pub type Result<T> = std::result::Result<T, String>;

/// For each call to [`Phone`] that reads or replaces saves. Whoever implements it should
/// give up earlier, because it knows better what went wrong.
pub const CALL_LIMIT: Duration = Duration::from_secs(4 * 60);

/// Of what is kept in each folder of [`Ready`], counting each save twice: as it is and
/// compressed.
pub const MAX_KEPT: u64 = 128 * 1024 * 1024;

/// What the connection needs from the phone it runs on.
pub trait Phone: Send + Sync + 'static {
    /// How this phone introduces itself.
    fn name(&self) -> String;
    fn catalog(&self) -> impl Future<Output = Result<Catalog>> + Send;
    /// Copies a save to the outbox. `None` only if the version in place is still `known`,
    /// by every check that the copy would go through.
    fn stage(
        &self,
        save_id: &str,
        known: Option<&str>,
    ) -> impl Future<Output = Result<Option<Parcel>>> + Send;
    /// The same, of a save about to be replaced. Failing only makes the copy slower, so
    /// the person does not hear of it.
    fn stage_base(
        &self,
        save_id: &str,
        known: Option<&str>,
    ) -> impl Future<Output = Result<Option<Parcel>>> + Send {
        self.stage(save_id, known)
    }
    /// Whether a received parcel is a whole `save_id`, before it gets anywhere near the
    /// games. A format that Heimdall does not know is no reason to refuse it.
    fn check(&self, save_id: &str, parcel_id: &str) -> impl Future<Output = Result<()>> + Send;
    /// The same, for a parcel that nobody here saw being made. Gives the fingerprint that
    /// it will have once in place, from its content.
    fn identify(
        &self,
        save_id: &str,
        parcel_id: &str,
    ) -> impl Future<Output = Result<String>> + Send;
    /// Refused if the parcel carries a save other than `save_id`.
    fn install(
        &self,
        save_id: &str,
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
    /// The other phone left a version here: see [`Link::arrivals`].
    fn arrived(&self) {}
}

/// Folders of the app. The parcels are shared with the privileged process.
pub struct Folders {
    /// Private to the app: keys, the paired phone and what was last synced.
    pub private: PathBuf,
    pub outbox: PathBuf,
    pub inbox: PathBuf,
    /// Private too: see [`Ready`].
    pub ready: PathBuf,
    /// Private: versions left by the other phone.
    pub arrived: PathBuf,
}

/// Everything but [`Link::open`] must be called inside a Tokio runtime.
pub struct Link<P: Phone> {
    inner: Arc<Inner<P>>,
    /// Dropped with this, it stops listening.
    listener: Mutex<Option<Listener>>,
}

impl<P: Phone> Link<P> {
    /// Reads the identity of this phone, or creates it the first time.
    pub fn open(phone: P, folders: Folders) -> Result<Self> {
        Self::open_with(phone, folders, Limits::default())
    }

    fn open_with(phone: P, folders: Folders, limits: Limits) -> Result<Self> {
        Ok(Self {
            inner: Arc::new(Inner::open(phone, folders, limits)?),
            listener: Mutex::new(None),
        })
    }

    pub fn peer(&self) -> Option<Peer> {
        self.inner.paired().map(|paired| paired.peer())
    }

    /// Listens for the paired phone while the app is on screen.
    pub async fn resume(&self) -> Result<()> {
        let is_paired = self.peer().is_some();
        if is_paired || self.inner.invitations.secret().is_some() {
            self.listen().await?;
        }
        if is_paired {
            self.inner.announce().await?;
        }
        Ok(())
    }

    /// Stops listening before it returns. A copy under way goes on, even if the
    /// handle, which ends with it, is dropped.
    pub async fn pause(&self) -> JoinHandle<()> {
        let sessions = match self.listener.lock().await.take() {
            Some(listener) => listener.stop().await,
            None => None,
        };
        tokio::spawn(async move {
            if let Some(sessions) = sessions {
                sessions.finish().await;
            }
        })
    }

    /// Replaces any earlier invitation.
    pub async fn invite(&self) -> Result<Invitation> {
        let port = self.listen().await?;
        self.inner.invite(port).await
    }

    /// Waits for the other phone to accept the current invitation.
    pub async fn wait_for_peer(&self) -> Result<Peer> {
        self.inner.invitations.wait(self.inner.limits.reply).await
    }

    /// Accepts the invitation whose QR code says `text`.
    pub async fn accept(&self, text: &str) -> Result<Peer> {
        // First of all, so that the other phone learns where to find this one.
        self.listen().await?;
        let peer = self.inner.accept(text).await?;
        // The app announces again each time it comes back to the screen.
        if let Err(message) = self.inner.announce().await {
            eprintln!("announce: {message}");
        }
        Ok(peer)
    }

    /// Ends the invitation or the search under way. A copy that already started
    /// goes on to the end.
    pub fn cancel(&self) {
        self.inner.invitations.close();
        self.inner.cancelled.send_modify(|count| *count += 1);
    }

    /// Unpairs. The backups and the saves stay.
    pub fn forget(&self) -> Result<()> {
        self.inner.set_paired(None)
    }

    /// Connects to the paired phone and compares both.
    pub async fn compare(&self) -> Result<Plan> {
        self.inner.compare().await
    }

    /// Copies what the plan decided and what the person chose, one save at a time.
    /// A save that fails does not stop the others.
    pub async fn sync(&self, plan_id: &str, choices: &[Choice]) -> Result<Report> {
        self.inner.sync(plan_id, choices).await
    }

    /// This phone, as the other ones know it.
    pub fn me(&self) -> Peer {
        self.inner.me()
    }

    /// The saves in place, and what each came after.
    pub async fn histories(&self) -> Result<(Catalog, Histories)> {
        self.inner.histories().await
    }

    /// To be called before anything but this connection replaces a save, such as a restored
    /// backup. After an error it must not happen: nobody would know that the version put in
    /// place did not come after the other.
    pub fn before_replacing(&self) -> Result<()> {
        self.inner.doubt()
    }

    /// And once it is surely over, whatever became of it.
    pub async fn after_replacing(&self) -> Result<()> {
        self.inner.trust().await
    }

    /// Another phone has the version in place too, and knows more of what it came after.
    pub fn learn(&self, save_id: &str, fingerprint: &str, ancestors: &[String]) -> Result<()> {
        self.inner.learn_past(save_id, fingerprint, ancestors)
    }

    /// The files of the version in place, if it is still the one with `fingerprint`.
    pub async fn take_out(&self, save_id: &str, fingerprint: &str) -> Result<Vec<File>> {
        self.inner.take_out(save_id, fingerprint).await
    }

    /// A version that did not come from the paired phone. Checks it and leaves it waiting
    /// among [`Self::arrivals`], in place of any other of the same save that came this way.
    pub async fn keep_fetched(&self, package: Package) -> Result<Arrival> {
        self.inner.keep_fetched(package).await
    }

    /// Versions that came from another phone, for the person to decide.
    pub async fn arrivals(&self) -> Result<Vec<Arrival>> {
        self.inner.arrivals().await
    }

    /// Puts one in place. Only for when the person asks.
    pub async fn use_arrival(&self, arrival: &Arrival) -> Result<Copied> {
        self.inner.use_arrival(arrival).await
    }

    pub fn drop_arrival(&self, save_id: &str, fingerprint: &str) -> Result<()> {
        self.inner.drop_arrival(save_id, fingerprint)
    }

    async fn listen(&self) -> Result<u16> {
        let mut listener = self.listener.lock().await;
        if let Some(running) = listener.as_ref().filter(|running| running.is_running()) {
            return Ok(running.port);
        }
        let started = Listener::start(&self.inner).await?;
        let port = started.port;
        self.inner.invitations.close_unless_on(port);
        *listener = Some(started);
        Ok(port)
    }
}

/// Whether the phone with this private folder has a pair, without opening the connection.
pub fn is_paired(private: &Path) -> bool {
    private.is_dir()
        && store::Store::open(private.to_owned())
            .and_then(|store| store.paired())
            .is_ok_and(|paired| paired.is_some())
}

/// Where the parcel `id` lives. `None` if `id` is not a plain name.
pub fn parcel_folder(box_folder: &Path, id: &str) -> Option<PathBuf> {
    wire::is_plain_name(id).then(|| box_folder.join(id))
}
