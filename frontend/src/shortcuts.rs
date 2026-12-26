//! The ways into Heimdall from outside the app: what a tap on them does, what they show
//! and the sheet that adds them.

use heimdall_types::{Glance, Shortcuts};
use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::app::{App, Layer};
use crate::bridge::shortcuts as bridge;
use crate::icons::{Icon, draw};
use crate::sheet::SheetFrame;
use crate::{glance, panel};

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
        let glance = Memo::new(move |_| self.glance());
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
                    Layer::Restore(_) | Layer::Pair | Layer::Unpair | Layer::Setup => true,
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

    /// `None` while the panel is about to change on its own.
    fn glance(self) -> Option<Glance> {
        if self.is_looking() || self.link.is_copying() {
            return None;
        }
        let seen_at = self.now.get();
        let needs_setup = self.status.with(|status| {
            status.as_ref().is_some_and(|status| {
                !status.is_ready() && !panel::only_needs_restart(status, self.was_ready.get())
            })
        });
        if needs_setup {
            return Some(glance::of_setup(seen_at));
        }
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
    Widget,
}

impl Shortcut {
    fn label(self) -> &'static str {
        match self {
            Self::Tile => "Configurações rápidas",
            Self::Widget => "Widget",
        }
    }

    /// As a masculine noun.
    fn name(self) -> &'static str {
        match self {
            Self::Tile => "Botão das Configurações rápidas",
            Self::Widget => "Widget",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Tile => Icon::Tile,
            Self::Widget => Icon::Widget,
        }
    }

    /// Android only says it of a tile that Heimdall already saw coming or going, so not
    /// knowing is the usual answer before the first one. Adding it twice does no harm.
    fn is_there(self, found: Option<Shortcuts>) -> bool {
        let state = found.and_then(|found| match self {
            Self::Tile => found.tile,
            Self::Widget => found.widget,
        });
        state == Some(true)
    }

    async fn add(self) -> Result<bool, String> {
        match self {
            Self::Tile => bridge::add_tile().await,
            Self::Widget => bridge::add_widget().await,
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
            (Ok(false), Self::Widget) => {
                Some("A tela inicial não abriu o pedido do widget. Nada mudou.".into())
            }
            (Err(reason), _) => Some(reason),
        }
    }
}

/// `None` until the first answer; inside, `None` when nobody could say.
type Found = RwSignal<Option<Option<Shortcuts>>>;

#[component]
pub fn ShortcutsSheet() -> impl IntoView {
    let found: Found = RwSignal::new(None);
    let answer = RwSignal::new(None::<String>);
    let added = RwSignal::new(None::<Shortcut>);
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
    view! {
        <SheetFrame name="Atalhos">
            <div class="content">
                <h2 class="headline-small">"Sincronizar com um toque"</h2>
                <p class="body-large lead">
                    "O atalho abre o Heimdall, compara os saves e copia se não houver nada a escolher. Deixe o Heimdall aberto também no outro celular."
                </p>
                <ul class="kept shortcuts">
                    {[Shortcut::Tile, Shortcut::Widget]
                        .map(|shortcut| view! { <Row shortcut found answer added /> })
                        .collect_view()}
                </ul>
                <div role="status">
                    // The row shows it; this is for TalkBack.
                    {move || {
                        added
                            .get()
                            .map(|s| view! { <p class="sr-only">{format!("{} adicionado", s.name())}</p> })
                    }}
                    {move || answer.get().map(|answer| view! { <p class="body-medium answer">{answer}</p> })}
                </div>
            </div>
        </SheetFrame>
    }
}

#[component]
fn Row(
    shortcut: Shortcut,
    found: Found,
    answer: RwSignal<Option<String>>,
    added: RwSignal<Option<Shortcut>>,
) -> impl IntoView {
    let asking = RwSignal::new(false);
    let is_there = Memo::new(move |_| found.get().map(|found| shortcut.is_there(found)));
    Effect::new(move |before: Option<Option<bool>>| {
        let now = is_there.get();
        if before == Some(Some(false)) && now == Some(true) {
            added.set(Some(shortcut));
        }
        now
    });
    let can_add = move || is_there.get() == Some(false) && !asking.get();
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
            answer.try_set(shortcut.answer(reply));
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
        let (icon, label) = match is_there.get()? {
            true => (Icon::Check, "Adicionado"),
            false => (Icon::Add, "Adicionar"),
        };
        Some(view! { {draw(icon)} {label} }.into_any())
    };
    view! {
        <li>
            <button
                class="item pressable"
                aria-disabled=move || (!can_add()).then_some("true")
                on:click=add
            >
                {draw(shortcut.icon())}
                <span class="text body-large">{shortcut.label()}</span>
                <span
                    class="row-action label-large"
                    class:done=move || is_there.get() == Some(true)
                >
                    {action}
                </span>
            </button>
        </li>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_nobody_knows_about_can_still_be_added() {
        let found = Some(Shortcuts {
            tile: None,
            widget: Some(true),
        });
        assert!(!Shortcut::Tile.is_there(found));
        assert!(Shortcut::Widget.is_there(found));
        assert!(!Shortcut::Widget.is_there(None));
    }

    #[test]
    fn only_a_refusal_or_a_failure_is_explained() {
        for shortcut in [Shortcut::Tile, Shortcut::Widget] {
            assert_eq!(shortcut.answer(Ok(true)), None);
            assert!(shortcut.answer(Ok(false)).is_some());
            let failed = shortcut.answer(Err("Motivo.".into()));
            assert_eq!(failed.as_deref(), Some("Motivo."));
        }
    }
}
