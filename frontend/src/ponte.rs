//! Chamadas ao app. Fora do Tauri (`trunk serve`), devolve dados de exemplo.

use std::collections::BTreeMap;

use heimdall_tipos::{Acao, Cores, Estado, Par, Passo, Registro};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = invoke, catch)]
    async fn invocar(comando: &str, dados: JsValue) -> Result<JsValue, JsValue>;
}

fn no_app() -> bool {
    js_sys::Reflect::has(&window(), &"__TAURI__".into()).unwrap_or(false)
}

async fn chamar<T: DeserializeOwned>(comando: &str, dados: impl Serialize) -> Result<T, String> {
    let conversor = serde_wasm_bindgen::Serializer::json_compatible();
    let dados = dados.serialize(&conversor).map_err(|e| e.to_string())?;
    let resposta = invocar(comando, dados)
        .await
        .map_err(|e| e.as_string().unwrap_or_else(|| format!("{e:?}")))?;
    serde_wasm_bindgen::from_value(resposta).map_err(|e| e.to_string())
}

pub async fn estado() -> Result<Estado, String> {
    if no_app() {
        chamar("estado", sem_dados()).await
    } else {
        Ok(exemplo())
    }
}

pub async fn agir(acao: Acao, par: Option<Par>) -> Result<(), String> {
    #[derive(Serialize)]
    struct Dados {
        acao: Acao,
        par: Option<Par>,
    }
    if no_app() {
        chamar("agir", Dados { acao, par }).await
    } else {
        Err("Disponível só no celular".into())
    }
}

fn sem_dados() -> BTreeMap<String, String> {
    Default::default()
}

/// Troca as cores de reserva pelas cores dinâmicas do Android.
pub fn aplicar_cores() {
    if !no_app() {
        return;
    }
    spawn_local(async {
        let Ok(cores) = chamar::<Cores>("cores", sem_dados()).await else {
            return;
        };
        // Pelo CSSOM, porque a CSP do Tauri pode barrar uma tag <style>.
        let Some(raiz) = document()
            .document_element()
            .and_then(|e| e.dyn_into::<web_sys::HtmlElement>().ok())
        else {
            return;
        };
        for (tema, papeis) in [("claro", cores.claro), ("escuro", cores.escuro)] {
            for (papel, cor) in papeis {
                let _ = raiz
                    .style()
                    .set_property(&format!("--{tema}-{papel}"), &cor);
            }
        }
    });
}

fn exemplo() -> Estado {
    let mut rede = Passo::novo("Transferência por Wi-Fi");
    rede.etapa("Conectar", true, "192.168.0.10:47800");
    rede.etapa("Enviar", true, "42.0 MB/s (0.25 s)");
    rede.etapa("Receber", true, "38.1 MB/s (0.28 s)");
    let trabalho = Passo::novo("Trabalho em Rust").concluir("25 MB gravados em 5.4 s");
    let falha = Passo::novo("Transferência por Wi-Fi").falhar("código recusado pelo par");
    Estado {
        aparelho: "Exemplo no navegador".into(),
        sdk: 37,
        notificacoes: true,
        registros: vec![
            Registro {
                quando: 1_798_300_000_000,
                origem: "tile".into(),
                duracao_ms: 6200,
                processo: 1234,
                passos: vec![
                    trabalho,
                    rede.concluir("10 MB em cada sentido, hash conferido"),
                ],
                ..Registro::default()
            },
            Registro {
                quando: 1_798_290_000_000,
                origem: "app".into(),
                app_aberto: true,
                duracao_ms: 300,
                processo: 1200,
                passos: vec![falha],
            },
        ],
        ..Estado::default()
    }
}
