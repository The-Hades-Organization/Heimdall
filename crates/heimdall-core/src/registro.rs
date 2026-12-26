//! Resultados e par salvos na pasta privada do app.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use heimdall_tipos::{Par, Registro};

use crate::gravacao::GravacaoSegura;

const RESULTADOS: &str = "resultados.json";
const PAR: &str = "par.json";
const LIMITE: usize = 20;

pub fn agora_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Do mais novo para o mais antigo. Arquivo ausente ou inválido vira lista vazia.
pub fn ler(dir: &Path) -> Vec<Registro> {
    fs::read(dir.join(RESULTADOS))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn acrescentar(dir: &Path, registro: Registro) -> io::Result<()> {
    let mut todos = ler(dir);
    todos.insert(0, registro);
    todos.truncate(LIMITE);
    gravar(&dir.join(RESULTADOS), &serde_json::to_vec(&todos)?)
}

pub fn ler_par(dir: &Path) -> Option<Par> {
    serde_json::from_slice(&fs::read(dir.join(PAR)).ok()?).ok()
}

pub fn salvar_par(dir: &Path, par: &Par) -> io::Result<()> {
    gravar(&dir.join(PAR), &serde_json::to_vec(par)?)
}

fn gravar(destino: &Path, dados: &[u8]) -> io::Result<()> {
    let mut g = GravacaoSegura::nova(destino)?;
    g.escrever(dados)?;
    g.concluir(None).map(|_| ())
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::gravacao::testes::pasta_temporaria;

    #[test]
    fn guarda_os_mais_novos_primeiro_e_respeita_o_limite() {
        let dir = pasta_temporaria("registro");
        for quando in 0..25 {
            let r = Registro {
                quando,
                ..Registro::default()
            };
            acrescentar(&dir, r).unwrap();
        }
        let lidos = ler(&dir);
        assert_eq!(lidos.len(), LIMITE);
        assert_eq!(lidos[0].quando, 24);
    }
}
