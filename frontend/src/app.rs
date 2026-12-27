//! The app's state, navigation and read cycle.

use std::collections::BTreeSet;
use std::time::Duration;

use heimdall_types::{Action, Backup, Backups, Game, Glance, SETUP_STEPS, Snapshot, Status};
use heimdall_view::closing::Closing;
use heimdall_view::setup::CodePairing;
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::prelude::*;

use crate::arrivals::Arrivals;
use crate::backups::BackupsScreen;
use crate::closing::CloseGameDialog;
use crate::home::Home;
use crate::link::Link;
use crate::outlook::{COPY_CONTINUES, Outlook, Phase};
use crate::pairing::{MenuPopup, Pairing, UnpairDialog};
use crate::panel::{self, Failure, Panel, PanelAction};
use crate::restore::{Errand, Request, RestoreDialog, Stage};
use crate::setup::Setup;
use crate::sheet::Sheets;
use crate::shortcuts::Tap;
use crate::storage::GameList;
use crate::{bridge, clock, storage};

/// Before this, an automatic reload changes nothing on screen.
const SLOW_READ: Duration = Duration::from_millis(400);
/// Opening the app and learning that a shortcut opened it take less than this.
const RETURN_MS: f64 = 5_000.0;
/// How long the good result of a copy that ended off screen waits for the person before it
/// needs a new comparison.
const UNSEEN_RESULT_MS: u64 = 60_000;
/// If the request only opened a dialog, the app never hides and no event signals the return.
const RETURN_WAIT: Duration = Duration::from_secs(3);
const NOTICE_TIME: Duration = Duration::from_secs(6);
/// Long enough to find the button with a screen reader.
const UNDO_TIME: Duration = Duration::from_secs(20);
/// How late the names of the days may be after midnight.
const DAY_CHECK: Duration = Duration::from_secs(30);
/// From here on the layout adapts to enlarged text.
const LARGE_TEXT_SCALE: f64 = 1.3;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sheet {
    Save(String),
    HowTo,
    HowToFix,
    HowToConnect,
    Shortcuts,
    Ahead,
}

/// What was opened over the root screen; each one is a history entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Layer {
    Setup,
    Sheet(Sheet),
    /// With the save to show first, when it came from the details.
    Backups(Option<String>),
    Restore(Request),
    /// Asks whether to close this game, open on this phone.
    CloseGame(Game),
    Menu,
    Pair,
    Unpair,
    /// Invisible: keeps the back gesture from closing the app during a copy.
    CopyGuard,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Screen {
    Opening,
    Setup,
    Backups(Option<String>),
    Pair,
    Home,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    text: String,
    undo: Option<Request>,
}

#[derive(Clone, Copy)]
pub struct App {
    pub link: Link,
    pub arrivals: Arrivals,
    pub outlook: Memo<Option<Outlook>>,
    pub panel: Memo<Panel>,
    /// The last sentence sent to the tile, the widget and the notifications.
    pub shown: StoredValue<Option<Glance>>,
    pub tap: StoredValue<Tap>,
    /// When a copy ended with the app off screen or under a dialog of Android.
    unseen_result: StoredValue<Option<u64>>,
    pub status: RwSignal<Option<Status>>,
    pub snapshot: RwSignal<Option<Snapshot>>,
    pub failure: RwSignal<Option<Failure>>,
    /// `None` until the first read that works.
    pub backups: RwSignal<Option<Vec<Backup>>>,
    /// How many old ones Android would delete with the app.
    pub left_behind: RwSignal<u32>,
    /// Why some old ones are not in the list.
    pub not_moved: RwSignal<Option<String>>,
    pub backups_failure: RwSignal<Option<String>>,
    /// The user asked for a reload and the backups have not arrived yet.
    pub backups_busy: RwSignal<bool>,
    pub restore_stage: RwSignal<Stage>,
    pub closing: RwSignal<Closing>,
    /// A read is in progress and has taken long enough to show.
    pub busy: RwSignal<bool>,
    pub now: RwSignal<u64>,
    pub collapsed: RwSignal<BTreeSet<Game>>,
    pub collapsed_backups: RwSignal<BTreeSet<Game>>,
    pub confirmed_wifi: RwSignal<bool>,
    pub undone: RwSignal<Option<usize>>,
    pub code_pairing: RwSignal<CodePairing>,
    /// A request opened another app or dialog and the user has not come back yet.
    pub waiting: RwSignal<bool>,
    pub notice: RwSignal<Option<Notice>>,
    notice_timer: StoredValue<Option<TimeoutHandle>>,
    /// For TalkBack only.
    pub announcement: RwSignal<&'static str>,
    pub layers: RwSignal<Vec<Layer>>,
    setting_up: RwSignal<bool>,
    in_progress: RwSignal<bool>,
    request: StoredValue<u32>,
    returned_at: StoredValue<f64>,
    /// The app left the screen, or lost the focus to a dialog of Android, since the last
    /// return. `focus` may come long after `visibilitychange`, in the same return.
    has_left: StoredValue<bool>,
    /// The read under way, or the last one, leads to a comparison.
    leads_to_comparison: StoredValue<bool>,
    /// History answers later, so a double tap could go back twice.
    going_back: StoredValue<bool>,
}

