use std::time::Duration;

use heimdall_tipos::{Acao, Estado, Par, Passo, Registro};
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsValue;

use crate::ponte;

#[component]
pub fn Testes() -> impl IntoView {
    let estado = RwSignal::new(Estado::default());
    let erro = RwSignal::new(None::<String>);
    let endereco = RwSignal::new(String::new());
    let codigo = RwSignal::new(String::new());
    let preenchido = StoredValue::new(false);

    let ler = move || {
        spawn_local(async move {
            match ponte::estado().await {
                Ok(novo) => {
                    if !preenchido.get_value() {
                        preenchido.set_value(true);
                        if let Some(par) = &novo.par {
                            endereco.set(par.endereco.clone());
                            codigo.set(par.codigo.clone());
                        }
                    }
                    // Só redesenha quando algo muda.
                    if estado.with_untracked(|atual| *atual != novo) {
                        estado.set(novo);
                    }
                }
                Err(e) => erro.set(Some(e)),
            }
        });
    };
    ler();
    if let Ok(relogio) = set_interval_with_handle(ler, Duration::from_secs(1)) {
        on_cleanup(move || relogio.clear());
    }

    let agir = move |acao: Acao, par: Option<Par>| {
        erro.set(None);
        spawn_local(async move {
            if let Err(e) = ponte::agir(acao, par).await {
                erro.set(Some(e));
            }
            ler();
        });
    };
    let botao = move |nome: &'static str, acao: Acao| {
        view! {
            <button
                class="botao"
                disabled=move || {
                    matches!(acao, Acao::IniciarTrabalho | Acao::IniciarSaves)
                        && estado.read().executando
                }
                on:click=move |_| agir(acao, None)
            >
                {nome}
            </button>
        }
    };
    let shizuku_pronto = move || estado.read().shizuku.permitido;
    let shizuku_texto = move || {
        let s = &estado.read().shizuku;
        match (s.instalado, s.ativo, s.permitido) {
            (false, ..) => "não instalado",
            (_, false, _) => "parado",
            (.., false) => "falta permitir",
            _ => "pronto",
        }
    };
    let permitido = move || estado.read().notificacoes && estado.read().rede_local;

    view! {
        <h1>"Heimdall teste"</h1>
        <p class="suave">
            {move || estado.with(|e| format!("{} · SDK {}", e.aparelho, e.sdk))}
        </p>
        <Show when=move || erro.read().is_some()>
            <p class="aviso" role="alert">{move || erro.get()}</p>
        </Show>
        <Show when=move || estado.read().executando>
            <div class="andamento" role="progressbar" aria-label="Trabalhando"></div>
        </Show>

        <section class="cartao">
            <h2>"Permissões"</h2>
            <Situacao nome="Notificações" ok=Signal::derive(move || estado.read().notificacoes) />
            <Situacao nome="Rede local" ok=Signal::derive(move || estado.read().rede_local) />
            <Show when=move || !permitido()>
                <div class="acoes">{botao("Permitir", Acao::PedirPermissoes)}</div>
            </Show>
        </section>

        <section class="cartao">
            <h2>"Atalho e widget"</h2>
            <p class="suave">"Adicione, feche o app e toque neles."</p>
            <div class="acoes">
                {botao("Adicionar atalho", Acao::AdicionarTile)}
                {botao("Adicionar widget", Acao::AdicionarWidget)}
                {botao("Testar aqui", Acao::IniciarTrabalho)}
            </div>
        </section>

        <section class="cartao">
            <h2>"Wi-Fi com o PC"</h2>
            <label>
                "Endereço"
                <input
                    placeholder="192.168.0.10"
                    autocomplete="off"
                    prop:value=endereco
                    on:input=move |e| endereco.set(event_target_value(&e))
                />
            </label>
            <label>
                "Código"
                <input
                    inputmode="numeric"
                    autocomplete="off"
                    prop:value=codigo
                    on:input=move |e| codigo.set(event_target_value(&e))
                />
            </label>
            <div class="acoes">
                <button
                    class="botao principal"
                    disabled=move || {
                        estado.read().executando
                            || endereco.read().trim().is_empty()
                            || codigo.read().trim().is_empty()
                    }
                    on:click=move |_| {
                        let par = Par { endereco: endereco.get(), codigo: codigo.get() };
                        agir(Acao::IniciarRede, Some(par));
                    }
                >
                    "Transferir 10 MB"
                </button>
            </div>
        </section>

        <section class="cartao">
            <h2>"Acesso aos saves"</h2>
            <Situacao nome="Shizuku" ok=Signal::derive(shizuku_pronto) texto=Signal::derive(shizuku_texto) />
            <div class="acoes">
                <Show
                    when=shizuku_pronto
                    fallback=move || botao("Permitir", Acao::PedirShizuku)
                >
                    {botao("Testar arquivo", Acao::IniciarSaves)}
                </Show>
            </div>
        </section>

        <section class="cartao">
            <h2>"Resultados"</h2>
            <Show when=move || estado.read().registros.is_empty()>
                <p class="suave">"Nenhum teste ainda."</p>
            </Show>
            <For
                each=move || estado.get().registros
                key=|r| (r.quando, r.processo)
                children=|r| view! { <Resultado registro=r /> }
            />
        </section>
    }
}

