//! Trabalho local que dura o bastante para a notificação ser vista.

use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use heimdall_tipos::Passo;

use crate::gravacao::{GravacaoSegura, Hash};
use crate::{Gerador, Progresso, hex};

const BLOCOS: u64 = 50;
const BLOCO: usize = 512 * 1024;

pub fn executar(dir: &Path, pausa: Duration, progresso: Progresso) -> Passo {
    let passo = Passo::novo("Trabalho em Rust");
    let inicio = Instant::now();
    match gravar(&dir.join("trabalho.bin"), pausa, progresso) {
        Ok(hash) => passo.concluir(format!(
            "{} MB gravados em {:.1} s, SHA-256 {}…",
            BLOCOS * BLOCO as u64 / (1024 * 1024),
            inicio.elapsed().as_secs_f32(),
            &hex(&hash)[..16]
        )),
        Err(e) => passo.falhar(e.to_string()),
    }
}

fn gravar(destino: &Path, pausa: Duration, progresso: Progresso) -> io::Result<Hash> {
    let mut gravacao = GravacaoSegura::nova(destino)?;
    let mut gerador = Gerador::do_relogio();
    let mut bloco = vec![0; BLOCO];
    for n in 1..=BLOCOS {
        gerador.encher(&mut bloco);
        gravacao.escrever(&bloco)?;
        progresso("Gravando", n, BLOCOS);
        std::thread::sleep(pausa);
    }
    let hash = gravacao.concluir(None)?;
    std::fs::remove_file(destino)?;
    Ok(hash)
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::gravacao::testes::pasta_temporaria;

    #[test]
    fn avisa_o_progresso_e_limpa_a_pasta() {
        let dir = pasta_temporaria("trabalho");
        let mut ultimo = 0;
        let passo = executar(&dir, Duration::ZERO, &mut |_, n, _| ultimo = n);
        assert!(passo.ok, "{passo:?}");
        assert_eq!(ultimo, BLOCOS);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }
}