impl App {
    fn new() -> Self {
        let link = Link::new();
        let outlook = Memo::new(move |_| link.outlook());
        let status = RwSignal::new(None);
        let snapshot = RwSignal::new(storage::snapshot());
        let failure = RwSignal::new(None);
        Self {
            link,
            arrivals: Arrivals::new(),
            outlook,
            panel: Memo::new(move |_| current_panel(link, outlook, (status, snapshot, failure))),
            shown: StoredValue::new(None),
            tap: StoredValue::new(Tap::None),
            unseen_result: StoredValue::new(None),
            status,
            snapshot,
            failure,
            backups: RwSignal::new(None),
            left_behind: RwSignal::new(0),
            not_moved: RwSignal::new(None),
            backups_failure: RwSignal::new(None),
            backups_busy: RwSignal::new(false),
            restore_stage: RwSignal::new(Stage::default()),
            closing: RwSignal::new(Closing::default()),
            busy: RwSignal::new(false),
            now: RwSignal::new(clock::now()),
            collapsed: RwSignal::new(storage::collapsed(GameList::Saves)),
            collapsed_backups: RwSignal::new(storage::collapsed(GameList::Backups)),
            confirmed_wifi: RwSignal::new(false),
            undone: RwSignal::new(None),
            code_pairing: RwSignal::new(CodePairing::Idle),
            waiting: RwSignal::new(false),
            notice: RwSignal::new(None),
            notice_timer: StoredValue::new(None),
            announcement: RwSignal::new(""),
            layers: RwSignal::new(Vec::new()),
            setting_up: RwSignal::new(false),
            in_progress: RwSignal::new(false),
            request: StoredValue::new(0),
            returned_at: StoredValue::new(f64::MIN),
            has_left: StoredValue::new(true),
            leads_to_comparison: StoredValue::new(false),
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

    /// What the user sees on top.
    pub fn top(self) -> Option<Layer> {
        self.layers.with(|layers| {
            layers
                .iter()
                .rfind(|layer| **layer != Layer::CopyGuard)
                .cloned()
        })
    }

    pub fn sheet(self) -> Option<Sheet> {
        match self.top() {
            Some(Layer::Sheet(sheet)) => Some(sheet),
            _ => None,
        }
    }

    pub fn restore_request(self) -> Option<Request> {
        match self.top() {
            Some(Layer::Restore(request)) => Some(request),
            _ => None,
        }
    }

    /// Something modal covers the screen.
    fn is_covered(self) -> bool {
        matches!(
            self.top(),
            Some(
                Layer::Sheet(_)
                    | Layer::Restore(_)
                    | Layer::CloseGame(_)
                    | Layer::Menu
                    | Layer::Unpair
            )
        )
    }

    fn screen(self) -> Screen {
        if self.opening() {
            return Screen::Opening;
        }
        if self.in_setup() {
            return Screen::Setup;
        }
        self.layers.with(|c| {
            c.iter()
                .find_map(|layer| match layer {
                    Layer::Backups(save) => Some(Screen::Backups(save.clone())),
                    Layer::Pair => Some(Screen::Pair),
                    Layer::Setup
                    | Layer::Sheet(_)
                    | Layer::Restore(_)
                    | Layer::CloseGame(_)
                    | Layer::Menu
                    | Layer::Unpair
                    | Layer::CopyGuard => None,
                })
                .unwrap_or(Screen::Home)
        })
    }

    fn is_restoring(self) -> bool {
        self.restore_stage.with_untracked(|s| *s == Stage::Running)
    }

    pub fn steps(self) -> [bool; SETUP_STEPS] {
        self.status.with(|status| {
            status.as_ref().map_or([false; SETUP_STEPS], |status| {
                panel::steps(status, self.confirmed_wifi.get())
            })
        })
    }

    /// The saves of this phone could be read the last time.
    pub fn is_readable(self) -> bool {
        self.failure.with(|failure| {
            self.status
                .with(|status| is_readable(status.as_ref(), failure.as_ref()))
        })
    }

    /// The saves, here or on both phones, are being read.
    pub fn is_looking(self) -> bool {
        self.in_progress.get() || self.link.phase.with(|phase| *phase == Phase::Searching)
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

    /// Rereads the status and, once ready, the saves and the backups. Only the latest request changes the screen.
    ///
    /// Then compares with the other phone, whose last comparison stops counting right away.
    pub fn reload(self, by_user: bool) {
        self.tap.set_value(Tap::None);
        self.unseen_result.set_value(None);
        self.link.expect_comparison();
        self.read(by_user, true);
    }

    /// Keeps the result of a sync on screen.
    pub fn reload_without_comparing(self) {
        let is_seen = !document().hidden() && document().has_focus().unwrap_or(true);
        self.unseen_result.set_value((!is_seen).then(clock::now));
        self.read(false, false);
    }

    fn read(self, by_user: bool, compare: bool) {
        self.request.update_value(|n| *n = n.wrapping_add(1));
        let request = self.request.get_value();
        self.leads_to_comparison.set_value(compare);
        self.in_progress.set(true);
        self.announcement.set("");
        if by_user {
            self.busy.set(true);
            self.backups_busy.set(true);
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
            let ready = self.receive_status(status);
            if ready {
                let snapshot = bridge::read_saves().await;
                if !self.is_latest(request) {
                    return;
                }
                self.receive_snapshot(snapshot);
                if by_user && !self.in_backups() && self.failure.with_untracked(Option::is_none) {
                    self.announcement.set("Lista atualizada");
                }
            }
            self.in_progress.set(false);
            self.busy.set(false);
            if compare && ready && self.failure.with_untracked(Option::is_none) {
                spawn_local(self.compare(by_user));
            } else if compare {
                self.link.give_up_comparison();
                self.end_shortcut();
            }
            if ready {
                let backups = bridge::backups().await;
                if !self.is_latest(request) {
                    return;
                }
                self.receive_backups(backups);
                if by_user
                    && self.in_backups()
                    && self.backups_failure.with_untracked(Option::is_none)
                {
                    self.announcement.set("Backups atualizados");
                }
            }
            self.backups_busy.set(false);
        });
    }

    fn in_backups(self) -> bool {
        matches!(untrack(|| self.screen()), Screen::Backups(_))
    }

    fn receive_backups(self, backups: Result<Backups, String>) {
        match backups {
            Ok(Backups {
                backups,
                left_behind,
                not_moved,
            }) => {
                self.left_behind.set(left_behind);
                self.not_moved.set(not_moved);
                self.backups.set(Some(backups));
                self.backups_failure.set(None);
            }
            Err(reason) => self.backups_failure.set(Some(reason)),
        }
    }

    /// Returns whether the saves can be read.
    fn receive_status(self, status: Result<Status, String>) -> bool {
        self.waiting.set(false);
        // Whatever came back, the check that follows the pairing ended.
        if self
            .code_pairing
            .with_untracked(|c| *c == CodePairing::Checking)
        {
            self.code_pairing.set(CodePairing::Idle);
        }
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
        let ready = status.is_ready();
        let was_known = self.status.with_untracked(Option::is_some);
        let before = untrack(|| self.steps());
        if panel::needs_setup(&status) {
            self.setting_up.set(true);
            // Setup becomes the root, so nothing about the backups may stay underneath.
            self.leave_from(|layer| {
                matches!(
                    layer,
                    Layer::Backups(_)
                        | Layer::Restore(_)
                        | Layer::CloseGame(_)
                        | Layer::Menu
                        | Layer::Pair
                        | Layer::Unpair
                )
            });
        }
        self.status.set(Some(status));
        let after = untrack(|| self.steps());
        if was_known && let Some(step) = panel::undone(before, after) {
            self.undone.set(Some(step));
        } else if self.undone.get_untracked().is_some_and(|i| after[i]) {
            self.undone.set(None);
        }
        if ready {
            self.leave_access_help();
        }
        ready
    }

    /// With the access back, the help and steps opened over the list no longer make sense.
    fn leave_access_help(self) {
        self.leave_from(|layer| match layer {
            Layer::Setup => true,
            Layer::Sheet(Sheet::HowToFix) => true,
            Layer::Sheet(
                Sheet::HowTo
                | Sheet::HowToConnect
                | Sheet::Shortcuts
                | Sheet::Ahead
                | Sheet::Save(_),
            )
            | Layer::Backups(_)
            | Layer::Restore(_)
            | Layer::CloseGame(_)
            | Layer::Menu
            | Layer::Pair
            | Layer::Unpair
            | Layer::CopyGuard => false,
        });
    }

    /// Closes the first matching layer and everything above it.
    fn leave_from(self, matches: impl FnMut(&Layer) -> bool) {
        let open_layers = self.layers.with_untracked(|c| {
            c.iter().position(matches).map_or(0, |i| {
                c[i..].iter().filter(|l| **l != Layer::CopyGuard).count()
            })
        });
        self.go_back(open_layers);
    }

    fn receive_snapshot(self, snapshot: Result<Snapshot, String>) {
        match snapshot {
            Ok(snapshot) => {
                storage::save_snapshot(&snapshot);
                self.link.update_record(|record| record.read(&snapshot));
                self.snapshot.set(Some(snapshot));
                self.failure.set(None);
            }
            Err(reason) => self.failure.set(Some(Failure::Read(reason))),
        }
    }

    /// Returning to the app has just started a comparison, which a tap may take over.
    pub fn is_comparing_on_return(self) -> bool {
        instant() - self.returned_at.get_value() < RETURN_MS
            && self.leads_to_comparison.get_value()
            && untrack(|| self.is_looking())
    }

    /// "Hoje" turns into "Ontem" at midnight, even with nothing else to read.
    fn turn_day(self) {
        let now = clock::now();
        let day = |ms| clock::moment(ms).day_number();
        if day(now) != self.now.with_untracked(|seen| day(*seen)) {
            self.now.set(now);
        }
    }

    fn on_return(self) {
        if document().hidden() {
            self.has_left.set_value(true);
            if self.tap.get_value() == Tap::Comparing {
                self.tap.set_value(Tap::None);
            }
            return;
        }
        let had_left = self.has_left.get_value();
        self.has_left.set_value(false);
        // A restore and a copy reload everything when they end.
        if self.is_restoring() || untrack(|| self.link.is_copying()) {
            return;
        }
        let tap = self.tap.get_value();
        if !had_left && tap != Tap::Waiting {
            return;
        }
        self.returned_at.set_value(instant());
        measure_font();
        let unseen_result = self.unseen_result.try_update_value(Option::take).flatten();
        let result = LastResult {
            is_unresolved: self
                .outlook
                .with_untracked(|o| o.as_ref().is_some_and(Outlook::is_unresolved)),
            is_news: unseen_result.is_some_and(|ended| is_recent(ended, clock::now())),
        };
        match first_look(tap, result) {
            FirstLook::CompareForTap => self.compare_for_shortcut(),
            FirstLook::Keep => {}
            FirstLook::Refresh => self.reload_without_comparing(),
            FirstLook::Compare => self.reload(false),
        }
    }

    pub fn perform(self, action: Action) {
        self.dismiss_notice();
        self.waiting.set(true);
        spawn_local(async move {
            if let Err(reason) = bridge::perform(action).await {
                self.waiting.set(false);
                self.notify(reason);
                return;
            }
            set_timeout(
                move || {
                    if self.waiting.get_untracked() && !document().hidden() {
                        self.reload(false);
                    }
                },
                RETURN_WAIT,
            );
        });
    }

    /// Has to start before the person leaves for the settings: it is what looks for the
    /// window with the code and shows the notification that takes it.
    pub fn pair_with_code(self) {
        if self.code_pairing.with_untracked(CodePairing::is_running) {
            return;
        }
        self.dismiss_notice();
        self.code_pairing.set(CodePairing::Preparing);
        spawn_local(async move {
            if let Err(reason) = bridge::prepare_pairing().await {
                self.code_pairing.set(CodePairing::Failed(reason));
                return;
            }
            self.code_pairing.set(CodePairing::Waiting);
            let next = match bridge::pair().await {
                Ok(true) => CodePairing::Checking,
                Ok(false) => CodePairing::Idle,
                Err(reason) => CodePairing::Failed(reason),
            };
            let gave_up = next == CodePairing::Idle;
            self.code_pairing.set(next);
            if !gave_up {
                self.reload(false);
            }
        });
    }

    /// From the list, straight to the step that gives the access back.
    fn pair_again(self) {
        if !untrack(|| self.in_setup()) {
            self.open(Layer::Setup);
            focus_heading();
        }
        self.pair_with_code();
    }

    pub fn run(self, action: PanelAction) {
        match action {
            PanelAction::Refresh
            | PanelAction::Retry
            | PanelAction::Search
            | PanelAction::Verify => {
                if !self.busy.get_untracked() {
                    self.reload(true);
                }
            }
            PanelAction::OpenDebugging => self.perform(Action::OpenWirelessDebugging),
            PanelAction::PairThisPhone => self.pair_again(),
            PanelAction::CloseGame(game) => self.ask_close_game(game, false),
            PanelAction::HowToFix => self.open(Layer::Sheet(Sheet::HowToFix)),
            PanelAction::HowToConnect => self.open(Layer::Sheet(Sheet::HowToConnect)),
            PanelAction::Pair => self.open_pairing(false),
            PanelAction::Sync | PanelAction::SyncOthers(_) => self.sync(),
            PanelAction::CompareVersions | PanelAction::Decide => self.open_question(),
        }
    }

    pub fn ask_restore(self, request: Request) {
        // The second tap of a double tap would open the dialog twice.
        if untrack(|| self.is_covered()) || self.blocked_by_copy() {
            return;
        }
        self.restore_stage.set(Stage::Asking);
        self.open(Layer::Restore(request));
    }

    /// Takes the place of the sheet that asked for it.
    pub fn ask_restore_from_sheet(self, request: Request) {
        if untrack(|| self.sheet()).is_none() || self.blocked_by_copy() {
            return;
        }
        self.restore_stage.set(Stage::Asking);
        self.replace_top(Layer::Restore(request));
    }

    /// Undoing is a restore of the version just replaced, already confirmed by the tap.
    fn undo(self, request: Request) {
        if untrack(|| self.is_covered()) || self.blocked_by_copy() {
            return;
        }
        self.ask_restore(request.clone());
        self.restore(request);
    }

    pub fn restore(self, request: Request) {
        if matches!(
            self.restore_stage.get_untracked(),
            Stage::Running | Stage::Done
        ) {
            return;
        }
        self.restore_stage.set(Stage::Running);
        if let Some(id) = self.save_of(&request.errand) {
            self.link.update_record(|record| record.touch(&id));
        }
        spawn_local(async move {
            let result = match &request.errand {
                Errand::Restore(id) => bridge::restore(id.clone()).await.map(|r| r.replaced),
                Errand::Accept(id) => bridge::accept(id.clone()).await.map(|()| None),
            };
            match result {
                Ok(replaced) => {
                    self.restore_stage.set(Stage::Done);
                    self.close();
                    self.notify_restored(request, replaced);
                }
                Err(failure) => self.restore_stage.set(Stage::Failed(failure)),
            }
            // Even a failed attempt may have created a backup.
            self.reload(false);
        });
    }

    /// The save that the dialog is about, unless the backup is not listed any more.
    fn save_of(self, errand: &Errand) -> Option<String> {
        match errand {
            Errand::Accept(save_id) => Some(save_id.clone()),
            Errand::Restore(backup_id) => self.backups.with_untracked(|backups| {
                let mut backups = backups.iter().flatten();
                let backup = backups.find(|backup| backup.id == *backup_id)?;
                Some(backup.save.id.clone())
            }),
        }
    }

    fn notify_restored(self, request: Request, replaced: Option<String>) {
        let name = &request.save_name;
        if matches!(request.errand, Errand::Accept(_)) {
            self.notify(format!("Aviso de {name} resolvido"));
            return;
        }
        if request.question.is_none() {
            self.notify(format!("Restauração de {name} desfeita"));
            return;
        }
        self.show_notice(Notice {
            text: format!("Backup de {name} restaurado"),
            undo: replaced.map(|backup_id| Request {
                errand: Errand::Restore(backup_id),
                question: None,
                ..request
            }),
        });
    }

    pub fn notify(self, text: impl Into<String>) {
        self.show_notice(Notice {
            text: text.into(),
            undo: None,
        });
    }

    fn show_notice(self, notice: Notice) {
        self.dismiss_notice();
        let time = if notice.undo.is_some() {
            UNDO_TIME
        } else {
            NOTICE_TIME
        };
        self.notice.set(Some(notice));
        // Without a timer the notice just stays until the next one.
        self.notice_timer
            .set_value(set_timeout_with_handle(move || self.notice.set(None), time).ok());
    }

    fn dismiss_notice(self) {
        if let Some(timer) = self.notice_timer.get_value() {
            timer.clear();
        }
        self.notice_timer.set_value(None);
        self.notice.set(None);
    }

    pub fn collapsed_in(self, list: GameList) -> RwSignal<BTreeSet<Game>> {
        match list {
            GameList::Saves => self.collapsed,
            GameList::Backups => self.collapsed_backups,
        }
    }

    pub fn toggle_group(self, list: GameList, game: Game) {
        let collapsed = self.collapsed_in(list);
        collapsed.update(|games| {
            if !games.remove(&game) {
                games.insert(game);
            }
        });
        collapsed.with_untracked(|games| storage::save_collapsed(list, games));
    }

    pub fn show_saves(self) {
        self.setting_up.set(false);
        focus_heading();
    }

    pub fn open(self, layer: Layer) {
        // The person went on to something else.
        self.tap.set_value(Tap::None);
        let depth = self.layers.with_untracked(Vec::len) + 1;
        // Its button would sit outside whatever opens now.
        if self
            .notice
            .with_untracked(|n| n.as_ref().is_some_and(|n| n.undo.is_some()))
        {
            self.dismiss_notice();
        }
        push_entry(depth);
        self.going_back.set_value(false);
        self.layers.update(|c| c.push(layer));
    }

    /// Replaces the top layer without adding another step back.
    pub fn replace_top(self, layer: Layer) {
        self.layers.update(|c| {
            if let Some(top) = c.iter_mut().rfind(|l| **l != Layer::CopyGuard) {
                *top = layer;
            }
        });
    }

    /// Until the copy ends, going back closes what is open but never the app.
    pub fn guard_copy(self) {
        if self
            .layers
            .with_untracked(|c| c.contains(&Layer::CopyGuard))
        {
            return;
        }
        push_entry(self.layers.with_untracked(Vec::len) + 1);
        self.layers.update(|c| c.push(Layer::CopyGuard));
    }

    pub fn close(self) {
        self.go_back(1);
    }

    /// Closes everything that is over the list.
    pub fn go_home(self) {
        self.go_back(self.layers.with_untracked(Vec::len));
    }

    fn go_back(self, count: usize) {
        let count = count.min(self.layers.with_untracked(Vec::len));
        if self.going_back.get_value() || self.is_restoring() {
            return;
        }
        if let Ok(count @ 1..) = i32::try_from(count) {
            self.going_back.set_value(true);
            with_history(|h| h.go_with_delta(-count));
        }
    }

    fn returned_to(self, depth: usize) {
        self.going_back.set_value(false);
        if self.is_restoring() {
            // Leaving would look like a cancel, so the gesture is undone.
            for depth in depth..self.layers.with_untracked(Vec::len) {
                push_entry(depth + 1);
            }
            return;
        }
        let open = self.layers.with_untracked(Vec::len);
        if open <= depth {
            return;
        }
        if !untrack(|| self.link.is_copying()) {
            self.layers.update(|c| c.truncate(depth));
            return;
        }
        self.layers.update(|c| {
            while c.len() > depth
                && let Some(top) = c.iter().rposition(|l| *l != Layer::CopyGuard)
            {
                c.remove(top);
            }
        });
        let left = self.layers.with_untracked(Vec::len);
        for depth in depth..left {
            push_entry(depth + 1);
        }
        if left > depth {
            self.notify(COPY_CONTINUES);
        }
    }
}

pub fn instant() -> f64 {
    window().performance().map_or(0.0, |p| p.now())
}

/// What the last copy left on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LastResult {
    is_unresolved: bool,
    /// It ended a moment ago, without the person looking.
    is_news: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FirstLook {
    CompareForTap,
    Keep,
    /// Reads this phone again under the same result, which may be hours old.
    Refresh,
    Compare,
}

fn first_look(tap: Tap, result: LastResult) -> FirstLook {
    match tap {
        Tap::Waiting => FirstLook::CompareForTap,
        // The tap arrived before the event of the return, and is already comparing.
        Tap::Comparing => FirstLook::Keep,
        Tap::None if result.is_unresolved => FirstLook::Refresh,
        Tap::None if result.is_news => FirstLook::Keep,
        Tap::None => FirstLook::Compare,
    }
}

/// With the clock set back there is no telling, so it is not.
fn is_recent(ended: u64, now: u64) -> bool {
    now.checked_sub(ended)
        .is_some_and(|age| age < UNSEEN_RESULT_MS)
}

fn is_readable(status: Option<&Status>, failure: Option<&Failure>) -> bool {
    failure.is_none() && status.is_none_or(Status::is_ready)
}

type OwnReading = (
    RwSignal<Option<Status>>,
    RwSignal<Option<Snapshot>>,
    RwSignal<Option<Failure>>,
);

fn current_panel(
    link: Link,
    outlook: Memo<Option<Outlook>>,
    (status, snapshot, failure): OwnReading,
) -> Panel {
    let (status, snapshot, failure) = (status.read(), snapshot.read(), failure.read());
    let base = panel::panel(status.as_ref(), snapshot.as_ref(), failure.as_ref());
    match &*outlook.read() {
        Some(outlook) => outlook.panel(
            base,
            is_readable(status.as_ref(), failure.as_ref()),
            snapshot.as_ref().is_some_and(panel::all_folders_read),
        ),
        None if link.is_unpaired() => base.offering_to_pair(),
        None => link
            .peer_failure
            .with(|reason| base.without_peer(reason.as_deref())),
    }
}

/// Without a history entry, Android's back gesture would close the app.
fn push_entry(depth: usize) {
    with_history(|h| h.push_state(&(depth as u32).into(), ""));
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

/// Focuses a dialog when it opens and gives focus back to what opened it.
pub fn hold_focus(dialog: NodeRef<html::Div>) {
    let opener = StoredValue::new_local(
        document()
            .active_element()
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
            .filter(|e| e.tag_name() != "BODY"),
    );
    Effect::new(move || {
        if let Some(dialog) = dialog.get() {
            // The dialog just entered the screen and has a tabindex: focus only fails if it is already gone.
            dialog.focus().ok();
        }
    });
    on_cleanup(move || {
        let opener = opener.try_get_value().flatten();
        // One frame later, once the background is no longer `inert`.
        request_animation_frame(move || match opener.filter(|e| e.is_connected()) {
            Some(opener) => {
                opener.focus().ok();
            }
            None => focus_heading(),
        });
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
        window_event_listener(ev::blur, move |_| app.has_left.set_value(true)),
        window_event_listener(ev::resize, |_| measure_font()),
        window_event_listener(ev::keydown, move |e| {
            if e.key() == "Escape" && untrack(|| app.is_covered()) {
                app.close();
            }
        }),
    ];
    let midnight = set_interval_with_handle(move || app.turn_day(), DAY_CHECK).ok();
    on_cleanup(move || {
        for listener in listeners {
            listener.remove();
        }
        if let Some(midnight) = midnight {
            midnight.clear();
        }
    });

    // Only after mount, which is what starts the spawn_local executor.
    Effect::new(move || {
        measure_font();
        spawn_local(bridge::apply_colors());
        app.on_return();
        app.watch_link();
        app.watch_arrivals();
        app.watch_shortcuts();
        #[cfg(feature = "samples")]
        crate::samples::stage(app);
    });

    // The guard may have to wait for a sheet opened over it.
    Effect::new(move || {
        let on_top = app
            .layers
            .with(|c| matches!(c.last(), Some(Layer::CopyGuard)));
        if on_top && !app.link.is_copying() {
            app.close();
        }
    });

    let is_covered = Memo::new(move |_| app.is_covered());
    let screen = Memo::new(move |_| app.screen());
    let popup = Memo::new(move |_| app.top());
    let restore_request = Memo::new(move |_| app.restore_request());
    view! {
        <div id="ruler" aria-hidden="true"></div>
        <div class="app" inert=move || is_covered.get()>
            {move || match screen.get() {
                Screen::Opening => None,
                Screen::Setup => Some(view! { <Setup /> }.into_any()),
                Screen::Backups(target) => Some(view! { <BackupsScreen target /> }.into_any()),
                Screen::Pair => Some(view! { <Pairing /> }.into_any()),
                Screen::Home => Some(view! { <Home /> }.into_any()),
            }}
        </div>
        <Sheets />
        <Show when=move || popup.get() == Some(Layer::Menu)>
            <MenuPopup />
        </Show>
        <Show when=move || popup.get() == Some(Layer::Unpair)>
            <UnpairDialog />
        </Show>
        {move || match popup.get() {
            Some(Layer::CloseGame(game)) => Some(view! { <CloseGameDialog game /> }),
            _ => None,
        }}
        {move || restore_request.get().map(|request| view! { <RestoreDialog request /> })}
        <div
            class="snackbar-slot"
            class:above-panel=move || screen.get() == Screen::Home
            role="status"
        >
            {move || {
                app.notice
                    .get()
                    .map(|notice| {
                        view! {
                            <div class="snackbar">
                                <p class="body-medium">{notice.text}</p>
                                {notice
                                    .undo
                                    .map(|request| {
                                        view! {
                                            <button
                                                class="text-button label-large pressable"
                                                on:click=move |_| app.undo(request.clone())
                                            >
                                                "Desfazer"
                                            </button>
                                        }
                                    })}
                            </div>
                        }
                    })
            }}
        </div>
        <p class="sr-only" role="status">
            {move || app.announcement.get()}
        </p>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_RESULT: LastResult = LastResult {
        is_unresolved: false,
        is_news: false,
    };

    #[test]
    fn only_a_result_that_still_matters_survives_the_return() {
        let news = LastResult {
            is_news: true,
            ..NO_RESULT
        };
        let unresolved = LastResult {
            is_unresolved: true,
            ..NO_RESULT
        };
        assert_eq!(first_look(Tap::None, NO_RESULT), FirstLook::Compare);
        assert_eq!(first_look(Tap::None, news), FirstLook::Keep);
        assert_eq!(first_look(Tap::None, unresolved), FirstLook::Refresh);
        for result in [news, unresolved] {
            assert_eq!(first_look(Tap::Waiting, result), FirstLook::CompareForTap);
        }
        assert_eq!(first_look(Tap::Comparing, NO_RESULT), FirstLook::Keep);
    }

    #[test]
    fn a_clock_set_back_does_not_make_a_result_recent() {
        let ended = 10 * UNSEEN_RESULT_MS;
        assert!(is_recent(ended, ended));
        assert!(is_recent(ended, ended + UNSEEN_RESULT_MS - 1));
        assert!(!is_recent(ended, ended + UNSEEN_RESULT_MS));
        assert!(!is_recent(ended, ended - 1));
    }
}
