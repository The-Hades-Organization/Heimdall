//! Gravação segura: temporário na mesma pasta, conferência por hash e rename.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub type Hash = [u8; 32];

pub struct GravacaoSegura {
    temporario: PathBuf,
    destino: PathBuf,
    saida: BufWriter<File>,
    hash: Sha256,
}

impl GravacaoSegura {
    pub fn nova(destino: &Path) -> io::Result<Self> {
        let mut temporario = destino.as_os_str().to_owned();
        temporario.push(".parcial");
        let temporario = PathBuf::from(temporario);
        // Sobra de uma execução interrompida.
        match fs::remove_file(&temporario) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let arquivo = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporario)?;
        Ok(Self {
            temporario,
            destino: destino.to_owned(),
            saida: BufWriter::with_capacity(256 * 1024, arquivo),
            hash: Sha256::new(),
        })
    }

    pub fn escrever(&mut self, dados: &[u8]) -> io::Result<()> {
        self.hash.update(dados);
        self.saida.write_all(dados)
    }

    /// Relê o temporário e só então troca o destino.
    pub fn concluir(mut self, esperado: Option<&Hash>) -> io::Result<Hash> {
        self.saida.flush()?;
        self.saida.get_ref().sync_all()?;
        let escrito: Hash = self.hash.finalize_reset().into();
        let lido = hash_do_arquivo(&self.temporario)?;
        if lido != escrito || esperado.is_some_and(|e| *e != lido) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "hash não confere; destino mantido",
            ));
        }
        fs::rename(&self.temporario, &self.destino)?;
        Ok(lido)
    }
}

impl Drop for GravacaoSegura {
    fn drop(&mut self) {
        // Depois do rename o temporário não existe mais; antes, é resto.
        let _ = fs::remove_file(&self.temporario);
    }
}

pub fn hash_do_arquivo(caminho: &Path) -> io::Result<Hash> {
    let mut arquivo = File::open(caminho)?;
    let mut hash = Sha256::new();
    let mut bloco = vec![0; 256 * 1024];
    loop {
        match arquivo.read(&mut bloco)? {
            0 => return Ok(hash.finalize().into()),
            n => hash.update(&bloco[..n]),
        }
    }
}

#[cfg(test)]
pub(crate) mod testes {
    use super::*;

    /// Pasta limpa dentro de `target/`, para não usar /tmp.
    pub(crate) fn pasta_temporaria(nome: &str) -> PathBuf {
        let pasta = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/testes")
            .join(nome);
        let _ = fs::remove_dir_all(&pasta);
        fs::create_dir_all(&pasta).unwrap();
        pasta
    }

    #[test]
    fn troca_o_destino_quando_o_hash_confere() {
        let destino = pasta_temporaria("troca").join("a");
        fs::write(&destino, b"velho").unwrap();
        let mut g = GravacaoSegura::nova(&destino).unwrap();
        g.escrever(b"no").unwrap();
        g.escrever(b"vo").unwrap();
        g.concluir(Some(&Sha256::digest(b"novo").into())).unwrap();
        assert_eq!(fs::read(&destino).unwrap(), b"novo");
    }

    #[test]
    fn mantem_o_destino_quando_o_hash_difere() {
        let pasta = pasta_temporaria("mantem");
        let destino = pasta.join("a");
        fs::write(&destino, b"velho").unwrap();
        let mut g = GravacaoSegura::nova(&destino).unwrap();
        g.escrever(b"novo").unwrap();
        assert!(g.concluir(Some(&[0; 32])).is_err());
        assert_eq!(fs::read(&destino).unwrap(), b"velho");
        assert_eq!(fs::read_dir(&pasta).unwrap().count(), 1);
    }
}
