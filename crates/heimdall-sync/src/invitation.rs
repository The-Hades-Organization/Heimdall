//! The invitation being shown. It pairs one phone, once, and expires.

use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use heimdall_types::Peer;
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until, timeout};

use crate::inner::lock;
use crate::store::Key;
use crate::{Result, messages};

type Outcome = watch::Sender<Option<Result<Peer>>>;

struct Open {
    secret: Key,
    port: u16,
    until: Instant,
    /// Milliseconds since 1970: `until` stops while the phone sleeps.
    expires_at: u64,
    is_used: bool,
    outcome: Outcome,
}

impl Open {
    fn is_valid(&self) -> bool {
        !self.is_used && Instant::now() < self.until && now() < self.expires_at
    }
}

#[derive(Default)]
pub struct Invitations(Mutex<Option<Open>>);

impl Invitations {
    /// Replaces the earlier one. Returns when it expires.
    pub fn open(&self, secret: Key, port: u16, lasts: Duration) -> u64 {
        let expires_at = now().saturating_add(lasts.as_millis() as u64);
        *lock(&self.0) = Some(Open {
            secret,
            port,
            until: Instant::now() + lasts,
            expires_at,
            is_used: false,
            outcome: watch::Sender::new(None),
        });
        expires_at
    }

    pub fn close(&self) {
        *lock(&self.0) = None;
    }

    /// The code that was shown says a port that is no longer in use.
    pub fn close_unless_on(&self, port: u16) {
        lock(&self.0).take_if(|open| open.port != port);
    }

    pub fn secret(&self) -> Option<Key> {
        let open = lock(&self.0);
        open.as_ref()
            .filter(|open| open.is_valid())
            .map(|open| open.secret)
    }

    /// Only the first phone to arrive with a valid secret gets the outcome.
    pub fn take(&self, secret: &Key) -> Option<Outcome> {
        let mut open = lock(&self.0);
        let open = open
            .as_mut()
            .filter(|open| open.is_valid() && open.secret == *secret)?;
        open.is_used = true;
        Some(open.outcome.clone())
    }

    /// `grace` is for a phone that arrived just before the end.
    pub async fn wait(&self, grace: Duration) -> Result<Peer> {
        let (mut outcome, until) = {
            let open = lock(&self.0);
            let open = open.as_ref().ok_or(messages::NO_INVITATION)?;
            (open.outcome.subscribe(), open.until)
        };
        let mut finished = async || match outcome.wait_for(Option::is_some).await {
            Ok(outcome) => outcome.clone(),
            Err(_) => Some(Err(messages::INVITATION_REPLACED.into())),
        };
        let result = tokio::select! {
            result = finished() => result,
            () = sleep_until(until) => None,
        };
        let is_used = || lock(&self.0).as_ref().is_some_and(|open| open.is_used);
        let result = match result {
            None if is_used() => timeout(grace, finished()).await.ok().flatten(),
            result => result,
        };
        result.unwrap_or_else(|| Err(messages::INVITATION_EXPIRED.into()))
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}
