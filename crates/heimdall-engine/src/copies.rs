//! Follows the copy under way, on either phone, and takes it outside the app: to the
//! tile, the widget and the notification that keeps the process alive.

use std::time::Duration;

use heimdall_types::{CopyGlance, Glance, LinkState, Outcome, Report};
use tokio::sync::watch;
use tokio::time::timeout;

use crate::presence::Cover;
use crate::sentences::{self, Queue, Step};

/// Android drops the updates of a notification that come too fast.
const PACE: Duration = Duration::from_millis(500);

/// One of the two roles of this phone in a copy.
struct Run {
    glance: CopyGlance,
    /// Until the copy ends, leaving the app does not close the connection.
    _cover: Cover,
}

struct Led {
    run: Run,
    queue: Queue,
    /// The other phone copied while this one waited for its turn.
    has_served: bool,
}

/// Both roles at once when both people tap: the copy led from here waits.
#[derive(Default)]
struct Board {
    led: Option<Led>,
    served: Option<Run>,
    /// How many times it all ended, noticed even if another copy begins at once.
    ends: u64,
    result: Option<Glance>,
    /// What was copied since it was last told outside, by both roles.
    outcomes: Vec<Outcome>,
    /// Saves that the copy got to, by both roles, the current one included.
    reached: Vec<String>,
}

impl Board {
    fn glance(&self) -> Option<&CopyGlance> {
        let run = self
            .served
            .as_ref()
            .or(self.led.as_ref().map(|led| &led.run));
        run.map(|run| &run.glance)
    }

    /// Unless the other role goes on, which will tell its own result.
    fn end(&mut self, result: Option<Glance>) {
        if self.glance().is_none() {
            self.ends += 1;
            self.result = result;
            self.reached.clear();
        }
    }

    fn reach(&mut self, save_id: &str) {
        if !self.reached.iter().any(|id| id == save_id) {
            self.reached.push(save_id.into());
        }
    }
}

#[derive(Default)]
pub struct Copies(watch::Sender<Board>);

impl Copies {
    /// This phone starts a sync. It lasts until the result is dropped.
    pub fn lead(&self, queue: Queue, cover: Cover) -> Lead<'_> {
        self.0.send_modify(|board| {
            board.led = Some(Led {
                run: Run {
                    glance: queue.preparing(),
                    _cover: cover,
                },
                queue,
                has_served: board.served.is_some(),
            });
        });
        Lead {
            copies: self,
            result: Some(sentences::unknown()),
            report: None,
            has_started: true,
        }
    }

    /// Led by either phone, also between two saves.
    pub fn are_under_way(&self) -> bool {
        self.0.borrow().glance().is_some()
    }

    /// Nobody waits for them, so taking them is no news.
    fn take_outcomes(&self) -> Vec<Outcome> {
        let mut outcomes = Vec::new();
        self.0.send_if_modified(|board| {
            outcomes = std::mem::take(&mut board.outcomes);
            false
        });
        outcomes
    }

    /// Every state of the connection goes through here, in order.
    pub fn observe(&self, state: &LinkState, cover: impl FnOnce() -> Cover) {
        self.0.send_if_modified(|board| match state {
            LinkState::Copying {
                leads,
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
                if *leads {
                    let Some(led) = &mut board.led else {
                        return false;
                    };
                    led.run.glance = led.queue.advance(step);
                    board.reach(save_id);
                    return true;
                }
                if let Some(led) = &mut board.led {
                    led.has_served = true;
                }
                // It never hears how this one ends.
                let mut outcomes = board.outcomes.iter().rev();
                let last = outcomes.find(|outcome| outcome.save_id == *save_id);
                if last.is_none_or(|outcome| outcome.arrived.is_some()) {
                    board.outcomes.push(Outcome {
                        save_id: save_id.clone(),
                        arrived: None,
                    });
                }
                board.reach(save_id);
                let glance = sentences::serving(step);
                match &mut board.served {
                    Some(run) => run.glance = glance,
                    None => {
                        board.served = Some(Run {
                            glance,
                            _cover: cover(),
                        });
                    }
                }
                true
            }
            // Another save may come.
            LinkState::Connected { .. } => false,
            LinkState::Idle | LinkState::Searching => {
                let was_serving = board.served.take().is_some();
                if was_serving {
                    board.end(Some(sentences::served()));
                }
                was_serving
            }
        });
    }
}