#[component]
fn Situacao(
    nome: &'static str,
    ok: Signal<bool>,
    #[prop(optional, into)] texto: Option<Signal<&'static str>>,
) -> impl IntoView {
    let texto = move || match (texto, ok.get()) {
        (Some(texto), _) => texto.get(),
        (None, true) => "permitida",
        (None, false) => "falta permitir",
    };
    view! {
        <p class="situacao">
            <span class="sinal" class:falta=move || !ok.get() aria-hidden="true">
                {move || if ok.get() { "✓" } else { "✕" }}
            </span>
            {nome}
            <span class="suave">{texto}</span>
        </p>
    }
}

/// Resumo em uma linha; os detalhes abrem ao toque.
#[component]
fn Resultado(registro: Registro) -> impl IntoView {
    let aberto = RwSignal::new(false);
    let falhou = registro.passos.iter().any(|p| !p.ok && !p.pulado);
    let origem = match registro.origem.as_str() {
        "tile" => "Atalho",
        "widget" => "Widget",
        _ => "App",
    };
    let app = if registro.app_aberto {
        "app aberto"
    } else {
        "app fechado"
    };
    let quando = js_sys::Date::new(&JsValue::from_f64(registro.quando as f64))
        .to_locale_time_string("pt-BR")
        .as_string()
        .unwrap_or_default();
    let segundos = registro.duracao_ms as f64 / 1000.0;
    view! {
        <div class:aberto=aberto>
            <button
                class="cabeca"
                aria-expanded=move || aberto.get().to_string()
                on:click=move |_| aberto.update(|a| *a = !*a)
            >
                <span class="sinal" class:falta=falhou>{if falhou { "✕" } else { "✓" }}</span>
                <span>
                    {origem} <span class="suave">{format!(" · {app} · {quando}")}</span>
                </span>
                <Seta />
            </button>
            <div class="dobra">
                <div>
                    {registro.passos.into_iter().map(passo).collect_view()}
                    <p class="passo suave">
                        {format!("{segundos:.1} s · processo {}", registro.processo)}
                    </p>
                </div>
            </div>
        </div>
    }
}

fn passo(p: Passo) -> impl IntoView {
    let (sinal, classe) = match (p.ok, p.pulado) {
        (true, _) => ("✓", "sinal"),
        (_, true) => ("–", "sinal neutro"),
        _ => ("✕", "sinal falta"),
    };
    view! {
        <div class="passo">
            <p class="situacao"><span class=classe>{sinal}</span>{p.nome}</p>
            <p class="suave">{p.resumo}</p>
            {p
                .etapas
                .into_iter()
                .map(|e| {
                    let falha = if e.ok { "" } else { " (falhou)" };
                    view! { <p class="suave">{format!("{}{falha}: {}", e.nome, e.detalhe)}</p> }
                })
                .collect_view()}
        </div>
    }
}

#[component]
pub fn Seta() -> impl IntoView {
    view! {
        <svg class="seta" width="24" height="24" viewBox="0 0 24 24" aria-hidden="true">
            <path d="M7 10l5 5 5-5" fill="none" stroke="currentColor" stroke-width="2" />
        </svg>
    }
}
