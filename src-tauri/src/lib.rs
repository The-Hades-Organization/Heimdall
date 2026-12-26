//! App do protótipo: expõe três comandos à interface Leptos.

use std::path::Path;

use heimdall_core::{rede, registro};
use heimdall_ponte::Ponte;
use heimdall_tipos::{Acao, Cores, Estado, Par};
use tauri::State;

type Wry = tauri::Wry;

#[tauri::command]
async fn estado(ponte: State<'_, Ponte<Wry>>) -> Result<Estado, String> {
    let mut estado: Estado = ponte.chamar("estado", ()).await?;
    let dir = Path::new(&estado.dir);
    estado.registros = registro::ler(dir);
    estado.par = registro::ler_par(dir);
    Ok(estado)
}

#[tauri::command]
async fn cores(ponte: State<'_, Ponte<Wry>>) -> Result<Cores, String> {
    ponte.chamar("cores", ()).await
}

#[tauri::command]
async fn agir(ponte: State<'_, Ponte<Wry>>, acao: Acao, par: Option<Par>) -> Result<(), String> {
    if let Some(par) = par {
        rede::ler_endereco(&par.endereco)?;
        let estado: Estado = ponte.chamar("estado", ()).await?;
        registro::salvar_par(Path::new(&estado.dir), &par).map_err(|e| e.to_string())?;
    }
    ponte.chamar(acao.comando(), ()).await
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(heimdall_ponte::iniciar())
        .invoke_handler(tauri::generate_handler![estado, cores, agir])
        .run(tauri::generate_context!())
        .expect("falha ao iniciar o app");
}
