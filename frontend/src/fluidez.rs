//! Lista, dobra e painel com dados inventados, e um medidor de quadros.

use std::cell::RefCell;
use std::rc::Rc;

use leptos::prelude::*;

use crate::testes::Seta;

const GRUPOS: usize = 5;
const SAVES: usize = 24;
const DURACAO_MS: f64 = 5000.0;

#[component]
pub fn Fluidez() -> impl IntoView {
    let abertos: Vec<_> = (0..GRUPOS).map(|n| RwSignal::new(n < 2)).collect();
    let escolhido = RwSignal::new(None::<String>);
    // Mantém o texto durante a animação de saída.
    let titulo = RwSignal::new(String::new());
    let painel = move || escolhido.read().is_some();
    let medicao = RwSignal::new(None::<String>);
    let medindo = RwSignal::new(false);

    let abrir = move |nome: String| {
        titulo.set(nome.clone());
        escolhido.set(Some(nome));
    };
    let para_medir = abertos.clone();
    let medir = move |_| {
        medindo.set(true);
        medicao.set(None);
        let abertos = para_medir.clone();
        let mut fase = 0;
        percorrer(
            move |passou| {
                // A cada 500 ms muda algo na tela enquanto a página rola.
                let atual = (passou / 500.0) as usize;
                if atual != fase {
                    fase = atual;
                    match atual % 3 {
                        0 => escolhido.set(None),
                        1 => abertos[atual % GRUPOS].update(|a| *a = !*a),
                        _ => abrir("Mundo de exemplo".into()),
                    }
                }
                let altura = document()
                    .document_element()
                    .map_or(0.0, |e| f64::from(e.scroll_height()));
                let onda = (1.0 - (passou / DURACAO_MS * std::f64::consts::TAU).cos()) / 2.0;
                window().scroll_to_with_x_and_y(0.0, onda * altura * 0.6);
            },
            move |quadros| {
                escolhido.set(None);
                medindo.set(false);
                medicao.set(Some(resumir(quadros)));
                window().scroll_to_with_x_and_y(0.0, 0.0);
            },
        );
    };

    view! {
        <h1>"Fluidez"</h1>
        <p class="suave">"Role, abra e feche. Os itens são inventados."</p>
        <div class="acoes">
            <button class="botao principal" disabled=medindo on:click=medir>
                "Medir por 5 s"
            </button>
        </div>
        <p class="situacao" role="status">{medicao}</p>

        {abertos
            .into_iter()
            .enumerate()
            .map(|(g, aberto)| {
                view! {
                    <section class="cartao" class:aberto=aberto>
                        <button
                            class="cabeca"
                            aria-expanded=move || aberto.get().to_string()
                            on:click=move |_| aberto.update(|a| *a = !*a)
                        >
                            <span class="sinal">{g + 1}</span>
                            <h2>{format!("Jogo {}", g + 1)}</h2>
                            <Seta />
                        </button>
                        <div class="dobra">
                            <div>
                                {(1..=SAVES)
                                    .map(|n| {
                                        let nome = format!("Mundo {}.{n}", g + 1);
                                        let rotulo = nome.clone();
                                        view! {
                                            <button
                                                class="save"
                                                on:click=move |_| abrir(nome.clone())
                                            >
                                                <span>{rotulo}</span>
                                                <span class="suave">{format!("há {n} h")}</span>
                                            </button>
                                        }
                                    })
                                    .collect_view()}
                            </div>
                        </div>
                    </section>
                }
            })
            .collect_view()}

        <div class="veu" class:visivel=painel on:click=move |_| escolhido.set(None)></div>
        <div class="painel" class:visivel=painel role="dialog" aria-label=titulo>
            <h2>{titulo}</h2>
            <p class="suave">"12 min jogados · 1,4 MB"</p>
            <div class="acoes">
                <button class="botao" on:click=move |_| escolhido.set(None)>"Fechar"</button>
            </div>
        </div>
    }
}

/// Chama `quadro` a cada quadro e entrega os intervalos, em ms, ao final.
fn percorrer(mut quadro: impl FnMut(f64) + 'static, fim: impl FnOnce(Vec<f64>) + 'static) {
    let agora = || window().performance().map_or(0.0, |p| p.now());
    let inicio = agora();
    let mut anterior = inicio;
    let mut intervalos = Vec::new();
    let mut fim = Some(fim);

    type Laco = Rc<RefCell<Option<Box<dyn FnMut() -> bool>>>>;
    let laco: Laco = Rc::default();
    *laco.borrow_mut() = Some(Box::new(move || {
        let instante = agora();
        intervalos.push(instante - anterior);
        anterior = instante;
        if instante - inicio < DURACAO_MS {
            quadro(instante - inicio);
            return true;
        }
        if let Some(fim) = fim.take() {
            fim(std::mem::take(&mut intervalos));
        }
        false
    }));
    fn agendar(laco: Laco) {
        request_animation_frame(move || {
            let continua = laco.borrow_mut().as_mut().is_some_and(|f| f());
            if continua {
                agendar(laco);
            }
        });
    }
    agendar(laco);
}

fn resumir(mut q: Vec<f64>) -> String {
    if q.is_empty() {
        return "Sem quadros".into();
    }
    let total: f64 = q.iter().sum();
    let media = 1000.0 * q.len() as f64 / total;
    q.sort_by(f64::total_cmp);
    let p95 = q[(q.len() * 95 / 100).min(q.len() - 1)];
    let lentos = q.iter().filter(|ms| **ms > 20.0).count();
    format!(
        "{media:.0} quadros/s · 95% até {p95:.1} ms · {lentos} de {} acima de 20 ms",
        q.len()
    )
}
