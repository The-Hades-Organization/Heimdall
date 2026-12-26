//! The app's state, navigation and read cycle.

use std::collections::BTreeSet;
use std::time::Duration;

use heimdall_types::{Action, Game, SETUP_STEPS, Snapshot, Status};
use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::prelude::*;

use crate::home::Home;
use crate::panel::{self, Failure};
use crate::setup::Setup;
use crate::sheet::Sheets;
use crate::{bridge, clock, storage};

/// Before this, an automatic reload changes nothing on screen.
const SLOW_READ: Duration = Duration::from_millis(400);
/// `visibilitychange` and `focus` arrive together when returning to the app.
const SAME_RETURN_MS: f64 = 500.0;
/// If the request only opened a dialog, the app never hides and no event signals the return.
const RETURN_WAIT: Duration = Duration::from_secs(3);
const NOTICE_TIME: Duration = Duration::from_secs(6);
const PERMISSION_REFUSED: &str = "Sem essa permissão, o Heimdall não alcança os saves.";
/// From here on the layout adapts to enlarged text.
const LARGE_TEXT_SCALE: f64 = 1.3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sheet {
    Save(String),
    HowTo,
    HowToFix,
}

/// What was opened over the root screen; each one is a history entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Layer {
    Setup,
    Sheet(Sheet),
}

#[derive(Clone, Copy)]
pub struct App {
    pub status: RwSignal<Option<Status>>,
    pub snapshot: RwSignal<Option<Snapshot>>,
    pub failure: RwSignal<Option<Failure>>,
    /// A read is in progress and has taken long enough to show.
    pub busy: RwSignal<bool>,
    pub now: RwSignal<u64>,
    pub collapsed: RwSignal<BTreeSet<Game>>,
    pub was_ready: RwSignal<bool>,
    pub confirmed_wifi: RwSignal<bool>,
    pub undone: RwSignal<Option<usize>>,
    /// A request opened another app or dialog and the user has not come back yet.
    pub waiting: RwSignal<bool>,
    pub notice: RwSignal<Option<String>>,
    /// For TalkBack only.
    pub announcement: RwSignal<&'static str>,
    pub layers: RwSignal<Vec<Layer>>,
    setting_up: RwSignal<bool>,
    in_progress: RwSignal<bool>,
    request: StoredValue<u32>,
    returned_at: StoredValue<f64>,
    /// The permission dialog was answered; the next status tells how.
    permission_answered: StoredValue<bool>,
    /// History answers later, so a double tap could go back twice.
    going_back: StoredValue<bool>,
}

impl App {
    fn new() -> Self {
        Self {
            status: RwSignal::new(None),
            snapshot: RwSignal::new(storage::snapshot()),
            failure: RwSignal::new(None),
            busy: RwSignal::new(false),
            now: RwSignal::new(clock::now()),
            collapsed: RwSignal::new(storage::collapsed()),
            was_ready: RwSignal::new(storage::was_ready()),
            confirmed_wifi: RwSignal::new(false),
            undone: RwSignal::new(None),
            waiting: RwSignal::new(false),
            notice: RwSignal::new(None),
            announcement: RwSignal::new(""),
            layers: RwSignal::new(Vec::new()),
            setting_up: RwSignal::new(false),
            in_progress: RwSignal::new(false),
            request: StoredValue::new(0),
            returned_at: StoredValue::new(f64::MIN),
            permission_answered: StoredValue::new(false),
            going_back: StoredValue::new(false),
        }
    }

    /// Setup is the root screen, with nothing underneath.
    pub fn setup_is_root(self) -> bool {
        self.setting_up.get()
    }

    pub fn in_setup(self) -> bool {
        self.setting_up.get() || self.layers.with(|c| c.contains(&Layer::Setup))
    }

    pub fn sheet(self) -> Option<Sheet> {
        self.layers.with(|c| match c.last() {
            Some(Layer::Sheet(sheet)) => Some(sheet.clone()),
            Some(Layer::Setup) | None => None,
        })
    }

    pub fn steps(self) -> [bool; SETUP_STEPS] {
        self.status.with(|status| {
            status.as_ref().map_or([false; SETUP_STEPS], |status| {
                panel::steps(status, self.confirmed_wifi.get(), self.was_ready.get())
            })
        })
    }

    /// It is not known yet which screen to open.
    fn opening(self) -> bool {
        self.status.with(Option::is_none)
            && self.failure.with(Option::is_none)
            && self.snapshot.with(Option::is_none)
            && !self.busy.get()
    }

    fn is_latest(self, request: u32) -> bool {
        self.request.get_value() == request
    }

