//! The ways into Heimdall from outside the app: what a tap on them does, what they show
//! and the sheet that adds them.

use heimdall_types::{Glance, GlanceList, Shortcuts, WidgetKind};
use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::app::{App, Layer};
use crate::bridge::shortcuts as bridge;
use crate::icons::{Icon, draw};
use crate::outlook::peer_name;
use crate::sheet::SheetFrame;
use crate::widgets::{self, Miniature, SETS, WidgetSet};
use crate::{glance, panel, record, storage};

/// The tap on the button of a shortcut. It is worth one comparison.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tap {
    #[default]
    None,
    /// It came before the app was back on screen.
    Waiting,
    /// The comparison under way belongs to it.
    Comparing,
}

impl App {
    pub fn watch_shortcuts(self) {
        spawn_local(async move {
            bridge::on_shortcut(move || self.take_shortcut()).await;
            self.take_shortcut();
        });
        Effect::new(move || self.link.record.with(|r| storage::save_record(r.as_ref())));
        let list = Memo::new(move |_| self.list());
        // Also when the sentence does not change: a copy led by the other phone needs it.
        Effect::new(move || spawn_local(bridge::keep_list(list.get())));
        let glance = Memo::new(move |_| Some(self.glance()?.with_list(list.get())));
        Effect::new(move || {
            if let Some(glance) = glance.get() {
                self.show_glance(glance);
            }
        });
    }

    fn take_shortcut(self) {
        spawn_local(async move {
            if bridge::take_shortcut().await {
                self.follow_shortcut();
            }
        });
    }

    fn follow_shortcut(self) {
        if untrack(|| self.is_busy_elsewhere()) {
            return;
        }
        self.link.leave_served_copy();
        self.go_home();
        if document().hidden() {
            self.tap.set_value(Tap::Waiting);
        } else if self.is_comparing_on_return() {
            // Opening the app already started the comparison that the tap asks for.
            self.tap.set_value(Tap::Comparing);
        } else {
            self.compare_for_shortcut();
        }
    }

    pub fn compare_for_shortcut(self) {
        self.reload(false);
        self.tap.set_value(Tap::Comparing);
    }

    /// Something that a shortcut must not interrupt, or nothing to compare with.
    fn is_busy_elsewhere(self) -> bool {
        (self.link.is_copying() && !self.link.has_served())
            || self.link.is_unpaired()
            || self.in_setup()
            || self.layers.with(|layers| {
                layers.iter().any(|layer| match layer {
                    Layer::Restore(_)
                    | Layer::CloseGame(_)
                    | Layer::Pair
                    | Layer::Unpair
                    | Layer::Setup => true,
                    Layer::Sheet(_) | Layer::Backups(_) | Layer::Menu | Layer::CopyGuard => false,
                })
            })
    }

    /// The comparison of a tap ended, well or not, and no later one belongs to it.
    pub fn end_shortcut(self) {
        let tapped = self.tap.get_value() == Tap::Comparing;
        self.tap.set_value(Tap::None);
        if tapped && untrack(|| self.can_copy_unattended()) {
            self.sync();
        }
    }

    fn can_copy_unattended(self) -> bool {
        self.top().is_none()
            && self.is_readable()
            && self
                .snapshot
                .with(|snapshot| snapshot.as_ref().is_some_and(panel::is_sound))
            && self
                .outlook
                .with(|outlook| outlook.as_ref().is_some_and(|o| o.can_copy_unattended()))
    }

    /// For a copy about to start, which may come before the effect that follows the list.
    pub fn keep_list_now(self) -> impl Future<Output = ()> {
        bridge::keep_list(untrack(|| self.list()))
    }

    /// The saves of both phones, or only of this one while there is no other: without
    /// them, every widget would look the same.
    fn list(self) -> GlanceList {
        let (peer, record) = (self.link.peer.get(), self.link.record.get());
        let name = match (&peer, &record) {
            (Some(peer), _) => Some(&*peer.name),
            // Who the other phone is may not be known yet.
            (None, Some(record)) => Some(record.peer_name()),
            (None, None) => None,
        };
        let games = self.snapshot.with(|snapshot| {
            let snapshot = snapshot.as_ref()?;
            let decisions = self.link.decisions.get();
            Some(record::games(record.as_ref(), snapshot, &decisions))
        });
        GlanceList::new(
            name.map(peer_name),
            record.as_ref().map(|record| record.compared_at),
            games.unwrap_or_default(),
        )
    }

    /// `None` while the panel is about to change on its own.
    fn glance(self) -> Option<Glance> {
        if self.is_looking() || self.link.is_copying() {
            return None;
        }
        let seen_at = self.now.get();
        let is_known = self.status.with(Option::is_some) || self.failure.with(Option::is_some);
        // Without the saves of this phone, the other one does not matter.
        if !is_known || (self.is_readable() && self.link.is_undecided()) {
            return None;
        }
        self.panel.with(|panel| glance::of_panel(panel, seen_at))
    }

