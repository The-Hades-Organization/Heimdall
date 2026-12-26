//! Follows the copy under way, on either phone, and takes it outside the app: to the
//! tile, the widget and the notification that keeps the process alive.

use std::time::Duration;

use heimdall_types::{CopyGlance, Glance, LinkState};
use tokio::sync::watch;
use tokio::time::timeout;

use crate::presence::Cover;
use crate::sentences::{self, Queue, Step};

/// Android drops the updates of a notification that come too fast.
const PACE: Duration = Duration::from_millis(500);

struct Run {
    /// `None` when the other phone leads.
    led: Option<Queue>,
    glance: CopyGlance,
    /// Until the copy ends, leaving the app does not close the connection.
    _cover: Cover,
}

#[derive(Default)]
struct Board {
    run: Option<Run>,
    /// How many runs ended, so that an end is noticed even if another begins at once.
    ends: u64,
    result: Option<Glance>,
}

impl Board {
    fn glance(&self) -> Option<&CopyGlance> {
        self.run.as_ref().map(|run| &run.glance)
    }

    fn end(&mut self, result: Option<Glance>) {
        self.run = None;
        self.ends += 1;
        self.result = result;
    }
}

#[derive(Default)]
pub struct Copies(watch::Sender<Board>);

impl Copies {
    /// This phone starts a sync. It lasts until the result is dropped.
    pub fn lead(&self, queue: Queue, cover: Cover) -> Lead<'_> {
        self.0.send_modify(|board| {
            board.run = Some(Run {
                glance: queue.preparing(),
                led: Some(queue),
                _cover: cover,
            });
        });
        Lead {
            copies: self,
            result: Some(sentences::unknown()),
        }
    }

    /// Every state of the connection goes through here, in order.
    pub fn observe(&self, state: &LinkState, cover: impl FnOnce() -> Cover) {
        self.0.send_if_modified(|board| match state {
            LinkState::Copying {
                save_id,
                name,
                direction,
                done,
                total,
            } => {
                let step = Step {
                    save_id,
                    name,
                    direction: *direction,
                    done: *done,
                    total: *total,
                };
                match &mut board.run {
                    Some(run) => {
                        run.glance = match &mut run.led {
                            Some(queue) => queue.advance(step),
                            None => sentences::serving(step),
                        };
                    }
                    None => {
                        board.run = Some(Run {
                            led: None,
                            glance: sentences::serving(step),
                            _cover: cover(),
                        });
                    }
                }
                true
            }
            // Another save may come.
            LinkState::Connected { .. } => false,
            LinkState::Idle | LinkState::Searching => {
                let is_served = board.run.as_ref().is_some_and(|run| run.led.is_none());
                if is_served {
                    board.end(Some(sentences::served()));
                }
                is_served
            }
        });
    }
}

/// A sync led by this phone. Dropped with no other result, it says that the result
/// is unknown.
pub struct Lead<'a> {
    copies: &'a Copies,
    result: Option<Glance>,
}

impl Lead<'_> {
    pub fn finish(mut self, result: impl FnOnce(&Queue) -> Option<Glance>) {
        let board = self.copies.0.borrow();
        let queue = board.run.as_ref().and_then(|run| run.led.as_ref());
        self.result = queue.and_then(result);
        drop(board);
    }
}

impl Drop for Lead<'_> {
    fn drop(&mut self) {
        let result = self.result.take();
        self.copies.0.send_modify(|board| board.end(result));
    }
}

pub trait Outside {
    async fn show(&self, copy: CopyGlance);
    async fn end(&self, result: Option<Glance>);
}