/// A sync led by this phone. Dropped with no other result, it says that the result
/// is unknown.
pub struct Lead<'a> {
    copies: &'a Copies,
    result: Option<Glance>,
    report: Option<Report>,
    /// False when it is certain that nothing was copied.
    has_started: bool,
}

impl Lead<'_> {
    pub fn finish(mut self, report: &Result<Report, String>) {
        self.result = self
            .copies
            .0
            .borrow()
            .led
            .as_ref()
            .and_then(|led| match report {
                Ok(report) => led.queue.finished(report),
                Err(reason) => Some(sentences::not_started(reason, led.has_served)),
            });
        self.has_started = report.is_ok();
        self.report = report.as_ref().ok().cloned();
    }
}

impl Drop for Lead<'_> {
    fn drop(&mut self) {
        let result = self.result.take();
        self.copies.0.send_modify(|board| {
            if let Some(led) = board.led.take()
                && self.has_started
            {
                board
                    .outcomes
                    .extend(led.queue.outcomes(self.report.as_ref()));
            }
            board.end(result);
        });
    }
}

pub trait Outside {
    /// `reached` are the saves that may have changed already, even if never shown here.
    async fn show(&self, copy: CopyGlance, reached: Vec<String>);
    /// `outcomes` in the order of the copies, so the last one about a save counts.
    async fn end(&self, result: Option<Glance>, outcomes: Vec<Outcome>);
}