    /// Rereads the status and, once ready, the saves. Only the latest request changes the screen.
    pub fn reload(self, by_user: bool) {
        self.request.update_value(|n| *n = n.wrapping_add(1));
        let request = self.request.get_value();
        self.in_progress.set(true);
        self.announcement.set("");
        if by_user {
            self.busy.set(true);
        } else {
            set_timeout(
                move || {
                    if self.is_latest(request) && self.in_progress.get_untracked() {
                        self.busy.set(true);
                    }
                },
                SLOW_READ,
            );
        }
        spawn_local(async move {
            let status = bridge::status().await;
            if !self.is_latest(request) {
                return;
            }
            self.now.set(clock::now());
            if self.receive_status(status) {
                let snapshot = bridge::read_saves().await;
                if !self.is_latest(request) {
                    return;
                }
                self.receive_snapshot(snapshot);
                if by_user && self.failure.with_untracked(Option::is_none) {
                    self.announcement.set("Lista atualizada");
                }
            }
            self.in_progress.set(false);
            self.busy.set(false);
        });
    }

    /// Returns whether the saves can be read.
    fn receive_status(self, status: Result<Status, String>) -> bool {
        self.waiting.set(false);
        let status = match status {
            Ok(status) => status,
            Err(reason) => {
                self.failure.set(Some(Failure::Status(reason)));
                return false;
            }
        };
        if self
            .failure
            .with_untracked(|f| matches!(f, Some(Failure::Status(_))))
        {
            self.failure.set(None);
        }
        let answered = self.permission_answered.get_value();
        self.permission_answered.set_value(false);
        // A permanent refusal already changes the step itself.
        if answered && !status.shizuku.granted && !status.shizuku.denied {
            self.notify(PERMISSION_REFUSED.into());
        }
        let ready = status.is_ready();
        let was_known = self.status.with_untracked(Option::is_some);
        let before = untrack(|| self.steps());
        if !ready && !panel::only_needs_restart(&status, self.was_ready.get_untracked()) {
            self.setting_up.set(true);
        }
        self.status.set(Some(status));
        let after = untrack(|| self.steps());
        if was_known && let Some(step) = panel::undone(before, after) {
            self.undone.set(Some(step));
        } else if self.undone.get_untracked().is_some_and(|i| after[i]) {
            self.undone.set(None);
        }
        if ready {
            if !self.was_ready.get_untracked() {
                storage::save_ready();
                self.was_ready.set(true);
            }
            self.leave_shizuku_help();
        }
        ready
    }

    /// With Shizuku back, the help and steps opened over the list no longer make sense.
    fn leave_shizuku_help(self) {
        let open_layers = self.layers.with_untracked(|c| {
            let about_shizuku = |layer: &Layer| match layer {
                Layer::Setup => true,
                Layer::Sheet(Sheet::HowToFix) => true,
                Layer::Sheet(Sheet::HowTo | Sheet::Save(_)) => false,
            };
            c.iter().position(about_shizuku).map_or(0, |i| c.len() - i)
        });
        self.go_back(open_layers);
    }

    fn receive_snapshot(self, snapshot: Result<Snapshot, String>) {
        match snapshot {
            Ok(snapshot) => {
                storage::save_snapshot(&snapshot);
                self.snapshot.set(Some(snapshot));
                self.failure.set(None);
            }
            Err(reason) => self.failure.set(Some(Failure::Read(reason))),
        }
    }

    fn on_return(self) {
        if document().hidden() {
            return;
        }
        let now = window().performance().map_or(0.0, |p| p.now());
        if now - self.returned_at.get_value() < SAME_RETURN_MS {
            return;
        }
        self.returned_at.set_value(now);
        measure_font();
        self.reload(false);
    }

    pub fn perform(self, action: Action) {
        self.notice.set(None);
        self.waiting.set(true);
        spawn_local(async move {
            if let Err(reason) = bridge::perform(action).await {
                self.waiting.set(false);
                self.notify(reason);
                return;
            }
            match action {
                // Resolves with any answer, so only the status says whether it was granted.
                Action::RequestShizukuPermission => {
                    self.permission_answered.set_value(true);
                    self.reload(false);
                }
                Action::InstallShizuku
                | Action::OpenAboutPhone
                | Action::OpenDeveloperOptions
                | Action::OpenShizuku => set_timeout(
                    move || {
                        if self.waiting.get_untracked() && !document().hidden() {
                            self.reload(false);
                        }
                    },
                    RETURN_WAIT,
                ),
            }
        });
    }

    fn notify(self, reason: String) {
        self.notice.set(Some(reason.clone()));
        set_timeout(
            move || {
                if self.notice.with_untracked(|r| r.as_ref() == Some(&reason)) {
                    self.notice.set(None);
                }
            },
            NOTICE_TIME,
        );
    }