/// One call at a time and always with the latest, so that a slow Android skips steps
/// but never the end.
pub async fn follow(copies: &Copies, outside: impl Outside) {
    let mut boards = copies.0.subscribe();
    let mut ends = 0;
    let mut shown = None;
    loop {
        let news = boards.wait_for(|board| board.ends != ends || board.glance() != shown.as_ref());
        let (ended, copy) = match news.await {
            Ok(board) => {
                let ended = (board.ends != ends).then(|| board.result.clone());
                ends = board.ends;
                (ended, board.glance().cloned())
            }
            Err(_) => return,
        };
        if let Some(result) = ended {
            outside.end(result).await;
        }
        shown.clone_from(&copy);
        if let Some(copy) = copy {
            outside.show(copy).await;
            // Running out of time is the point: only the end is in a hurry.
            timeout(PACE, boards.wait_for(|board| board.ends != ends))
                .await
                .ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use heimdall_types::{Direction, GlanceTone, Peer};
    use tokio::time::sleep;

    use super::*;
    use crate::presence::Presence;
    use crate::sentences::tests::two_saves;

    fn copying(save_id: &str, done: u64) -> LinkState {
        LinkState::Copying {
            save_id: save_id.into(),
            name: save_id.into(),
            direction: Direction::Receive,
            done,
            total: 100,
        }
    }

    fn connected() -> LinkState {
        LinkState::Connected {
            peer: Peer {
                id: "peer".into(),
                name: "Moto".into(),
            },
        }
    }

    #[derive(Default)]
    struct Fake(RefCell<Vec<String>>);

    impl Outside for &Fake {
        async fn show(&self, copy: CopyGlance) {
            self.0
                .borrow_mut()
                .push(format!("{} {}", copy.title, copy.done));
        }

        async fn end(&self, result: Option<Glance>) {
            let title = result.map_or("nothing".into(), |glance| glance.title);
            self.0.borrow_mut().push(format!("end: {title}"));
        }
    }

    /// Time is simulated. Ends once there is nothing left to show.
    async fn run(story: impl AsyncFnOnce(&Copies, &Presence)) -> Vec<String> {
        let (copies, presence, fake) = (Copies::default(), Presence::default(), Fake::default());
        let story = async {
            sleep(PACE).await;
            story(&copies, &presence).await;
            sleep(PACE * 4).await;
        };
        tokio::select! {
            () = follow(&copies, &fake) => panic!("stopped following"),
            () = story => {}
        }
        fake.0.into_inner()
    }

    #[tokio::test(start_paused = true)]
    async fn the_phone_that_answers_shows_the_copy_and_does_not_claim_a_result() {
        let calls = run(async |copies, presence| {
            let observe = |state| copies.observe(&state, || presence.cover());
            observe(connected());
            observe(copying("a", 0));
            sleep(PACE * 2).await;
            observe(connected());
            sleep(PACE * 2).await;
            observe(copying("b", 5));
            sleep(PACE * 2).await;
            observe(LinkState::Idle);
        })
        .await;
        assert_eq!(
            calls,
            ["Recebendo a 0", "Recebendo b 5", "end: Cópia encerrada"]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_comparison_shows_nothing() {
        let calls = run(async |copies, presence| {
            for state in [LinkState::Searching, connected(), LinkState::Idle] {
                copies.observe(&state, || presence.cover());
            }
        })
        .await;
        assert!(calls.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_copy_too_quick_to_be_seen_still_ends() {
        let calls = run(async |copies, presence| {
            copies.observe(&copying("a", 0), || presence.cover());
            copies.observe(&LinkState::Idle, || presence.cover());
        })
        .await;
        assert_eq!(calls, ["end: Cópia encerrada"]);
    }

    #[tokio::test(start_paused = true)]
    async fn quick_steps_reach_android_at_its_pace() {
        let calls = run(async |copies, presence| {
            for done in 0..100 {
                copies.observe(&copying("a", done), || presence.cover());
                sleep(PACE / 50).await;
            }
        })
        .await;
        assert!(calls.len() < 8, "{calls:?}");
        assert_eq!(calls.last().unwrap(), "Recebendo a 99");
    }

    #[tokio::test(start_paused = true)]
    async fn a_sync_led_from_here_ends_with_its_own_result() {
        let calls = run(async |copies, presence| {
            let lead = copies.lead(two_saves(), presence.cover());
            for state in [LinkState::Searching, connected(), copying("a", 7)] {
                copies.observe(&state, || presence.cover());
            }
            sleep(PACE * 2).await;
            // The connection rests just before the report comes.
            copies.observe(&LinkState::Idle, || presence.cover());
            lead.finish(|_| Some(sentences::not_started("Motivo.")));
        })
        .await;
        assert_eq!(calls, ["Recebendo a 7", "end: A sincronização não começou"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_sync_cut_short_ends_as_unknown() {
        let copies = Copies::default();
        drop(copies.lead(two_saves(), Presence::default().cover()));
        let board = copies.0.borrow();
        assert!(board.run.is_none());
        assert_eq!(board.result.as_ref().unwrap().tone, GlanceTone::Attention);
    }

    #[tokio::test(start_paused = true)]
    async fn the_connection_is_held_from_the_first_save_to_the_end() {
        let (copies, presence) = (Copies::default(), Presence::default());
        presence.set_on_screen(false);
        let observe = |state| copies.observe(&state, || presence.cover());
        observe(connected());
        assert!(!presence.is_here());
        for state in [copying("a", 0), connected(), copying("b", 0), connected()] {
            observe(state);
            assert!(presence.is_here());
        }
        observe(LinkState::Idle);
        assert!(!presence.is_here());
    }
}