/// One call at a time and always with the latest, so that a slow Android skips steps
/// but never the end.
pub async fn follow(copies: &Copies, outside: impl Outside) {
    let mut boards = copies.0.subscribe();
    let mut ends = 0;
    let mut shown = None;
    loop {
        let news = boards.wait_for(|board| board.ends != ends || board.glance() != shown.as_ref());
        let (ended, copy, reached) = match news.await {
            Ok(board) => {
                let ended = (board.ends != ends).then(|| board.result.clone());
                ends = board.ends;
                (ended, board.glance().cloned(), board.reached.clone())
            }
            Err(_) => return,
        };
        if let Some(result) = ended {
            outside.end(result, copies.take_outcomes()).await;
        }
        shown.clone_from(&copy);
        if let Some(copy) = copy {
            outside.show(copy, reached).await;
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
        step(false, save_id, done)
    }

    fn step(leads: bool, save_id: &str, done: u64) -> LinkState {
        LinkState::Copying {
            leads,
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
    struct Fake {
        calls: RefCell<Vec<String>>,
        reached: RefCell<Vec<Vec<String>>>,
    }

    impl Outside for &Fake {
        async fn show(&self, copy: CopyGlance, reached: Vec<String>) {
            let line = format!("{} {}", copy.title, copy.done);
            self.calls.borrow_mut().push(line);
            self.reached.borrow_mut().push(reached);
        }

        async fn end(&self, result: Option<Glance>, outcomes: Vec<Outcome>) {
            let title = result.map_or("nothing".into(), |glance| glance.title);
            let mut line = format!("end: {title}");
            for outcome in outcomes {
                line += &format!(" {} {:?}", outcome.save_id, outcome.arrived);
            }
            self.calls.borrow_mut().push(line);
        }
    }

    /// Time is simulated. Ends once there is nothing left to show.
    async fn run(story: impl AsyncFnOnce(&Copies, &Presence)) -> Vec<String> {
        follow_story(story).await.calls.into_inner()
    }

    async fn follow_story(story: impl AsyncFnOnce(&Copies, &Presence)) -> Fake {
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
        fake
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
            [
                "Recebendo a 0",
                "Recebendo b 5",
                "end: Cópia encerrada a None b None"
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn every_save_that_the_copy_got_to_is_told_even_the_ones_too_quick_to_show() {
        let fake = follow_story(async |copies, presence| {
            let observe = |state| copies.observe(&state, || presence.cover());
            let lead = copies.lead(two_saves(), presence.cover());
            sleep(PACE * 2).await;
            observe(step(true, "a", 100));
            observe(step(true, "b", 1));
            sleep(PACE * 2).await;
            drop(lead);
            sleep(PACE * 2).await;
            observe(copying("c", 1));
        })
        .await;
        let reached = fake.reached.into_inner();
        assert_eq!(reached, [vec![], vec!["a", "b"], vec!["c"]]);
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
        assert_eq!(calls, ["end: Cópia encerrada a None"]);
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
            for state in [LinkState::Searching, connected(), step(true, "a", 7)] {
                copies.observe(&state, || presence.cover());
            }
            sleep(PACE * 2).await;
            // The connection rests just before the report comes.
            copies.observe(&LinkState::Idle, || presence.cover());
            lead.finish(&Err("Motivo.".into()));
        })
        .await;
        assert_eq!(calls, ["Recebendo a 7", "end: A sincronização não começou"]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_end_tells_how_each_save_ended() {
        let calls = run(async |copies, presence| {
            let lead = copies.lead(two_saves(), presence.cover());
            sleep(PACE * 2).await;
            let copied = heimdall_types::Copied {
                save_id: "a".into(),
                direction: Direction::Send,
                failure: None,
                replaced: None,
            };
            lead.finish(&Ok(Report {
                copied: vec![copied],
                others_same: false,
                open_here: None,
            }));
        })
        .await;
        assert_eq!(
            calls.last().unwrap(),
            "end: Falta o resultado de 1 save a Some(Send) b None"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn failing_to_lead_does_not_end_the_copy_being_served() {
        let calls = run(async |copies, presence| {
            presence.set_on_screen(false);
            let observe = |state| copies.observe(&state, || presence.cover());
            let lead = copies.lead(two_saves(), presence.cover());
            observe(LinkState::Searching);
            observe(copying("a", 1));
            sleep(PACE * 2).await;
            lead.finish(&Err("Ocupado.".into()));
            sleep(PACE * 2).await;
            assert!(presence.is_here());
            observe(copying("a", 2));
            sleep(PACE * 2).await;
            observe(LinkState::Idle);
            assert!(!presence.is_here());
        })
        .await;
        assert_eq!(
            calls,
            [
                "Recebendo a 1",
                "Recebendo a 2",
                "end: Cópia encerrada a None"
            ]
        );
    }

    /// Stopping the service in between could leave no way to start it again.
    #[tokio::test(start_paused = true)]
    async fn the_copy_led_from_here_goes_on_after_the_one_being_served() {
        let calls = run(async |copies, presence| {
            let observe = |state| copies.observe(&state, || presence.cover());
            let lead = copies.lead(two_saves(), presence.cover());
            observe(copying("b", 1));
            sleep(PACE * 2).await;
            observe(LinkState::Searching);
            sleep(PACE * 2).await;
            let glance = |board: &Board| board.glance().unwrap().position.clone();
            assert_eq!(glance(&copies.0.borrow()).as_deref(), Some("1 de 2"));
            observe(step(true, "a", 3));
            assert_eq!(glance(&copies.0.borrow()).as_deref(), Some("1 de 2"));
            sleep(PACE * 2).await;
            lead.finish(&Err("Motivo.".into()));
            let result = copies.0.borrow().result.clone().unwrap();
            assert_eq!(result.support.as_deref(), Some("Motivo."));
        })
        .await;
        assert_eq!(
            calls,
            [
                "Recebendo b 1",
                "Preparando os saves 0",
                "Recebendo a 3",
                "end: A sincronização não começou b None"
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_sync_cut_short_ends_as_unknown() {
        let copies = Copies::default();
        drop(copies.lead(two_saves(), Presence::default().cover()));
        let board = copies.0.borrow();
        assert!(board.glance().is_none());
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
