//! Pairing with the other phone, and the menu and dialog around it.

use heimdall_types::{Invitation, Peer};
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;

use crate::app::{App, Layer, Sheet, focus_heading, hold_focus};
use crate::bridge::link as bridge;
use crate::clock;
use crate::icons::{Icon, draw};
use crate::outlook::peer_name;

/// A shorter validity than this is a mistake, and renewing it would never end.
const SHORTEST_INVITATION_MS: u64 = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Show,
    Scan,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Code {
    Making,
    /// As a `data:` address of an image.
    Ready(String),
    Expired,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Scan {
    Idle,
    Running,
    Failed(String),
}

#[derive(Clone, Copy)]
struct Screen {
    app: App,
    tab: RwSignal<Tab>,
    code: RwSignal<Code>,
    scan: RwSignal<Scan>,
    paired: StoredValue<bool>,
    /// Changing tabs or leaving makes an earlier answer worthless.
    turn: StoredValue<u32>,
}

impl Screen {
    fn next_turn(self) -> u32 {
        self.turn.update_value(|n| *n = n.wrapping_add(1));
        self.turn.get_value()
    }

    /// Also false once the screen is gone.
    fn is_current(self, turn: u32) -> bool {
        self.turn.try_get_value() == Some(turn)
    }

    fn show_code(self) {
        let turn = self.next_turn();
        self.tab.set(Tab::Show);
        self.code.set(Code::Making);
        spawn_local(async move {
            bridge::cancel_link().await;
            while self.is_current(turn) {
                let invitation = bridge::invite().await;
                if !self.is_current(turn) {
                    return;
                }
                let valid_ms = invitation
                    .as_ref()
                    .map_or(0, |i| i.expires_at.saturating_sub(clock::now()));
                match invitation {
                    Ok(invitation) => self.code.set(Code::Ready(image(&invitation))),
                    Err(reason) => return self.code.set(Code::Failed(reason)),
                }
                let expires_at = clock::now() + valid_ms;
                let answer =
                    bridge::wait_for_peer(i32::try_from(valid_ms).unwrap_or(i32::MAX)).await;
                if !self.is_current(turn) {
                    return;
                }
                let answer = self.confirm(answer.map(Some)).await;
                if !self.is_current(turn) {
                    return;
                }
                match answer {
                    Ok(Some(peer)) => return self.finish(peer),
                    // Nobody is looking at a code that would be renewed in the background.
                    _ if clock::now() >= expires_at
                        && (document().hidden() || valid_ms < SHORTEST_INVITATION_MS) =>
                    {
                        return self.code.set(Code::Expired);
                    }
                    _ if clock::now() >= expires_at => {}
                    Ok(None) => return self.code.set(Code::Expired),
                    Err(reason) => return self.code.set(Code::Failed(reason)),
                }
            }
        });
    }

    fn scan(self) {
        if self.scan.get_untracked() == Scan::Running {
            return;
        }
        let turn = self.next_turn();
        self.tab.set(Tab::Scan);
        self.scan.set(Scan::Running);
        spawn_local(async move {
            bridge::cancel_link().await;
            let answer = bridge::scan_invitation().await;
            let answer = self.confirm(answer).await;
            if !self.is_current(turn) {
                return;
            }
            match answer {
                Ok(Some(peer)) => self.finish(peer),
                Ok(None) => self.scan.set(Scan::Idle),
                Err(reason) => self.scan.set(Scan::Failed(reason)),
            }
        });
    }

    /// The pairing may have worked even when its answer got lost.
    async fn confirm(self, answer: Result<Option<Peer>, String>) -> Result<Option<Peer>, String> {
        let Err(reason) = answer else { return answer };
        let before = self.app.link.peer.get_untracked();
        match bridge::peer().await {
            Ok(Some(peer)) if before.is_none_or(|before| before.id != peer.id) => Ok(Some(peer)),
            Ok(_) | Err(_) => Err(reason),
        }
    }

    fn finish(self, peer: Peer) {
        self.next_turn();
        self.paired.set_value(true);
        let app = self.app;
        let name = peer_name(&peer.name);
        app.link.paired_with(peer);
        app.close();
        app.notify(format!("Pareado com o {name}"));
        app.reload(false);
    }
}

/// As an image, whatever is inside cannot touch the page.
fn image(invitation: &Invitation) -> String {
    const NAMESPACE: &str = "xmlns=\"http://www.w3.org/2000/svg\"";
    let svg = &invitation.qr_svg;
    let svg = if svg.contains("xmlns=") {
        svg.clone()
    } else {
        svg.replacen("<svg", &format!("<svg {NAMESPACE}"), 1)
    };
    let svg = String::from(js_sys::encode_uri_component(&svg));
    format!("data:image/svg+xml,{svg}")
}

#[component]
pub fn Pairing() -> impl IntoView {
    let app = expect_context::<App>();
    let screen = Screen {
        app,
        tab: RwSignal::new(Tab::Show),
        code: RwSignal::new(Code::Making),
        scan: RwSignal::new(Scan::Idle),
        paired: StoredValue::new(false),
        turn: StoredValue::new(0),
    };
    let replaces = app
        .link
        .peer
        .get_untracked()
        .map(|peer| peer_name(&peer.name));
    focus_heading();
    screen.show_code();
    on_cleanup(move || {
        if screen.paired.get_value() {
            return;
        }
        spawn_local(async move {
            bridge::cancel_link().await;
            app.link.check_peer().await;
            app.link.set_pairing(false);
            // The search for the phone already paired had stopped for this screen.
            app.reload(false);
        });
        focus_heading();
    });
    let is_on = move |tab| screen.tab.get() == tab;
    view! {
        <main class="screen pairing">
            <header class="top-bar">
                <button class="icon-button pressable" aria-label="Voltar" on:click=move |_| app.close()>
                    {draw(Icon::Back)}
                </button>
                <div class="heading">
                    <h1 class="title-large" tabindex="-1">
                        "Parear os celulares"
                    </h1>
                </div>
            </header>
            <div class="scroll">
                <div class="tabs" role="radiogroup" aria-label="Como parear" on:keydown=move_focus>
                    <button
                        class="label-large pressable"
                        role="radio"
                        aria-checked=move || is_on(Tab::Show).to_string()
                        tabindex=move || if is_on(Tab::Show) { "0" } else { "-1" }
                        on:click=move |_| {
                            if screen.tab.get_untracked() != Tab::Show {
                                screen.show_code();
                            }
                        }
                    >
                        {draw(Icon::QrCode)}
                        <span>"Mostrar QR"</span>
                    </button>
                    <button
                        class="label-large pressable"
                        role="radio"
                        aria-checked=move || is_on(Tab::Scan).to_string()
                        tabindex=move || if is_on(Tab::Scan) { "0" } else { "-1" }
                        on:click=move |_| screen.scan()
                    >
                        {draw(Icon::Camera)}
                        <span>"Ler QR"</span>
                    </button>
                </div>
                <div role="status">
                    {move || match screen.tab.get() {
                        Tab::Show => view! { <CodePane screen /> }.into_any(),
                        Tab::Scan => view! { <ScanPane screen /> }.into_any(),
                    }}
                </div>
                {replaces
                    .map(|name| {
                        view! {
                            <p class="pairing-note body-medium">
                                {format!("O Heimdall pareia com um celular por vez. O {name} deixa de estar pareado.")}
                            </p>
                        }
                    })}
            </div>
        </main>
    }
}

/// Arrows only move the focus, because choosing "Ler QR" opens the camera.
fn move_focus(event: web_sys::KeyboardEvent) {
    let forward = match event.key().as_str() {
        "ArrowRight" | "ArrowDown" => true,
        "ArrowLeft" | "ArrowUp" => false,
        _ => return,
    };
    event.prevent_default();
    let Some(current) = event
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .and_then(|e| e.closest("[role=radio], [role=menuitem]").ok().flatten())
    else {
        return;
    };
    let next = if forward {
        current.next_element_sibling()
    } else {
        current.previous_element_sibling()
    };
    if let Some(next) = next.and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok()) {
        // It is on screen, next to the one in focus.
        next.focus().ok();
    }
}

