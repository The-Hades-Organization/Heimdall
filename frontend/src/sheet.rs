//! Modal sheets: a save's details and the two help texts.

use heimdall_types::{Action, Save};
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::app::{App, Layer, Sheet, focus_heading};
use crate::icons::{Icon, draw};
use crate::{clock, panel, text};

#[component]
pub fn Sheets() -> impl IntoView {
    let app = expect_context::<App>();
    let sheet = Memo::new(move |_| app.sheet());
    move || {
        sheet.get().map(|sheet| match sheet {
            Sheet::Save(id) => view! { <Details id /> }.into_any(),
            Sheet::HowTo => view! { <HowTo /> }.into_any(),
            Sheet::HowToFix => view! { <HowToFix /> }.into_any(),
        })
    }
}

#[component]
fn SheetFrame(#[prop(into)] name: Signal<String>, children: Children) -> impl IntoView {
    let app = expect_context::<App>();
    let dialog = NodeRef::<html::Div>::new();
    let opener = StoredValue::new_local(
        document()
            .active_element()
            .and_then(|e| e.dyn_into::<HtmlElement>().ok())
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
    view! {
        <button class="scrim" aria-label="Fechar" tabindex="-1" on:click=move |_| app.close()></button>
        <div
            class="sheet"
            role="dialog"
            aria-modal="true"
            aria-label=move || name.get()
            tabindex="-1"
            node_ref=dialog
        >
            <button class="handle" aria-label="Fechar" on:click=move |_| app.close()></button>
            {children()}
        </div>
    }
}

#[component]
fn Details(id: String) -> impl IntoView {
    let app = expect_context::<App>();
    let save = Memo::new(move |_| {
        app.snapshot.with(|snapshot| {
            snapshot
                .iter()
                .flat_map(|l| &l.games)
                .flat_map(|j| &j.saves)
                .find(|s| s.id == id)
                .cloned()
        })
    });
    Effect::new(move || {
        if save.with(Option::is_none) {
            app.close();
        }
    });
    let name = Signal::derive(move || save.get().map(|s| s.name).unwrap_or_default());
    let stale_note = Memo::new(move |_| {
        let stopped = app
            .status
            .with(|e| e.as_ref().is_some_and(|e| !e.shizuku.running));
        if stopped {
            Some("Dados da última leitura. Sem o Shizuku, o Heimdall não vê os saves.")
        } else if app.failure.with(Option::is_some) {
            Some("Dados da última leitura que funcionou.")
        } else {
            None
        }
    });
    view! {
        <SheetFrame name>
            <div class="content">
                <h2 class="headline-small">{move || name.get()}</h2>
                {move || stale_note.get().map(|note| view! { <p class="body-large lead">{note}</p> })}
                {move || save.get().map(|save| fact_sheet(&save, app.now.get()))}
            </div>
        </SheetFrame>
    }
}

fn fact_sheet(save: &Save, now: u64) -> impl IntoView + use<> {
    let facts = text::facts(save, clock::moment(save.saved_at), clock::moment(now));
    view! {
        {save
            .warning
            .map(|warning| {
                let (title, explanation) = text::warning(warning);
                view! {
                    <div class="alert">
                        {draw(Icon::Error)} <div>
                            <p class="title-medium">{title}</p>
                            <p class="body-medium">{explanation}</p>
                        </div>
                    </div>
                }
            })}
        {(!facts.is_empty())
            .then(|| {
                view! {
                    <dl class="facts">
                        {facts
                            .into_iter()
                            .map(|(name, value)| {
                                view! {
                                    <div>
                                        <dt class="body-medium">{name}</dt>
                                        <dd class="body-large tabular">{value}</dd>
                                    </div>
                                }
                            })
                            .collect_view()}
                    </dl>
                }
            })}
        <p class="body-medium description">{text::description(save)}</p>
    }
}

const STEPS: [(&str, &str); 5] = [
    (
        "Instalar o Shizuku",
        "Baixe na Play Store. É ele que abre as pastas dos jogos para o Heimdall.",
    ),
    (
        "Ativar as Opções do desenvolvedor",
        "Fica em Configurações, Sobre o telefone, Informações do software. Toque 7 vezes em Número de compilação.",
    ),
    (
        "Ligar a Depuração por Wi-Fi",
        "Fica nas Opções do desenvolvedor. Pode desligar sozinha quando o celular muda de rede.",
    ),
    (
        "Parear e iniciar o Shizuku",
        "No Shizuku, toque em Pareamento. Digite na notificação dele o código que o Android mostrar. Depois toque em Iniciar.",
    ),
    (
        "Permitir o Heimdall",
        "O Shizuku pergunta se o Heimdall pode usar o acesso. Toque em Permitir.",
    ),
];

#[component]
fn HowTo() -> impl IntoView {
    view! {
        <SheetFrame name="Como fazer">
            <div class="content">
                <h2 class="headline-small">"Como fazer"</h2>
                <p class="body-medium">
                    "O Android não deixa um app ver a pasta de outro. O Shizuku abre essa porta. Faça isto uma vez."
                </p>
                <ol class="how-to">
                    {STEPS
                        .map(|(title, explanation)| {
                            view! {
                                <li>
                                    <p class="title-medium">{title}</p>
                                    <p class="body-medium">{explanation}</p>
                                </li>
                            }
                        })
                        .collect_view()}
                </ol>
            </div>
        </SheetFrame>
    }
}

#[component]
fn HowToFix() -> impl IntoView {
    let app = expect_context::<App>();
    let action = panel::PanelAction::OpenShizuku;
    view! {
        <SheetFrame name="Iniciar o Shizuku">
            <div class="content">
                <h2 class="headline-small">"Iniciar o Shizuku"</h2>
                <ol class="how-to">
                    <li class="body-large">"Abra o Shizuku e toque em Iniciar."</li>
                    <li class="body-large">
                        "Se ele pedir, ligue de novo a Depuração por Wi-Fi, nas Opções do desenvolvedor."
                    </li>
                    <li class="body-large">"Volte ao Heimdall."</li>
                </ol>
                <p class="body-medium">
                    "O que você já configurou continua valendo. O Android para o Shizuku quando o celular reinicia."
                </p>
            </div>
            <div class="footer">
                <button
                    class="button title-medium pressable filled"
                    on:click=move |_| {
                        app.close();
                        app.perform(Action::OpenShizuku);
                    }
                >
                    {draw(action.icon())}
                    <span>{action.label()}</span>
                </button>
                <button class="text-button title-medium pressable" on:click=move |_| app.replace_top(Layer::Setup)>
                    {draw(Icon::Checklist)}
                    <span>"Conferir as etapas"</span>
                </button>
            </div>
        </SheetFrame>
    }
}