    pub fn toggle_group(self, game: Game) {
        self.collapsed.update(|games| {
            if !games.remove(&game) {
                games.insert(game);
            }
        });
        self.collapsed.with_untracked(storage::save_collapsed);
    }

    pub fn show_saves(self) {
        self.setting_up.set(false);
        focus_heading();
    }

    pub fn open(self, layer: Layer) {
        let depth = self.layers.with_untracked(Vec::len) + 1;
        // Without a history entry, Android's back gesture would close the app.
        with_history(|h| h.push_state(&(depth as u32).into(), ""));
        self.going_back.set_value(false);
        self.layers.update(|c| c.push(layer));
    }

    /// Replaces the top layer without adding another step back.
    pub fn replace_top(self, layer: Layer) {
        self.layers.update(|c| {
            c.pop();
            c.push(layer);
        });
    }

    pub fn close(self) {
        self.go_back(1);
    }

    fn go_back(self, count: usize) {
        let count = count.min(self.layers.with_untracked(Vec::len));
        if self.going_back.get_value() {
            return;
        }
        if let Ok(count @ 1..) = i32::try_from(count) {
            self.going_back.set_value(true);
            with_history(|h| h.go_with_delta(-count));
        }
    }

    fn returned_to(self, depth: usize) {
        self.going_back.set_value(false);
        if self.layers.with_untracked(Vec::len) > depth {
            self.layers.update(|c| c.truncate(depth));
        }
    }
}

fn with_history(run: impl FnOnce(&web_sys::History) -> Result<(), JsValue>) {
    if let Err(e) = window().history().and_then(|h| run(&h)) {
        web_sys::console::error_2(&"heimdall: history".into(), &e);
    }
}

pub fn reduced_motion() -> bool {
    window()
        .match_media("(prefers-reduced-motion: reduce)")
        .ok()
        .flatten()
        .is_some_and(|m| m.matches())
}

/// Waits for the new screen to exist and moves focus to its heading.
pub fn focus_heading() {
    request_animation_frame(|| {
        if let Some(title) = document()
            .query_selector("main h1")
            .ok()
            .flatten()
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        {
            // An element that left the screen cannot take focus, and there is nothing to do about it.
            title.focus().ok();
        }
    });
}

/// WebView text zoom does not show up in media queries, so a 100px ruler is measured.
fn measure_font() {
    let (Some(root), Some(ruler)) = (bridge::root(), document().get_element_by_id("ruler")) else {
        return;
    };
    let scale = ruler.get_bounding_client_rect().height() / 100.0;
    if scale <= 0.0 {
        return;
    }
    // The CSS has a fallback for the scale, and a repeated class is not an error.
    root.style()
        .set_property("--font-scale", &format!("{scale:.3}"))
        .ok();
    root.class_list()
        .toggle_with_force("large-text", scale >= LARGE_TEXT_SCALE)
        .ok();
}

#[component]
pub fn Root() -> impl IntoView {
    #[cfg(feature = "samples")]
    crate::samples::prepare();
    let app = App::new();
    provide_context(app);
    with_history(|h| h.replace_state(&0.into(), ""));

    let listeners = [
        window_event_listener(ev::popstate, move |e| {
            app.returned_to(e.state().as_f64().unwrap_or(0.0) as usize);
        }),
        window_event_listener(ev::focus, move |_| app.on_return()),
        window_event_listener(ev::visibilitychange, move |_| app.on_return()),
        window_event_listener(ev::resize, |_| measure_font()),
        window_event_listener(ev::keydown, move |e| {
            if e.key() == "Escape" && app.sheet().is_some() {
                app.close();
            }
        }),
    ];
    on_cleanup(move || {
        for listener in listeners {
            listener.remove();
        }
    });

    // Only after mount, which is what starts the spawn_local executor.
    Effect::new(move || {
        measure_font();
        spawn_local(bridge::apply_colors());
        app.on_return();
        #[cfg(feature = "samples")]
        crate::samples::stage(app);
    });

    let has_sheet = Memo::new(move |_| app.sheet().is_some());
    let in_setup = Memo::new(move |_| app.in_setup());
    let opening = Memo::new(move |_| app.opening());
    view! {
        <div id="ruler" aria-hidden="true"></div>
        <div class="app" inert=move || has_sheet.get()>
            {move || {
                if opening.get() {
                    None
                } else if in_setup.get() {
                    Some(view! { <Setup /> }.into_any())
                } else {
                    Some(view! { <Home /> }.into_any())
                }
            }}
        </div>
        <Sheets />
        <div class="snackbar-slot" class:above-panel=move || !in_setup.get() role="status">
            {move || {
                app.notice
                    .get()
                    .map(|notice| view! { <p class="snackbar body-medium">{notice}</p> })
            }}
        </div>
        <p class="sr-only" role="status">
            {move || app.announcement.get()}
        </p>
    }
}