#[component]
fn CodePane(screen: Screen) -> impl IntoView {
    move || match screen.code.get() {
        Code::Making => view! {
            <div class="qr waiting">
                <i class="spinner"></i>
                <span class="sr-only">"Preparando o código"</span>
            </div>
        }
        .into_any(),
        Code::Ready(image) => view! {
            <div class="qr">
                <img src=image alt="QR code deste celular" />
            </div>
            <p class="instruction title-medium">"No outro celular, toque em Ler QR"</p>
        }
        .into_any(),
        Code::Expired => view! {
            <Trouble
                title="O código expirou"
                reason="Cada código vale por pouco tempo.".into()
                button="Mostrar outro código"
                icon=Icon::Refresh
                run=Callback::new(move |()| screen.show_code())
            />
        }
        .into_any(),
        Code::Failed(reason) => view! {
            <Trouble
                title="O pareamento não terminou"
                reason
                button="Mostrar outro código"
                icon=Icon::Refresh
                run=Callback::new(move |()| screen.show_code())
            />
        }
        .into_any(),
    }
}

#[component]
fn ScanPane(screen: Screen) -> impl IntoView {
    move || match screen.scan.get() {
        Scan::Idle | Scan::Running => {
            let running = move || screen.scan.get() == Scan::Running;
            view! {
                <div class="viewfinder" aria-hidden="true">
                    <span>{draw(Icon::QrCode)}</span>
                </div>
                <p class="instruction title-medium">"Aponte para o QR do outro celular"</p>
                <button
                    class="button title-medium pressable filled"
                    aria-disabled=move || running().then_some("true")
                    on:click=move |_| screen.scan()
                >
                    {move || {
                        if running() {
                            view! { <i class="spinner"></i> }.into_any()
                        } else {
                            draw(Icon::Camera).into_any()
                        }
                    }}
                    <span>{move || if running() { "Pareando" } else { "Abrir a câmera" }}</span>
                </button>
            }
            .into_any()
        }
        Scan::Failed(reason) => view! {
            <Trouble
                title="O pareamento não terminou"
                reason
                button="Abrir a câmera"
                icon=Icon::Camera
                run=Callback::new(move |()| screen.scan())
            />
        }
        .into_any(),
    }
}