    fn show_glance(self, glance: Glance) {
        if self
            .shown
            .with_value(|shown| shown.as_ref() == Some(&glance))
        {
            return;
        }
        self.shown.set_value(Some(glance.clone()));
        spawn_local(async move {
            if !bridge::show_glance(glance).await {
                self.shown.set_value(None);
            }
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shortcut {
    Tile,
    Widget(WidgetKind),
}

impl Shortcut {
    fn label(self) -> &'static str {
        match self {
            Self::Tile => "Configurações rápidas",
            Self::Widget(kind) => widgets::name(kind),
        }
    }

    /// For TalkBack, once it is there.
    fn arrival(self) -> String {
        match self {
            Self::Tile => "Botão das Configurações rápidas adicionado".into(),
            Self::Widget(kind) => format!("Widget {} adicionado", widgets::name(kind)),
        }
    }

    /// Android only says it of a tile that Heimdall already saw coming or going, so not
    /// knowing is the usual answer before the first one. Adding it twice does no harm.
    fn is_there(self, found: Option<&Shortcuts>) -> bool {
        found.is_some_and(|found| match self {
            Self::Tile => found.tile == Some(true),
            Self::Widget(kind) => found.added.contains(&kind),
        })
    }

    /// A home screen takes the same widget many times; there is only one tile.
    /// `is_there` is `None` until Android answers.
    fn can_add(self, is_there: Option<bool>) -> bool {
        match self {
            Self::Tile => is_there == Some(false),
            Self::Widget(_) => true,
        }
    }

    async fn add(self) -> Result<bool, String> {
        match self {
            Self::Tile => bridge::add_tile().await,
            Self::Widget(kind) => bridge::add_widget(kind).await,
        }
    }

    /// What to say after asking Android, or `None` when there is nothing to explain. A
    /// phone where it can only be done by hand says how in the error.
    fn answer(self, added: Result<bool, String>) -> Option<String> {
        match (added, self) {
            (Ok(true), _) => None,
            (Ok(false), Self::Tile) => {
                Some("O botão não entrou nas Configurações rápidas. Nada mudou.".into())
            }
            (Ok(false), Self::Widget(_)) => {
                Some("A tela inicial não abriu o pedido do widget. Nada mudou.".into())
            }
            (Err(reason), _) => Some(reason),
        }
    }
}

/// `None` until the first answer; inside, `None` when nobody could say.
type Found = RwSignal<Option<Option<Shortcuts>>>;

/// The last answer that needs words, beside the row it is about.
type Answer = RwSignal<Option<(Shortcut, String)>>;

#[component]
pub fn ShortcutsSheet() -> impl IntoView {
    let found: Found = RwSignal::new(None);
    let answer: Answer = RwSignal::new(None);
    let look = move || {
        spawn_local(async move {
            let now = bridge::shortcuts().await;
            // The sheet may have closed in the meantime.
            found.try_set(Some(now));
        });
    };
    look();
    let look_again = move || {
        if !document().hidden() {
            look();
        }
    };
    // Android answers about the widget only by having it, or not, when the app is back.
    let listeners = [
        window_event_listener(ev::focus, move |_| look_again()),
        window_event_listener(ev::visibilitychange, move |_| look_again()),
    ];
    on_cleanup(move || {
        for listener in listeners {
            listener.remove();
        }
    });
    let set = move |set: &'static WidgetSet| {
        let rows = set.kinds.iter().map(|&kind| {
            let shortcut = Shortcut::Widget(kind);
            view! { <Row shortcut found answer /> }
        });
        view! {
            <h4 class="title-medium set-title">{set.title}</h4>
            <ul class="kept shortcuts">{rows.collect_view()}</ul>
        }
    };
    view! {
        <SheetFrame name="Atalhos e widgets">
            <div class="content">
                <h2 class="headline-small">"Sincronizar com um toque"</h2>
                <p class="body-large lead">
                    "O atalho abre o Heimdall, compara os saves e copia se não houver nada a escolher. Deixe o Heimdall aberto também no outro celular."
                </p>
                <ul class="kept shortcuts">
                    <Row shortcut=Shortcut::Tile found answer />
                </ul>
                <h3 class="title-large widgets-title">"Widgets"</h3>
                <p class="body-medium">"Todos estão também na lista de widgets do Android."</p>
                {SETS.iter().map(set).collect_view()}
            </div>
        </SheetFrame>
    }
}

#[component]
fn Row(shortcut: Shortcut, found: Found, answer: Answer) -> impl IntoView {
    let asking = RwSignal::new(false);
    let has_arrived = RwSignal::new(false);
    let is_there = Memo::new(move |_| {
        found.with(|found| {
            let found = found.as_ref()?;
            Some(shortcut.is_there(found.as_ref()))
        })
    });
    Effect::new(move |before: Option<Option<bool>>| {
        let now = is_there.get();
        if before == Some(Some(false)) && now == Some(true) {
            has_arrived.set(true);
        }
        now
    });
    let can_add = move || shortcut.can_add(is_there.get()) && !asking.get();
    let add = move |_| {
        if !untrack(can_add) {
            return;
        }
        asking.set(true);
        answer.set(None);
        spawn_local(async move {
            let reply = shortcut.add().await;
            let now = bridge::shortcuts().await;
            // All of these are gone once the sheet closes.
            asking.try_set(false);
            found.try_set(Some(now));
            answer.try_set(shortcut.answer(reply).map(|text| (shortcut, text)));
        });
    };
    let action = move || {
        if asking.get() {
            return Some(
                view! {
                    <i class="spinner"></i>
                    <span class="sr-only">"Esperando a resposta do Android"</span>
                }
                .into_any(),
            );
        }
        let (icon, label) = match (shortcut, is_there.get()) {
            (Shortcut::Tile, None) => return None,
            (Shortcut::Tile, Some(true)) => (Icon::Check, "Adicionado"),
            (Shortcut::Widget(_), Some(true)) => (Icon::Add, "Adicionar outro"),
            (_, Some(false) | None) => (Icon::Add, "Adicionar"),
        };
        Some(view! { {draw(icon)} {label} }.into_any())
    };
    let is_done = move || shortcut == Shortcut::Tile && is_there.get() == Some(true);
    let support = move |kind| {
        if is_there.get() == Some(true) {
            view! {
                <span class="badge">{draw(Icon::Check)} "Na tela inicial"</span>
            }
            .into_any()
        } else {
            widgets::support(kind).into_any()
        }
    };
    let label = view! { <span class="name body-large">{shortcut.label()}</span> };
    let action = view! {
        <span class="row-action label-large" class:done=is_done>
            {action}
        </span>
    };
    let content = match shortcut {
        Shortcut::Tile => view! {
            {draw(Icon::Tile)}
            <span class="text">{label}</span>
            {action}
        }
        .into_any(),
        Shortcut::Widget(kind) => view! {
            <Miniature kind />
            <span class="caption">
                <span class="text">
                    {label} <span class="support body-medium">{move || support(kind)}</span>
                </span>
                {action}
            </span>
        }
        .into_any(),
    };
    let said = move || {
        answer.with(|answer| {
            let (about, text) = answer.as_ref()?;
            (*about == shortcut).then(|| text.clone())
        })
    };
    view! {
        <li>
            <button
                class="item pressable"
                class:widget=matches!(shortcut, Shortcut::Widget(_))
                aria-disabled=move || (!can_add()).then_some("true")
                on:click=add
            >
                {content}
            </button>
            <div role="status">
                // The row shows it; this is for TalkBack.
                {move || {
                    has_arrived
                        .get()
                        .then(|| view! { <p class="sr-only">{shortcut.arrival()}</p> })
                }}
                {move || said().map(|text| view! { <p class="body-medium answer">{text}</p> })}
            </div>
        </li>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVERY: [Shortcut; 3] = [
        Shortcut::Tile,
        Shortcut::Widget(WidgetKind::Adaptive),
        Shortcut::Widget(WidgetKind::Save),
    ];

    #[test]
    fn each_widget_is_known_apart() {
        let found = Shortcuts {
            tile: None,
            widget: Some(true),
            added: vec![WidgetKind::Save],
        };
        let there = EVERY.map(|shortcut| shortcut.is_there(Some(&found)));
        assert_eq!(there, [false, false, true]);
        assert_eq!(EVERY.map(|shortcut| shortcut.is_there(None)), [false; 3]);
    }

    #[test]
    fn a_widget_can_be_added_again_and_the_tile_cannot() {
        let can_add = |is_there| EVERY.map(|shortcut| shortcut.can_add(is_there));
        assert_eq!(can_add(Some(true)), [false, true, true]);
        assert_eq!(can_add(Some(false)), [true; 3]);
        // The tile waits for Android to say whether it is there.
        assert_eq!(can_add(None), [false, true, true]);
    }

    #[test]
    fn only_a_refusal_or_a_failure_is_explained() {
        for shortcut in EVERY {
            assert_eq!(shortcut.answer(Ok(true)), None);
            assert!(shortcut.answer(Ok(false)).is_some());
            let failed = shortcut.answer(Err("Motivo.".into()));
            assert_eq!(failed.as_deref(), Some("Motivo."));
        }
    }
}
