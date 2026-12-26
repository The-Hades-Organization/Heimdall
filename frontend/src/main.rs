//! Interface do protótipo: uma tela de testes e uma de fluidez.

mod fluidez;
mod ponte;
mod testes;

use leptos::prelude::*;

#[derive(Clone, Copy, PartialEq)]
enum Aba {
    Testes,
    Fluidez,
}

fn main() {
    leptos::mount::mount_to_body(App);
}

#[component]
fn App() -> impl IntoView {
    // Só depois do mount: é ele que inicia o executor do spawn_local.
    ponte::aplicar_cores();
    let aba = RwSignal::new(Aba::Testes);
    let botao = move |alvo: Aba, nome: &'static str| {
        view! {
            <button
                aria-current=move || (aba.get() == alvo).then_some("page")
                on:click=move |_| aba.set(alvo)
            >
                {nome}
            </button>
        }
    };
    view! {
        <main>
            {move || match aba.get() {
                Aba::Testes => view! { <testes::Testes /> }.into_any(),
                Aba::Fluidez => view! { <fluidez::Fluidez /> }.into_any(),
            }}
        </main>
        <nav>{botao(Aba::Testes, "Testes")} {botao(Aba::Fluidez, "Fluidez")}</nav>
    }
}