#[component]
fn Trouble(
    title: &'static str,
    reason: String,
    button: &'static str,
    icon: Icon,
    run: Callback<()>,
) -> impl IntoView {
    view! {
        <div class="problem-card">
            <p class="title-medium">{title}</p>
            <p class="body-medium">{reason}</p>
            <button class="text-button title-medium pressable" on:click=move |_| run.run(())>
                {draw(icon)}
                <span>{button}</span>
            </button>
        </div>
    }
}

#[component]
pub fn MenuPopup() -> impl IntoView {
    let app = expect_context::<App>();
    let menu = NodeRef::<html::Div>::new();
    hold_focus(menu);
    let peer = app
        .link
        .peer
        .get_untracked()
        .map(|peer| peer_name(&peer.name));
    let pair_label = if peer.is_some() {
        "Parear outro celular"
    } else {
        "Parear com o outro celular"
    };
    view! {
        <button class="scrim clear" aria-label="Fechar o menu" tabindex="-1" on:click=move |_| app.close()></button>
        <div
            class="menu"
            role="menu"
            aria-label="Mais opções"
            tabindex="-1"
            node_ref=menu
            on:keydown=move |event| {
                let on_menu = event.target() == event.current_target();
                if on_menu && event.key() == "ArrowDown" {
                    event.prevent_default();
                    focus_first_item();
                } else {
                    move_focus(event);
                }
            }
        >
            <button
                class="body-large pressable"
                role="menuitem"
                on:click=move |_| app.replace_top(Layer::Sheet(Sheet::Shortcuts))
            >
                {draw(Icon::Widget)}
                <span>"Atalhos e widgets"</span>
            </button>
            <button
                class="body-large pressable"
                role="menuitem"
                on:click=move |_| app.replace_top(Layer::Sheet(Sheet::Ahead))
            >
                {draw(Icon::Clock)}
                <span>"Com o app fechado"</span>
            </button>
            <button class="body-large pressable" role="menuitem" on:click=move |_| app.open_pairing(true)>
                {draw(Icon::Phones)}
                <span>{pair_label}</span>
            </button>
            {peer
                .map(|name| {
                    view! {
                        <button
                            class="body-large pressable"
                            role="menuitem"
                            on:click=move |_| {
                                if !app.blocked_by_copy() {
                                    app.replace_top(Layer::Unpair);
                                }
                            }
                        >
                            {draw(Icon::Unlink)}
                            <span>{format!("Desemparelhar o {name}")}</span>
                        </button>
                    }
                })}
        </div>
    }
}

