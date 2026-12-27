//! Keeps the connection listening while the person is in the app, or a copy runs.

use std::time::Duration;

use tokio::sync::watch;
use tokio::time::timeout;

/// A new font size or a system prompt takes the app off the screen for an instant.
const AWAY_GRACE: Duration = Duration::from_secs(2);
/// The Wi-Fi or the permission may come while the app is open.
const RETRY: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug)]
struct State {
    on_screen: bool,
    /// Copies under way, and requests that cover the app with the camera or a
    /// permission prompt.
    covers: u32,
    /// Each one may change what there is to listen for.
    pairings: u32,
}

impl State {
    fn is_here(&self) -> bool {
        self.on_screen || self.covers > 0
    }
}

pub struct Presence(watch::Sender<State>);

/// Away, until someone says that the app is on the screen.
impl Default for Presence {
    fn default() -> Self {
        Self(watch::Sender::new(State {
            on_screen: false,
            covers: 0,
            pairings: 0,
        }))
    }
}

impl Presence {
    pub fn set_on_screen(&self, on_screen: bool) {
        self.0.send_modify(|state| state.on_screen = on_screen);
    }

    /// Counts as being in the app until the result is dropped.
    pub fn cover(&self) -> Cover {
        self.0.send_modify(|state| state.covers += 1);
        Cover(self.0.clone())
    }

    #[cfg(test)]
    pub fn is_here(&self) -> bool {
        self.0.borrow().is_here()
    }

    pub fn paired(&self) {
        self.0.send_modify(|state| state.pairings += 1);
    }
}

pub struct Cover(watch::Sender<State>);

impl Drop for Cover {
    fn drop(&mut self) {
        self.0.send_modify(|state| state.covers -= 1);
    }
}

pub trait Reception {
    /// May be called again while open.
    async fn open(&self) -> Result<(), String>;
    async fn close(&self);
}

/// One change at a time, each decided from the latest state, so that whatever
/// happens during one is made up for right after it.
pub async fn follow(presence: &Presence, reception: impl Reception) {
    let mut states = presence.0.subscribe();
    let mut may_be_open = false;
    let mut open_for = None;
    loop {
        let state = *states.borrow_and_update();
        if state.is_here() && open_for != Some(state.pairings) {
            may_be_open = true;
            if let Err(error) = reception.open().await {
                eprintln!("link: listen: {error}");
                // Running out of time is the point: it tries again.
                timeout(RETRY, states.changed()).await.ok();
                continue;
            }
            open_for = Some(state.pairings);
        } else if !state.is_here() && may_be_open {
            let back = timeout(AWAY_GRACE, states.wait_for(State::is_here));
            if back.await.is_ok() {
                continue;
            }
            reception.close().await;
            may_be_open = false;
            open_for = None;
        }
        if states.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use tokio::time::sleep;

    use super::*;

    const SLOW: Duration = Duration::from_secs(1);
    const LONG: Duration = Duration::from_secs(60);

    #[derive(Default)]
    struct Fake {
        calls: RefCell<Vec<&'static str>>,
        failures: Cell<u32>,
        is_open: Cell<bool>,
    }

    impl Reception for &Fake {
        async fn open(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("open");
            sleep(SLOW).await;
            if self.failures.get() > 0 {
                self.failures.set(self.failures.get() - 1);
                return Err("no network".into());
            }
            self.is_open.set(true);
            Ok(())
        }

        async fn close(&self) {
            self.calls.borrow_mut().push("close");
            sleep(SLOW).await;
            self.is_open.set(false);
        }
    }

    /// Time is simulated, so the waits take no time and always end in order.
    async fn run(fake: &Fake, person: impl AsyncFnOnce(&Presence)) {
        let presence = Presence::default();
        presence.set_on_screen(true);
        let story = async {
            sleep(LONG).await;
            person(&presence).await;
            sleep(LONG).await;
        };
        tokio::select! {
            () = follow(&presence, fake) => panic!("stopped following"),
            () = story => {}
        }
    }

    #[tokio::test(start_paused = true)]
    async fn leaving_closes_and_coming_back_opens() {
        let fake = Fake::default();
        run(&fake, async |presence| {
            presence.set_on_screen(false);
            sleep(LONG).await;
            assert!(!fake.is_open.get());
            presence.set_on_screen(true);
        })
        .await;
        assert_eq!(*fake.calls.borrow(), ["open", "close", "open"]);
        assert!(fake.is_open.get());
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_opens_before_the_app_is_on_the_screen() {
        let (fake, presence) = (Fake::default(), Presence::default());
        let story = async {
            sleep(LONG).await;
            presence.paired();
            sleep(LONG).await;
        };
        tokio::select! {
            () = follow(&presence, &fake) => panic!("stopped following"),
            () = story => {}
        }
        assert!(fake.calls.borrow().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn an_instant_away_changes_nothing() {
        let fake = Fake::default();
        run(&fake, async |presence| {
            presence.set_on_screen(false);
            sleep(AWAY_GRACE / 2).await;
            presence.set_on_screen(true);
        })
        .await;
        assert_eq!(*fake.calls.borrow(), ["open"]);
    }

    #[tokio::test(start_paused = true)]
    async fn coming_back_during_the_closing_ends_open() {
        let fake = Fake::default();
        run(&fake, async |presence| {
            presence.set_on_screen(false);
            sleep(AWAY_GRACE + SLOW / 2).await;
            presence.set_on_screen(true);
        })
        .await;
        assert_eq!(*fake.calls.borrow(), ["open", "close", "open"]);
        assert!(fake.is_open.get());
    }

    #[tokio::test(start_paused = true)]
    async fn leaving_during_the_opening_ends_closed() {
        let fake = Fake::default();
        run(&fake, async |presence| {
            presence.set_on_screen(false);
            sleep(LONG).await;
            presence.set_on_screen(true);
            sleep(SLOW / 2).await;
            presence.set_on_screen(false);
        })
        .await;
        assert_eq!(*fake.calls.borrow(), ["open", "close", "open", "close"]);
        assert!(!fake.is_open.get());
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_is_tried_again_only_while_in_the_app() {
        let fake = Fake::default();
        fake.failures.set(2);
        run(&fake, async |_| {}).await;
        assert_eq!(*fake.calls.borrow(), ["open", "open", "open"]);
        assert!(fake.is_open.get());

        let fake = Fake::default();
        fake.failures.set(u32::MAX);
        run(&fake, async |presence| {
            presence.set_on_screen(false);
            sleep(LONG).await;
            fake.calls.borrow_mut().clear();
        })
        .await;
        assert!(fake.calls.borrow().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn the_camera_over_the_app_does_not_count_as_leaving() {
        let fake = Fake::default();
        run(&fake, async |presence| {
            let cover = presence.cover();
            presence.set_on_screen(false);
            sleep(LONG).await;
            assert_eq!(*fake.calls.borrow(), ["open"]);
            drop(cover);
        })
        .await;
        assert_eq!(*fake.calls.borrow(), ["open", "close"]);
    }

    #[tokio::test(start_paused = true)]
    async fn pairing_opens_again() {
        let fake = Fake::default();
        run(&fake, async |presence| presence.paired()).await;
        assert_eq!(*fake.calls.borrow(), ["open", "open"]);
    }
}
