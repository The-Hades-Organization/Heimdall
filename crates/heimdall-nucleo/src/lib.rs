//! Porta JNI do núcleo, carregada pelo foreground service e, no processo com
//! uid shell, pelo serviço do Shizuku. Não depende do Tauri, da Activity nem do
//! WebView.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::time::Duration;

use heimdall_core::{Progresso, acesso, rede, registro, trabalho};
use heimdall_tipos::{Passo, Registro};
use jni::JNIEnv;
use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::jstring;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(tag = "acao", rename_all = "camelCase")]
enum Pedido {
    Trabalho { dir: PathBuf },
    Rede { dir: PathBuf },
    Registrar { dir: PathBuf, registro: Registro },
}

fn atender(pedido: Pedido, progresso: Progresso) -> Passo {
    match pedido {
        Pedido::Trabalho { dir } => trabalho::executar(&dir, Duration::from_millis(100), progresso),
        Pedido::Rede { dir } => match registro::ler_par(&dir) {
            Some(par) => rede::testar(&par, &dir, rede::TAMANHO_TESTE, progresso),
            None => Passo {
                pulado: true,
                ..Passo::novo("Transferência por Wi-Fi").falhar("Nenhum PC salvo")
            },
        },
        Pedido::Registrar { dir, registro } => {
            let passo = Passo::novo("Registrar");
            match registro::acrescentar(&dir, registro) {
                Ok(()) => passo.concluir("salvo"),
                Err(e) => passo.falhar(e.to_string()),
            }
        }
    }
}

/// `Nucleo.executar(pedido: String, progresso: Progresso): String`
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_hades_heimdall_ponte_Nucleo_executar<'l>(
    mut env: JNIEnv<'l>,
    _classe: JClass<'l>,
    pedido: JString<'l>,
    progresso: JObject<'l>,
) -> jstring {
    devolver(&mut env, |env| responder(env, &pedido, &progresso))
}

/// `NucleoPrivilegiado.ciclo(nome: String): String`
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_hades_heimdall_ponte_NucleoPrivilegiado_ciclo<'l>(
    mut env: JNIEnv<'l>,
    _classe: JClass<'l>,
    nome: JString<'l>,
) -> jstring {
    devolver(&mut env, |env| {
        Ok(acesso::ciclo_terraria(&texto(env, &nome)?))
    })
}

/// `NucleoPrivilegiado.recusas(): String`
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_hades_heimdall_ponte_NucleoPrivilegiado_recusas<'l>(
    mut env: JNIEnv<'l>,
    _classe: JClass<'l>,
) -> jstring {
    devolver(&mut env, |_| Ok(acesso::testar_recusas()))
}

/// Nenhum pânico pode atravessar a fronteira JNI.
fn devolver(env: &mut JNIEnv, f: impl FnOnce(&mut JNIEnv) -> Result<Passo, String>) -> jstring {
    let passo = catch_unwind(AssertUnwindSafe(|| f(env)))
        .unwrap_or_else(|_| Err("Falha interna no Rust".into()))
        .unwrap_or_else(|erro| Passo::novo("Núcleo").falhar(erro));
    let json = serde_json::to_string(&passo).unwrap_or_default();
    env.new_string(json)
        .map_or(std::ptr::null_mut(), JString::into_raw)
}

fn texto(env: &mut JNIEnv, s: &JString) -> Result<String, String> {
    env.get_string(s)
        .map(Into::into)
        .map_err(|e| format!("Texto inválido do Kotlin: {e}"))
}

fn responder(env: &mut JNIEnv, pedido: &JString, progresso: &JObject) -> Result<Passo, String> {
    let pedido =
        serde_json::from_str(&texto(env, pedido)?).map_err(|e| format!("Pedido inválido: {e}"))?;
    Ok(atender(pedido, &mut |fase, feito, total| {
        // Um erro no aviso não pode derrubar o trabalho.
        let _ = avisar(env, progresso, fase, feito, total);
        if env.exception_check().unwrap_or(false) {
            let _ = env.exception_clear();
        }
    }))
}

fn avisar(
    env: &mut JNIEnv,
    progresso: &JObject,
    fase: &str,
    feito: u64,
    total: u64,
) -> jni::errors::Result<()> {
    // O quadro local evita acumular referências nos laços longos.
    env.with_local_frame(4, |env| {
        let fase = env.new_string(fase)?;
        let args = [
            JValue::Object(&fase),
            JValue::Long(feito as i64),
            JValue::Long(total as i64),
        ];
        env.call_method(progresso, "avancar", "(Ljava/lang/String;JJ)V", &args)?;
        Ok(())
    })
}