fn focus_first_item() {
    if let Some(item) = document()
        .query_selector(".menu [role=menuitem]")
        .ok()
        .flatten()
        .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
    {
        // The menu is open, so its first item can take focus.
        item.focus().ok();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Unpairing {
    Asking,
    Running,
    Failed(String),
}

#[component]
pub fn UnpairDialog() -> impl IntoView {
    let app = expect_context::<App>();
    let dialog = NodeRef::<html::Div>::new();
    hold_focus(dialog);
    let name = app
        .link
        .peer
        .get_untracked()
        .map_or_else(|| peer_name(""), |peer| peer_name(&peer.name));
    let title = format!("Desemparelhar o {name}?");
    let stage = RwSignal::new(Unpairing::Asking);
    let running = move || stage.with(|s| *s == Unpairing::Running);
    let unpair = move |_| {
        if untrack(running) || app.blocked_by_copy() {
            return;
        }
        stage.set(Unpairing::Running);
        let name = name.clone();
        spawn_local(async move {
            let mut result = bridge::forget_peer().await;
            if result.is_err() && matches!(bridge::peer().await, Ok(None)) {
                result = Ok(());
            }
            match result {
                Ok(()) => {
                    app.link.unpaired();
                    app.close();
                    app.notify(format!("{name} desemparelhado"));
                }
                // The dialog may have been closed meanwhile.
                Err(reason) => {
                    stage.try_set(Unpairing::Failed(reason));
                }
            }
        });
    };
    view! {
        <button class="scrim" aria-label="Fechar" tabindex="-1" on:click=move |_| app.close()></button>
        <div
            class="dialog"
            role="alertdialog"
            aria-modal="true"
            aria-labelledby="unpair-title"
            aria-describedby="unpair-text"
            tabindex="-1"
            node_ref=dialog
        >
            <h2 id="unpair-title" class="headline-small">
                {title}
            </h2>
            <p id="unpair-text" class="body-medium" aria-live="polite">
                {move || match stage.get() {
                    Unpairing::Failed(reason) => reason,
                    Unpairing::Asking | Unpairing::Running => {
                        "Os saves e os backups ficam nos dois. Para sincronizar de novo, será preciso parear."
                            .into()
                    }
                }}
            </p>
            <div class="choices">
                <button class="text-button label-large pressable" on:click=move |_| app.close()>
                    "Cancelar"
                </button>
                <button
                    class="text-button label-large pressable"
                    aria-disabled=move || running().then_some("true")
                    on:click=unpair
                >
                    {draw(Icon::Unlink)}
                    <span>"Desemparelhar"</span>
                </button>
            </div>
        </div>
    }
}
